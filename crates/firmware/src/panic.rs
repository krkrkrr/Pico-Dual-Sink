//! Panic capture (NFR-V-2).
//!
//! The firmware is written so that it does not panic; this handler exists
//! so that a panic, if one happens anyway, is not hidden. It stores the
//! message in RAM that survives a reset (`.uninit`), forces a watchdog
//! reset, and the next boot reports it in the `boot` event.

use core::fmt::Write;
use core::mem::MaybeUninit;
use core::panic::PanicInfo;

const MAGIC: u32 = 0x5041_4e43; // "PANC"
const MSG_LEN: usize = 160;

#[repr(C)]
struct PanicRecord {
    magic: u32,
    len: u32,
    msg: [u8; MSG_LEN],
}

#[unsafe(link_section = ".uninit.PANIC_RECORD")]
static mut PANIC_RECORD: MaybeUninit<PanicRecord> = MaybeUninit::uninit();

struct Buf<'a> {
    buf: &'a mut [u8; MSG_LEN],
    len: usize,
}

impl Write for Buf<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for &b in s.as_bytes() {
            if self.len < MSG_LEN {
                self.buf[self.len] = b;
                self.len += 1;
            }
        }
        Ok(())
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    cortex_m::interrupt::disable();
    // SAFETY: interrupts are off and the other core is not touching this
    // record; we only write it here and read it once at boot.
    unsafe {
        let rec = &mut *core::ptr::addr_of_mut!(PANIC_RECORD).cast::<PanicRecord>();
        let mut b = Buf { buf: &mut rec.msg, len: 0 };
        let _ = write!(b, "{info}");
        rec.len = b.len as u32;
        rec.magic = MAGIC;
    }
    force_reset()
}

/// Reset the chip through the watchdog, so the boot event reports `forced`.
pub fn force_reset() -> ! {
    embassy_rp::pac::WATCHDOG.ctrl().modify(|w| w.set_trigger(true));
    loop {
        cortex_m::asm::nop();
    }
}

/// Take the message left by a panic before the last reset, if any.
/// `f` is called with the message; the record is cleared.
pub fn take_previous(f: impl FnOnce(&str)) {
    // SAFETY: called once at boot on core 0 before anything can panic
    // concurrently; reads plain bytes that may be garbage (checked by MAGIC
    // and length, and decoded leniently).
    unsafe {
        let rec = &mut *core::ptr::addr_of_mut!(PANIC_RECORD).cast::<PanicRecord>();
        let magic = core::ptr::read_volatile(&rec.magic);
        if magic == MAGIC {
            let len = (rec.len as usize).min(MSG_LEN);
            let msg = &rec.msg[..len];
            let s = match core::str::from_utf8(msg) {
                Ok(s) => s,
                Err(e) => core::str::from_utf8(&msg[..e.valid_up_to()]).unwrap_or(""),
            };
            f(s);
        }
        core::ptr::write_volatile(&mut rec.magic, 0);
    }
}
