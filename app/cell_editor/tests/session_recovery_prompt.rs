//! Dedicated gate usable before the shell's module/XML wiring is installed.
#![cfg(feature = "memory-first-authoring")]

#[path = "../src/ui/session_recovery.rs"]
mod session_recovery;
