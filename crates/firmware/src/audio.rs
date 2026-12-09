//! Audio output path (core 1): source → gain/mute stage → I2S (PIO1 + DMA).
//!
//! Core 0 (`control`) owns the verified mute state machine and sends
//! commands; this side executes them and reports events:
//!
//! - `Mute`: ramp the output to zero over `RAMP_MS` (FR-MUTE-4), then send
//!   zeros (FR-MUTE-7). Once two whole blocks of zeros have been handed to the
//!   DMA (so the DAC is being fed zeros), report `Silent` (FR-MUTE-1).
//! - `Apply`: apply an output configuration. A sample-rate change writes the
//!   PIO clock divider and reads it back (`RegReadback`, FR-MUTE-5 ①); the
//!   source switch is reported with `SwitchDone` (FR-MUTE-5 ②).
//! - `Unmute`: discard buffered input (FR-MUTE-8) and ramp back up.
//!
//! The I2S slot is always 32 bits (64·fs); samples live in the slot domain
//! of `audio_core::convert`.

use audio_core::convert;
use embassy_rp::dma::{self, Channel};
use embassy_rp::pac;
use embassy_rp::peripherals::{DMA_CH0, PIN_20, PIN_21, PIN_22, PIO1};
use embassy_rp::pio::{
    Config, Direction, FifoJoin, InterruptHandler as PioIrq, Pio, ShiftConfig, ShiftDirection, StateMachine,
};
use embassy_rp::{Peri, bind_interrupts, mode};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel as Chan;
use portable_atomic::{AtomicU32, AtomicU8, Ordering};

use crate::tap;

/// Mute ramp length (FR-MUTE-4).
pub const RAMP_MS: u32 = 4;
/// Largest block: 1 ms at 48 kHz.
const MAX_FRAMES: usize = 48;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rate {
    R44100,
    R48000,
}

impl Rate {
    pub const fn hz(self) -> u32 {
        match self {
            Rate::R44100 => 44_100,
            Rate::R48000 => 48_000,
        }
    }
    pub fn from_hz(hz: u32) -> Option<Rate> {
        match hz {
            44_100 => Some(Rate::R44100),
            48_000 => Some(Rate::R48000),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(dead_code)] // Usb from M4, Bt from M7
pub enum Source {
    None,
    Usb,
    Bt,
    /// Test tone, in Hz (console command `tone`).
    Tone(u32),
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Source::None => "none",
            Source::Usb => "usb",
            Source::Bt => "bt",
            Source::Tone(_) => "tone",
        }
    }
    pub fn code(self) -> u8 {
        match self {
            Source::None => 0,
            Source::Usb => 1,
            Source::Bt => 2,
            Source::Tone(_) => 3,
        }
    }
}

/// Output configuration: every change to it goes through the mute sequence.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct OutCfg {
    pub rate: Rate,
    pub source: Source,
}

pub const BOOT_CFG: OutCfg = OutCfg { rate: Rate::R48000, source: Source::None };

pub enum Cmd {
    Mute,
    Apply { generation: u32, cfg: OutCfg },
    Unmute,
}

pub enum Evt {
    Silent,
    RegReadback { generation: u32, wrote: u32, read: u32 },
    SwitchDone { generation: u32 },
}

pub static CMD: Chan<CriticalSectionRawMutex, Cmd, 4> = Chan::new();
pub static EVT: Chan<CriticalSectionRawMutex, Evt, 8> = Chan::new();

// Metrics (FR-OBS-M1), written by core 1.
pub static BLOCKS: AtomicU32 = AtomicU32::new(0);
/// The I2S state machine found its FIFO empty: an output underrun (xrun).
pub static XRUNS: AtomicU32 = AtomicU32::new(0);
/// Host/sender volume gain, Q16 (UNITY = bit-perfect).
pub static VOLUME_GAIN: AtomicU32 = AtomicU32::new(convert::UNITY);
/// 1 while the output is ramping down or muted.
pub static MUTED: AtomicU8 = AtomicU8::new(1);
/// Time spent filling the last block, µs (load of core 1).
pub static BUSY_US: AtomicU32 = AtomicU32::new(0);
/// Applied output configuration, for `status`.
pub static CUR_RATE: AtomicU32 = AtomicU32::new(48_000);
pub static CUR_SRC: AtomicU8 = AtomicU8::new(0);
pub static CUR_TONE_HZ: AtomicU32 = AtomicU32::new(0);

pub struct Resources {
    pub pio: Peri<'static, PIO1>,
    pub dma: Peri<'static, DMA_CH0>,
    pub bclk: Peri<'static, PIN_20>,
    pub lrclk: Peri<'static, PIN_21>,
    pub data: Peri<'static, PIN_22>,
}

bind_interrupts!(struct Irqs {
    PIO1_IRQ_0 => PioIrq<PIO1>;
    DMA_IRQ_0 => dma::InterruptHandler<DMA_CH0>;
});

