//! Shared package host used by the desktop, worker and terminal.
//! Keeping a registration pins the exact generation while approval is pending.
mod process;
mod store;
use process::Pipe;
pub use process::Progress;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    future::Future,
    path::PathBuf,
    pin::Pin,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, LazyLock, RwLock,
    },
};
pub use store::{download_client, fetch, fetch_manifest, platform, relative, valid_id, validate, web_asset, Installed, PackageBundle, Store};
use tokio::sync::{watch, Mutex};

pub type Reply = Result<Value, String>;
pub type Host = Arc<
    dyn Fn(String, u64, String, Value, Progress) -> Pin<Box<dyn Future<Output = Reply> + Send>>
        + Send
        + Sync,
>;

/// Adapters have synchronous entry points too. Child readers must make
/// progress even when a calling thread is waiting on the reply.
fn io() -> &'static tokio::runtime::Runtime {
    static IO: LazyLock<tokio::runtime::Runtime> = LazyLock::new(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("plugin-io")
            .build()
            .expect("plugin I/O runtime")
    });
    &IO
}

struct Connection {
    pipe: Arc<Pipe>,
    initialized: Value,
    activation: Option<watch::Receiver<Option<Result<(), String>>>>,
}
pub struct Registration {
    pub manifest: Value,
    pub dir: PathBuf,
    pub generation: u64,
    pub config: Value,
    config_path: PathBuf,
    desktop: bool,
    host: Host,
    revoked: watch::Sender<bool>,
    published: AtomicBool,
    pipe: Mutex<Option<Connection>>,
}

