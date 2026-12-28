//! e0 Next 本机宿主

pub mod api;
pub mod approval;
pub mod claude;
pub mod control;
pub mod db;
pub mod ensemble;
pub mod environment;
pub mod follow;
pub mod goals;
mod health;
mod improve;
pub use improve::sample as replay_sample;
pub mod ingress;
pub mod ipc;
pub mod native;
pub mod observer;
pub mod problems;
pub mod queue;
mod references;
mod research;
pub mod runtime;
pub mod study;
pub mod supervise;
pub mod versions;
pub mod view;
