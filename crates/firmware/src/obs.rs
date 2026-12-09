//! Observability core (§3.6): log levels, event records, retention ring.
//!
//! Every record (log, metrics, response) is a JSON line. Records are written
//! into one byte ring of `RING_SIZE` bytes, which serves two purposes:
//!
//! - output queue: the console task sends bytes between `sent` and `head`
//!   when the host has the port open (DTR set);
//! - retention (FR-OBS-5): bytes stay in the ring after they are sent, so
//!   `dump` can replay them, and records produced while no host is attached
//!   wait there until one is.
//!
//! When a new record does not fit, whole records are discarded from the
//! oldest end (`tail`). Unsent records discarded this way are counted in
//! `dropped` (FR-OBS-4), and every log record carries a sequence number, so
//! gaps are visible on the host side. Producers never block: audio-side code
//! may call `log` from any core or interrupt priority (FR-OBS-3).

use core::cell::RefCell;

use critical_section::Mutex;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::signal::Signal;
use portable_atomic::{AtomicU8, AtomicU32, Ordering};
use protocol::{Category, JsonWriter, Level};

pub const RING_SIZE: usize = 16 * 1024;
/// Longest single record, in bytes. Longer ones are dropped and counted.
pub const MAX_RECORD: usize = 384;

/// Default level per category at boot (unresolved question: defaults).
const DEFAULT_LEVEL: Level = Level::Info;

static LEVELS: [AtomicU8; Category::COUNT] = [const { AtomicU8::new(DEFAULT_LEVEL as u8) }; Category::COUNT];

/// Sequence number of the next log record.
static SEQ: AtomicU32 = AtomicU32::new(0);
/// Records that were produced but never sent (ring overrun or encoding overflow).
static DROPPED: AtomicU32 = AtomicU32::new(0);
/// Highest ring occupancy seen, in bytes.
static HIGH_WATER: AtomicU32 = AtomicU32::new(0);

/// Wakes the console writer when new bytes are queued.
pub static NEW_DATA: Signal<CriticalSectionRawMutex, ()> = Signal::new();

struct Ring {
    buf: [u8; RING_SIZE],
    /// Oldest retained byte (always the start of a record).
    tail: usize,
    /// First byte not yet sent (start of a record, or inside one being sent).
    sent: usize,
    /// Next byte to write.
    head: usize,
    /// Bytes between tail and head.
    len: usize,
    /// Bytes between sent and head.
    unsent: usize,
    /// Bumped whenever `sent` moves for a reason other than `mark_sent`,
    /// so a writer holding a stale peek does not advance it.
    epoch: u32,
}

static RING: Mutex<RefCell<Ring>> = Mutex::new(RefCell::new(Ring {
    buf: [0; RING_SIZE],
    tail: 0,
    sent: 0,
    head: 0,
    len: 0,
    unsent: 0,
    epoch: 0,
}));

impl Ring {
    fn at(&self, i: usize) -> u8 {
        self.buf[i % RING_SIZE]
    }

    /// Length of the record starting at `tail` (through its `\n`).
    fn tail_record_len(&self) -> usize {
        let mut n = 0;
        while n < self.len {
            let b = self.at(self.tail + n);
            n += 1;
            if b == b'\n' {
                break;
            }
        }
        n
    }

    /// Drop the oldest record. Returns true if it had not been sent yet.
    fn drop_oldest(&mut self) -> bool {
        let n = self.tail_record_len();
        let sent_before = self.len - self.unsent;
        let was_unsent = n > sent_before;
        if was_unsent {
            // The writer may be part-way through this record; skip it entirely.
            let unsent_in_rec = n - sent_before;
            self.unsent -= unsent_in_rec;
            self.sent = (self.tail + n) % RING_SIZE;
            self.epoch = self.epoch.wrapping_add(1);
        }
        self.tail = (self.tail + n) % RING_SIZE;
        self.len -= n;
        was_unsent
    }

