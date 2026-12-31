//! 宿主内核：人类的对话通道与控制、只追加的记录、版本切换、授权执行、签名确认，以及决定改进能否采用的复跑与换版。
//! 自我改进的候选只要改动本目录，就按修改宿主内核走指纹确认。
pub mod approval;
pub mod codemode;
pub mod control;
pub(crate) mod egress;
pub(crate) mod improve;
pub mod ingress;
pub mod ipc;
pub(crate) mod merge;
pub(crate) mod native_policy;
pub(crate) mod phone;
pub mod record;
pub(crate) mod sandbox;
pub mod supervise;
pub mod versions;
