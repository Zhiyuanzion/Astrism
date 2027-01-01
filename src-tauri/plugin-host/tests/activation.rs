//! Real plugin processes; no provider, network service or installed desktop required.
use astrism_plugin_host::{Host, Installed, Registration, Registry, Store};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::sync::mpsc;

const ID: &str = "probe-activation";
const GOOD: &str = r#"
const readline=require("node:readline"); let init, version;
const send = x => process.stdout.write(JSON.stringify(x)+"\n");
readline.createInterface({input:process.stdin}).on("line", line => {
 const m=JSON.parse(line);
 if(m.method==="initialize"){
   init=m.id;version=m.params.version;
   if(version==="2.0.0")send({id:500,method:"on_start",params:{}});
   else send({id:init,result:true});
 } else if(m.id===500) send({id:init,result:true});
 else if(m.method==="version")send({id:m.id,result:version});
});
"#;
fn source(version: &str, code: &str) -> String {
    json!({"apiVersion":2,"id":ID,"version":version,"name":"Fixture","description":"fixture",
        "files":{"impl.cjs":code},"backend":{"runtime":"node","program":"impl.cjs","host":["on_start"],"services":["test"]}}).to_string()
}
struct Fixture {
    _dir: tempfile::TempDir,
    store: Store,
    registry: Arc<Registry>,
    http: reqwest::Client,
    host: Host,
}
impl Fixture {
    fn new() -> (
        Arc<Self>,
        mpsc::UnboundedReceiver<(u64, tokio::sync::oneshot::Sender<()>)>,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store {
            root: dir.path().join("store"),
            dist: dir.path().to_owned(),
        };
        let registry = Arc::new(Registry::default());
        let weak = Arc::downgrade(&registry);
        let (tx, rx) = mpsc::unbounded_channel();
        let host: Host = Arc::new(move |id, generation, method, _, _| {
            let registry = weak.upgrade().unwrap();
            let tx = tx.clone();
            Box::pin(async move {
                assert_eq!(method, "on_start");
                assert!(registry
                    .callback_at(&id, generation)?
                    .provides("host", "on_start"));
                assert!(registry.at(&id, generation).is_err());
                let (finish, wait) = tokio::sync::oneshot::channel();
                tx.send((generation, finish)).unwrap();
                wait.await.map_err(|e| e.to_string())?;
                Ok(Value::Null)
            })
        });
        (
            Arc::new(Self {
                store,
                registry,
                http: reqwest::Client::new(),
                host,
                _dir: dir,
            }),
            rx,
        )
    }
    fn registration(&self, i: &Installed) -> Result<Registration, String> {
        Registration::new(
            i,
            &self.store.root,
            json!({}),
            self.store.root.join("config"),
            false,
            self.host.clone(),
        )
    }
    async fn install(&self, version: &str, code: &str) -> Result<Installed, String> {
        self.store
            .install_checked(
                &self.http,
                &source(version, code),
                None,
                &self.registry,
                |i| self.registration(i),
            )
            .await
    }
    async fn enable(&self, enabled: bool) -> Result<(), String> {
        self.store
            .enable_checked(ID, enabled, &self.registry, |i| self.registration(i))
            .await
    }
    async fn remove(&self) -> Result<(), String> {
        self.store.remove_checked(ID, &self.registry).await
    }
    async fn pending(self: &Arc<Self>) -> tokio::task::JoinHandle<Result<Installed, String>> {
        let f = self.clone();
        tokio::spawn(async move { f.install("2.0.0", GOOD).await })
    }
}
#[tokio::test]
async fn failed_upgrade_preserves_live_process_and_persisted_generation() {
    let (f, mut ready) = Fixture::new();
    let original = f.install("1.0.0", GOOD).await.unwrap();
    let old = f.registry.get(ID).unwrap();
    assert!(f
        .install("1.1.0", "this is invalid javascript !!")
        .await
        .is_err());
    assert_eq!(f.store.list().unwrap(), vec![original.clone()]);
    assert!(Arc::ptr_eq(&old, &f.registry.service("test").unwrap()));
    assert_eq!(old.call("version", Value::Null).await.unwrap(), "1.0.0");
    // A fresh launcher reconstructs the predecessor from the durable pointer,
    // not the archive whose initialize just failed.
    let rebooted = Registry::default();
    f.store
        .refresh_registry(&rebooted, |i| f.registration(i))
        .unwrap();
    assert_eq!(
        rebooted
            .get(ID)
            .unwrap()
            .call("version", Value::Null)
            .await
            .unwrap(),
        "1.0.0"
    );
    let upgrade = f.pending().await;
    let (gen, finish) = ready.recv().await.unwrap();
    f.store.clean(ID).unwrap();
    assert!(f
        .registry
        .callback_at(ID, gen)
        .unwrap()
        .dir
        .join("impl.cjs")
        .is_file());
    assert_eq!(f.store.list().unwrap(), vec![original]);
    assert!(Arc::ptr_eq(&old, &f.registry.get(ID).unwrap()));
    finish.send(()).unwrap();
    let new = upgrade.await.unwrap().unwrap();
    assert_eq!(gen, new.installed_at_ms);
    assert!(!old.current());
    assert_eq!(
        f.registry
            .get(ID)
            .unwrap()
            .call("version", Value::Null)
            .await
            .unwrap(),
        "2.0.0"
    );
}
#[tokio::test]
async fn later_actions_retire_initializing_upgrades_without_resurrecting_them() {
    let (f, mut ready) = Fixture::new();
    f.install("1.0.0", GOOD).await.unwrap();
    let p = f.pending().await;
    let (gen, _wait) = ready.recv().await.unwrap();
    f.enable(false).await.unwrap();
    assert!(p.await.unwrap().is_err());
    assert!(f.registry.callback_at(ID, gen).is_err());
    assert!(!f.store.list().unwrap()[0].enabled);
    f.enable(true).await.unwrap();
    let p = f.pending().await;
    let (_, wait) = ready.recv().await.unwrap();
    let newer = f.install("3.0.0", GOOD).await.unwrap();
    drop(wait);
    assert!(p.await.unwrap().is_err());
    assert_eq!(f.store.list().unwrap(), vec![newer]);
    let p = f.pending().await;
    let (_, wait) = ready.recv().await.unwrap();
    f.remove().await.unwrap();
    drop(wait);
    assert!(p.await.unwrap().is_err());
    assert!(f.registry.get(ID).is_none() && f.store.list().unwrap().is_empty());
}

