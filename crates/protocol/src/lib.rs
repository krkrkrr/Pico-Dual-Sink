//! CDC#1 control protocol.
//!
//! Host → device: one command per line, space-separated tokens, ASCII.
//! Device → host: one JSON object per line (JSON Lines). Every object has a
//! `"t"` field: `"resp"` (command response), `"log"` (event), `"metrics"`.
//!
//! Nothing here allocates or panics; the firmware and host tests share it.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod cmd;
pub mod json;

pub use cmd::{Category, Command, Level, ParseError, parse, TapMode};
pub use json::JsonWriter;

/// Longest accepted command line, in bytes (excluding the line terminator).
pub const MAX_LINE: usize = 128;
