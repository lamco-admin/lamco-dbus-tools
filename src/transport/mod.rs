//! The only code that touches the system: A bus, and `/proc`.
//!
//! Everything a mechanism records comes through here, so what the toolkit
//! may do to a machine can be read in one place.

pub(crate) mod bus;
pub(crate) mod helper;
pub(crate) mod journal;
pub(crate) mod monitor;
pub(crate) mod pcap;
pub(crate) mod proc;
pub(crate) mod rawbus;
pub(crate) mod wire;
