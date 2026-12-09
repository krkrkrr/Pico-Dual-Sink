//! CDC#1: line commands in, JSON Lines out (FR-OBS-1, FR-OBS-6, FR-OBS-C*).

use embassy_futures::select::select;
use embassy_rp::peripherals::USB;
use embassy_rp::usb::Driver;
use embassy_time::{Duration, Timer};
use embassy_usb::class::cdc_acm::device::{ControlChanged, Receiver, Sender};
use portable_atomic::{AtomicU32, Ordering};
use protocol::{Category, Command, JsonWriter, Level, ParseError, MAX_LINE};

use crate::{info, obs, sys};

type UsbDriver = Driver<'static, USB>;

/// Metrics interval in ms; 0 = off (FR-OBS-M1). Default off.
pub static METRICS_INTERVAL_MS: AtomicU32 = AtomicU32::new(0);

const PACKET: usize = 64;

/// Send queued records to the host while it has the port open (DTR).
#[embassy_executor::task]
pub async fn writer_task(mut tx: Sender<'static, UsbDriver>) -> ! {
    let mut buf = [0u8; PACKET];
    loop {
        tx.wait_connection().await;
        if !tx.dtr() {
            // Nobody is listening: keep records in the ring (FR-OBS-5).
            Timer::after(Duration::from_millis(20)).await;
            continue;
        }
        let (n, epoch) = obs::peek_unsent(&mut buf);
        if n == 0 {
            // Wake on new data, or periodically to re-check DTR.
            let _ = select(obs::NEW_DATA.wait(), Timer::after(Duration::from_millis(100))).await;
            continue;
        }
        match tx.write_packet(&buf[..n]).await {
            Ok(()) => {
                obs::mark_sent(n, epoch);
                // A full packet with nothing after it needs a ZLP to end the transfer.
                if n == PACKET && obs::peek_unsent(&mut [0u8; 1]).0 == 0 {
                    let _ = tx.write_packet(&[]).await;
                }
            }
            Err(_) => Timer::after(Duration::from_millis(20)).await,
        }
    }
}

/// Watch the control lines: 1200-baud touch reboots into BOOTSEL; DTR
/// changes are logged as the host opening/closing the port.
#[embassy_executor::task]
pub async fn control_task(ctl: ControlChanged<'static>) -> ! {
    let mut last_dtr = false;
    loop {
        ctl.control_changed().await;
        let dtr = ctl.dtr();
        let baud = ctl.line_coding().map(|c| c.data_rate()).unwrap_or(0);
        if baud == 1200 && !dtr {
            info!(Category::Sys, "bootsel", |w| { w.str("reason", "1200bps_touch"); });
            Timer::after(Duration::from_millis(50)).await;
            sys::reboot_to_bootsel();
        }
        if dtr != last_dtr {
            last_dtr = dtr;
            info!(Category::Usb, if dtr { "cdc_open" } else { "cdc_close" }, |w| { w.u64("baud", baud as u64); });
        }
    }
}

/// Read command lines and execute them.
#[embassy_executor::task]
pub async fn reader_task(mut rx: Receiver<'static, UsbDriver>) -> ! {
    let mut pkt = [0u8; PACKET];
    let mut line = [0u8; MAX_LINE];
    let mut len = 0usize;
    // Set when the current line exceeded MAX_LINE: discard until terminator.
    let mut overlong = false;
    loop {
        rx.wait_connection().await;
        let n = match rx.read_packet(&mut pkt).await {
            Ok(n) => n,
            Err(_) => continue,
        };
        for &b in &pkt[..n] {
            if b == b'\n' || b == b'\r' {
                if overlong {
                    respond_err("?", ParseError::LineTooLong);
                } else if len > 0 {
                    execute_line(&line[..len]).await;
                }
                len = 0;
                overlong = false;
            } else if overlong {
                // discard
            } else if len < MAX_LINE {
                line[len] = b;
                len += 1;
            } else {
                overlong = true;
            }
        }
    }
}

fn respond_err(cmd: &str, e: ParseError) {
    obs::record(|w| {
        w.str("t", "resp").str("cmd", cmd).bool("ok", false).str("err", e.code());
    });
}