/// PIO clock divider (16.8 fixed point): the program spends 2 cycles per
/// bit, 64 bits per frame.
fn clkdiv_x256(rate: Rate) -> u32 {
    let sys = embassy_rp::clocks::clk_sys_freq() as u64;
    let target = rate.hz() as u64 * 64 * 2;
    ((sys * 256 + target / 2) / target) as u32
}

fn read_clkdiv() -> u32 {
    let rb = pac::PIO1.sm(0).clkdiv().read();
    ((rb.int() as u32) << 8) | rb.frac() as u32
}

/// Write the I2S state machine's clock divider and read it back (FR-MUTE-5 ①).
fn set_rate(sm: &mut StateMachine<'static, PIO1, 0>, rate: Rate) -> (u32, u32) {
    let div = clkdiv_x256(rate);
    pac::PIO1.sm(0).clkdiv().write(|w| {
        w.set_int((div >> 8) as u16);
        w.set_frac((div & 0xff) as u8);
    });
    sm.clkdiv_restart();
    (div, read_clkdiv())
}

/// Frames in block number `n`: 48 at 48 kHz; at 44.1 kHz 44 or 45, so that
/// every 10 blocks hold exactly 441 frames.
fn block_frames(rate: Rate, n: u32) -> usize {
    match rate {
        Rate::R48000 => 48,
        Rate::R44100 => {
            if n % 10 == 0 { 45 } else { 44 }
        }
    }
}

const SINE: [i16; 256] = include!("sine.in");

/// A configuration change waiting for the DMA to drain (rate changes).
struct PendingApply {
    generation: u32,
    cfg: OutCfg,
}

/// Producer-side state between blocks.
struct Gen {
    cfg: OutCfg,
    muting: bool,
    ramp_pos: u32,
    zero_blocks: u32,
    silent_reported: bool,
    phase: u32,
    block_no: u32,
    sample_pos: u64,
    pending: Option<PendingApply>,
    tap: tap::BlockTap,
}

impl Gen {
    /// Fill `out` with the next block. Returns the number of u32 words.
    fn fill(&mut self, out: &mut [u32; 2 * MAX_FRAMES]) -> usize {
        let t0 = embassy_time::Instant::now();
        let frames = block_frames(self.cfg.rate, self.block_no);
        let out = &mut out[..2 * frames];
        match self.cfg.source {
            Source::Tone(hz) => {
                let inc = (((hz as u64) << 32) / self.cfg.rate.hz() as u64) as u32;
                for f in 0..frames {
                    // -6 dBFS sine.
                    let s = convert::i16_to_slot(SINE[(self.phase >> 24) as usize] / 2) as u32;
                    self.phase = self.phase.wrapping_add(inc);
                    out[2 * f] = s;
                    out[2 * f + 1] = s;
                }
            }
            // USB arrives in M4, BT in M7: silence until then.
            Source::None | Source::Usb | Source::Bt => out.fill(0),
        }

        // Gain stage: volume × mute ramp. At unity the samples pass untouched
        // (bit-perfect, `Proofs.Convert.bit_perfect_16/24`).
        let ramp_len = self.cfg.rate.hz() * RAMP_MS / 1000;
        let vol = VOLUME_GAIN.load(Ordering::Relaxed);
        let mut all_zero = true;
        for f in 0..frames {
            if self.muting {
                self.ramp_pos = self.ramp_pos.saturating_sub(1);
            } else if self.ramp_pos < ramp_len {
                self.ramp_pos += 1;
            }
            let g = if self.ramp_pos >= ramp_len {
                vol
            } else {
                convert::mul_gain(vol, convert::ramp_gain(self.ramp_pos, ramp_len))
            };
            for c in 0..2 {
                // FR-MUTE-7: once the ramp is down every sample is exactly 0.
                let v = if self.ramp_pos == 0 { 0 } else { convert::apply_gain(out[2 * f + c] as i32, g) };
                all_zero &= v == 0;
                out[2 * f + c] = v as u32;
            }
        }

        self.tap.block(out, self.sample_pos, self.cfg);
        self.block_no = self.block_no.wrapping_add(1);
        self.sample_pos += frames as u64;
        BLOCKS.store(self.block_no, Ordering::Relaxed);

        if self.muting && all_zero && self.ramp_pos == 0 {
            self.zero_blocks = self.zero_blocks.saturating_add(1);
        }
        BUSY_US.store(t0.elapsed().as_micros() as u32, Ordering::Relaxed);
        2 * frames
    }

    /// After a block was queued: report silence once the DAC is fed zeros.
    fn after_queue(&mut self) {
        if self.muting && !self.silent_reported && self.zero_blocks >= 2 {
            self.silent_reported = true;
            let _ = EVT.try_send(Evt::Silent);
        }
    }

