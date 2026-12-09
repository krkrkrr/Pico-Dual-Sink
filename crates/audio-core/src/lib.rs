//! Audio data path core for Pico-Dual-Sink.
//!
//! Every function here is pure (no I/O, no globals with interior mutability)
//! and written in the subset of Rust that Charon/Aeneas can translate to Lean:
//! no `unsafe`, no iterators or closures, plain `while` loops, no floats.
//! Proofs about these functions live in `proofs/Proofs/`.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod cobs;
pub mod convert;
pub mod crc;
pub mod mute;
pub mod ring;
pub mod select;
pub mod system;
