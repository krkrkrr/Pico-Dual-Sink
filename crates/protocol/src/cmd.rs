//! Command line parser.

/// Log level. Lower value = more severe. `Off` disables a category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Level {
    Off = 0,
    Error = 1,
    Warn = 2,
    Info = 3,
    Debug = 4,
    Trace = 5,
}

impl Level {
    pub const ALL: [Level; 6] = [
        Level::Off,
        Level::Error,
        Level::Warn,
        Level::Info,
        Level::Debug,
        Level::Trace,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Level::Off => "OFF",
            Level::Error => "ERROR",
            Level::Warn => "WARN",
            Level::Info => "INFO",
            Level::Debug => "DEBUG",
            Level::Trace => "TRACE",
        }
    }

    pub fn from_u8(v: u8) -> Level {
        match v {
            0 => Level::Off,
            1 => Level::Error,
            2 => Level::Warn,
            3 => Level::Info,
            4 => Level::Debug,
            _ => Level::Trace,
        }
    }

    fn parse(s: &[u8]) -> Option<Level> {
        Level::ALL.into_iter().find(|l| eq_ignore_case(s, l.name().as_bytes()))
    }
}

/// Log category (FR-OBS-L1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Category {
    Sys = 0,
    Usb = 1,
    Bt = 2,
    Sel = 3,
    Mute = 4,
    Out = 5,
    Obs = 6,
}

impl Category {
    pub const COUNT: usize = 7;
    pub const ALL: [Category; Self::COUNT] = [
        Category::Sys,
        Category::Usb,
        Category::Bt,
        Category::Sel,
        Category::Mute,
        Category::Out,
        Category::Obs,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Category::Sys => "sys",
            Category::Usb => "usb",
            Category::Bt => "bt",
            Category::Sel => "sel",
            Category::Mute => "mute",
            Category::Out => "out",
            Category::Obs => "obs",
        }
    }

    fn parse(s: &[u8]) -> Option<Category> {
        Category::ALL.into_iter().find(|c| eq_ignore_case(s, c.name().as_bytes()))
    }
}

/// A parsed command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// List commands.
    Help,
    /// Firmware version and build information.
    Version,
    /// Current state (FR-OBS-C1).
    Status,
    /// Reboot into the USB bootloader (FR-OBS-C6).
    Bootsel,
    /// Reboot (FR-OBS-C6).
    Reboot,
    /// Set log level: `log <cat|all> <level>`; `log` alone reports levels.
    Log(Option<(Option<Category>, Level)>),
    /// Metrics interval in ms; 0 = off. `metrics` alone = report now.
    Metrics(Option<u32>),
    /// Time sync ping: `sync <token>`. The device answers with its µs clock.
    Sync(u32),
    /// Record the host time (µs since Unix epoch) for a previous sync:
    /// `synced <device_us> <host_us>` (FR-OBS-T2/T4). Logged as an event.
    Synced(u64, u64),
    /// Replay retained events (FR-OBS-5).
    Dump,
    /// `tone <hz>` plays a test sine on the output; `tone off` (0) stops it.
    Tone(u32),
    /// `rate 44100|48000`: output sample rate (debug; goes through the mute sequence).
    Rate(u32),
    /// `tap off|crc`: CDC#2 binary tap mode.
    Tap(TapMode),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TapMode {
    Off,
    Crc,
}

impl TapMode {
    pub const fn name(self) -> &'static str {
        match self {
            TapMode::Off => "off",
            TapMode::Crc => "crc",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    Empty,
    UnknownCommand,
    BadArgument,
    TooManyArguments,
    MissingArgument,
    LineTooLong,
    NotAscii,
}

impl ParseError {
    pub const fn code(self) -> &'static str {
        match self {
            ParseError::Empty => "empty",
            ParseError::UnknownCommand => "unknown_command",
            ParseError::BadArgument => "bad_argument",
            ParseError::TooManyArguments => "too_many_arguments",
            ParseError::MissingArgument => "missing_argument",
            ParseError::LineTooLong => "line_too_long",
            ParseError::NotAscii => "not_ascii",
        }
    }
}

/// Command names, for `help` and for naming the command in responses.
pub const COMMANDS: [&str; 13] = [
    "help", "version", "status", "bootsel", "reboot", "log", "metrics", "sync", "synced", "dump",
    "tone", "rate", "tap",
];

