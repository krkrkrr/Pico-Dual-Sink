//! Input selector (§3.3, FR-SEL-1..4).
//!
//! Exactly one source, or none, is selected at any time (FR-SEL-1). The
//! selection is decided by a policy from which inputs are active and when
//! each became active. A manual choice (button or command) locks out
//! automatic switching until `manual_until` (FR-SEL-4).
//!
//! Every change of selection is reported as `changed = true`; the caller
//! must then request a change from the mute sequencer (FR-SEL-5). The
//! combined step `crate::system::step` does exactly that.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    None,
    Usb,
    Bt,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Policy {
    /// Switch to whichever input started playing last (default, FR-SEL-2).
    LastWins,
    UsbFirst,
    BtFirst,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct State {
    pub selected: Source,
    pub policy: Policy,
    pub usb_active: bool,
    pub bt_active: bool,
    /// When USB / BT last became active (µs). Meaningful while active.
    pub usb_since: u64,
    pub bt_since: u64,
    /// Automatic switching is suspended while `now < manual_until`.
    pub manual_until: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    UsbActive(bool),
    BtActive(bool),
    /// Manual choice of a source (button toggles; command names one).
    Manual(Source),
    SetPolicy(Policy),
    Tick,
}

/// Why the selection changed (logged with the switch, FR-OBS-L2).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reason {
    Unchanged,
    Auto,
    Manual,
}

pub const fn initial(policy: Policy) -> State {
    State {
        selected: Source::None,
        policy,
        usb_active: false,
        bt_active: false,
        usb_since: 0,
        bt_since: 0,
        manual_until: 0,
    }
}

/// The source the policy wants, given the activity state.
pub fn decide(s: State) -> Source {
    match s.policy {
        Policy::UsbFirst => {
            if s.usb_active {
                Source::Usb
            } else if s.bt_active {
                Source::Bt
            } else {
                Source::None
            }
        }
        Policy::BtFirst => {
            if s.bt_active {
                Source::Bt
            } else if s.usb_active {
                Source::Usb
            } else {
                Source::None
            }
        }
        Policy::LastWins => {
            if s.usb_active && s.bt_active {
                // Later start wins; on a tie keep the current choice if it is one of them.
                if s.usb_since > s.bt_since {
                    Source::Usb
                } else if s.bt_since > s.usb_since {
                    Source::Bt
                } else if s.selected == Source::Bt {
                    Source::Bt
                } else {
                    Source::Usb
                }
            } else if s.usb_active {
                Source::Usb
            } else if s.bt_active {
                Source::Bt
            } else {
                Source::None
            }
        }
    }
}

pub fn locked(s: State, now: u64) -> bool {
    now < s.manual_until
}

/// Record an activity or policy change (no selection change yet).
pub fn record(s: State, ev: Event, now: u64) -> State {
    match ev {
        Event::UsbActive(a) => {
            if a && !s.usb_active {
                State { usb_active: true, usb_since: now, ..s }
            } else {
                State { usb_active: a, ..s }
            }
        }
        Event::BtActive(a) => {
            if a && !s.bt_active {
                State { bt_active: true, bt_since: now, ..s }
            } else {
                State { bt_active: a, ..s }
            }
        }
        Event::SetPolicy(p) => State { policy: p, ..s },
        Event::Manual(_) => s,
        Event::Tick => s,
    }
}

/// Manual choice: take it, lock automatic switching until `now + lock_us`
/// (saturating), and count it as a fresh start so that LastWins keeps it
/// after the lock expires.
pub fn manual(s: State, src: Source, now: u64, lock_us: u64) -> (State, Reason) {
    let until = now.saturating_add(lock_us);
    let s2 = match src {
        Source::Usb => State { selected: Source::Usb, usb_since: now, manual_until: until, ..s },
        Source::Bt => State { selected: Source::Bt, bt_since: now, manual_until: until, ..s },
        Source::None => State { selected: Source::None, manual_until: until, ..s },
    };
    if src == s.selected { (s2, Reason::Unchanged) } else { (s2, Reason::Manual) }
}

