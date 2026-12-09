//! Mute sequencer for configuration changes (§3.5, FR-MUTE-1..8).
//!
//! ```text
//!  Playing --Request--> Muting --Silent--> Changing --Complete--> Holding --Tick(now >= deadline)--> Playing
//!                         ^ Request          | Request (gen+1)      | Request (gen+1)
//!                         +------------------+----------------------+--> Changing
//! ```
//!
//! - `Muting`: the output stage is ramping to zero; no change may start yet.
//! - `Changing`: the output is all zeros; the change for generation `gen`
//!   may be applied. It is complete once both the register read-back
//!   matched and the software switch finished, for that same `gen`
//!   (FR-MUTE-5). Completions for an older `gen` are ignored.
//! - `Holding`: complete; unmute at `complete_at + hold` (FR-MUTE-2).
//!   A new request here goes back to `Changing` and the hold restarts
//!   from the new completion (FR-MUTE-3).
//! - No error is detected anywhere: completion always leads to unmute
//!   (FR-MUTE-5a).

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Playing,
    Muting,
    Changing,
    Holding,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct State {
    pub phase: Phase,
    /// Generation of the change currently being applied.
    pub generation: u32,
    /// Register read-back matched for `generation`.
    pub reg_ok: bool,
    /// Software switch finished for `generation`.
    pub sw_done: bool,
    /// Time the current change was confirmed complete (µs).
    pub complete_at: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    /// A configuration change is wanted.
    Request,
    /// The output stage confirms zeros are reaching the DAC.
    Silent,
    /// Register write was read back and matched, for a generation.
    RegReadback(u32),
    /// Software switch finished, for a generation.
    SwitchDone(u32),
    /// Time passed.
    Tick,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    None,
    /// Start ramping the output to zero.
    StartMute,
    /// Output is silent: apply the change, tagged with this generation.
    ApplyChange(u32),
    /// Change complete (both conditions met); hold timer started.
    Completed(u32),
    /// Hold elapsed: flush stale input and ramp the output back up.
    Unmute,
}

pub const INITIAL: State =
    State { phase: Phase::Playing, generation: 0, reg_ok: false, sw_done: false, complete_at: 0 };

/// Initial state at boot: the first output start is itself a configuration
/// change (§3.5 table: "起動時に初めて出力するとき"), so begin muted.
pub fn boot() -> State {
    State { phase: Phase::Muting, generation: 0, reg_ok: false, sw_done: false, complete_at: 0 }
}

/// Is the output required to be muted (zero or ramping down) in this state?
pub fn is_muted(s: State) -> bool {
    match s.phase {
        Phase::Playing => false,
        _ => true,
    }
}

fn start_change(s: State) -> (State, Action) {
    let g = s.generation.wrapping_add(1);
    (
        State { phase: Phase::Changing, generation: g, reg_ok: false, sw_done: false, complete_at: s.complete_at },
        Action::ApplyChange(g),
    )
}

fn check_complete(s: State, now: u64) -> (State, Action) {
    if s.reg_ok && s.sw_done {
        (
            State { phase: Phase::Holding, generation: s.generation, reg_ok: true, sw_done: true, complete_at: now },
            Action::Completed(s.generation),
        )
    } else {
        (s, Action::None)
    }
}

/// Deadline reached? Written to avoid overflow: `now - complete_at >= hold`.
pub fn hold_elapsed(s: State, now: u64, hold_us: u64) -> bool {
    now >= s.complete_at && now - s.complete_at >= hold_us
}