impl Command {
    pub const fn name(&self) -> &'static str {
        match self {
            Command::Help => "help",
            Command::Version => "version",
            Command::Status => "status",
            Command::Bootsel => "bootsel",
            Command::Reboot => "reboot",
            Command::Log(_) => "log",
            Command::Metrics(_) => "metrics",
            Command::Sync(_) => "sync",
            Command::Synced(..) => "synced",
            Command::Dump => "dump",
            Command::Tone(_) => "tone",
            Command::Rate(_) => "rate",
            Command::Tap(_) => "tap",
        }
    }
}

const MAX_TOKENS: usize = 4;

/// Parse one command line (without terminator). Never panics.
pub fn parse(line: &[u8]) -> Result<Command, ParseError> {
    if line.len() > crate::MAX_LINE {
        return Err(ParseError::LineTooLong);
    }
    if !line.iter().all(|b| b.is_ascii() && (*b >= 0x20 || *b == b'\t')) {
        return Err(ParseError::NotAscii);
    }
    let mut toks: [&[u8]; MAX_TOKENS] = [&[]; MAX_TOKENS];
    let mut n = 0;
    for t in line.split(|b| *b == b' ' || *b == b'\t').filter(|t| !t.is_empty()) {
        if n == MAX_TOKENS {
            return Err(ParseError::TooManyArguments);
        }
        toks[n] = t;
        n += 1;
    }
    if n == 0 {
        return Err(ParseError::Empty);
    }
    let name = toks[0];
    let args = &toks[1..n];
    let is = |s: &str| eq_ignore_case(name, s.as_bytes());
    let no_args = |c: Command| if args.is_empty() { Ok(c) } else { Err(ParseError::TooManyArguments) };

    if is("help") || is("?") {
        no_args(Command::Help)
    } else if is("version") {
        no_args(Command::Version)
    } else if is("status") {
        no_args(Command::Status)
    } else if is("bootsel") {
        no_args(Command::Bootsel)
    } else if is("reboot") {
        no_args(Command::Reboot)
    } else if is("dump") {
        no_args(Command::Dump)
    } else if is("log") {
        match args.len() {
            0 => Ok(Command::Log(None)),
            1 => Err(ParseError::MissingArgument),
            2 => {
                let cat = if eq_ignore_case(args[0], b"all") {
                    None
                } else {
                    Some(Category::parse(args[0]).ok_or(ParseError::BadArgument)?)
                };
                let lvl = Level::parse(args[1]).ok_or(ParseError::BadArgument)?;
                Ok(Command::Log(Some((cat, lvl))))
            }
            _ => Err(ParseError::TooManyArguments),
        }
    } else if is("metrics") {
        match args.len() {
            0 => Ok(Command::Metrics(None)),
            1 => {
                let ms = if eq_ignore_case(args[0], b"off") {
                    0
                } else {
                    parse_u64(args[0]).and_then(|v| u32::try_from(v).ok()).ok_or(ParseError::BadArgument)?
                };
                Ok(Command::Metrics(Some(ms)))
            }
            _ => Err(ParseError::TooManyArguments),
        }
    } else if is("sync") {
        match args.len() {
            0 => Err(ParseError::MissingArgument),
            1 => {
                let tok = parse_u64(args[0]).and_then(|v| u32::try_from(v).ok()).ok_or(ParseError::BadArgument)?;
                Ok(Command::Sync(tok))
            }
            _ => Err(ParseError::TooManyArguments),
        }
    } else if is("synced") {
        match args.len() {
            0 | 1 => Err(ParseError::MissingArgument),
            2 => {
                let d = parse_u64(args[0]).ok_or(ParseError::BadArgument)?;
                let h = parse_u64(args[1]).ok_or(ParseError::BadArgument)?;
                Ok(Command::Synced(d, h))
            }
            _ => Err(ParseError::TooManyArguments),
        }
    } else if is("tone") {
        match args.len() {
            0 => Err(ParseError::MissingArgument),
            1 => {
                let hz = if eq_ignore_case(args[0], b"off") {
                    0
                } else {
                    match parse_u64(args[0]) {
                        Some(v) if (20..=20_000).contains(&v) => v as u32,
                        _ => return Err(ParseError::BadArgument),
                    }
                };
                Ok(Command::Tone(hz))
            }
            _ => Err(ParseError::TooManyArguments),
        }
    } else if is("rate") {
        match args.len() {
            0 => Err(ParseError::MissingArgument),
            1 => match parse_u64(args[0]) {
                Some(44_100) => Ok(Command::Rate(44_100)),
                Some(48_000) => Ok(Command::Rate(48_000)),
                _ => Err(ParseError::BadArgument),
            },
            _ => Err(ParseError::TooManyArguments),
        }
    } else if is("tap") {
        match args.len() {
            0 => Err(ParseError::MissingArgument),
            1 => {
                if eq_ignore_case(args[0], b"off") {
                    Ok(Command::Tap(TapMode::Off))
                } else if eq_ignore_case(args[0], b"crc") {
                    Ok(Command::Tap(TapMode::Crc))
                } else {
                    Err(ParseError::BadArgument)
                }
            }
            _ => Err(ParseError::TooManyArguments),
        }
    } else {
        Err(ParseError::UnknownCommand)
    }
}