fn resp<'a>(w: &mut JsonWriter<'a>, cmd: &str) {
    w.str("t", "resp").str("cmd", cmd).bool("ok", true);
}

async fn execute_line(line: &[u8]) {
    let cmd = match protocol::parse(line) {
        Ok(c) => c,
        Err(ParseError::Empty) => return,
        Err(e) => {
            // Name the command if the first token is printable, for the host's sake.
            let first = line.split(|b| *b == b' ').next().unwrap_or(&[]);
            let name = core::str::from_utf8(first).ok().filter(|s| s.len() <= 16).unwrap_or("?");
            respond_err(name, e);
            return;
        }
    };
    let name = cmd.name();
    match cmd {
        Command::Help => obs::record(|w| {
            resp(w, name);
            w.begin_arr("commands");
            for c in protocol::cmd::COMMANDS {
                w.item_str(c);
            }
            w.end_arr();
        }),
        Command::Version => obs::record(|w| {
            resp(w, name);
            sys::write_version(w);
        }),
        Command::Status => obs::record(|w| {
            resp(w, name);
            sys::write_status(w);
        }),
        Command::Bootsel => {
            obs::record(|w| resp(w, name));
            Timer::after(Duration::from_millis(100)).await;
            sys::reboot_to_bootsel();
        }
        Command::Reboot => {
            obs::record(|w| resp(w, name));
            Timer::after(Duration::from_millis(100)).await;
            crate::panic::force_reset();
        }
        Command::Log(set) => {
            if let Some((cat, lvl)) = set {
                match cat {
                    Some(c) => obs::set_level(c, lvl),
                    None => Category::ALL.into_iter().for_each(|c| obs::set_level(c, lvl)),
                }
            }
            obs::record(|w| {
                resp(w, name);
                write_levels(w);
            });
        }
        Command::Metrics(set) => {
            if let Some(ms) = set {
                METRICS_INTERVAL_MS.store(ms, Ordering::Relaxed);
            }
            obs::record(|w| {
                resp(w, name);
                w.u64("interval_ms", METRICS_INTERVAL_MS.load(Ordering::Relaxed) as u64);
            });
            if set.is_none() {
                crate::metrics::emit();
            }
        }
        Command::Sync(tok) => {
            // Take the timestamp as late as possible before queueing.
            let us = obs::now_us();
            obs::record(|w| {
                resp(w, name);
                w.u64("tok", tok as u64).u64("us", us);
            });
        }
        Command::Synced(dev_us, host_us) => {
            // Record the correspondence as an event so that logs before and
            // after it can be converted to host time (FR-OBS-T2/T4).
            obs::log(Category::Obs, Level::Info, "time_sync", |w| {
                w.u64("dev_us", dev_us).u64("host_us", host_us);
            });
            obs::record(|w| resp(w, name));
        }
        Command::Tone(hz) => {
            let src = if hz == 0 { crate::audio::Source::None } else { crate::audio::Source::Tone(hz) };
            crate::control::REQ.send(crate::control::Req::Source(src)).await;
            obs::record(|w| {
                resp(w, name);
                w.u64("hz", hz as u64);
            });
        }
        Command::Rate(hz) => {
            if let Some(r) = crate::audio::Rate::from_hz(hz) {
                crate::control::REQ.send(crate::control::Req::Rate(r)).await;
            }
            obs::record(|w| {
                resp(w, name);
                w.u64("rate", hz as u64);
            });
        }
        Command::Tap(m) => {
            crate::tap::set_mode(m);
            obs::record(|w| {
                resp(w, name);
                w.str("mode", m.name());
            });
        }
        Command::Dump => {
            obs::record(|w| {
                resp(w, name);
                w.u64("retained_bytes", obs::ring_len() as u64);
            });
            obs::replay_all();
        }
    }
}

pub fn write_levels(w: &mut JsonWriter) {
    w.begin_obj("levels");
    for c in Category::ALL {
        w.str(c.name(), obs::level(c).name());
    }
    w.end_obj();
}
