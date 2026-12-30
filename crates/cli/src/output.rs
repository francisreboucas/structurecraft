//! Printing that survives a reader that has gone away.
//!
//! The standard `println!` panics when the other end of the pipe is closed, as in
//! `stcad catalog | head`. The macros here take its place in the whole crate: what nobody reads
//! any more is dropped and the command goes on, so a change to a project is still saved and the
//! exit code still says what happened (`check --fail-on-error` returns 3 with or without a
//! reader). Any other failure to write, such as a full disk, panics as before.

use std::fmt::Arguments;
use std::io::{ErrorKind, Write};

pub fn write_to(mut stream: impl Write, name: &str, text: Arguments) {
    match stream.write_fmt(text) {
        Err(e) if e.kind() != ErrorKind::BrokenPipe => panic!("failed printing to {name}: {e}"),
        _ => {}
    }
}

macro_rules! print {
    ($($arg:tt)*) => {
        $crate::output::write_to(std::io::stdout().lock(), "stdout", format_args!($($arg)*))
    };
}

macro_rules! println {
    ($($arg:tt)*) => {
        $crate::output::write_to(
            std::io::stdout().lock(),
            "stdout",
            format_args!("{}\n", format_args!($($arg)*)),
        )
    };
}

macro_rules! eprint {
    ($($arg:tt)*) => {
        $crate::output::write_to(std::io::stderr().lock(), "stderr", format_args!($($arg)*))
    };
}

macro_rules! eprintln {
    ($($arg:tt)*) => {
        $crate::output::write_to(
            std::io::stderr().lock(),
            "stderr",
            format_args!("{}\n", format_args!($($arg)*)),
        )
    };
}
