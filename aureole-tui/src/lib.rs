//! Aureole terminal interface and optional OpenTUI frontend.
use tokio::sync::oneshot;
type Reply = oneshot::Sender<Option<String>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmDecision {
    AllowOnce,
    AllowSession,
    Deny,
}

#[derive(Default)]
pub struct ContextInfo {
    pub project: String,
    pub title: String,
    pub model: String,
    pub thinking: String,
    pub mode: String,
    pub effective_mode: String,
    pub collaboration_mode: String,
    pub goal: String,
    pub session_grants: usize,
}

pub enum Message {
    Output(String),
    Prompt(&'static str, Reply),
    Context(ContextInfo),
    Choose(&'static str, Vec<(String, String)>, Reply),
    Confirm(String, String, String, oneshot::Sender<ConfirmDecision>),
    Reset,
}


pub const CHAT: &str = "\nYou > ";
#[cfg(feature="render")]
mod render;
#[cfg(feature="render")]
pub use render::{run,enabled,send,interrupted,choose,confirm_dialog};
#[cfg(not(feature="render"))]
mod plain {
    use super::*;
    pub fn enabled()->bool{false}
    pub fn send(_msg:Message){}
    pub async fn interrupted(){let _=tokio::signal::ctrl_c().await;}
    pub async fn choose(_title:&'static str,_items:Vec<(String,String)>)->Option<String>{None}
    pub async fn confirm_dialog(_name:String,_label:String,_detail:String)->ConfirmDecision{ConfirmDecision::Deny}
    pub async fn run(future:impl std::future::Future<Output=Result<(),String>>,_icon:Option<&'static [u8]>)->Result<(),String>{future.await}
}
#[cfg(not(feature="render"))]
pub use plain::*;
