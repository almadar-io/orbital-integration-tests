// G-CROSS-1061: each renderer's pattern table lists every installed pattern, one row each, under its own host; the
// canvas hosts (desktop and the phones share the Dioxus canvas wrapper) paint exactly what orbital-canvas draws as a scene.
use orbital_core::client_hosts::{installed_patterns, ClientHost, PatternTable};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn crates() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("the crates folder").to_path_buf()
}

fn tables() -> Vec<(PathBuf, ClientHost)> {
    let root = crates();
    vec![
        (root.join("orbital-shell-typescript/renderers/web/patterns.json"), ClientHost::Web),
        (root.join("orbital-shell-typescript/hosts/chrome/patterns.json"), ClientHost::Chrome),
        (root.join("orbital-shell-rust/renderers/dioxus/patterns.json"), ClientHost::Desktop),
        (root.join("orbital-shell-android/renderers/native/patterns.json"), ClientHost::Android),
        (root.join("orbital-shell-ios/renderers/native/patterns.json"), ClientHost::Ios),
        (root.join("orbital-shell-rust/renderers/tui/patterns.json"), ClientHost::Terminal),
    ]
}

fn read(path: &Path) -> PatternTable {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn every_renderers_pattern_table_lists_every_installed_pattern_once_under_its_own_host() {
    let patterns = installed_patterns();
    assert!(!patterns.is_empty());
    let mut hosts = Vec::new();
    for (path, host) in tables() {
        let table = read(&path);
        assert_eq!(table.host, host, "{}", path.display());
        assert!(
            table.is_current(&patterns),
            "{} is not the table core generates for the installed patterns; write this:\n{}",
            path.display(),
            serde_json::to_string_pretty(&table.regenerated(&patterns)).unwrap()
        );
        hosts.push(host);
    }
    assert_eq!(hosts, ClientHost::ALL.to_vec(), "one table per client host");
}

#[test]
fn the_canvas_hosts_paint_exactly_the_scene_patterns_and_the_game_hud() {
    let patterns = installed_patterns();
    let drawn: BTreeSet<String> = orbital_canvas::mappers::scene::scene_patterns()
        .chain(["game-hud"])
        .map(str::to_string)
        .filter(|name| patterns.contains(name))
        .collect();
    for (path, host) in tables().into_iter().filter(|(_, host)| matches!(host, ClientHost::Desktop | ClientHost::Android | ClientHost::Ios)) {
        let painted: BTreeSet<String> = read(&path).paints.into_iter().filter(|(_, paints)| *paints).map(|(name, _)| name).collect();
        assert_eq!(painted, drawn, "{host:?}: {}", path.display());
    }
}

#[test]
fn control_a_table_missing_a_pattern_is_not_current() {
    let patterns = installed_patterns();
    let (path, _) = &tables()[0];
    let mut table = read(path);
    table.paints.remove(&patterns[0]);
    assert!(!table.is_current(&patterns));
}