fn eq_ignore_case(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.eq_ignore_ascii_case(y))
}

/// Decimal u64, at most 20 digits, no sign. `None` on overflow or junk.
fn parse_u64(s: &[u8]) -> Option<u64> {
    if s.is_empty() || s.len() > 20 {
        return None;
    }
    let mut v: u64 = 0;
    for &b in s {
        if !b.is_ascii_digit() {
            return None;
        }
        v = v.checked_mul(10)?.checked_add(u64::from(b - b'0'))?;
    }
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic() {
        assert_eq!(parse(b"version"), Ok(Command::Version));
        assert_eq!(parse(b"  VERSION  "), Ok(Command::Version));
        assert_eq!(parse(b"log usb trace"), Ok(Command::Log(Some((Some(Category::Usb), Level::Trace)))));
        assert_eq!(parse(b"log all off"), Ok(Command::Log(Some((None, Level::Off)))));
        assert_eq!(parse(b"metrics 1000"), Ok(Command::Metrics(Some(1000))));
        assert_eq!(parse(b"metrics off"), Ok(Command::Metrics(Some(0))));
        assert_eq!(parse(b"sync 42"), Ok(Command::Sync(42)));
        assert_eq!(parse(b"tone 1000"), Ok(Command::Tone(1000)));
        assert_eq!(parse(b"tone off"), Ok(Command::Tone(0)));
        assert_eq!(parse(b"rate 44100"), Ok(Command::Rate(44_100)));
        assert_eq!(parse(b"tap crc"), Ok(Command::Tap(TapMode::Crc)));
        assert_eq!(parse(b"tone 5"), Err(ParseError::BadArgument));
        assert_eq!(parse(b"rate 96000"), Err(ParseError::BadArgument));
        assert_eq!(
            parse(b"synced 1 1765000000000000"),
            Ok(Command::Synced(1, 1_765_000_000_000_000))
        );
    }

    #[test]
    fn errors() {
        assert_eq!(parse(b""), Err(ParseError::Empty));
        assert_eq!(parse(b"   "), Err(ParseError::Empty));
        assert_eq!(parse(b"frobnicate"), Err(ParseError::UnknownCommand));
        assert_eq!(parse(b"version x"), Err(ParseError::TooManyArguments));
        assert_eq!(parse(b"log usb"), Err(ParseError::MissingArgument));
        assert_eq!(parse(b"log nope info"), Err(ParseError::BadArgument));
        assert_eq!(parse(b"metrics 99999999999"), Err(ParseError::BadArgument));
        assert_eq!(parse(b"sync 99999999999999999999999"), Err(ParseError::BadArgument));
        assert_eq!(parse(b"a b c d e"), Err(ParseError::TooManyArguments));
        assert_eq!(parse(&[b'x'; 200]), Err(ParseError::LineTooLong));
        assert_eq!(parse(&[0xff, 0x00]), Err(ParseError::NotAscii));
    }

    proptest::proptest! {
        /// T15: arbitrary input never panics.
        #[test]
        fn never_panics(line: Vec<u8>) {
            let _ = parse(&line);
        }
    }
}
