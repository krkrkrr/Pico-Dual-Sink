//! Mute sequencer driver (core 0). The decisions are made by the verified
//! `audio_core::mute::step` (`proofs/Proofs/Mute.lean`); this task only
//! feeds it events, carries out its actions on the audio core and logs
//! every step (FR-MUTE-6, T5b/T5c).

use audio_core::mute::{self, Action, Event, Phase};
use embassy_futures::select::{Either3, select3};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use embassy_time::Timer;
use portable_atomic::{AtomicU8, Ordering};
use protocol::{Category, Level};

use crate::audio::{self, Cmd, Evt, OutCfg, Rate, Source};
use crate::obs;

/// Hold after completion before unmuting (FR-MUTE-3).
pub const HOLD_US: u64 = 1_000_000;

/// Requests from the console / selector (M5).
pub enum Req {
    Source(Source),
    Rate(Rate),
}

pub static REQ: Channel<CriticalSectionRawMutex, Req, 4> = Channel::new();

/// Phase, for `status` (0 playing, 1 muting, 2 changing, 3 holding).
pub static PHASE: AtomicU8 = AtomicU8::new(1);

pub fn phase_name(p: u8) -> &'static str {
    match p {
        0 => "playing",
        1 => "muting",
        2 => "changing",
        _ => "holding",
    }
}

#[embassy_executor::task]
pub async fn control_task() -> ! {
    let mut st = mute::boot();
    // The configuration the next ApplyChange installs.
    let mut want: OutCfg = audio::BOOT_CFG;
    obs::log(Category::Mute, Level::Info, "mute_start", |w| {
        w.str("why", "boot");
    });
    loop {
        let ev = match select3(REQ.receive(), audio::EVT.receive(), Timer::after_millis(10)).await {
            Either3::First(req) => {
                match req {
                    Req::Source(s) => want.source = s,
                    Req::Rate(r) => want.rate = r,
                }
                obs::log(Category::Mute, Level::Info, "change_request", |w| {
                    w.str("src", want.source.name()).u64("rate", want.rate.hz() as u64);
                });
                Event::Request
            }
            Either3::Second(Evt::Silent) => {
                obs::log(Category::Mute, Level::Info, "silent", |_| {});
                Event::Silent
            }
            Either3::Second(Evt::RegReadback { generation, wrote, read }) => {
                let ok = wrote == read;
                obs::log(Category::Mute, if ok { Level::Info } else { Level::Error }, "reg_readback", |w| {
                    w.u64("gen", generation as u64).hex("wrote", wrote).hex("read", read).bool("ok", ok);
                });
                if !ok {
                    // FR-MUTE-5a: no confirmation, no completion; stay muted.
                    continue;
                }
                Event::RegReadback(generation)
            }
            Either3::Second(Evt::SwitchDone { generation }) => {
                obs::log(Category::Mute, Level::Info, "switch_done", |w| {
                    w.u64("gen", generation as u64);
                });
                Event::SwitchDone(generation)
            }
            Either3::Third(()) => Event::Tick,
        };
        let now = obs::now_us();
        let (next, act) = mute::step(st, ev, now, HOLD_US);
        st = next;
        PHASE.store(
            match st.phase {
                Phase::Playing => 0,
                Phase::Muting => 1,
                Phase::Changing => 2,
                Phase::Holding => 3,
            },
            Ordering::Relaxed,
        );
        match act {
            Action::None => {}
            Action::StartMute => {
                obs::log(Category::Mute, Level::Info, "mute_start", |w| {
                    w.str("why", "change");
                });
                audio::CMD.send(Cmd::Mute).await;
            }
            Action::ApplyChange(g) => {
                obs::log(Category::Mute, Level::Info, "apply", |w| {
                    w.u64("gen", g as u64).str("src", want.source.name()).u64("rate", want.rate.hz() as u64);
                });
                audio::CMD.send(Cmd::Apply { generation: g, cfg: want }).await;
            }
            Action::Completed(g) => {
                obs::log(Category::Mute, Level::Info, "completed", |w| {
                    w.u64("gen", g as u64).u64("hold_ms", HOLD_US / 1000);
                });
            }
            Action::Unmute => {
                audio::CMD.send(Cmd::Unmute).await;
                obs::log(Category::Mute, Level::Info, "unmute", |w| {
                    w.str("src", want.source.name()).u64("rate", want.rate.hz() as u64);
                });
            }
        }
    }
}
