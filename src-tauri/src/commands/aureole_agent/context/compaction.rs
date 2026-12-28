//! Request-sized, non-destructive context compaction. The session transcript
//! remains intact and Lumen owns the durable task/checkpoint metadata.
use super::*;

/// Model-specific tokenizer is not guaranteed by Magpie. Serialize the actual
/// request envelope and use a UTF-8 byte/3 estimate, calibrated with the last
/// *reported* prompt count for this model when available. This is not a bill.
pub(crate) fn raw_estimate(payload:&serde_json::Map<String,Value>) -> usize {
    serde_json::to_vec(payload).map_or(0,|b| b.len().div_ceil(3))
}

fn envelope(messages:&[Value],tools:&[Value],model:&str,thinking:Option<&str>) -> serde_json::Map<String,Value> {
    let mut p=serde_json::Map::new();
    p.insert("messages".into(),json!(messages));
    p.insert("model".into(),json!(model));
    p.insert("stream".into(),json!(true));
    if let Some(t)=thinking.filter(|t|!t.trim().is_empty()) { p.insert("reasoning_effort".into(),json!(t)); }
    if !tools.is_empty() {
        p.insert("tools".into(),json!(tools));
        p.insert("tool_choice".into(),json!("auto"));
    }
    p
}

pub(crate) struct Compactor {
    capacity:usize,
    known_window:bool,
    percent:usize,
    calibration:Option<(usize,usize)>,
    last_no_gain:Option<(usize,usize,usize)>,
    managed:bool,
}

impl Compactor {
    pub(crate) fn new(window:Option<usize>,percent:usize,managed:bool)->Self {
        // Preserve the former 96k-character fallback as an estimated 32k
        // token window. Never present it as a known provider limit.
        Self{capacity:window.filter(|w|*w>0).unwrap_or(32_000),known_window:window.is_some_and(|w|w>0),
            percent:if (10..=95).contains(&percent){percent}else{60},
            calibration:None,last_no_gain:None,managed}
    }
    pub(crate) fn observe(&mut self,raw:usize,actual:Option<usize>) {
        if let Some(n)=actual.filter(|n|*n>0 && raw>0) {
            self.calibration=Some((raw,n));
        }
    }
    fn calibrated(&self,raw:usize)->usize {
        if let Some((prior,actual))=self.calibration {
            ((raw as u128*actual as u128).div_ceil(prior as u128)).min(usize::MAX as u128) as usize
        }else{raw}
    }
    fn estimate(&self,messages:&[Value],tools:&[Value],model:&str,thinking:Option<&str>)->usize {
        self.calibrated(raw_estimate(&envelope(messages,tools,model,thinking)))
    }
    fn reached(&self,tokens:usize)->bool {
        (tokens as u128)*100 >= (self.capacity as u128)*(self.percent as u128)
    }
    pub(crate) fn should_compact(&self,messages:&[Value],tools:&[Value],model:&str,thinking:Option<&str>)->bool {
        let estimate=self.estimate(messages,tools,model,thinking);
        self.reached(estimate) && self.last_no_gain!=Some((estimate,messages.len(),tools.len()))
    }

