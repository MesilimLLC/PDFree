//! Opt-in control socket for local agents. The GUI listens only when it is
//! started with an explicit mode, and every connection must present a token
//! before anything else is answered.
//!
//! Socket threads parse, authenticate and authorize. Only the UI thread owns
//! the window, so accepted requests reach it through a queue.

mod actions;
mod auth;
mod config;
mod protocol;
mod server;
mod state;
mod ui_bridge;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub use actions::action_spec;
pub use config::{USAGE, prepare, requested_mode, save_mode, saved_mode};
pub use protocol::{IpcMode, mode_choice, mode_from_choice};
pub use server::{AgentIpcServer, start};
pub use ui_bridge::start_ipc_timer;
