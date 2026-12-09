//! Index arithmetic for single-producer / single-consumer sample rings.
//!
//! The producer owns `w`, the consumer owns `r`. Both run modulo `2 * cap`,
//! which distinguishes "full" (count = cap) from "empty" (count = 0)
//! without a separate counter, and never needs wrapping arithmetic.
//! `cap` must be at most `MAX_CAP`, so nothing here can overflow.
//!
//! Invariant `wf cap w r`: `0 < cap <= MAX_CAP`, `w < 2cap`, `r < 2cap`,
//! `count cap w r <= cap`. Proved preserved by `push`/`pop`/`flush` in Lean.

/// Largest supported capacity (in elements).
pub const MAX_CAP: u32 = 1 << 20;

/// Number of elements available to the consumer.
pub fn count(cap: u32, w: u32, r: u32) -> u32 {
    if w >= r { w - r } else { w + 2 * cap - r }
}

/// Number of free slots available to the producer.
pub fn free(cap: u32, w: u32, r: u32) -> u32 {
    let c = count(cap, w, r);
    if c <= cap { cap - c } else { 0 }
}

/// Advance an index by `n` (n <= 2cap), modulo 2cap.
pub fn advance(cap: u32, i: u32, n: u32) -> u32 {
    let j = i + n;
    if j >= 2 * cap { j - 2 * cap } else { j }
}

/// Storage slot of an index.
pub fn slot(cap: u32, i: u32) -> u32 {
    if i >= cap { i - cap } else { i }
}

/// Outcome of a producer request for `n` elements.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Push {
    /// How many elements to actually write (n, or less when full).
    pub accepted: u32,
    /// How many were rejected (overrun, counted as an xrun by the caller).
    pub rejected: u32,
    /// New write index after writing `accepted` elements.
    pub w: u32,
}

/// Plan a write of `n` elements. Never overwrites unread data: whatever
/// does not fit is rejected.
pub fn push(cap: u32, w: u32, r: u32, n: u32) -> Push {
    let f = free(cap, w, r);
    let accepted = if n <= f { n } else { f };
    Push { accepted, rejected: n - accepted, w: advance(cap, w, accepted) }
}

/// Outcome of a consumer request for `n` elements.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Pop {
    /// How many elements can be read.
    pub taken: u32,
    /// How many were missing (underrun, filled with silence by the caller).
    pub missing: u32,
    /// New read index after reading `taken` elements.
    pub r: u32,
}

/// Plan a read of `n` elements.
pub fn pop(cap: u32, w: u32, r: u32, n: u32) -> Pop {
    let c = count(cap, w, r);
    let taken = if n <= c { n } else { c };
    Pop { taken, missing: n - taken, r: advance(cap, r, taken) }
}

/// Discard everything buffered: the consumer jumps to the producer's
/// position, so the next read is the newest data (FR-MUTE-8).
pub fn flush(w: u32) -> u32 {
    w
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    #[test]
    fn full_and_empty() {
        let cap = 4;
        assert_eq!(count(cap, 0, 0), 0);
        let p = push(cap, 0, 0, 6);
        assert_eq!((p.accepted, p.rejected, p.w), (4, 2, 4));
        assert_eq!(count(cap, p.w, 0), 4);
        assert_eq!(free(cap, p.w, 0), 0);
        let q = pop(cap, p.w, 0, 5);
        assert_eq!((q.taken, q.missing, q.r), (4, 1, 4));
    }

    proptest::proptest! {
        /// The index arithmetic, driving a real buffer, behaves like a VecDeque
        /// bounded at `cap` that rejects pushes when full.
        #[test]
        fn matches_bounded_queue(cap in 1u32..16, ops in proptest::collection::vec((proptest::bool::ANY, 0u32..20), 0..200)) {
            let mut buf = vec![0u32; cap as usize];
            let (mut w, mut r) = (0u32, 0u32);
            let mut model: VecDeque<u32> = VecDeque::new();
            let mut next = 0u32;
            for (is_push, n) in ops {
                if is_push {
                    let p = push(cap, w, r, n);
                    for k in 0..p.accepted {
                        buf[slot(cap, advance(cap, w, k)) as usize] = next;
                        model.push_back(next);
                        next += 1;
                    }
                    // Rejected elements are dropped, not written.
                    next += p.rejected;
                    proptest::prop_assert!(model.len() <= cap as usize);
                    w = p.w;
                } else {
                    let q = pop(cap, w, r, n);
                    for k in 0..q.taken {
                        let v = buf[slot(cap, advance(cap, r, k)) as usize];
                        proptest::prop_assert_eq!(Some(v), model.pop_front());
                    }
                    proptest::prop_assert_eq!(q.missing as usize, (n as usize).saturating_sub(q.taken as usize));
                    r = q.r;
                }
                proptest::prop_assert_eq!(count(cap, w, r) as usize, model.len());
                proptest::prop_assert!(w < 2 * cap && r < 2 * cap);
            }
        }
    }
}
