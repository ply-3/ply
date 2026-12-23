//! Writes the CLI's output to the terminal, a file, or a pipe.
//!
//! `println!` panics when a write fails, and a write to a pipe fails as soon
//! as its reader has read enough, as in `ply symbols src | head`. Use
//! `out!`, `outln!`, and `errln!` instead. Clippy denies the standard
//! macros in this crate.

use std::fmt::Arguments;
use std::io::{self, ErrorKind, Write};
use std::sync::OnceLock;

/// The first failed write to standard output. Nothing is written after it.
static STOPPED: OnceLock<io::Error> = OnceLock::new();

/// `print!` for standard output that can close early.
macro_rules! out {
    ($($arg:tt)*) => { $crate::out::stdout(format_args!($($arg)*)) };
}

/// `println!` for standard output that can close early.
macro_rules! outln {
    () => { $crate::out::stdout(format_args!("\n")) };
    ($($arg:tt)*) => { $crate::out::stdout(format_args!("{}\n", format_args!($($arg)*))) };
}

/// `eprintln!` for standard error that can close early.
macro_rules! errln {
    () => { $crate::out::stderr(format_args!("\n")) };
    ($($arg:tt)*) => { $crate::out::stderr(format_args!("{}\n", format_args!($($arg)*))) };
}

/// Writes to standard output, or does nothing after a write failed. The
/// command goes on, so `ply check` still exits with its own result and
/// `ply ack` still writes the lock.
pub fn stdout(text: Arguments<'_>) {
    if STOPPED.get().is_none() {
        record(io::stdout().lock().write_fmt(text));
    }
}

/// Writes to standard error. A failure has nowhere to be reported.
pub fn stderr(text: Arguments<'_>) {
    drop(io::stderr().lock().write_fmt(text));
}

/// Writes what is still buffered, and returns the error that lost output. A
/// reader that closed the pipe wanted no more, so that isn't an error.
pub fn finish() -> Option<&'static io::Error> {
    if STOPPED.get().is_none() {
        record(io::stdout().lock().flush());
    }
    STOPPED
        .get()
        .filter(|err| err.kind() != ErrorKind::BrokenPipe)
}

fn record(result: io::Result<()>) {
    if let Err(err) = result {
        STOPPED.get_or_init(|| err);
    }
}
