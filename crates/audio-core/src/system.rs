//! Composition of the selector and the mute sequencer (FR-SEL-5):
//! every change of selection is a configuration change, so it goes
//! through the mute sequence. Proved in Lean: `changed → mute requested`.

use crate::mute;
use crate::select;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct State {
    pub sel: select::State,
    pub mute: mute::State,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Config {
    /// FR-MUTE-2/6: wait after completion before unmuting (µs).
    pub hold_us: u64,
    /// FR-SEL-4: automatic switching suspended after a manual choice (µs).
    pub manual_lock_us: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Output {
    pub reason: select::Reason,
    pub action: mute::Action,
}

/// Selector event, then (if the selection changed) a mute request.
pub fn select_step(s: State, ev: select::Event, now: u64, cfg: Config) -> (State, Output) {
    let (sel, reason) = select::step(s.sel, ev, now, cfg.manual_lock_us);
    match reason {
        select::Reason::Unchanged => (State { sel, mute: s.mute }, Output { reason, action: mute::Action::None }),
        _ => {
            let (m, action) = mute::step(s.mute, mute::Event::Request, now, cfg.hold_us);
            (State { sel, mute: m }, Output { reason, action })
        }
    }
}

/// Mute sequencer event (silence reached, completion, tick).
pub fn mute_step(s: State, ev: mute::Event, now: u64, cfg: Config) -> (State, mute::Action) {
    let (m, action) = mute::step(s.mute, ev, now, cfg.hold_us);
    (State { sel: s.sel, mute: m }, action)
}
