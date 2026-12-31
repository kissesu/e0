//! e0 本机宿主

pub mod api;
mod checklist;
pub mod claude;
pub mod db;
pub mod ensemble;
pub mod environment;
pub mod follow;
pub mod goals;
pub mod kernel;
pub(crate) use kernel::improve;
pub use kernel::{approval, codemode, control, ingress, ipc, record, supervise, versions};
mod health;
mod local_usage;
pub mod native;
pub mod observer;
pub mod problems;
pub mod queue;
mod references;
mod research;
pub mod runtime;
pub mod study;
pub mod view;
