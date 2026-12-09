//! Periodic metrics (FR-OBS-M1). Fields grow as subsystems are added.

use embassy_time::{Duration, Timer};
use portable_atomic::Ordering;

use crate::console::METRICS_INTERVAL_MS;
use crate::{audio, obs, tap};

pub fn emit() {
    obs::record(|w| {
        w.str("t", "metrics").u64("us", obs::now_us());
        w.begin_obj("obs")
            .u64("dropped", obs::dropped() as u64)
            .u64("ring_bytes", obs::ring_len() as u64)
            .u64("ring_high_water", obs::high_water() as u64)
            .u64("next_seq", obs::next_seq() as u64)
            .end_obj();
        w.begin_obj("sys").u64("uptime_s", obs::now_us() / 1_000_000).end_obj();
        w.begin_obj("out")
            .u64("blocks", audio::BLOCKS.load(Ordering::Relaxed) as u64)
            .u64("xruns", audio::XRUNS.load(Ordering::Relaxed) as u64)
            .u64("busy_us", audio::BUSY_US.load(Ordering::Relaxed) as u64)
            .bool("muted", audio::MUTED.load(Ordering::Relaxed) != 0)
            .end_obj();
        w.begin_obj("tap")
            .u64("frames", tap::SENT_FRAMES.load(Ordering::Relaxed) as u64)
            .u64("dropped", tap::DROPPED.load(Ordering::Relaxed) as u64)
            .end_obj();
    });
}

#[embassy_executor::task]
pub async fn metrics_task() -> ! {
    loop {
        let ms = METRICS_INTERVAL_MS.load(Ordering::Relaxed);
        if ms == 0 {
            Timer::after(Duration::from_millis(100)).await;
            continue;
        }
        Timer::after(Duration::from_millis(ms.max(10) as u64)).await;
        if METRICS_INTERVAL_MS.load(Ordering::Relaxed) != 0 {
            emit();
        }
    }
}
