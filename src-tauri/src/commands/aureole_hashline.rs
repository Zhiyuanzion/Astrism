//! Desktop Trail integration; hashline implementation is owned by Aureole Core.
pub(super) use aureole_core::hashline::{INSTRUCTION,read_definition,write_definition,read,prepare};
use serde_json::Value;
pub(super) fn commit(cwd:&str,args:&Value,approved:aureole_core::hashline::Prepared,trail:Option<crate::plugins::trail::provenance::Owner>)->Result<Value,String>{
    let fingerprint=|diff:&str|trail.as_ref().map(|owner|crate::plugins::trail::provenance::fingerprints(owner,diff)).unwrap_or_default();
    aureole_core::hashline::commit(cwd,args,approved,trail.as_ref().map(|_|&fingerprint as &dyn Fn(&str)->Vec<String>))
}
