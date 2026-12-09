//! Pico-Dual-Sink firmware: USB Audio + Bluetooth A2DP receiver for Pico W.
//!
//! Milestone status: M3 (I2S output on core 1, test tone, mute sequence,
//! CRC tap). USB Audio comes in M4, Bluetooth in M6+.
#![no_std]
#![no_main]

mod audio;
mod console;
mod control;
mod metrics;
mod obs;
mod panic;
mod spsc;
mod sys;
mod tap;

use embassy_executor::Spawner;
use embassy_rp::bind_interrupts;
use embassy_rp::executor::Executor;
use embassy_rp::flash::Flash;
use embassy_rp::multicore::{Stack, spawn_core1};
use embassy_rp::mode::Blocking;
use embassy_rp::peripherals::USB;
use embassy_rp::usb::{Driver, InterruptHandler};
use embassy_usb::UsbDevice;
use embassy_usb::class::cdc_acm::device::{CdcAcmClass, Config as CdcConfig, State};
use protocol::{Category, Level};
use static_cell::StaticCell;

/// `info!(cat, "event", |w| { ... })`: log an INFO event with fields.
#[macro_export]
macro_rules! info {
    ($cat:expr, $ev:expr, $f:expr) => {
        $crate::obs::log($cat, ::protocol::Level::Info, $ev, $f)
    };
    ($cat:expr, $ev:expr) => {
        $crate::obs::log($cat, ::protocol::Level::Info, $ev, |_| {})
    };
}

bind_interrupts!(struct Irqs {
    USBCTRL_IRQ => InterruptHandler<USB>;
});

const FLASH_SIZE: usize = 2 * 1024 * 1024;

/// USB identity. pid.codes test VID/PID (allowed for personal use, §4.5).
const USB_VID: u16 = 0x1209;
const USB_PID: u16 = 0x0001;
/// Bump whenever the descriptor layout changes, so Windows re-reads it.
const USB_BCD_DEVICE: u16 = 0x0100;

type UsbDriver = Driver<'static, USB>;

#[embassy_executor::main(executor = "embassy_rp::executor::Executor", entry = "cortex_m_rt::entry")]
async fn main(spawner: Spawner) {
    let p = embassy_rp::init(Default::default());

    // Boot information (FR-OBS-L2: boot event with version and reset cause).
    let reset = sys::reset_reason();
    let mut panicked = false;
    panic::take_previous(|msg| {
        panicked = true;
        obs::log(Category::Sys, Level::Error, "prev_panic", |w| {
            w.str("msg", msg);
        });
    });
    let serial = {
        let mut flash = Flash::<Blocking, FLASH_SIZE>::new_blocking(p.FLASH);
        let mut uid = [0u8; 8];
        let mut hex = [b'0'; 16];
        if flash.blocking_unique_id(&mut uid).is_ok() {
            const H: &[u8; 16] = b"0123456789ABCDEF";
            for (i, b) in uid.iter().enumerate() {
                hex[2 * i] = H[(b >> 4) as usize];
                hex[2 * i + 1] = H[(b & 0xf) as usize];
            }
        }
        hex
    };
    sys::set_boot_info(sys::BootInfo { reset, panicked, serial });
    info!(Category::Sys, "boot", |w| {
        sys::write_version(w);
        w.str("reset", reset);
    });

    // Core 1: the audio path, with its own executor (NFR-P: USB/console
    // traffic on core 0 cannot delay DMA refills).
    static mut CORE1_STACK: Stack<8192> = Stack::new();
    static EXECUTOR1: StaticCell<Executor> = StaticCell::new();
    let res = audio::Resources { pio: p.PIO1, dma: p.DMA_CH0, bclk: p.PIN_20, lrclk: p.PIN_21, data: p.PIN_22 };
    spawn_core1(
        p.CORE1,
        // SAFETY: the only reference to the core-1 stack, taken once at boot.
        unsafe { &mut *core::ptr::addr_of_mut!(CORE1_STACK) },
        move || {
            let executor1 = EXECUTOR1.init(Executor::new());
            executor1.run(|spawner| spawner.spawn(audio::audio_task(res).unwrap()))
        },
    );
    spawner.spawn(control::control_task().unwrap());

    // USB composite device: CDC#1 (console) + CDC#2 (tap). UAC joins in M4.
    let driver = Driver::new(p.USB, Irqs);
    let mut config = embassy_usb::Config::new(USB_VID, USB_PID);
    config.manufacturer = Some("Pico-Dual-Sink");
    config.product = Some("PicoW Dual Audio");
    static SERIAL: StaticCell<[u8; 16]> = StaticCell::new();
    let serial = SERIAL.init(serial);
    config.serial_number = core::str::from_utf8(serial).ok();
    config.device_release = USB_BCD_DEVICE;
    config.max_power = 250;
    config.max_packet_size_0 = 64;
    config.composite_with_iads = true;
    config.device_class = 0xEF;
    config.device_sub_class = 0x02;
    config.device_protocol = 0x01;

    static CONFIG_DESC: StaticCell<[u8; 512]> = StaticCell::new();
    static BOS_DESC: StaticCell<[u8; 64]> = StaticCell::new();
    static CONTROL_BUF: StaticCell<[u8; 128]> = StaticCell::new();
    let mut builder = embassy_usb::Builder::new(
        driver,
        config,
        CONFIG_DESC.init([0; 512]),
        BOS_DESC.init([0; 64]),
        &mut [],
        CONTROL_BUF.init([0; 128]),
    );

    static CONSOLE_STATE: StaticCell<State> = StaticCell::new();
    let console = CdcAcmClass::new(&mut builder, CONSOLE_STATE.init(State::new()), CdcConfig::new());
    static TAP_STATE: StaticCell<State> = StaticCell::new();
    let tap = CdcAcmClass::new(&mut builder, TAP_STATE.init(State::new()), CdcConfig::new());

    let usb = builder.build();
    spawner.spawn(usb_task(usb).unwrap());

    let (tx, rx, ctl) = console.split_with_control();
    spawner.spawn(console::writer_task(tx).unwrap());
    spawner.spawn(console::reader_task(rx).unwrap());
    spawner.spawn(console::control_task(ctl).unwrap());
    spawner.spawn(metrics::metrics_task().unwrap());
    spawner.spawn(tap::tap_task(tap).unwrap());
}

#[embassy_executor::task]
async fn usb_task(mut usb: UsbDevice<'static, UsbDriver>) -> ! {
    usb.run().await
}
