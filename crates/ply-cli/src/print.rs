//! `print!`, `println!`, and `eprintln!` for this crate, in place of the
//! standard ones, which panic when the reader closes the pipe, as `head` does
//! after its last line.
//!
//! When the reader is gone, the rest of the output is dropped and the command
//! runs to its end. Its exit code is still its own result, so `ply check`
//! fails on an error whether or not anyone read the output. Any other write
//! failure, such as a full disk, panics as it does with the standard macros.
//!
//! Clippy denies the standard macros, so a print that bypasses this module
//! doesn't pass `scripts/check.sh`.

use std::fmt::Arguments;
use std::io::{self, ErrorKind, Write};

macro_rules! print {
    ($($arg:tt)*) => {
        $crate::print::stdout(format_args!($($arg)*))
    };
}

macro_rules! println {
    () => {
        $crate::print::stdout(format_args!("\n"))
    };
    ($($arg:tt)*) => {
        $crate::print::stdout(format_args!("{}\n", format_args!($($arg)*)))
    };
}

macro_rules! eprintln {
    () => {
        $crate::print::stderr(format_args!("\n"))
    };
    ($($arg:tt)*) => {
        $crate::print::stderr(format_args!("{}\n", format_args!($($arg)*)))
    };
}

pub fn stdout(text: Arguments) {
    write(io::stdout().lock(), "stdout", text);
}

pub fn stderr(text: Arguments) {
    write(io::stderr().lock(), "stderr", text);
}

fn write(mut stream: impl Write, name: &str, text: Arguments) {
    // Standard output holds back an unfinished last line, and a failure to
    // write it at exit is ignored, so flush it here.
    match stream.write_fmt(text).and_then(|()| stream.flush()) {
        Err(err) if err.kind() != ErrorKind::BrokenPipe => {
            panic!("failed printing to {name}: {err}")
        }
        _ => {}
    }
}