impl Registration {
    pub fn id(&self) -> &str {
        self.manifest["id"].as_str().unwrap_or_default()
    }
    pub fn current(&self) -> bool {
        !*self.revoked.borrow()
    }
    pub fn on_revoke(&self) -> watch::Receiver<bool> {
        self.revoked.subscribe()
    }
    pub fn revoke(&self) {
        self.revoked.send_replace(true);
    }
    pub fn provides(&self, kind: &str, key: &str) -> bool {
        self.manifest["backend"][kind]
            .as_array()
            .is_some_and(|list| list.iter().any(|s| s == key))
    }
    pub fn new(
        item: &Installed,
        root: &std::path::Path,
        config: Value,
        config_path: PathBuf,
        desktop: bool,
        host: Host,
    ) -> Result<Self, String> {
        let mut manifest = item.manifest()?;
        for key in ["files", "assets", "code"] {
            manifest.as_object_mut().unwrap().remove(key);
        }
        Ok(Self {
            manifest,
            dir: item.dir(root),
            generation: item.installed_at_ms,
            config,
            config_path,
            desktop,
            host,
            revoked: watch::channel(false).0,
            pipe: Mutex::new(None),
            published: AtomicBool::new(false),
        })
    }
    fn initial(&self) -> Value {
        json!({"id":self.id(),"version":self.manifest["version"],"directory":self.dir,
            "configPath":self.config_path,"desktop":self.desktop,
            "settings":self.config,"config":self.config})
    }
    pub async fn start(&self) -> Reply {
        if !self.manifest["backend"].is_object() {
            return Ok(Value::Null);
        }
        if self.manifest["backend"]["transport"] == "oneshot" {
            // Explicitly handshake-less programs cannot confirm readiness; never
            // substitute a real user operation as a probe.
            if self.manifest["backend"]["initialize"] == false {
                return Ok(Value::Null);
            }
            return self.call("initialize", self.initial()).await;
        }
        let mut revoked = self.revoked.subscribe();
        tokio::select! {
            biased;
            _=revoked.wait_for(|v|*v)=>Err(self.stale()),
            result=self.connect()=>result.map(|(_,v)|v),
        }
    }
    async fn connect(&self) -> Result<(Arc<Pipe>, Value), String> {
        let mut lock = self.pipe.lock().await;
        if !lock.as_ref().is_some_and(|c| c.pipe.alive()) {
            let pipe = {
                let _runtime = io().enter();
                Pipe::open(self, self.host.clone())?
            };
            let initialized = if self.manifest["backend"]["initialize"] != false {
                pipe.request("initialize", self.initial(), |_| {}).await?
            } else {
                Value::Null
            };
            *lock = Some(Connection {
                pipe,
                initialized,
                activation: None,
            });
        }
        let c = lock.as_mut().unwrap();
        let result = (c.pipe.clone(), c.initialized.clone());
        if self.published.load(Ordering::Acquire) && self.manifest["backend"]["activate"] == true {
            let mut ready = c
                .activation
                .get_or_insert_with(|| {
                    let (done, rx) = watch::channel(None);
                    let pipe = c.pipe.clone();
                    let initial = self.initial();
                    // Independent of any one public call; cancelling a caller cannot
                    // cause the recovery hook to execute twice on the same child.
                    io().spawn(async move {
                        done.send_replace(Some(
                            pipe.request("activate", initial, |_| {}).await.map(|_| ()),
                        ));
                    });
                    rx
                })
                .clone();
            drop(lock);
            let activated = ready
                .wait_for(Option::is_some)
                .await
                .map_err(|_| "插件激活任务已停止")?
                .as_ref()
                .unwrap()
                .clone();
            activated?;
        }
        Ok(result)
    }
    fn on_publish(self: &Arc<Self>) {
        self.published.store(true, Ordering::Release);
        if self.manifest["backend"]["activate"] == true {
            let this = self.clone();
            io().spawn(async move {
                if let Err(e) = this.start().await {
                    if this.current() {
                        eprintln!("插件 {} 启动失败: {e}", this.id());
                    }
                }
            });
        }
    }
    fn stale(&self) -> String {
        format!("插件 {} 已停用或更新，请重新获取工具", self.id())
    }
    pub async fn call(&self, method: &str, params: Value) -> Reply {
        self.stream(method, params, |_| {}).await
    }
    pub async fn stream(&self, method: &str, params: Value, progress: impl FnMut(Value)) -> Reply {
        let mut revoked = self.revoked.subscribe();
        let result = tokio::select! {
            biased;
            _=revoked.wait_for(|v|*v)=>Err(self.stale()),
            result=async{
                if self.manifest["backend"]["transport"]=="oneshot" {
                    return process::oneshot(self,method,params).await;
                }
                let (pipe,_)=self.connect().await?;
                pipe.request(method,params,progress).await
            }=>result
        };
        if self.current() {
            result
        } else {
            Err(self.stale())
        }
    }
    pub fn call_sync(self: &Arc<Self>, method: &str, params: Value) -> Reply {
        let this = self.clone();
        let method = method.to_owned();
        let (tx, rx) = std::sync::mpsc::channel();
        io().spawn(async move {
            let _ = tx.send(this.call(&method, params).await);
        });
        let wait = move || rx.recv().unwrap_or_else(|_| Err("插件执行已取消".into()));
        if matches!(
            tokio::runtime::Handle::try_current().map(|h| h.runtime_flavor()),
            Ok(tokio::runtime::RuntimeFlavor::MultiThread)
        ) {
            tokio::task::block_in_place(wait)
        } else {
            wait()
        }
    }
    pub fn notify(&self, method: &str, params: Value) {
        if !self.current() {
            return;
        }
        if let Ok(guard) = self.pipe.try_lock() {
            if let Some(c) = guard.as_ref().filter(|c| {
                c.pipe.alive()
                    && (self.manifest["backend"]["activate"] != true
                        || c.activation
                            .as_ref()
                            .is_some_and(|rx| matches!(rx.borrow().as_ref(), Some(Ok(())))))
            }) {
                c.pipe.notify(method, params);
            }
        }
    }
}
#[derive(Default)]
struct Entries {
    installed_backends: BTreeSet<String>,
    transitions: BTreeMap<String, std::sync::Weak<Mutex<()>>>,
    live: BTreeMap<String, Arc<Registration>>,
    // During initialize a child may call the host, but it does not yet offer public services.
    starting: BTreeMap<String, Vec<Arc<Registration>>>,
}
#[derive(Default)]
pub struct Registry(RwLock<Entries>);

