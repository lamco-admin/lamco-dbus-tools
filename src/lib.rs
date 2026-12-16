//! lamco-dbus-tools: A toolkit that records, measures, diagnoses and audits
//! D-Bus.
//!
//! One library and thin programs, as in lamco-rdp-tools and lamco-dsi-tools.
//! The only public surface is each program's `run_cli`.
//!
//! The capture format's code (`record`, `timing`, `capture`, `capture_stream`,
//! `fault`) and the shared help code (`help_core`) are mirrored from lamco-dsi-tools, which owns it, and is never
//! edited here. `docs/reference/mirrored-sources.md` names the commit.

// The crate's own `println!` and `print!`. They are declared before the
// modules so that every one of them gets these and not the standard pair,
// which panics when the reader of standard output has closed the pipe.
macro_rules! println {
    () => {
        $crate::stdout::write(format_args!(""), true)
    };
    ($($arg:tt)*) => {
        $crate::stdout::write(format_args!($($arg)*), true)
    };
}
macro_rules! print {
    ($($arg:tt)*) => {
        $crate::stdout::write(format_args!($($arg)*), false)
    };
}

#[expect(
    dead_code,
    reason = "mirrored whole; parts serve a toolkit with build features this one lacks"
)]
mod capture;
#[expect(
    dead_code,
    reason = "mirrored whole; the recorder of stage 2 is its first user"
)]
mod capture_stream;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "mirrored whole; part of it serves the other toolkit's routes"
    )
)]
mod fault;
#[cfg(feature = "fuzzing")]
pub mod fuzzing;
mod record;
mod stdout;
#[expect(
    dead_code,
    reason = "mirrored whole; part of it serves the other toolkit's clocks"
)]
mod timing;

mod chain;
mod drive;
mod help;
mod help_core;
mod interchange;
mod interface;
mod junit;
mod keep;
mod kernel;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the help registry, next in stage 0, holds each command to its layer"
    )
)]
mod layer;
mod lens;
mod listen;
// The man pages are written by a test from the registry, so nothing outside tests calls this.
mod audit;
#[cfg(test)]
mod man;
mod mechanism;
mod observe;
mod policy;
mod privilege;
mod program;
mod sandbox;
mod scrub;
mod see;
#[cfg(test)]
mod sibling_captures;
mod span;
mod tell;
mod transport;
mod wall_time;

pub mod dbusdo;
pub mod dbuskeep;
pub mod dbussee;
pub mod dbussee_monitor;
pub mod dbustell;
