//! System information: version, boot info, reboot paths.

use core::cell::OnceCell;

use critical_section::Mutex;
use protocol::JsonWriter;

use crate::obs;

pub const FW_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const FW_GIT: &str = env!("FW_GIT");
pub const FW_BUILT: &str = env!("FW_BUILT");

/// Why the chip last reset.
#[derive(Clone, Copy)]
pub struct BootInfo {
    pub reset: &'static str,
    pub panicked: bool,
    pub serial: [u8; 16],
}

static BOOT: Mutex<OnceCell<BootInfo>> = Mutex::new(OnceCell::new());

pub fn set_boot_info(b: BootInfo) {
    critical_section::with(|cs| {
        let _ = BOOT.borrow(cs).set(b);
    });
}

pub fn boot_info() -> Option<BootInfo> {
    critical_section::with(|cs| BOOT.borrow(cs).get().copied())
}

/// Reset cause from the watchdog and chip-reset registers.
pub fn reset_reason() -> &'static str {
    let wd = embassy_rp::pac::WATCHDOG.reason().read();
    if wd.force() {
        return "watchdog_forced";
    }
    if wd.timer() {
        return "watchdog_timeout";
    }
    let chip = embassy_rp::pac::VREG_AND_CHIP_RESET.chip_reset().read();
    if chip.had_psm_restart() {
        "debug"
    } else if chip.had_run() {
        "run_pin"
    } else if chip.had_por() {
        "power_on"
    } else {
        "unknown"
    }
}

pub fn write_version(w: &mut JsonWriter) {
    w.str("fw", FW_VERSION).str("git", FW_GIT).str("built", FW_BUILT).str("board", "pico_w");
    if let Some(b) = boot_info() {
        w.str("serial", core::str::from_utf8(&b.serial).unwrap_or("?"));
    }
}

pub fn write_status(w: &mut JsonWriter) {
    w.u64("us", obs::now_us());
    if let Some(b) = boot_info() {
        w.str("reset", b.reset).bool("prev_panic", b.panicked);
    }
    use portable_atomic::Ordering::Relaxed;
    let src = match crate::audio::CUR_SRC.load(Relaxed) {
        1 => "usb",
        2 => "bt",
        3 => "tone",
        _ => "none",
    };
    w.str("input", src);
    if src == "tone" {
        w.u64("tone_hz", crate::audio::CUR_TONE_HZ.load(Relaxed) as u64);
    }
    w.str("mute", crate::control::phase_name(crate::control::PHASE.load(Relaxed)));
    w.begin_obj("format")
        .u64("rate", crate::audio::CUR_RATE.load(Relaxed) as u64)
        .u64("slot_bits", 32)
        .end_obj();
    w.str("tap", crate::tap::mode().name());
    w.begin_obj("bt").str("state", "off").end_obj();
    crate::console::write_levels(w);
}

/// Reboot into the RP2040 ROM USB bootloader (BOOTSEL, FR-OBS-C6).
pub fn reboot_to_bootsel() -> ! {
    // gpio mask 0: no activity LED; interface mask 0: enable both MSD and PICOBOOT.
    embassy_rp::rom_data::reset_to_usb_boot(0, 0);
    #[allow(clippy::empty_loop)]
    loop {}
}