struct Starting<'a> {
    registry: &'a Registry,
    item: Arc<Registration>,
}
impl Drop for Starting<'_> {
    fn drop(&mut self) {
        let mut entries = self.registry.0.write().unwrap();
        if let Some(list) = entries.starting.get_mut(self.item.id()) {
            list.retain(|r| !Arc::ptr_eq(r, &self.item));
            if list.is_empty() {
                entries.starting.remove(self.item.id());
            }
        }
        if !entries
            .live
            .get(self.item.id())
            .is_some_and(|r| Arc::ptr_eq(r, &self.item))
        {
            self.item.revoke();
        }
    }
}
impl Entries {
    fn publish(&mut self, id: &str, next: Option<Arc<Registration>>) {
        if let Some(list) = self.starting.remove(id) {
            for r in list {
                if !next.as_ref().is_some_and(|new| Arc::ptr_eq(new, &r)) {
                    r.revoke();
                }
            }
        }
        if let Some(old) = self.live.remove(id) {
            old.revoke();
        }
        if let Some(new) = next {
            new.on_publish();
            self.live.insert(id.to_owned(), new);
        }
    }
}
impl Registry {
    async fn transition(&self, id: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let gate = {
            let mut entries = self.0.write().unwrap();
            entries
                .transitions
                .retain(|_, lock| lock.strong_count() > 0);
            if let Some(lock) = entries.transitions.get(id).and_then(|w| w.upgrade()) {
                lock
            } else {
                let gate = Arc::new(Mutex::new(()));
                entries
                    .transitions
                    .insert(id.to_owned(), Arc::downgrade(&gate));
                gate
            }
        };
        gate.lock_owned().await
    }
    pub fn backend_installed(&self, id: &str) -> bool {
        self.0.read().unwrap().installed_backends.contains(id)
    }
    pub fn get(&self, id: &str) -> Option<Arc<Registration>> {
        self.0.read().unwrap().live.get(id).cloned()
    }
    pub fn all(&self) -> Vec<Arc<Registration>> {
        self.0.read().unwrap().live.values().cloned().collect()
    }
    pub fn service(&self, key: &str) -> Option<Arc<Registration>> {
        self.all().into_iter().find(|r| r.provides("services", key))
    }
    pub fn at(&self, id: &str, generation: u64) -> Result<Arc<Registration>, String> {
        self.get(id)
            .filter(|r| r.generation == generation)
            .ok_or_else(|| format!("插件 {id} 已停用或更新"))
    }
    /// Allow a child's declared host callbacks before publication. Not for service/tool lookup.
    pub fn callback_at(&self, id: &str, generation: u64) -> Result<Arc<Registration>, String> {
        let entries = self.0.read().unwrap();
        entries
            .live
            .get(id)
            .into_iter()
            .chain(entries.starting.get(id).into_iter().flatten())
            .find(|r| r.generation == generation && r.current())
            .cloned()
            .ok_or_else(|| format!("插件 {id} 已停用或更新"))
    }
    fn starting(&self, r: Registration) -> Result<Starting<'_>, String> {
        let r = Arc::new(r);
        let mut entries = self.0.write().unwrap();
        let list = entries.starting.entry(r.id().to_owned()).or_default();
        if list.iter().any(|p| p.generation == r.generation) {
            return Err(format!("插件 {} 正在启动", r.id()));
        }
        list.push(r.clone());
        Ok(Starting {
            registry: self,
            item: r,
        })
    }
    fn replace(
        &self,
        registrations: Vec<Registration>,
        installed_backends: BTreeSet<String>,
    ) -> Vec<Arc<Registration>> {
        let mut entries = self.0.write().unwrap();
        entries.installed_backends = installed_backends;
        let previous = &mut entries.live;
        let mut next = BTreeMap::new();
        let mut added = vec![];
        for r in registrations {
            let id = r.id().to_owned();
            if previous.get(&id).is_some_and(|p| {
                p.generation == r.generation
                    && p.dir == r.dir
                    && p.config == r.config
                    && p.config_path == r.config_path
                    && p.desktop == r.desktop
                    && p.current()
            }) {
                next.insert(id.clone(), previous.remove(&id).unwrap());
            } else {
                let r = Arc::new(r);
                added.push(r.clone());
                next.insert(id, r);
            }
        }
        let retired: Vec<_> = previous.keys().cloned().collect();
        for reg in previous.values() {
            reg.revoke();
        }
        *previous = next;
        // A refresh can observe a backend replaced/removed by another process or
        // a settings change. An in-flight local upgrade still has the old inputs.
        for id in retired {
            if let Some(candidates) = entries.starting.remove(&id) {
                for candidate in candidates {
                    candidate.revoke();
                }
            }
        }
        for r in &added {
            r.on_publish();
        }
        added
    }
    pub fn tools(&self) -> Vec<Tool> {
        self.all()
            .into_iter()
            .flat_map(|r| {
                r.manifest["tools"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|def| Tool {
                        owner: r.clone(),
                        definition: def.clone(),
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }
    pub fn tool(&self, name: &str) -> Option<Tool> {
        self.tools().into_iter().find(|tool| tool.name() == name)
    }
}

#[derive(Clone)]
pub struct Tool {
    pub owner: Arc<Registration>,
    pub definition: Value,
}
impl Tool {
    pub fn name(&self) -> &str {
        self.definition["name"].as_str().unwrap_or_default()
    }
    pub fn schema(&self, native: bool) -> Value {
        let d = &self.definition;
        let input = if native {
            d.get("nativeSchema").unwrap_or(&d["inputSchema"])
        } else {
            &d["inputSchema"]
        };
        json!({"name":self.name(),"description":d["description"],"inputSchema":input})
    }
    pub fn read_only(&self, args: &Value) -> bool {
        self.definition["readOnly"] == true
            || self.definition["readOnlyWhen"]
                .as_object()
                .is_some_and(|values| {
                    !values.is_empty() && values.iter().all(|(key, v)| args.get(key) == Some(v))
                })
    }
    pub fn requires_confirmation(&self, args: &Value) -> bool {
        !self.read_only(args) && self.definition["confirmation"] != false
    }
    pub async fn invoke(&self, args: Value, context: Value) -> Reply {
        self.owner
            .call(
                "tool",
                json!({"name":self.name(),"arguments":args,"context":context}),
            )
            .await
    }
}
