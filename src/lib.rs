//! Library behind the `clawscope` command, which inspects OpenClaw agent sessions.

pub mod agent;
pub mod error;
#[allow(unsafe_code)]
#[rustfmt::skip]
mod generated;
pub mod grammar;
pub mod output;
pub mod sessions;
pub mod stream;
