// G-CROSS-805: each shell's host-ask table lists every host ask of the operator table, one row each, under its own host.
use orbital_core::client_hosts::{client_host_asks, ClientHost, HostAskTable};
use std::path::{Path, PathBuf};

fn crates() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("the crates folder").to_path_buf()
}

fn tables() -> Vec<(PathBuf, ClientHost)> {
    let root = crates();
    vec![
        (root.join("orbital-shell-typescript/renderers/web/host-asks.json"), ClientHost::Web),
        (root.join("orbital-shell-typescript/hosts/chrome/host-asks.json"), ClientHost::Chrome),
        (root.join("orbital-shell-rust/renderers/dioxus/host-asks.json"), ClientHost::Desktop),
        (root.join("orbital-shell-android/renderers/native/host-asks.json"), ClientHost::Android),
        (root.join("orbital-shell-ios/renderers/native/host-asks.json"), ClientHost::Ios),
        (root.join("orbital-shell-rust/renderers/tui/host-asks.json"), ClientHost::Terminal),
    ]
}

#[test]
fn every_shells_host_ask_table_lists_every_host_ask_once_under_its_own_host() {
    let asks = client_host_asks().expect("the operator table is installed");
    assert!(!asks.is_empty());
    let mut hosts = Vec::new();
    for (path, host) in tables() {
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let table: HostAskTable = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(table.host, host, "{}", path.display());
        assert!(
            table.is_current(&asks),
            "{} is not the table core generates for the operator table; write this:\n{}",
            path.display(),
            serde_json::to_string_pretty(&table.regenerated(&asks)).unwrap()
        );
        hosts.push(host);
    }
    assert_eq!(hosts, ClientHost::ALL.to_vec(), "one table per client host");
}

fn declared_contracts() -> Vec<String> {
    let spec = crates().join("../../packages/almadar-std/behaviors/lolo/spec/host/contracts.lolo");
    let schema = orbital_lolo::lower_file(&spec, &Default::default()).unwrap_or_else(|e| panic!("{}: {e:?}", spec.display()));
    let expects: Vec<_> = schema.orbitals.iter().flat_map(|orbital| orbital.expects.iter().flatten().cloned()).collect();
    let contracts = orbital_core::runtime::host_contract::HostContracts::from_expects(&expects, Default::default()).expect("the std contracts declare both events");
    contracts.names().map(str::to_string).collect()
}

#[test]
fn every_shells_table_lists_every_std_host_contract_once() {
    let declared = declared_contracts();
    assert!(declared.contains(&"ClipboardWrite".to_string()));
    for (path, _) in tables() {
        let table: HostAskTable = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(
            table.is_current_contracts(&declared),
            "{} does not list the std host contracts; write this contracts block:\n{}",
            path.display(),
            serde_json::to_string_pretty(&table.regenerated_contracts(&declared).contracts).unwrap()
        );
    }
}

#[test]
fn control_a_table_missing_a_host_ask_is_not_current() {
    let asks = client_host_asks().expect("the operator table is installed");
    let (path, _) = &tables()[0];
    let mut table: HostAskTable = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    table.answers.remove(&asks[0]);
    assert!(!table.is_current(&asks));
}
