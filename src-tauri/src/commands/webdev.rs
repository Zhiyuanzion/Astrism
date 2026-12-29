//! Isolated, temporary developer browser. No generic CDP or JavaScript IPC.
use serde::Deserialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager, Webview, WebviewUrl, LogicalPosition, LogicalSize};
use std::sync::LazyLock;
use tokio::sync::Mutex;
use url::Url;

const LABEL: &str = "astrism-dev-browser";
static OWNER: LazyLock<Mutex<Option<String>>> = LazyLock::new(|| Mutex::new(None));

fn browser_url(raw: &str) -> Result<Url, String> {
    let url=Url::parse(raw.trim()).map_err(|_| "请输入完整的 http:// 或 https:// 地址")?;
    let host=url.host_str().unwrap_or_default().to_ascii_lowercase();
    if !matches!(url.scheme(),"http"|"https") || host.is_empty() ||
        matches!(host.as_str(),"tauri.localhost"|"ipc.localhost"|"asset.localhost") ||
        !url.username().is_empty() || url.password().is_some() {
        return Err("仅支持普通 HTTP(S) 页面；不支持应用内部协议和带凭据的 URL".into());
    }
    Ok(url)
}
fn local(url: &Url) -> bool {
    match url.host(){
        Some(url::Host::Ipv4(ip))=>ip.is_loopback(),
        Some(url::Host::Ipv6(ip))=>ip.is_loopback(),
        Some(url::Host::Domain(host))=>host.eq_ignore_ascii_case("localhost")||
            (host.to_ascii_lowercase().ends_with(".localhost")&&!matches!(host,"tauri.localhost"|"ipc.localhost"|"asset.localhost")),
        None=>false,
    }
}
#[derive(Deserialize)]
pub struct BrowserRect { x:f64,y:f64,width:f64,height:f64 }
impl BrowserRect {
    fn valid(&self) -> bool { [self.x,self.y,self.width,self.height].iter().all(|v|v.is_finite()&&*v>=0.0)&&self.width>0.0&&self.height>0.0 }
}
fn view(app:&AppHandle)->Result<Webview,String>{
    app.get_webview(LABEL).ok_or_else(||"先从更多菜单打开开发浏览器".into())
}
fn err(e:impl std::fmt::Display)->String{e.to_string()}
#[tauri::command]
pub async fn browser_panel(app:AppHandle, caller:Webview, session_id:String, action:String, url:Option<String>, rect:Option<BrowserRect>)->Result<Value,String>{
    if caller.label()!="main"{return Err("只允许主界面控制浏览器".into());}
    #[cfg(not(target_os="windows"))]
    {let _=(app,session_id,action,url,rect);return Err("当前开发浏览器使用 Windows WebView2".into());}
    #[cfg(target_os="windows")]
    {
        let mut owner=OWNER.lock().await;
        if action=="open" {
            let bounds=rect.ok_or("缺少浏览器尺寸")?;
            if !bounds.valid(){return Err("浏览器尺寸无效".into());}
            if let Some(old)=app.get_webview(LABEL){old.close().map_err(err)?;}
            *owner=None;
            let window=app.get_window("main").ok_or("主窗口不可用")?;
            let profile=app.path().app_local_data_dir().map_err(err)?.join("dev-browser");
            let builder=tauri::webview::WebviewBuilder::new(LABEL, WebviewUrl::External("about:blank".parse().unwrap()))
                .data_directory(profile).incognito(true).disable_drag_drop_handler()
                .on_navigation(|url| {windows_browser::page_changed(url);browser_url(url.as_str()).is_ok()||url.as_str()=="about:blank"})
                .on_new_window(|_,_|tauri::webview::NewWindowResponse::Deny)
                .on_download(|_,_|false);
            let child=window.add_child(builder, LogicalPosition::new(bounds.x,bounds.y), LogicalSize::new(bounds.width,bounds.height)).map_err(err)?;
            if let Err(e)=windows_browser::initialize(&child).await {let _=child.close();return Err(e);}
            *owner=Some(session_id);
            return Ok(json!({"url":"about:blank"}));
        }
        if owner.as_deref()!=Some(session_id.as_str()){return Err("开发浏览器已切换到其他会话".into());}
        let child=view(&app)?;
        match action.as_str(){
            "close"=>{child.close().map_err(err)?;*owner=None;return Ok(json!({}));},
            "hide"=>child.hide().map_err(err)?,
            "show"=>child.show().map_err(err)?,
            "resize"=>{let r=rect.ok_or("缺少浏览器尺寸")?;if !r.valid(){return Err("浏览器尺寸无效".into());}child.set_position(LogicalPosition::new(r.x,r.y)).map_err(err)?;child.set_size(LogicalSize::new(r.width,r.height)).map_err(err)?;},
            "navigate"=>child.navigate(browser_url(url.as_deref().ok_or("缺少 URL")?)?).map_err(err)?,
            "back"|"forward"|"reload"=>windows_browser::navigation(&child,&action).await?,
            "status"=>{},
            _=>return Err("未知浏览器操作".into())
        }
        Ok(json!({"url":child.url().map_err(err)?.as_str()}))
    }
}
pub fn definition()->Value{json!({"type":"function","function":{"name":"webdev","description":"使用当前会话打开的 WebView2 开发浏览器。支持 localhost、*.localhost 和 loopback IP 的开发页面；浏览器未打开时请先从更多菜单打开。snapshot 查看可见文本和交互元素，inspect 定位 CSS 选择器，diagnostics 取本次浏览日志和网络响应状态，screenshot 保存真实 PNG 路径；click/type 使用 CSS 选择器。只操作当前开发页面，不访问用户其他浏览器。","parameters":{"type":"object","properties":{"action":{"type":"string","enum":["navigate","snapshot","inspect","diagnostics","click","type","screenshot","reload"]},"url":{"type":"string"},"selector":{"type":"string"},"text":{"type":"string"}},"required":["action"]}}})}
pub fn mutating(args:&Value)->bool{matches!(args["action"].as_str(),Some("click"|"type"))}
pub async fn execute(app:&AppHandle,sid:&str,args:Value)->Result<Value,String>{
    #[cfg(not(target_os="windows"))]
    {let _=(app,sid,args);return Err("WebDev 当前需要 Windows WebView2".into());}
    #[cfg(target_os="windows")]
    {
        let owner=OWNER.lock().await;
        if owner.as_deref()!=Some(sid){return Err("请先为当前会话打开开发浏览器".into());}
        let child=view(app)?;
        let action=args["action"].as_str().ok_or("缺少操作")?;
        if action=="navigate"{
            let url=browser_url(args["url"].as_str().ok_or("缺少 URL")?)?;
            if !local(&url){return Err("Agent WebDev 首版仅操作本机开发服务；手动浏览仍支持 HTTP(S)".into());}
            child.navigate(url.clone()).map_err(err)?;
            return Ok(json!({"requested_url":url.as_str(),"note":"已请求导航；使用 snapshot 检查实际页面"}));
        }
        if !local(&child.url().map_err(err)?){return Err("Agent WebDev 仅操作当前本机开发页面".into());}
        if action=="reload"{windows_browser::navigation(&child,action).await?;return Ok(json!({"ok":true}));}
        if action=="diagnostics"{return windows_browser::diagnostics(&child).await;}
        if action=="screenshot"{
            use base64::Engine;
            use std::io::Write;
            let reply=windows_browser::cdp(&child,"Page.captureScreenshot",json!({"format":"png"})).await?;
            if !local(&child.url().map_err(err)?){return Err("截图期间页面发生跳转".into());}
            let bytes=base64::engine::general_purpose::STANDARD.decode(reply["data"].as_str().ok_or("没有截图")?).map_err(err)?;
            let mut file=tempfile::Builder::new().prefix("astrism-webdev-").suffix(".png").tempfile().map_err(err)?;
            file.write_all(&bytes).map_err(err)?;
            let (_,path)=file.keep().map_err(err)?;
            return Ok(json!({"path":path,"bytes":bytes.len(),"note":"PNG 截图已保存；未将图片注入文字上下文"}));
        }
        let selector=serde_json::to_string(args["selector"].as_str().unwrap_or_default()).map_err(err)?;
        let text=serde_json::to_string(args["text"].as_str().unwrap_or_default()).map_err(err)?;
        let script=match action {
            "snapshot"=>r#"return {url:location.href,title:document.title,text:(document.body?.innerText||'').slice(0,12000),elements:[...document.querySelectorAll('a,button,input,textarea,select,[role=button]')].filter(e=>e.getClientRects().length).slice(0,100).map(e=>({tag:e.tagName,id:e.id,name:e.getAttribute('name'),label:e.getAttribute('aria-label')||e.innerText||e.placeholder||'',type:e.type||''}))}"#.to_string(),
            "inspect"=>format!("const e=document.querySelector({selector}); if(!e)throw Error('element not found'); const r=e.getBoundingClientRect(),s=getComputedStyle(e);return {{html:e.outerHTML.slice(0,6000),rect:{{x:r.x,y:r.y,width:r.width,height:r.height}},display:s.display,color:s.color,font:s.font,background:s.backgroundColor}};"),
            "click"=>format!("const e=document.querySelector({selector}); if(!e||!e.getClientRects().length||e.disabled)throw Error('element not interactable');e.click();return {{ok:true}};"),
            "type"=>format!("const e=document.querySelector({selector});if(!e||!e.getClientRects().length||e.disabled||e.readOnly||e.type==='password'||!['INPUT','TEXTAREA'].includes(e.tagName))throw Error('element not editable');e.focus();const p=e.tagName==='TEXTAREA'?HTMLTextAreaElement.prototype:HTMLInputElement.prototype;Object.getOwnPropertyDescriptor(p,'value').set.call(e,{text});e.dispatchEvent(new Event('input',{{bubbles:true}}));e.dispatchEvent(new Event('change',{{bubbles:true}}));return {{ok:true}};"),
            _=>return Err("未知 WebDev 操作".into())
        };
        windows_browser::evaluate(&child,&script).await
    }
}

