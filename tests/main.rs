//! The integration tests, in one program. Each starts its own private bus
//! (`harness`), and none touches the machine's own buses.

mod activation;
mod analyzer;
mod ask_the_bus;
mod capture_file_mode;
mod drift;
mod driver;
mod filter;
mod harness;
mod helper;
mod interchange;
mod keep;
mod kernel;
mod output;
mod policy;
mod private_bus;
mod record;
mod reports;
mod sandbox;
mod statements;
mod watch_and_pending;