    /// Handle pending commands. A rate change needs the state machine
    /// stopped between transfers, so it is parked in `pending`.
    fn commands(&mut self) {
        while let Ok(cmd) = CMD.try_receive() {
            match cmd {
                Cmd::Mute => {
                    self.muting = true;
                    self.silent_reported = false;
                    self.zero_blocks = 0;
                    MUTED.store(1, Ordering::Relaxed);
                }
                Cmd::Apply { generation, cfg } => {
                    if cfg.rate != self.cfg.rate {
                        self.pending = Some(PendingApply { generation, cfg });
                    } else {
                        // No register to write: the read-back confirms it holds.
                        let (wrote, read) = (clkdiv_x256(cfg.rate), read_clkdiv());
                        self.apply(generation, cfg, wrote, read);
                    }
                }
                Cmd::Unmute => {
                    // FR-MUTE-8: input buffered while muted is dropped here
                    // (USB/BT rings, from M4).
                    self.muting = false;
                    MUTED.store(0, Ordering::Relaxed);
                }
            }
        }
    }

    fn apply(&mut self, generation: u32, cfg: OutCfg, wrote: u32, read: u32) {
        self.cfg = cfg;
        CUR_RATE.store(cfg.rate.hz(), Ordering::Relaxed);
        CUR_SRC.store(cfg.source.code(), Ordering::Relaxed);
        CUR_TONE_HZ.store(if let Source::Tone(hz) = cfg.source { hz } else { 0 }, Ordering::Relaxed);
        self.phase = 0;
        let _ = EVT.try_send(Evt::RegReadback { generation, wrote, read });
        let _ = EVT.try_send(Evt::SwitchDone { generation });
    }

    /// Between transfers: apply a parked rate change. The FIFO runs dry for
    /// a moment, which is harmless: the output is muted (zeros) here.
    fn idle(&mut self, sm: &mut StateMachine<'static, PIO1, 0>) {
        if let Some(p) = self.pending.take() {
            let (wrote, read) = set_rate(sm, p.cfg.rate);
            self.apply(p.generation, p.cfg, wrote, read);
            let _ = sm.tx().stalled(); // expected, not an xrun
        } else if sm.tx().stalled() {
            XRUNS.add(1, Ordering::Relaxed);
        }
    }
}

#[embassy_executor::task]
pub async fn audio_task(r: Resources) -> ! {
    let Pio { mut common, mut sm0, .. } = Pio::new(r.pio, Irqs);

    // Same program as embassy-rp's PioI2sOut, kept here so that we own the
    // state machine (clock divider read-back, stall flag).
    let prg = pio::pio_asm!(
        ".side_set 2",
        "    mov x, y           side 0b01",
        "left_data:",
        "    out pins, 1        side 0b00",
        "    jmp x-- left_data  side 0b01",
        "    out pins, 1        side 0b10",
        "    mov x, y           side 0b11",
        "right_data:",
        "    out pins, 1         side 0b10",
        "    jmp x-- right_data side 0b11",
        "    out pins, 1         side 0b00",
    );
    let prg = common.load_program(&prg.program);
    let data = common.make_pio_pin(r.data);
    let bclk = common.make_pio_pin(r.bclk);
    let lrclk = common.make_pio_pin(r.lrclk);
    let mut cfg = Config::default();
    cfg.use_program(&prg, &[&bclk, &lrclk]);
    cfg.set_out_pins(&[&data]);
    cfg.shift_out = ShiftConfig { threshold: 32, direction: ShiftDirection::Left, auto_fill: true };
    cfg.fifo_join = FifoJoin::TxOnly;
    sm0.set_config(&cfg);
    sm0.set_pin_dirs(Direction::Out, &[&data, &bclk, &lrclk]);
    // SAFETY: executes `set y` on a stopped state machine; 32-bit slots.
    unsafe { sm0.set_y(30) };

    let mut g = Gen {
        cfg: BOOT_CFG,
        muting: true,
        ramp_pos: 0,
        zero_blocks: 0,
        silent_reported: false,
        phase: 0,
        block_no: 0,
        sample_pos: 0,
        pending: None,
        tap: tap::BlockTap::new(),
    };
    set_rate(&mut sm0, g.cfg.rate);
    sm0.set_enable(true);

    let mut dma: Channel<'static, mode::Async> = Channel::new(r.dma, Irqs);
    let mut a = [0u32; 2 * MAX_FRAMES];
    let mut b = [0u32; 2 * MAX_FRAMES];
    let mut na = g.fill(&mut a);
    let _ = sm0.tx().stalled(); // clear the start-up stall flag

    // Double buffering, unrolled so that each buffer's borrow is plain:
    // while one buffer is transferred, the other is filled.
    loop {
        let ta = sm0.tx().dma_push(&mut dma, &a[..na], false);
        g.after_queue();
        g.commands();
        let nb = g.fill(&mut b);
        ta.await;
        g.idle(&mut sm0);

        let tb = sm0.tx().dma_push(&mut dma, &b[..nb], false);
        g.after_queue();
        g.commands();
        na = g.fill(&mut a);
        tb.await;
        g.idle(&mut sm0);
    }
}
