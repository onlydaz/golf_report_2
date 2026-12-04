//! PLC communication over Modbus TCP using the actor pattern.
//!
//! A single actor task owns the Modbus connection. Everyone else talks to it
//! through a cloneable [`PlcHandle`]; requests are queued in a bounded channel
//! and processed one at a time.

mod actor;
pub mod alarm_polling;
pub mod commands;
pub mod diagnostics;
mod config;
pub mod control;
mod decode;
mod poller;
pub mod record;
pub mod registers;
mod error;
mod handle;

#[cfg(test)]
mod tests;

pub use actor::{spawn_plc_actor, PlcStatus};
pub use config::PlcConfig;
pub use error::PlcError;
pub use handle::PlcHandle;
#[cfg(test)]
pub use poller::{run_poller, run_poller_with_shutdown};
pub use poller::{write_pc_read_count, PollEvent};
pub use poller::run_poller_with_alarm;