    fn push(&mut self, rec: &[u8]) {
        while RING_SIZE - self.len < rec.len() {
            if self.drop_oldest() {
                DROPPED.fetch_add(1, Ordering::Relaxed);
            }
        }
        for &b in rec {
            self.buf[self.head] = b;
            self.head = (self.head + 1) % RING_SIZE;
        }
        self.len += rec.len();
        self.unsent += rec.len();
        let hw = HIGH_WATER.load(Ordering::Relaxed);
        if self.len as u32 > hw {
            HIGH_WATER.store(self.len as u32, Ordering::Relaxed);
        }
    }
}

/// Monotonic device time in microseconds since boot (FR-OBS-T1).
pub fn now_us() -> u64 {
    embassy_time::Instant::now().as_micros()
}

pub fn level(cat: Category) -> Level {
    Level::from_u8(LEVELS[cat as usize].load(Ordering::Relaxed))
}

pub fn set_level(cat: Category, lvl: Level) {
    LEVELS[cat as usize].store(lvl as u8, Ordering::Relaxed);
}

pub fn enabled(cat: Category, lvl: Level) -> bool {
    lvl != Level::Off && lvl <= level(cat)
}

pub fn dropped() -> u32 {
    DROPPED.load(Ordering::Relaxed)
}

pub fn high_water() -> u32 {
    HIGH_WATER.load(Ordering::Relaxed)
}

pub fn next_seq() -> u32 {
    SEQ.load(Ordering::Relaxed)
}

/// Queue an already-encoded record.
pub fn push_record(rec: &[u8]) {
    critical_section::with(|cs| RING.borrow_ref_mut(cs).push(rec));
    NEW_DATA.signal(());
}

/// Encode a record with `f` and queue it. Counts it as dropped if it does not fit.
pub fn record(f: impl FnOnce(&mut JsonWriter)) {
    let mut buf = [0u8; MAX_RECORD];
    let mut w = JsonWriter::new(&mut buf);
    f(&mut w);
    match w.finish() {
        Some(line) => push_record(line),
        None => {
            DROPPED.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// Emit a log event if the category's level allows it.
///
/// `ev` is a stable machine-readable event name; `f` adds event fields.
pub fn log(cat: Category, lvl: Level, ev: &str, f: impl FnOnce(&mut JsonWriter)) {
    if !enabled(cat, lvl) {
        return;
    }
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    record(|w| {
        w.str("t", "log")
            .u64("seq", seq as u64)
            .u64("us", now_us())
            .str("lvl", lvl.name())
            .str("cat", cat.name())
            .str("ev", ev);
        f(w);
    });
}

/// Copy up to `out.len()` unsent bytes. Does not consume them; call
/// `mark_sent` with the returned epoch after they reach the host.
pub fn peek_unsent(out: &mut [u8]) -> (usize, u32) {
    critical_section::with(|cs| {
        let r = RING.borrow_ref(cs);
        let n = out.len().min(r.unsent);
        for (i, o) in out[..n].iter_mut().enumerate() {
            *o = r.at(r.sent + i);
        }
        (n, r.epoch)
    })
}

/// Mark `n` bytes as sent. Ignored if the ring dropped unsent records (or
/// was rewound by `dump`) since the matching `peek_unsent`: `sent` has then
/// already been moved to a record boundary.
pub fn mark_sent(n: usize, epoch: u32) {
    critical_section::with(|cs| {
        let mut r = RING.borrow_ref_mut(cs);
        if r.epoch != epoch {
            return;
        }
        let n = n.min(r.unsent);
        r.sent = (r.sent + n) % RING_SIZE;
        r.unsent -= n;
    });
}

/// Make every retained record unsent again, so it is replayed (`dump`).
pub fn replay_all() {
    critical_section::with(|cs| {
        let mut r = RING.borrow_ref_mut(cs);
        r.sent = r.tail;
        r.unsent = r.len;
        r.epoch = r.epoch.wrapping_add(1);
    });
    NEW_DATA.signal(());
}

pub fn ring_len() -> usize {
    critical_section::with(|cs| RING.borrow_ref(cs).len)
}
