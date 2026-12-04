//! The `dbusdo` program. Stage 0 gives it its flags; its commands come with
//! the stages that build them.

use std::process::ExitCode;

/// The program's entry point.
pub fn run_cli() -> ExitCode {
    crate::program::run_chain()
}
