//! What `dbusdo` does to a bus: Calls, signals, properties, names and
//! starts, each recorded as an act with its stamps at the caller.

pub(crate) mod act;
pub(crate) mod args;
pub(crate) mod policy;
pub(crate) mod relay;
pub(crate) mod replay;
pub(crate) mod sandbox;