#[cfg(target_os="windows")]
mod windows_browser{
    use super::*;
    use windows::core::PCWSTR;
    use webview2_com::{CallDevToolsProtocolMethodCompletedHandler,DevToolsProtocolEventReceivedEventHandler,CoTaskMemPWSTR};
    use std::sync::Mutex as SyncMutex;
    use std::collections::VecDeque;
    static EVENTS:LazyLock<SyncMutex<VecDeque<Value>>>=LazyLock::new(||SyncMutex::new(VecDeque::new()));
    static RECORD:std::sync::atomic::AtomicBool=std::sync::atomic::AtomicBool::new(false);
    pub fn page_changed(url:&Url){RECORD.store(local(url),std::sync::atomic::Ordering::Relaxed);EVENTS.lock().unwrap().clear();}
    fn wide(s:&str)->Vec<u16>{s.encode_utf16().chain(Some(0)).collect()}
    async fn timeout<T>(rx:tokio::sync::oneshot::Receiver<Result<T,String>>)->Result<T,String>{
        tokio::time::timeout(std::time::Duration::from_secs(15),rx).await.map_err(|_|"WebView2 操作超时")?.map_err(|_|"WebView2 操作中断")?
    }
    pub async fn cdp(child:&Webview,method:&str,args:Value)->Result<Value,String>{
        let method=wide(method);let params=wide(&args.to_string());
        let (tx,rx)=tokio::sync::oneshot::channel();
        child.with_webview(move|native| unsafe{
            let send=std::sync::Arc::new(SyncMutex::new(Some(tx)));
            let reply=send.clone();
            let handler=CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move|status,data|{
                let out=status.map_err(err).and_then(|_|serde_json::from_str(&data).map_err(err));
                if let Some(tx)=reply.lock().unwrap().take(){let _=tx.send(out);}
                Ok(())
            }));
            let result=native.controller().CoreWebView2().and_then(|core|core.CallDevToolsProtocolMethod(PCWSTR(method.as_ptr()),PCWSTR(params.as_ptr()),&handler));
            if let Err(e)=result{if let Some(tx)=send.lock().unwrap().take(){let _=tx.send(Err(err(e)));}}
        }).map_err(err)?;
        timeout(rx).await
    }
    pub async fn initialize(child:&Webview)->Result<(),String>{
        EVENTS.lock().unwrap().clear();
        let (tx,rx)=tokio::sync::oneshot::channel();
        child.with_webview(move|native|unsafe{
            let result=(||->windows::core::Result<()>{
                let core=native.controller().CoreWebView2()?;
                core.Settings()?.SetIsWebMessageEnabled(false)?;
                for event in ["Runtime.consoleAPICalled","Runtime.exceptionThrown","Network.responseReceived","Network.loadingFailed"]{
                    let receiver=core.GetDevToolsProtocolEventReceiver(PCWSTR(wide(event).as_ptr()))?;
                    let handler=DevToolsProtocolEventReceivedEventHandler::create(Box::new(move|_,args|{
                        if !RECORD.load(std::sync::atomic::Ordering::Relaxed){return Ok(());}
                        if let Some(args)=args{
                            let mut ptr=windows::core::PWSTR::null();
                            args.ParameterObjectAsJson(&mut ptr)?;
                            let data=CoTaskMemPWSTR::from(ptr).to_string();
                            if let Ok(v)=serde_json::from_str::<Value>(&data){
                                let data=match event{
                                    "Network.responseReceived"=>json!({"url":v["response"]["url"],"status":v["response"]["status"],"type":v["type"]}),
                                    "Network.loadingFailed"=>json!({"error":v["errorText"],"type":v["type"]}),
                                    "Runtime.consoleAPICalled"=>json!({"type":v["type"],"args":v["args"].as_array().map(|a|a.iter().map(|x|x.get("value").or_else(||x.get("description")).cloned().unwrap_or(Value::Null)).collect::<Vec<_>>())}),
                                    _=>json!({"text":v["exceptionDetails"]["text"],"description":v["exceptionDetails"]["exception"]["description"]})
                                };
                                let mut queue=EVENTS.lock().unwrap();
                                if queue.len()>=100{queue.pop_front();}
                                queue.push_back(json!({"event":event,"data":data}));
                            }
                        }
                        Ok(())
                    }));
                    let mut token=0;receiver.add_DevToolsProtocolEventReceived(&handler,&mut token)?;
                }
                Ok(())
            })();
            let _=tx.send(result.map_err(err));
        }).map_err(err)?;
        timeout(rx).await?;
        cdp(child,"Runtime.enable",json!({})).await?;
        cdp(child,"Network.enable",json!({})).await?;
        Ok(())
    }
    pub async fn evaluate(child:&Webview,script:&str)->Result<Value,String>{
        let expression=format!("(()=>{{const h=location.hostname.toLowerCase();if(!((h==='localhost'||h.endsWith('.localhost')||/^127\\./.test(h)||h==='[::1]')&&!['tauri.localhost','ipc.localhost','asset.localhost'].includes(h)))throw Error('not a local development page');{script}}})()");
        let out=cdp(child,"Runtime.evaluate",json!({"expression":expression,"returnByValue":true,"awaitPromise":true})).await?;
        if let Some(error)=out.get("exceptionDetails"){return Err(error.to_string());}
        out["result"].get("value").cloned().ok_or("页面未返回结果".into())
    }
    pub async fn diagnostics(child:&Webview)->Result<Value,String>{
        let resources=evaluate(child,"return performance.getEntriesByType('resource').slice(-50).map(e=>({name:e.name,type:e.initiatorType,duration:e.duration,status:e.responseStatus,transferSize:e.transferSize}))").await?;
        let events=EVENTS.lock().unwrap().iter().cloned().collect::<Vec<_>>();
        Ok(json!({"events":events,"resources":resources}))
    }
    pub async fn navigation(child:&Webview,action:&str)->Result<(),String>{
        let action=action.to_owned();let(tx,rx)=tokio::sync::oneshot::channel();
        child.with_webview(move|native|unsafe{
            let result=native.controller().CoreWebView2().and_then(|core|match action.as_str(){"back"=>core.GoBack(),"forward"=>core.GoForward(),_=>core.Reload()});
            let _=tx.send(result.map_err(err));
        }).map_err(err)?;
        timeout(rx).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn browser_urls_and_local_developer_scope(){
        for raw in ["http://localhost:5173","http://127.0.0.1:3000","http://[::1]:8080","http://127.0.0.2:8080","http://demo.localhost:5173"]{
            assert!(local(&browser_url(raw).unwrap()));
        }
        assert!(!local(&browser_url("https://example.org").unwrap()));
        for raw in ["file:///etc/passwd","tauri://localhost","http://tauri.localhost","http://user:password@localhost"]{
            assert!(browser_url(raw).is_err());
        }
    }
}