/// One step of the sequencer.
pub fn step(s: State, ev: Event, now: u64, hold_us: u64) -> (State, Action) {
    match s.phase {
        Phase::Playing => match ev {
            Event::Request => (
                State { phase: Phase::Muting, generation: s.generation, reg_ok: false, sw_done: false, complete_at: s.complete_at },
                Action::StartMute,
            ),
            _ => (s, Action::None),
        },
        Phase::Muting => match ev {
            Event::Silent => start_change(s),
            // Already muting: the request is served once silence is reached.
            _ => (s, Action::None),
        },
        Phase::Changing => match ev {
            Event::Request => start_change(s),
            Event::RegReadback(g) => {
                if g == s.generation {
                    check_complete(State { reg_ok: true, ..s }, now)
                } else {
                    (s, Action::None)
                }
            }
            Event::SwitchDone(g) => {
                if g == s.generation {
                    check_complete(State { sw_done: true, ..s }, now)
                } else {
                    (s, Action::None)
                }
            }
            _ => (s, Action::None),
        },
        Phase::Holding => match ev {
            Event::Request => start_change(s),
            Event::Tick => {
                if hold_elapsed(s, now, hold_us) {
                    (
                        State { phase: Phase::Playing, generation: s.generation, reg_ok: false, sw_done: false, complete_at: s.complete_at },
                        Action::Unmute,
                    )
                } else {
                    (s, Action::None)
                }
            }
            _ => (s, Action::None),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOLD: u64 = 1_000_000;

    fn run(s: State, evs: &[(Event, u64)]) -> (State, Vec<Action>) {
        let mut s = s;
        let mut acts = vec![];
        for &(e, t) in evs {
            let (s2, a) = step(s, e, t, HOLD);
            s = s2;
            acts.push(a);
        }
        (s, acts)
    }

    #[test]
    fn t5c_sequence() {
        use Action::*;
        use Event::*;
        let (s, a) = run(
            INITIAL,
            &[(Request, 0), (Silent, 5), (RegReadback(1), 10), (Tick, 20), (SwitchDone(1), 30), (Tick, 1_000_029), (Tick, 1_000_030)],
        );
        assert_eq!(a, vec![StartMute, ApplyChange(1), None, None, Completed(1), None, Unmute]);
        assert_eq!(s.phase, Phase::Playing);
    }

    #[test]
    fn t5b_request_during_hold_restarts() {
        use Action::*;
        use Event::*;
        let (s, a) = run(
            INITIAL,
            &[
                (Request, 0),
                (Silent, 1),
                (RegReadback(1), 2),
                (SwitchDone(1), 3),
                (Request, 500_000),
                (SwitchDone(1), 500_001), // stale generation: ignored
                (Tick, 1_000_003),        // old deadline: still muted
                (RegReadback(2), 600_000),
                (SwitchDone(2), 700_000),
                (Tick, 1_699_999),
                (Tick, 1_700_000),
            ],
        );
        assert_eq!(a, vec![StartMute, ApplyChange(1), None, Completed(1), ApplyChange(2), None, None, None, Completed(2), None, Unmute]);
        assert_eq!(s.phase, Phase::Playing);
    }

    proptest::proptest! {
        /// ApplyChange only when the output is (and stays) muted; Unmute only
        /// after the hold since the latest completion.
        #[test]
        fn safety(evs in proptest::collection::vec((0u8..5, 0u32..4, 0u64..3_000_000), 0..60)) {
            let mut s = INITIAL;
            let mut now = 0u64;
            for (k, g, dt) in evs {
                now += dt;
                let ev = match k { 0 => Event::Request, 1 => Event::Silent, 2 => Event::RegReadback(g), 3 => Event::SwitchDone(g), _ => Event::Tick };
                let prev = s;
                let (s2, a) = step(s, ev, now, HOLD);
                match a {
                    Action::ApplyChange(_) => {
                        proptest::prop_assert!(prev.phase == Phase::Muting && ev == Event::Silent || prev.phase == Phase::Changing || prev.phase == Phase::Holding);
                        proptest::prop_assert_eq!(s2.phase, Phase::Changing);
                    }
                    Action::Unmute => {
                        proptest::prop_assert_eq!(prev.phase, Phase::Holding);
                        proptest::prop_assert!(now - prev.complete_at >= HOLD);
                    }
                    _ => {}
                }
                if s2.phase == Phase::Playing && prev.phase != Phase::Playing {
                    proptest::prop_assert_eq!(a, Action::Unmute);
                }
                s = s2;
            }
        }
    }
}
