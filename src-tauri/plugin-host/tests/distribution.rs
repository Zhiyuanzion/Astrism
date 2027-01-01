use astrism_plugin_host::{platform, validate};
use serde_json::Value;
use sha2::{Digest, Sha256};

// Exercise the actual generated catalog with the same validator that installs
// packages. A syntactically built bundle need not be installable.
#[test]
fn distributed_packages_are_installable_manifests() {
    let Some(dist) = std::env::var_os("ASTRISM_TEST_PLUGIN_DIST") else {
        return;
    };
    let dist = std::path::PathBuf::from(dist);
    let catalog: Value =
        serde_json::from_slice(&std::fs::read(dist.join("plugins/catalog.json")).unwrap()).unwrap();
    let entries = catalog["packages"].as_array().unwrap();
    assert!(!entries.is_empty());
    for item in entries {
        let local = item["packageUrl"]
            .as_str()
            .unwrap()
            .strip_prefix("astrism-dist:")
            .unwrap();
        let source = std::fs::read_to_string(dist.join(local)).unwrap();
        let manifest = validate(&source).unwrap_or_else(|err| panic!("{}: {err}", item["id"]));
        assert_eq!(manifest["id"], item["id"]);
        let artifact = &manifest["backend"]["artifacts"][platform()];
        if let Some(url) = artifact["url"].as_str() {
            let local = url.strip_prefix("astrism-dist:").unwrap();
            let bytes = std::fs::read(dist.join(local)).unwrap();
            let hash = Sha256::digest(bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>();
            assert_eq!(artifact["sha256"], hash);
        }
    }
}
