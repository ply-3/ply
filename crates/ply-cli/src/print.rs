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

/// Prints a diagnostic or an error. They name files, IDs, and headings of a
/// repository that Ply doesn't trust.
pub fn stderr(text: Arguments) {
    let text = plain(&text.to_string());
    write(io::stderr().lock(), "stderr", format_args!("{text}"));
}

/// `text` as text only. A file name can hold a line break or an escape code.
/// GitHub Actions runs a line of a job's log that starts with `::`, or one
/// that holds `##[`, as a workflow command, and a terminal runs escape codes.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let start = line.len() - line.trim_start().len();
        let (indent, rest) = line.split_at(start);
        out.push_str(indent);
        if let Some(rest) = rest.strip_prefix("::") {
            out.push_str(": :");
            out.push_str(rest);
        } else {
            out.push_str(rest);
        }
    }
    let out = out.replace("##[", "# #[");
    let control = |c: char| c.is_control() && !matches!(c, '\n' | '\t');
    out.replace(control, "\u{FFFD}")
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

#[cfg(test)]
mod tests {
    use super::plain;

    /// The runner trims a line before it looks for `::`, and finds `##[`
    /// anywhere in it. What Ply prints itself must stay as it is.
    #[test]
    fn repository_text_on_stderr_is_no_command() {
        assert_eq!(
            plain("  --> docs/a\n ::add-mask::x.md:3\n"),
            "  --> docs/a\n : :add-mask::x.md:3\n"
        );
        assert_eq!(plain("docs/##[error]x.md"), "docs/# #[error]x.md");
        assert_eq!(plain("a\u{1b}[2Jb\rc"), "a\u{FFFD}[2Jb\u{FFFD}c");
        let own = "error[E_X]: `a::b` is gone\n  --> docs/a.md:3\n\thelp: run `ply ack`\n";
        assert_eq!(plain(own), own);
    }
}
