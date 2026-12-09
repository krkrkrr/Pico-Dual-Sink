//! CDC#2 binary tap (FR-OBS-A*). Core 1 builds one COBS frame per output
//! block and pushes it into a lock-free ring; core 0 sends the ring to the
//! host. If the ring is full the frame is dropped and counted (the audio
//! path never waits for the host, NFR-P-*), and `seq` shows the gap.
//!
//! CRC frame (`tap crc`), little-endian, before COBS:
//! ```text
//! 0  u8   kind = 1
//! 1  u8   source (0 none, 1 usb, 2 bt, 3 tone)
//! 2  u32  seq
//! 6  u64  sample_pos   frames since boot, first frame of this block
//! 14 u16  frames
//! 16 u32  rate (Hz)
//! 20 u32  crc32        over the output slots as s32le, L,R interleaved
//! ```
//! A host that sent 16-bit PCM shifts each sample left by 16 to get the
//! slot value; 24-bit by 8.

use audio_core::{cobs, crc};
use embassy_rp::peripherals::USB;
use embassy_rp::usb::Driver;
use embassy_time::Timer;
use embassy_usb::class::cdc_acm::device::CdcAcmClass;
use portable_atomic::{AtomicU32, AtomicU8, Ordering};
use protocol::TapMode;

use crate::audio::OutCfg;
use crate::spsc::Spsc;

const KIND_CRC: u8 = 1;
const HEADER: usize = 24;
const FRAME_MAX: usize = HEADER + HEADER / 254 + 2;

static MODE: AtomicU8 = AtomicU8::new(0);
static RING: Spsc<u8, 4096> = Spsc::new(0);
pub static DROPPED: AtomicU32 = AtomicU32::new(0);
pub static SENT_FRAMES: AtomicU32 = AtomicU32::new(0);

pub fn set_mode(m: TapMode) {
    MODE.store(
        match m {
            TapMode::Off => 0,
            TapMode::Crc => 1,
        },
        Ordering::Relaxed,
    );
}

pub fn mode() -> TapMode {
    match MODE.load(Ordering::Relaxed) {
        1 => TapMode::Crc,
        _ => TapMode::Off,
    }
}

/// Core 1 side.
pub struct BlockTap {
    seq: u32,
}

impl BlockTap {
    pub const fn new() -> Self {
        BlockTap { seq: 0 }
    }

    pub fn block(&mut self, slots: &[u32], sample_pos: u64, cfg: OutCfg) {
        if mode() != TapMode::Crc {
            return;
        }
        let mut c = 0xFFFF_FFFFu32;
        for s in slots {
            c = crc::update(c, &s.to_le_bytes());
        }
        let c = !c;
        let mut h = [0u8; HEADER];
        h[0] = KIND_CRC;
        h[1] = cfg.source.code();
        h[2..6].copy_from_slice(&self.seq.to_le_bytes());
        h[6..14].copy_from_slice(&sample_pos.to_le_bytes());
        h[14..16].copy_from_slice(&((slots.len() / 2) as u16).to_le_bytes());
        h[16..20].copy_from_slice(&cfg.rate.hz().to_le_bytes());
        h[20..24].copy_from_slice(&c.to_le_bytes());
        self.seq = self.seq.wrapping_add(1);

        let mut f = [0u8; FRAME_MAX];
        let n = cobs::encode(&h, &mut f[..FRAME_MAX - 1]);
        f[n] = 0;
        if !RING.push_all(&f[..n + 1]) {
            DROPPED.add(1, Ordering::Relaxed);
        }
    }
}

type UsbDriver = Driver<'static, USB>;

/// Core 0 side: drain the ring to CDC#2 while the host has it open.
#[embassy_executor::task]
pub async fn tap_task(mut cdc: CdcAcmClass<'static, UsbDriver>) -> ! {
    let mut buf = [0u8; 64];
    loop {
        if !cdc.dtr() {
            // Nobody is reading: discard, so the host sees fresh data on open.
            RING.flush();
            Timer::after_millis(10).await;
            continue;
        }
        let n = RING.pop(&mut buf);
        if n == 0 {
            Timer::after_millis(1).await;
            continue;
        }
        if cdc.write_packet(&buf[..n]).await.is_err() {
            Timer::after_millis(10).await;
        } else {
            SENT_FRAMES.add(buf[..n].iter().filter(|b| **b == 0).count() as u32, Ordering::Relaxed);
            if n == buf.len() && RING.len() == 0 {
                let _ = cdc.write_packet(&[]).await;
            }
        }
    }
}