    pub(crate) fn compact(&mut self,messages:&mut Vec<Value>,tools:&[Value],model:&str,
        thinking:Option<&str>,trace:&TraceHandle) {
        let before=self.estimate(messages,tools,model,thinking);
        if !self.reached(before) {return;}
        let target=(self.capacity as u128*self.percent as u128*4/500) as usize;
        // Hysteresis leaves output/growth room after the 60% trigger, rather
        // than trimming a small amount on every tool round.
        let mut estimate=before;
        let mut removed=0usize;
        let mut abbreviated=0usize;
        // Prior user/assistant TEXT messages can be recovered from the
        // transcript. Keep the current user prompt and recent exchange.
        let current=messages.iter().rposition(|m|m["role"]=="user").unwrap_or(messages.len());
        let first=messages.iter().position(|m|m["role"]!="system").unwrap_or(messages.len());
        let keep=current.saturating_sub(2).max(first);
        let mut end=first;
        while end<keep && estimate>target {
            let n=serde_json::to_vec(&messages[end]).map_or(0,|b|b.len().div_ceil(3));
            estimate=estimate.saturating_sub(self.calibrated(n));
            end+=1;
        }
        if end>first {
            removed+=end-first;
            messages.drain(first..end);
        }
        estimate=self.estimate(messages,tools,model,thinking);
        // Remove only complete older assistant/tool exchanges, never leave an
        // unmatched tool ID. Always retain the most recent exchange intact;
        // the latest Hashline page/result may be needed for the next call.
        if estimate>target {
            let groups=complete_groups(messages);
            let mut drop=Vec::new();
            for &(start,end) in groups.iter().take(groups.len().saturating_sub(1)) {
                if estimate<=target {break;}
                let size=serde_json::to_vec(&messages[start..end]).map_or(0,|b|b.len().div_ceil(3));
                estimate=estimate.saturating_sub(self.calibrated(size));
                drop.push((start,end));
            }
            for (start,end) in drop.into_iter().rev() {
                messages.drain(start..end);
                removed+=end-start;
            }
            estimate=self.estimate(messages,tools,model,thinking);
        }
        // Even the latest historical reply can be enormous. Retain a compact
        // head/tail excerpt, with the current user prompt still untouched.
        let current=messages.iter().rposition(|m|m["role"]=="user").unwrap_or(messages.len());
        for i in (0..current).rev() {
            if estimate<=target {break;}
            if !matches!(messages[i]["role"].as_str(),Some("user"|"assistant")) {continue;}
            let Some(text)=messages[i]["content"].as_str() else {continue;};
            if messages[i].get("tool_calls").is_some() {continue;}
            let len=text.chars().count();
            let marker="\n[旧消息已压缩，可通过 read_context_history 查原文]\n";
            let marker_len=marker.chars().count();
            if len<=marker_len*2 {continue;}
            // Adaptive share of the target, not a fixed execution limit.
            let remaining=estimate.saturating_sub(target);
            let raw_remove=((remaining as u128*3)
                .min((len-marker_len) as u128)) as usize;
            let keep=len.saturating_sub(raw_remove).max(marker_len).min(len);
            if keep+marker_len>=len {continue;}
            let half=keep/2;
            let head:String=text.chars().take(half).collect();
            let tail:String=text.chars().rev().take(keep-half).collect::<Vec<_>>().into_iter().rev().collect();
            messages[i]["content"]=json!(format!("{head}{marker}{tail}"));
            abbreviated+=1;
            estimate=self.estimate(messages,tools,model,thinking);
        }
        if (removed>0 || abbreviated>0) && !messages.iter().any(|m|m["role"]=="system" && m["content"].as_str().is_some_and(|s|s.starts_with("<aureole_context_compacted>")||s.starts_with("<aster_context_compacted>"))) {
            let index=messages.iter().position(|m|m["role"]!="system").unwrap_or(messages.len());
            let note=if self.managed {
                "<aureole_context_compacted>历史消息或旧工具轮已压缩；使用 Lumen 检查点继续，原会话文本可通过 read_context_history 定向查阅，旧文件内容/行锚点需重新读取，临时命令输出可通过已有 output_id 查询。</aureole_context_compacted>"
            }else{
                "<aureole_context_compacted>旧只读工具轮已压缩；保持当前任务，需原文或精确行锚点时重新查询。本次无持久会话检查点。</aureole_context_compacted>"
            };
            messages.insert(index,json!({"role":"system","content":note}));
        }
        let after=self.estimate(messages,tools,model,thinking);
        self.last_no_gain=if self.reached(after){Some((after,messages.len(),tools.len()))}else{None};
        trace.stage("Lumen · Aureole 自动压缩","占用触发","active",0,
            format!("估算输入 token {before} → {after}；{}窗口 {}；触发 {}%；移除 {removed} 条旧消息、截短 {abbreviated} 条；{}{}",
                if self.known_window {"模型"}else{"未知模型，备用估算"},self.capacity,self.percent,
                if self.calibration.is_some() {"已使用网关上轮实际 prompt_tokens 校准"}else{"无网关 token 用量，UTF-8 JSON 字节估算"},
                if self.reached(after) {"；剩余内容包含当前任务、最近工具或必需 schema，不强制删除"}else{""}),None);
    }
}

