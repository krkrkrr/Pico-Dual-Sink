//! Lock-free single-producer / single-consumer ring of `T: Copy`, usable
//! across the two cores. The index arithmetic is `audio_core::ring`
//! (verified in `proofs/Proofs/Ring.lean`: no overwrite of unread data,
//! FIFO order, no overflow). Only load/store atomics are needed, which the
//! Cortex-M0+ has; each index is written by exactly one side.

use core::cell::UnsafeCell;

use audio_core::ring;
use portable_atomic::{AtomicU32, Ordering};

pub struct Spsc<T: Copy, const N: usize> {
    buf: UnsafeCell<[T; N]>,
    w: AtomicU32,
    r: AtomicU32,
}

// SAFETY: the producer only writes slots in [w, w + free) and then publishes
// `w` with Release; the consumer only reads slots in [r, r + count) after an
// Acquire load of `w`, and publishes `r` with Release. The verified ring
// arithmetic guarantees these ranges never overlap.
unsafe impl<T: Copy + Send, const N: usize> Sync for Spsc<T, N> {}

impl<T: Copy, const N: usize> Spsc<T, N> {
    const CAP: u32 = {
        assert!(N > 0 && N as u32 <= ring::MAX_CAP);
        N as u32
    };

    pub const fn new(init: T) -> Self {
        Spsc { buf: UnsafeCell::new([init; N]), w: AtomicU32::new(0), r: AtomicU32::new(0) }
    }

    pub fn len(&self) -> u32 {
        ring::count(Self::CAP, self.w.load(Ordering::Acquire), self.r.load(Ordering::Acquire))
    }

    pub fn free(&self) -> u32 {
        ring::free(Self::CAP, self.w.load(Ordering::Acquire), self.r.load(Ordering::Acquire))
    }

    /// Producer: append as many of `src` as fit. Returns how many were written.
    pub fn push(&self, src: &[T]) -> usize {
        let w = self.w.load(Ordering::Relaxed);
        let r = self.r.load(Ordering::Acquire);
        let n = src.len().min(Self::CAP as usize) as u32;
        let p = ring::push(Self::CAP, w, r, n);
        let base = self.buf.get().cast::<T>();
        for k in 0..p.accepted {
            let slot = ring::slot(Self::CAP, ring::advance(Self::CAP, w, k));
            // SAFETY: slot < CAP (verified `slot_spec`), and in the producer's range.
            unsafe { base.add(slot as usize).write(src[k as usize]) };
        }
        self.w.store(p.w, Ordering::Release);
        p.accepted as usize
    }

    /// Producer: append all of `src`, or nothing if it does not fit.
    pub fn push_all(&self, src: &[T]) -> bool {
        if (self.free() as usize) < src.len() {
            return false;
        }
        self.push(src) == src.len()
    }

    /// Consumer: copy up to `dst.len()` elements out. Returns how many.
    pub fn pop(&self, dst: &mut [T]) -> usize {
        let w = self.w.load(Ordering::Acquire);
        let r = self.r.load(Ordering::Relaxed);
        let n = dst.len().min(Self::CAP as usize) as u32;
        let q = ring::pop(Self::CAP, w, r, n);
        let base = self.buf.get().cast::<T>();
        for k in 0..q.taken {
            let slot = ring::slot(Self::CAP, ring::advance(Self::CAP, r, k));
            // SAFETY: slot < CAP, and in the consumer's range.
            dst[k as usize] = unsafe { base.add(slot as usize).read() };
        }
        self.r.store(q.r, Ordering::Release);
        q.taken as usize
    }

    /// Consumer: discard everything currently buffered (FR-MUTE-8).
    pub fn flush(&self) {
        let w = self.w.load(Ordering::Acquire);
        self.r.store(ring::flush(w), Ordering::Release);
    }
}
