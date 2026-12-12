//! G-ORBITAL-CORE-206: a direct `serde_json::from_str/from_slice/from_value` compiles its type for another deserializer and
//! skips the kernel's depth bound, so kernel, lolo, compiler, cli and canvas sources read JSON through `json_value::from_json_*`.
//! The sites that remain are listed per file in `serde_json_direct_reads.allowlist`; a new one, or a listed one that went away, fails here.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const ROOTS: [&str; 5] = ["orbital-core", "orbital-lolo", "orbital-compiler", "orbital-cli", "orbital-canvas"];
const CALLS: [&str; 3] = ["serde_json::from_str", "serde_json::from_slice", "serde_json::from_value"];

fn crates_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("the crate sits under crates/").to_path_buf()
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("source dir reads").flatten() {
        let path = entry.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        if path.is_dir() {
            if name != "target" && name != "node_modules" {
                rust_files(&path, out);
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

fn in_scope(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    (rel.contains("/src/") || name == "build.rs")
        && !rel.contains("/tests/")
        && !rel.contains("/benches/")
        && name != "tests.rs"
        && !name.ends_with("_tests.rs")
        && !rel.ends_with("program/json_value.rs")
}

fn is_call(line: &str) -> bool {
    CALLS.iter().any(|call| {
        line.match_indices(call).any(|(at, _)| !line[at + call.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_'))
    })
}

fn direct_reads(source: &str) -> usize {
    let lines: Vec<&str> = source.lines().collect();
    let mut count = 0;
    for (n, line) in lines.iter().enumerate() {
        let next = lines.get(n + 1).map(|l| l.trim_start()).unwrap_or_default();
        let opens_test_module = line.trim() == "#[cfg(test)]" && (next.starts_with("mod ") || next.starts_with("pub mod ") || next.starts_with("pub(crate) mod ")) && next.ends_with('{');
        if opens_test_module {
            break;
        }
        if !line.trim_start().starts_with("//") && is_call(line) {
            count += 1;
        }
    }
    count
}

fn allowlist() -> BTreeMap<String, usize> {
    include_str!("serde_json_direct_reads.allowlist")
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let (path, count) = line.rsplit_once(' ').expect("`<path> <count>` per allowlist line");
            (path.to_string(), count.parse().expect("a site count"))
        })
        .collect()
}

#[test]
fn no_source_reads_json_with_serde_json_directly_beyond_the_allowlist() {
    let crates = crates_dir();
    let mut files = Vec::new();
    for root in ROOTS {
        rust_files(&crates.join(root), &mut files);
    }
    let mut found = BTreeMap::new();
    for file in files {
        let rel = file.strip_prefix(&crates).expect("under crates/").to_string_lossy().replace('\\', "/");
        if !in_scope(&rel) {
            continue;
        }
        let count = direct_reads(&fs::read_to_string(&file).expect("source reads"));
        if count > 0 {
            found.insert(rel, count);
        }
    }
    let allowed = allowlist();
    let mut problems = Vec::new();
    for (path, count) in &found {
        match allowed.get(path) {
            None => problems.push(format!("{path}: {count} direct serde_json read(s); use json_value::from_json_str/from_json_slice/from_json_value")),
            Some(limit) if count > limit => problems.push(format!("{path}: {count} direct reads, the allowlist holds {limit}")),
            Some(limit) if count < limit => problems.push(format!("{path}: {count} direct reads, the allowlist still lists {limit}; lower it")),
            Some(_) => {}
        }
    }
    for path in allowed.keys().filter(|path| !found.contains_key(*path)) {
        problems.push(format!("{path}: no direct reads left; remove it from serde_json_direct_reads.allowlist"));
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn control_the_scan_flags_a_direct_read_and_skips_comments_and_test_modules() {
    assert_eq!(direct_reads("fn f() { let _ = serde_json::from_str::<u8>(\"1\"); }"), 1);
    assert_eq!(direct_reads("// serde_json::from_value(x)\nfn f() {}"), 0);
    assert_eq!(direct_reads("fn f() {}\n#[cfg(test)]\nmod t {\n fn g() { serde_json::from_slice(b\"1\"); }\n}"), 0);
    assert_eq!(direct_reads("#[cfg(test)]\nfn g() {}\nfn f() { serde_json::from_value(v); }"), 1);
    assert_eq!(direct_reads("fn f() { serde_json::from_str_lossy(x); }"), 0);
}