/// Complete contiguous groups only; if the provider history is inconsistent,
/// leave it unchanged rather than produce an invalid tool-call sequence.
fn complete_groups(messages:&[Value])->Vec<(usize,usize)> {
    let current=messages.iter().rposition(|m|m["role"]=="user").map_or(0,|i|i+1);
    let mut groups=Vec::new();
    let mut i=current;
    while i<messages.len() {
        let Some(calls)=messages[i]["tool_calls"].as_array().filter(|a|!a.is_empty() && messages[i]["role"]=="assistant") else {i+=1;continue;};
        let end=i+1+calls.len();
        let ids:std::collections::HashSet<_>=calls.iter().filter_map(|c|c["id"].as_str()).collect();
        if ids.len()==calls.len() && end<=messages.len() {
            let results:std::collections::HashSet<_>=messages[i+1..end].iter().filter(|m|m["role"]=="tool")
                .filter_map(|m|m["tool_call_id"].as_str()).collect();
            if results==ids {groups.push((i,end));i=end;continue;}
        }
        i+=1;
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    fn m(role:&str,content:&str)->Value {json!({"role":role,"content":content})}
    fn group(id:&str,body:&str)->Vec<Value>{
        vec![json!({"role":"assistant","content":null,"tool_calls":[{"id":id,"type":"function","function":{"name":"read_file","arguments":"{}"}}]}),
             json!({"role":"tool","tool_call_id":id,"content":body})]
    }
    #[test]
    fn exact_threshold_and_override_apply_to_full_request_estimate(){
        let c=Compactor::new(Some(100),60,true);
        assert!(!c.reached(59));assert!(c.reached(60));assert!(c.reached(61));
        let o=Compactor::new(Some(100),75,true);
        assert!(!o.reached(60));assert!(o.reached(75));
        let messages=vec![m("user","short")];
        let tools=vec![json!({"type":"function","function":{"name":"code","description":"x".repeat(3000)}})];
        let mut c=Compactor::new(Some(1000),60,true);
        assert!(!c.should_compact(&messages,&[],"fixture",None));
        assert!(c.should_compact(&messages,&tools,"fixture",None));
        let raw=raw_estimate(&envelope(&messages,&tools,"fixture",None));
        c.observe(raw,Some(590));
        assert!(!c.should_compact(&messages,&tools,"fixture",None));
        c.observe(raw,Some(600));
        assert!(c.should_compact(&messages,&tools,"fixture",None));
    }
    #[test]
    fn compaction_keeps_current_prompt_lumen_and_latest_complete_tools(){
        let mut messages=vec![m("system","Lumen stable decision next step plan reference"),
            m("user",&"old user ".repeat(4000)),m("assistant",&"old reply ".repeat(4000)),
            m("user","CURRENT USER TASK")];
        messages.extend(group("old",&"PRIVATE_OLD_TOOL_RESULT".repeat(4000)));
        messages.extend(group("latest","HASHLINE_LATEST_RESULT"));
        let trace=TraceHandle::start("chat","native","native","fixture","chat-fixture",None,None,"fixture");
        let mut c=Compactor::new(Some(10_000),60,true);
        assert!(c.should_compact(&messages,&[],"fixture",None));
        c.compact(&mut messages,&[],"fixture",None,&trace);
        let text=serde_json::to_string(&messages).unwrap();
        assert!(text.contains("Lumen stable decision next step plan reference") && text.contains("CURRENT USER TASK"));
        assert!(text.contains("HASHLINE_LATEST_RESULT") && !text.contains("PRIVATE_OLD_TOOL_RESULT"));
        assert_eq!(complete_groups(&messages).len(),1);
        assert!(!c.should_compact(&messages,&[],"fixture",None));
        // A non-removable current prompt must never be cut or retried in a loop.
        let mut huge=vec![m("user",&"CURRENT ".repeat(100_000))];
        assert!(c.should_compact(&huge,&[],"fixture",None));
        let original=huge.clone();
        c.compact(&mut huge,&[],"fixture",None,&trace);
        assert_eq!(huge,original);
        assert!(!c.should_compact(&huge,&[],"fixture",None));
    }
}