/// Automatic decision: unless locked, select what the policy wants.
pub fn auto(s: State, now: u64) -> (State, Reason) {
    if locked(s, now) {
        (s, Reason::Unchanged)
    } else {
        let want = decide(s);
        if want == s.selected { (s, Reason::Unchanged) } else { (State { selected: want, ..s }, Reason::Auto) }
    }
}

/// Apply an event. Returns the new state and why the selection changed.
pub fn step(s: State, ev: Event, now: u64, lock_us: u64) -> (State, Reason) {
    match ev {
        Event::Manual(src) => manual(s, src, now, lock_us),
        _ => auto(record(s, ev, now), now),
    }
}

/// Source the button switches to: the other input (None → USB).
pub fn toggle(cur: Source) -> Source {
    match cur {
        Source::Usb => Source::Bt,
        Source::Bt => Source::Usb,
        Source::None => Source::Usb,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCK: u64 = 30_000_000;

    #[test]
    fn last_wins() {
        let s = initial(Policy::LastWins);
        let (s, r) = step(s, Event::UsbActive(true), 10, LOCK);
        assert_eq!((s.selected, r), (Source::Usb, Reason::Auto));
        let (s, r) = step(s, Event::BtActive(true), 20, LOCK);
        assert_eq!((s.selected, r), (Source::Bt, Reason::Auto));
        let (s, r) = step(s, Event::BtActive(false), 30, LOCK);
        assert_eq!((s.selected, r), (Source::Usb, Reason::Auto));
        let (s, r) = step(s, Event::UsbActive(false), 40, LOCK);
        assert_eq!((s.selected, r), (Source::None, Reason::Auto));
    }

    #[test]
    fn manual_lock() {
        let s = initial(Policy::LastWins);
        let (s, _) = step(s, Event::UsbActive(true), 10, LOCK);
        let (s, _) = step(s, Event::BtActive(true), 20, LOCK);
        let (s, r) = step(s, Event::Manual(Source::Usb), 30, LOCK);
        assert_eq!((s.selected, r), (Source::Usb, Reason::Manual));
        // BT restarts during the lock: no switch.
        let (s, _) = step(s, Event::BtActive(false), 40, LOCK);
        let (s, r) = step(s, Event::BtActive(true), 50, LOCK);
        assert_eq!((s.selected, r), (Source::Usb, Reason::Unchanged));
        // After the lock, BT started later than the manual choice: switch.
        let (s, r) = step(s, Event::Tick, 30 + LOCK, LOCK);
        assert_eq!((s.selected, r), (Source::Bt, Reason::Auto));
    }

    proptest::proptest! {
        #[test]
        fn invariants(evs in proptest::collection::vec((0u8..5, proptest::bool::ANY, 0u8..3, 0u64..40_000_000), 0..60)) {
            let mut s = initial(Policy::LastWins);
            let mut now = 0u64;
            for (k, b, x, dt) in evs {
                now += dt;
                let src = match x { 0 => Source::None, 1 => Source::Usb, _ => Source::Bt };
                let pol = match x { 0 => Policy::LastWins, 1 => Policy::UsbFirst, _ => Policy::BtFirst };
                let ev = match k { 0 => Event::UsbActive(b), 1 => Event::BtActive(b), 2 => Event::Manual(src), 3 => Event::SetPolicy(pol), _ => Event::Tick };
                let (s2, r) = step(s, ev, now, LOCK);
                // Reason reflects whether the selection changed.
                proptest::prop_assert_eq!(r == Reason::Unchanged, s2.selected == s.selected);
                // No automatic switch while locked.
                if locked(s, now) && !matches!(ev, Event::Manual(_)) {
                    proptest::prop_assert_eq!(s2.selected, s.selected);
                }
                // Unlocked: the selection is what the policy wants.
                if !locked(s2, now) {
                    proptest::prop_assert_eq!(s2.selected, decide(s2));
                }
                s = s2;
            }
        }
    }
}