#[tokio::test]
async fn enabling_a_broken_disabled_backend_does_not_flip_the_switch() {
    let (f, _) = Fixture::new();
    let mut package: Value = serde_json::from_str(&source("1.0.0", "process.exit(1)")).unwrap();
    package["backend"]["transport"] = json!("oneshot");
    let installed = f
        .store
        .install_checked(
            &f.http,
            &package.to_string(),
            Some(false),
            &f.registry,
            |i| f.registration(i),
        )
        .await
        .unwrap();
    assert!(f.registry.backend_installed(ID));
    assert!(f.registry.get(ID).is_none());
    assert!(f.enable(true).await.is_err());
    assert_eq!(f.store.list().unwrap(), vec![installed]);
    assert!(f.registry.get(ID).is_none());
    // A one-shot that answers initialize really can replace the disabled package.
    package["files"]["impl.cjs"] = json!(
        r#"process.stdin.once("data", d => { const req=JSON.parse(d); console.log(JSON.stringify({id:req.id,result:req.method})); });"#
    );
    f.store
        .install_checked(
            &f.http,
            &package.to_string(),
            Some(true),
            &f.registry,
            |i| f.registration(i),
        )
        .await
        .unwrap();
    assert_eq!(
        f.registry
            .get(ID)
            .unwrap()
            .call("version", Value::Null)
            .await
            .unwrap(),
        "version"
    );
    f.remove().await.unwrap();
    assert!(!f.registry.backend_installed(ID));
}

#[tokio::test]
async fn background_hook_runs_once_only_after_publication() {
    let (f, mut ready) = Fixture::new();
    f.install("1.0.0", GOOD).await.unwrap();
    // Persist a marker only from the post-promotion hook, not from initialize.
    let code=GOOD.replace("else if(m.method===\"version\")",r#"else if(m.method==="activate"){
        require("node:fs").appendFileSync("activation-marker","A");send({id:m.id,result:true});
    } else if(m.method==="check")send({id:m.id,result:require("node:fs").readFileSync("activation-marker","utf8")});
    else if(m.method==="version")"#);
    let mut package: Value = serde_json::from_str(&source("2.0.0", &code)).unwrap();
    package["backend"]["activate"] = json!(true);
    let clone = f.clone();
    let install = tokio::spawn(async move {
        clone
            .store
            .install_checked(
                &clone.http,
                &package.to_string(),
                None,
                &clone.registry,
                |i| clone.registration(i),
            )
            .await
    });
    let (gen, go) = ready.recv().await.unwrap();
    let owner = f.registry.callback_at(ID, gen).unwrap();
    assert!(!owner.dir.join("activation-marker").exists());
    go.send(()).unwrap();
    install.await.unwrap().unwrap();
    let owner = f.registry.get(ID).unwrap();
    let (a, b) = tokio::join!(
        owner.call("check", Value::Null),
        owner.call("check", Value::Null)
    );
    assert_eq!(a.unwrap(), "A");
    assert_eq!(b.unwrap(), "A");
}

#[tokio::test]
async fn explicit_disable_or_remove_waits_for_cleanup_but_an_upgrade_does_not_run_it() {
    let (f, _) = Fixture::new();
    let code=GOOD.replace("else if(m.method===\"version\")",r#"else if(m.method==="deactivate"){
        const fs=require("node:fs");if(fs.existsSync("reject"))return send({id:m.id,error:"restore failed"});
        fs.appendFileSync("restored",m.params.reason+"\n");send({id:m.id,result:true});
    } else if(m.method==="version")"#);
    let mut package: Value = serde_json::from_str(&source("1.0.0", &code)).unwrap();
    package["backend"]["deactivate"] = json!(true);
    let old = f
        .store
        .install_checked(&f.http, &package.to_string(), None, &f.registry, |i| {
            f.registration(i)
        })
        .await
        .unwrap();
    package["version"] = json!("3.0.0");
    let new = f
        .store
        .install_checked(&f.http, &package.to_string(), None, &f.registry, |i| {
            f.registration(i)
        })
        .await
        .unwrap();
    assert!(!old.dir(&f.store.root).join("restored").exists());
    let dir = new.dir(&f.store.root);
    std::fs::write(dir.join("reject"), b"no").unwrap();
    assert!(f.remove().await.unwrap_err().contains("restore failed"));
    assert!(f.store.list().unwrap()[0].enabled && f.registry.get(ID).unwrap().current());
    std::fs::remove_file(dir.join("reject")).unwrap();
    f.enable(false).await.unwrap();
    f.enable(true).await.unwrap();
    f.remove().await.unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join("restored")).unwrap(),
        "disable\nremove\n"
    );
}
