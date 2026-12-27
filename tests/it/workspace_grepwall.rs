//! Workspace-wide single-owner gates: a canonical helper or embedded registry
//! must have exactly one home across every crate, and no shell template may
//! use `unknown`/`any` as a type.

use std::fs;
use std::path::Path;

#[path = "../../../orbital-shell-typescript/tests/common/grep_helpers.rs"]
mod grep_helpers;
use grep_helpers::{count, strip_test_blocks, ts_escape_hatch_uses};

/// Walk every `crates/*/src/**.rs` in the WHOLE workspace (not just this crate),
/// so cross-crate single-embed invariants can be asserted.
/// Every `.rs` source of the workspace's crates, read once: installed packages and build output hold none of them.
fn all_workspace_src() -> &'static str {
    static SRC: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    fn walk(dir: &Path, out: &mut String) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                if !matches!(entry.file_name().to_str(), Some("node_modules" | "target" | "dist")) {
                    walk(&path, out);
                }
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs")
                && path.to_string_lossy().contains("/src/")
            {
                out.push_str(&fs::read_to_string(&path).unwrap_or_default());
            }
        }
    }
    SRC.get_or_init(|| {
        // CARGO_MANIFEST_DIR = <ws>/crates/orbital-integration-tests → parent = <ws>/crates
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("crates dir");
        let mut out = String::new();
        walk(crates, &mut out);
        out
    })
}

/// Pillar F1 — the pattern vocabulary is embedded NOWHERE. `component-mapping.json`,
/// `event-contracts.json`, `patterns-registry.json` and `services-registry.json` are
/// read at runtime from the installed `@almadar/core` (`orbital_core::language_data`),
/// so no crate may `include_str!`/`include_bytes!` them. This is the workspace-wide
/// successor to the per-shell triplication that let codegen and the validator drift.
#[test]
fn registry_json_embedded_once() {
    let src = all_workspace_src();
    for file in [
        "component-mapping.json",
        "event-contracts.json",
        "patterns-registry.json",
        "services-registry.json",
    ] {
        assert_eq!(
            count(&src, &format!("include_str!(\"baked/{file}\")")),
            0,
            "Pillar-F1 gate: {file} must not be include_str!'d — it is installed language data \
             (orbital_core::language_data)."
        );
        assert_eq!(
            count(&src, &format!("baked-gz/{file}.gz")),
            0,
            "Pillar-F1 gate: {file} must not be embedded gzipped — it is installed language data."
        );
    }
    // Every `registry.json")` occurrence must be the tail of `patterns-registry.json")` or
    // `services-registry.json")` — a DIFFERENT artifact from the pattern registry:
    // orbital-cli's runtime path-joins to the services registry, not a pattern-registry embed. A standalone
    // `registry.json` embed (the old per-shell copies) makes the counts diverge.
    assert_eq!(
        count(&src, "registry.json\")"),
        count(&src, "patterns-registry.json\")") + count(&src, "services-registry.json\")"),
        "Pillar-F1 gate: a standalone registry.json embed is back — the pattern registry \
         must read the single patterns-registry.json (shared with the validator's embedded view)."
    );
}

/// Pillar F3 — the effect operators are read from the operator table's `effect` category (no hand list);
/// `effect/utils` DERIVES the effect-position superset from it (`effect_operators()`). And the canonical case converters live
/// uniquely in `orbital_core::str_utils` — the per-crate copies were deleted or now
/// delegate to them (so a core effect / a casing rule can't drift between copies).
#[test]
fn effect_operators_and_casing_single_home() {
    let src = all_workspace_src();
    assert_eq!(
        count(&src, "pub const EFFECT_OPERATORS"),
        0,
        "Pillar-F3 gate: the effect operators are the table's `effect` category (sexpr::operators::effect_category_operators); \
         a hand-written EFFECT_OPERATORS list is back."
    );
    for canon in [
        "pub fn to_snake_case(",
        "pub fn to_kebab_case(",
        "pub fn to_kebab_case_simple(",
        "pub fn capitalize_first(",
        "pub fn to_pascal_case(",
        "pub fn to_title_case(",
        "pub fn escape_js_string(",
    ] {
        assert_eq!(
            count(&src, canon),
            1,
            "Pillar-F3 gate: `{canon}` must be defined exactly once (orbital_core::str_utils). \
             A duplicate canonical case converter is back."
        );
    }
}

/// Pillar F4 — the render-ui effect extractors live once in
/// `render_ui::item_actions`. The byte-identical re-spellings in `slot.rs` and
/// `trait_validator.rs` were deleted and now import the canonical helpers, so a
/// fix to "what is a render-ui effect / its slot" can't land in one rule and
/// miss its siblings.
#[test]
fn render_ui_extractors_single_home() {
    let src = all_workspace_src();
    assert_eq!(
        count(&src, "fn is_render_ui_effect("),
        1,
        "Pillar-F4 gate: is_render_ui_effect must be defined once (render_ui::item_actions)."
    );
    assert_eq!(
        count(&src, "fn extract_slot("),
        1,
        "Pillar-F4 gate: extract_slot must be defined once (render_ui::item_actions)."
    );
}

/// Build the source corpus used by the str_utils fork gate:
/// every `crates/*/src/**/*.rs` EXCLUDING `orbital-core/crates/base/src/str_utils.rs`
/// (the canonical owner) and any test files, with `#[cfg(test)]` blocks
/// stripped from the body of each included file.
/// The canonical string-helper owner, relative to the workspace's `crates/`.
const STR_UTILS_OWNER: &str = "orbital-core/crates/base/src/util/str_utils.rs";

fn workspace_src_no_str_utils_no_tests() -> String {
    fn walk(dir: &Path, out: &mut String) {
        let mut entries: Vec<_> = fs::read_dir(dir).into_iter().flatten().flatten().collect();
        entries.sort_by_key(|e| e.path());
        for entry in entries {
            let path = entry.path();
            if path.is_dir() {
                // Integration tests, installed packages and build output are not production source.
                if matches!(path.file_name().and_then(|n| n.to_str()), Some("tests" | "node_modules" | "target")) {
                    continue;
                }
                walk(&path, out);
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs")
                && path.to_string_lossy().contains("/src/")
            {
                let p = path.to_string_lossy();
                // Exclude the canonical owner — it is allowed to define these fns.
                if p.contains(STR_UTILS_OWNER) {
                    continue;
                }
                // Exclude files whose name ends with `_test.rs` or `_tests.rs`.
                if is_test_file(&p) || p.ends_with("_test.rs") {
                    continue;
                }
                let body = fs::read_to_string(&path).unwrap_or_default();
                out.push_str(&strip_test_blocks(&body));
            }
        }
    }
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates dir")
        .to_path_buf();
    let mut out = String::new();
    walk(&crates, &mut out);
    out
}

/// Pillar G — canonical string-helper fork gate.
///
/// The helpers in `orbital_core::str_utils` are the ONE source of truth for
/// case-conversion and string-escaping.  Private re-implementations are as
/// harmful as public ones: they silently diverge on edge cases and make
/// cross-cutting fixes (e.g. acronym handling) miss callers.
///
/// This test scans every production `.rs` file in the workspace (excluding
/// the canonical owner `STR_UTILS_OWNER` and any `#[cfg(test)]` / test-file code)
/// and asserts that ZERO `fn <helper>(` definitions exist outside the canonical
/// owner — regardless of whether they are `pub`, `pub(crate)`, or private.
#[test]
fn no_str_utils_helper_forks() {
    let owner = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join(STR_UTILS_OWNER);
    assert!(
        owner.is_file(),
        "the canonical owner moved: {} does not exist",
        owner.display()
    );
    let src = workspace_src_no_str_utils_no_tests();
    for banned in [
        "fn to_snake_case(",
        "fn to_kebab_case(",
        "fn to_camel_case(",
        "fn to_pascal_case(",
        "fn to_title_case(",
        "fn capitalize_first(",
        "fn kebab_to_pascal(",
        "fn split_to_pascal_case(",
        "fn split_to_camel_case(",
        "fn escape_js_string(",
        "fn escape_python_string(",
        "fn escape_double_quoted(",
        "fn sanitize_identifier(",
    ] {
        assert_eq!(
            count(&src, banned),
            0,
            "Pillar-G gate: `{banned}` is defined outside `orbital_core::str_utils` — \
             route to the canonical implementation there instead of adding a local copy \
             (even a private one that merely delegates). \
             Canonical owner: crates/orbital-core/crates/base/src/util/str_utils.rs."
        );
    }
}

/// Every `.ts`/`.tsx` under the workspace's static shell templates
/// (each shell crate's `template/` / `templates/`), which are copied verbatim into generated apps.
fn template_sources() -> Vec<(String, String)> {
    fn walk(dir: &Path, out: &mut Vec<(String, String)>) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                if path.file_name().and_then(|n| n.to_str()) != Some("node_modules") {
                    walk(&path, out);
                }
            } else if matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("ts" | "tsx")
            ) {
                out.push((
                    path.display().to_string(),
                    fs::read_to_string(&path).unwrap_or_default(),
                ));
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut out = Vec::new();
    for entry in fs::read_dir(root.join("crates"))
        .into_iter()
        .flatten()
        .flatten()
    {
        for dir in ["templates"] {
            let template = entry.path().join(dir);
            if template.is_dir() {
                walk(&template, &mut out);
            }
        }
    }
    out
}

/// The static shell templates are copied verbatim into generated apps, so they
/// carry the same no-`unknown`/`any` rule as the emitter (`gate_grepwall.rs`).
#[test]
fn shell_templates_have_no_unknown_or_any() {
    let templates = template_sources();
    assert!(!templates.is_empty(), "no shell templates found");
    let hits: Vec<String> = templates
        .iter()
        .flat_map(|(path, text)| {
            ts_escape_hatch_uses(text)
                .into_iter()
                .map(move |u| format!("{path}: {u}"))
        })
        .collect();
    assert!(
        hits.is_empty(),
        "shell templates use `unknown`/`any` as a type ({} hit(s)):\n{}",
        hits.len(),
        hits.join("\n")
    );
}

/// EXEC rules no unit test can assert: ownership and design rules, or ruled but not built.
const EXEC_DESIGN_RULES: &[(&str, &str)] = &[
    ("EXEC-BOUND-1", "ownership order is a design rule"),
    (
        "EXEC-BOUND-2",
        "a host deciding nothing is checked per mechanism, not by one test",
    ),
    ("EXEC-BOUND-3", "nothing implicit is a design rule"),
    (
        "EXEC-BOUND-4",
        "ownership of a new mechanism is a design rule",
    ),
    (
        "EXEC-BOUND-5",
        "one implementation is enforced by the single-owner gates above",
    ),
    ("EXEC-EVAL-3", "design rule"),
    ("EXEC-CONC-7", "the guest kernel part is ruled, not built"),
    ("EXEC-PERF-1", "ruled, not built (P-003)"),
    ("EXEC-PERF-2", "ruled, not built (P-003)"),
];

/// EXEC rules proven outside orbital-core: the test that proves each.
const EXEC_RULES_PROVEN_ELSEWHERE: &[(&str, &str)] = &[
    ("EXEC-RENDER-11", "orbital-canvas src/host/tests.rs (a_rendered_host_asks_for_one_more_tick and its neighbours)"),
    (
        "EXEC-FETCH-5",
        "std cli/atoms/std-orb-lint-entity-access.lolo (spec/cli/lint-entity-access.replay.goldens.json); the kernel reads no access waiver",
    ),
    (
        "EXEC-GPU-7",
        "orbital-canvas crates/render/src/gpu/tests.rs (a_live_buffer_resolves_for_drawing_and_control_released_or_on_another_device_it_does_not)",
    ),
    (
        "EXEC-ENDPOINT-2",
        "orbital-compiler phases/validation/ui/page.rs",
    ),
    (
        "EXEC-ENDPOINT-4",
        "orbital-compiler phases/validation/ui/page.rs",
    ),
    (
        "EXEC-LANG-4",
        "orbital-compiler tests/sibling_pull_cross_atom.rs",
    ),
    (
        "EXEC-STORE-1",
        "std spec/store/firestore-twin.replay.goldens.json",
    ),
    (
        "EXEC-STORE-2",
        "std spec/store/postgres-twin.replay.goldens.json",
    ),
    (
        "EXEC-STORE-3",
        "std spec/store/couchdb-twin.replay.goldens.json",
    ),
    (
        "EXEC-LANG-3",
        "retired 2026-10-31 (owner): @user is never null (EXEC-SEED-5)",
    ),
    (
        "EXEC-DIST-3",
        "retired 2026-12-08 (owner, P-071): no optimistic commit, so nothing rolls back",
    ),
    (
        "EXEC-SEED-5",
        "host twin: needs a host test outside orbital-core",
    ),
    (
        "EXEC-CONC-8",
        "host twin: pinned by the host twin suite (fixtures/host-twins, P-058 W19), not an orbital-core test",
    ),
    (
        "EXEC-QUEUE-4",
        "std spec/codec/semver-request-id.replay.goldens.json",
    ),
    (
        "EXEC-BOUND-10",
        "std spec/kernel/kernel-dispatch.replay.goldens.json parity-a-served-guest-compares-which-process-stepped-a-boot-trait-and-a-route-trait, run by orbital-cli kernel_parity_gate",
    ),
    (
        "EXEC-SEED-6",
        "orbital-shell-typescript hosts/node/test/runtime-parity/kernel-engine.test.ts",
    ),
    (
        "EXEC-BOUND-6",
        "a rule about how the spec is kept (the spec decides), pinned by every_pinned_by_in_the_spec_names_a_test_that_exists",
    ),
    (
        "EXEC-LOAD-1",
        "orbital-compiler phases/mod.rs resolving_stamps_the_program_and_a_resolved_program_is_returned_unchanged_without_inlining and a_program_resolved_under_another_type_contract_is_refused",
    ),
];

/// EXEC rules orbital-core does not cite yet (P-014 Phase 3). Shrinks only: citing one makes this gate
/// fail until its entry is deleted.
const EXEC_RULES_PENDING: &[&str] = &[
    // No test yet: no test asserts a failed hop's `handledBy` (present only when every failed result declares a route).
    "EXEC-TRACE-5",
    // No test yet: unproven that a hop carries no value, that an undeclared request string or malformed client
    // reference is not written, and that a process mark is a keyed hash.
    "EXEC-TRACE-8",
    // Not observable in the kernel; each needs a test where it lives.
    "EXEC-RENDER-5",   // toast slot UI: the web renderer
    "EXEC-LANG-1",     // brackets are data: the orbital-lolo parser
    "EXEC-HTTP-1",     // the http driver is archived; the std http atom's twin parity proves it
    "EXEC-HTTP-4",     // the redis driver is archived; the std redis atom's twin parity proves it
    "EXEC-HTTP-5",     // the postgres driver is archived; the std postgres atom's twin parity proves it
    "EXEC-METAL-2",    // P-021 on `metal`: each rule gains its kernel test as its family lands
    "EXEC-METAL-3",
    "EXEC-METAL-4",
    "EXEC-METAL-6",
];

/// Every `**EXEC-<FAMILY>-<N> - …**` rule heading in the execution-semantics spec.
fn exec_rule_ids() -> Vec<String> {
    let spec =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/Almadar_Execution_Semantics.md");
    let text = fs::read_to_string(&spec).unwrap_or_else(|e| panic!("read {}: {e}", spec.display()));
    text.lines()
        .filter_map(|line| line.strip_prefix("**EXEC-"))
        .filter(|rest| rest.contains(" - "))
        .map(|rest| format!("EXEC-{}", rest.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).next().unwrap_or_default()))
        .collect()
}

/// orbital-core's test code: files under `tests/`, [`is_test_file`] files, and what follows a file's first `#[cfg(test)]`.
fn core_test_code() -> String {
    fn walk(dir: &Path, crates: &Path, out: &mut String) {
        for path in fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
        {
            if path.is_dir() {
                if !matches!(path.file_name().and_then(|n| n.to_str()), Some("node_modules" | "target")) {
                    walk(&path, crates, out);
                }
                continue;
            }
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            if !name.ends_with(".rs") {
                continue;
            }
            let text = fs::read_to_string(&path).unwrap_or_default();
            let rel = path.strip_prefix(crates).unwrap().to_string_lossy().replace('\\', "/");
            let in_tests = path.components().any(|c| c.as_os_str() == "tests") || is_test_file(&rel);
            out.push_str(if in_tests {
                &text[..]
            } else {
                // A test module is gated by `test` alone or by `test` with a target.
                [text.find("#[cfg(test)]"), text.find("#[cfg(all(test")].into_iter().flatten().min().map_or("", |i| &text[i..])
            });
            out.push('\n');
        }
    }
    let mut out = String::new();
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    walk(&crates.join("orbital-core/crates"), &crates, &mut out);
    out
}

/// A rule is cited by its id (not followed by a letter or digit, so `EXEC-ENDPOINT-3` is not `EXEC-ENDPOINT-3a`)
/// or by a test named after it (`fn exec_endpoint_3a_…`).
fn cites(test_code: &str, id: &str) -> bool {
    let by_id = test_code
        .match_indices(id)
        .any(|(i, _)| !test_code[i + id.len()..].starts_with(|c: char| c.is_ascii_alphanumeric()));
    let fn_prefix = format!("fn {}_", id.to_ascii_lowercase().replace('-', "_"));
    by_id || test_code.contains(&fn_prefix)
}

#[test]
fn every_exec_rule_is_cited_by_a_core_test_or_listed_with_its_reason() {
    let rules = exec_rule_ids();
    assert!(
        rules.len() >= 100,
        "the spec's rule headings were not found ({} read)",
        rules.len()
    );
    let test_code = core_test_code();
    let cited: std::collections::BTreeSet<&str> = rules
        .iter()
        .map(String::as_str)
        .filter(|id| cites(&test_code, id))
        .collect();
    let listed = |id: &str| {
        EXEC_DESIGN_RULES
            .iter()
            .chain(EXEC_RULES_PROVEN_ELSEWHERE)
            .any(|(r, _)| *r == id)
            || EXEC_RULES_PENDING.contains(&id)
    };
    let uncovered: Vec<&String> = rules
        .iter()
        .filter(|r| !cited.contains(r.as_str()) && !listed(r))
        .collect();
    assert!(
        uncovered.is_empty(),
        "EXEC rules with no citing orbital-core test and no listed reason: {uncovered:?}"
    );
    let stale: Vec<&&str> = EXEC_RULES_PENDING
        .iter()
        .filter(|r| cited.contains(**r))
        .collect();
    assert!(
        stale.is_empty(),
        "now cited, delete from EXEC_RULES_PENDING: {stale:?}"
    );
    let unknown: Vec<&str> = EXEC_DESIGN_RULES
        .iter()
        .chain(EXEC_RULES_PROVEN_ELSEWHERE)
        .map(|(r, _)| *r)
        .chain(EXEC_RULES_PENDING.iter().copied())
        .filter(|r| !rules.iter().any(|x| x == r))
        .collect();
    assert!(
        unknown.is_empty(),
        "listed rules the spec no longer has: {unknown:?}"
    );
    let mut seen = std::collections::BTreeSet::new();
    let twice: Vec<&str> = EXEC_DESIGN_RULES
        .iter()
        .chain(EXEC_RULES_PROVEN_ELSEWHERE)
        .map(|(r, _)| *r)
        .chain(EXEC_RULES_PENDING.iter().copied())
        .filter(|r| !seen.insert(*r))
        .collect();
    assert!(
        twice.is_empty(),
        "a rule is listed more than once: {twice:?}"
    );
}

/// P-017 T4: every `#[ignore]` in the workspace names the recorded gap that keeps the test off
/// (a `G-...-NNN` code in the attribute's reason or the comment lines right above it), or is an
/// on-demand tool whose reason starts `tool: <what it does>`. A test
/// that is ignored with no gap is a red nobody tracks. `IGNORES_WITHOUT_GAP` is the ratchet:
/// an uncoded ignore not listed fails, and so does a listed one that now carries a code or is gone.
const IGNORES_WITHOUT_GAP: &[&str] = &[];

fn is_tool_ignore(attribute: &str) -> bool {
    let Some(reason) = attribute.split_once("#[ignore = \"").map(|(_, rest)| rest) else {
        return false;
    };
    let Some(description) = reason.strip_prefix("tool: ") else {
        return false;
    };
    description
        .trim_start()
        .chars()
        .next()
        .is_some_and(|c| c != '"')
}

fn names_gap_code(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i + 2 < bytes.len() {
        if &bytes[i..i + 2] == b"G-" && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric()) {
            let end = bytes[i..]
                .iter()
                .position(|b| !(b.is_ascii_uppercase() || b.is_ascii_digit() || *b == b'-'))
                .map_or(bytes.len(), |p| i + p);
            let token = &text[i..end];
            let tail = token.rsplit('-').next().unwrap_or("");
            if token.matches('-').count() >= 2
                && !tail.is_empty()
                && tail.bytes().all(|b| b.is_ascii_digit())
            {
                return true;
            }
            i = end;
        } else {
            i += 1;
        }
    }
    false
}

/// `(workspace-relative path, fn name, whether a gap code is named)` for every `#[ignore` attribute in `source`.
fn ignore_sites(path: &str, source: &str) -> Vec<(String, bool)> {
    let lines: Vec<&str> = source.lines().collect();
    let mut sites = Vec::new();
    let mut n = 0;
    while n < lines.len() {
        let trimmed = lines[n].trim_start();
        let is_ignore = ["#[ignore]", "#[ignore ", "#[ignore="].iter().any(|form| trimmed.starts_with(form));
        if !is_ignore {
            n += 1;
            continue;
        }
        let mut attribute = String::new();
        let mut last = n;
        while last < lines.len() {
            attribute.push_str(lines[last]);
            attribute.push('\n');
            if lines[last].trim_end().ends_with(']') {
                break;
            }
            last += 1;
        }
        let mut above = String::new();
        let mut k = n;
        while k > 0 {
            let prev = lines[k - 1].trim_start();
            if prev.starts_with("//") || prev.starts_with("#[") {
                above.push_str(prev);
                above.push('\n');
                k -= 1;
            } else {
                break;
            }
        }
        let name = lines[last + 1..]
            .iter()
            .find_map(|l| {
                let t = l.trim_start();
                let rest = t.strip_prefix("fn ").or_else(|| t.strip_prefix("pub fn "))?;
                Some(rest.split(|c: char| !(c.is_alphanumeric() || c == '_')).next()?.to_string())
            })
            .unwrap_or_else(|| "?".to_string());
        sites.push((
            format!("{path}::{name}"),
            names_gap_code(&attribute) || is_tool_ignore(&attribute) || names_gap_code(&above),
        ));
        n = last + 1;
    }
    sites
}

fn rust_sources(dir: &Path, root: &Path, out: &mut Vec<(String, String)>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "target" && name != "node_modules" && name != ".git" {
                rust_sources(&path, root, out);
            }
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            if let Ok(text) = fs::read_to_string(&path) {
                let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().into_owned();
                out.push((rel, text));
            }
        }
    }
}

#[test]
fn every_ignored_test_names_a_gap_code() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("crates dir").to_path_buf();
    let mut files = Vec::new();
    rust_sources(&crates, &crates, &mut files);
    let mut uncoded = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for (path, text) in &files {
        for (site, coded) in ignore_sites(path, text) {
            seen.insert(site.clone());
            if !coded {
                uncoded.push(site);
            }
        }
    }
    uncoded.sort();
    let new: Vec<&String> = uncoded.iter().filter(|s| !IGNORES_WITHOUT_GAP.contains(&s.as_str())).collect();
    assert!(
        new.is_empty(),
        "an #[ignore] with no gap code (name the G-... gap in its reason, or fix the test): {new:#?}"
    );
    let stale: Vec<&&str> = IGNORES_WITHOUT_GAP
        .iter()
        .filter(|s| !uncoded.iter().any(|u| u == **s))
        .collect();
    assert!(
        stale.is_empty(),
        "listed in IGNORES_WITHOUT_GAP but now coded, fixed or gone, delete from the list: {stale:#?}"
    );
}

#[test]
fn ignore_scan_reads_codes_from_reasons_and_comments() {
    let source = "\
    // Tracked by G-ORB-446.\n    #[test]\n    #[ignore]\n    fn above() {}\n\n    #[test]\n    #[ignore = \"lands with G-ORB-487 (absolute-path ruling)\"]\n    fn reason() {}\n\n    #[test]\n    #[ignore = \"long reason \\\n               continues, G-STD-169\"]\n    fn wrapped() {}\n\n    #[test]\n    #[ignore = \"needs a fixture\"]\n    fn bare() {}\n\n    #[test]\n    #[ignore = \"see AG-ORB-1 and G-ORB\"]\n    fn near_miss() {}\n\n    #[test]\n    #[ignore = \"tool: prints the seed\"]\n    fn tool() {}\n\n    #[test]\n    #[ignore = \"tool:\"]\n    fn tool_without_description() {}\n\n    #[test]\n    #[ignore = \"tool: \"]\n    fn tool_with_blank_description() {}\n\n    #[test]\n    #[ignore = \"toolbox: prints the seed\"]\n    fn tool_lookalike() {}\n";
    let sites = ignore_sites("t.rs", source);
    let find = |n: &str| sites.iter().find(|(s, _)| s == &format!("t.rs::{n}")).map(|(_, c)| *c);
    assert_eq!(find("above"), Some(true));
    assert_eq!(find("reason"), Some(true));
    assert_eq!(find("wrapped"), Some(true));
    assert_eq!(find("bare"), Some(false));
    assert_eq!(find("near_miss"), Some(false));
    assert_eq!(find("tool"), Some(true));
    assert_eq!(find("tool_without_description"), Some(false));
    assert_eq!(find("tool_with_blank_description"), Some(false));
    assert_eq!(find("tool_lookalike"), Some(false));
}

#[test]
fn an_attribute_whose_name_starts_with_ignore_is_not_a_test_ignore() {
    let source = "#[ignore_malloc_size_of = \"measured elsewhere\"]\nfn a() {}\n#[ignore = \"G-CROSS-1: why\"]\nfn b() {}\n#[ignore]\nfn c() {}\n";
    assert_eq!(
        ignore_sites("f.rs", source),
        vec![("f.rs::b".to_string(), true), ("f.rs::c".to_string(), false)]
    );
}

/// G-ORBITAL-CORE-206: a direct `serde_json` deserialize skips the kernel's depth bound; `json_value::from_json_*` is the
/// one door. The files below are the sites that predate this wall: a count may fall, never rise, and no other file may call.
#[test]
fn no_new_direct_serde_json_deserialize_calls() {
    const KNOWN: &[(&str, usize)] = &[
        ("orbital-cli/src/commands/dev.rs", 1),
        ("orbital-cli/src/commands/program_host.rs", 6),
        ("orbital-compiler/src/phases/inline/page.rs", 2),
        ("orbital-core/crates/base/src/contract/emit_contract.rs", 1),
        ("orbital-core/crates/base/src/contract/inbound.rs", 2),
        ("orbital-core/crates/base/src/program/def_refs.rs", 2),
        ("orbital-core/crates/base/src/wire/blobs.rs", 1),
        ("orbital-core/crates/runtime/src/client/client_kernel/port_driver.rs", 1),
        ("orbital-core/crates/runtime/src/client/render_probe.rs", 1),
        ("orbital-core/crates/runtime/src/kernel/resumable/hosts.rs", 1),
        ("orbital-core/crates/runtime/src/kernel/step_replay.rs", 2),
        ("orbital-core/crates/runtime/src/stores/entity_access.rs", 1),
        ("orbital-core/crates/runtime/src/stores/store_driver.rs", 1),
    ];
    const ROOTS: &[&str] = &[
        "orbital-core/crates/base/src",
        "orbital-core/crates/eval/src",
        "orbital-core/crates/runtime/src",
        "orbital-lolo/src",
        "orbital-compiler/src",
        "orbital-cli/src",
        "orbital-canvas/src",
    ];
    fn walk(dir: &Path, base: &Path, found: &mut Vec<(String, usize)>) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                if !matches!(path.file_name().and_then(|n| n.to_str()), Some("node_modules" | "target")) {
                    walk(&path, base, found);
                }
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs")
                && path.file_name().and_then(|n| n.to_str()) != Some("json_value.rs")
                && !is_test_file(&path.to_string_lossy().replace('\\', "/"))
            {
                let text = fs::read_to_string(&path).unwrap_or_default();
                let calls = ["str", "slice", "value"]
                    .iter()
                    .map(|k| text.matches(&format!("serde_json::from_{k}")).count())
                    .sum::<usize>();
                if calls > 0 {
                    let rel = path.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
                    found.push((rel, calls));
                }
            }
        }
    }
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("crates dir").to_path_buf();
    let mut found = Vec::new();
    for root in ROOTS {
        walk(&crates.join(root), &crates, &mut found);
    }
    let mut bad = Vec::new();
    for (file, calls) in &found {
        match KNOWN.iter().find(|(f, _)| f == file) {
            None => bad.push(format!("{file}: {calls} direct call(s), none allowed: use json_value::from_json_*")),
            Some((_, allowed)) if calls > allowed => {
                bad.push(format!("{file}: {calls} direct calls, {allowed} allowed: use json_value::from_json_*"))
            }
            Some(_) => {}
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Spec "Pinned by" names with no test behind them. Shrinks only.
const PINS_MISSING: &[&str] = &[];

fn all_workspace_rs() -> String {
    fn walk(dir: &Path, out: &mut String) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                if !matches!(path.file_name().and_then(|n| n.to_str()), Some("target" | "node_modules")) {
                    walk(&path, out);
                }
            } else if path.file_name().and_then(|n| n.to_str()) == Some("Cargo.toml") {
                out.push_str(&fs::read_to_string(&path).unwrap_or_default());
                out.push('\n');
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                if let Some(stem) = path.file_stem().and_then(|n| n.to_str()) {
                    out.push_str(&format!("mod {stem}\n"));
                }
                out.push_str(&fs::read_to_string(&path).unwrap_or_default());
                out.push('\n');
            }
        }
    }
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("crates dir").to_path_buf();
    let mut out = String::new();
    walk(&crates, &mut out);
    out
}

fn all_goldens() -> String {
    fn walk(dir: &Path, out: &mut String) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                if path.file_name().and_then(|n| n.to_str()) != Some("node_modules") {
                    walk(&path, out);
                }
            } else if [".goldens.json", ".test.ts", "vitest.config.ts"].iter().any(|end| path.to_string_lossy().ends_with(end)) {
                out.push_str(&fs::read_to_string(&path).unwrap_or_default());
                out.push('\n');
            }
        }
    }
    let mut out = String::new();
    walk(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../packages"), &mut out);
    walk(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../orbital-shell-typescript"), &mut out);
    out
}

/// Backticked names in each "Pinned by" sentence that no Rust `fn` or goldens case id backs.
fn missing_pins(spec: &str, rust: &str, goldens: &str) -> Vec<String> {
    let mut missing = Vec::new();
    for line in spec.lines() {
        let mut rest = line;
        while let Some(i) = rest.find("Pinned by").or_else(|| rest.find("pinned by")) {
            let after = &rest[i..];
            let bytes = after.as_bytes();
            let end = (0..bytes.len())
                .find(|&k| bytes[k] == b'.' && bytes.get(k + 1).is_none_or(|b| *b == b' '))
                .unwrap_or(after.len());
            let sentence = &after[..end];
            for name in sentence.split('`').skip(1).step_by(2) {
                let rust_like = !name.is_empty()
                    && name.contains('_')
                    && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
                let golden_like = !name.is_empty()
                    && name.contains('-')
                    && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
                let found = if rust_like {
                    ["(", "<"].iter().any(|end| rust.contains(&format!("fn {name}{end}")))
                        || ["\n", ";", " {"].iter().any(|end| rust.contains(&format!("mod {name}{end}")))
                } else if golden_like {
                    goldens.contains(&format!("\"{name}\""))
                        || goldens.contains(&format!("'{name}'"))
                        || rust.contains(&format!("name = \"{name}\""))
                } else {
                    continue;
                };
                if !found && !missing.iter().any(|m| m == name) {
                    missing.push(name.to_string());
                }
            }
            rest = &after["Pinned by".len()..];
        }
    }
    missing
}

#[test]
fn missing_pins_reports_a_dead_name_and_passes_a_live_one() {
    let spec = "A rule. Pinned by `a_live_test` and `a_dead_test`. Other text `not_a_pin`.";
    assert_eq!(missing_pins(spec, "fn a_live_test() {}", ""), vec!["a_dead_test".to_string()]);
}

#[test]
fn every_pinned_by_in_the_spec_names_a_test_that_exists() {
    let spec_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/Almadar_Execution_Semantics.md");
    let spec = fs::read_to_string(&spec_path).unwrap_or_else(|e| panic!("read {}: {e}", spec_path.display()));
    let missing = missing_pins(&spec, &all_workspace_rs(), &all_goldens());
    let unlisted: Vec<&String> = missing.iter().filter(|m| !PINS_MISSING.contains(&m.as_str())).collect();
    assert!(unlisted.is_empty(), "spec pins naming no test: {unlisted:?}");
    let stale: Vec<&&str> = PINS_MISSING.iter().filter(|p| !missing.iter().any(|m| m == **p)).collect();
    assert!(stale.is_empty(), "now present, delete from PINS_MISSING: {stale:?}");
}

/// Pillar: execution semantics live in the kernel; shells do raw I/O and paint.
const SHELL_EVALUATOR_TOKENS: &[&str] = &[
    "orbital_core_eval::evaluator",
    "Evaluator::new",
    "eval_expr(",
    "evaluate_guard",
    "apply_read_access",
    "check_mutation_access",
];

/// Shell evaluator reaches that exist today. Shrinks only.
/// Covers only the `.rs` files of the shell crates: TypeScript evaluator calls are not seen (G-CROSS-1267, `fn-form-lambda.ts`).
const SHELL_EVALUATOR_REACHES: &[&str] = &["orbital-shell-typescript/bridges/node/src/lib.rs: evaluate_guard"];

fn evaluator_reaches(path: &str, src: &str) -> Vec<String> {
    SHELL_EVALUATOR_TOKENS
        .iter()
        .filter(|t| src.contains(**t))
        .map(|t| format!("{path}: {t}"))
        .collect()
}

#[test]
fn evaluator_reaches_flags_a_forbidden_token_and_passes_clean_source() {
    assert_eq!(
        evaluator_reaches("a.rs", "let v = eval_expr(&e, &c);"),
        vec!["a.rs: eval_expr(".to_string()]
    );
    assert!(evaluator_reaches("b.rs", "fn paint() {}").is_empty());
}

#[test]
fn shells_do_not_reach_the_evaluator() {
    fn walk(dir: &Path, crates: &Path, out: &mut Vec<String>) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
                if name != "tests" && name != "target" && name != "node_modules" {
                    walk(&path, crates, out);
                }
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                let src = strip_test_blocks(&fs::read_to_string(&path).unwrap_or_default());
                let rel = path.strip_prefix(crates).unwrap().to_string_lossy().replace('\\', "/");
                out.extend(evaluator_reaches(&rel, &src));
            }
        }
    }
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("crates dir").to_path_buf();
    let mut found = Vec::new();
    for entry in fs::read_dir(&crates).into_iter().flatten().flatten() {
        let p = entry.path();
        if p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("orbital-shell-")) {
            walk(&p, &crates, &mut found);
        }
    }
    let unlisted: Vec<&String> = found.iter().filter(|f| !SHELL_EVALUATOR_REACHES.contains(&f.as_str())).collect();
    assert!(unlisted.is_empty(), "shell code reaches the evaluator: {unlisted:?}");
    let stale: Vec<&&str> = SHELL_EVALUATOR_REACHES.iter().filter(|r| !found.iter().any(|f| f == **r)).collect();
    assert!(stale.is_empty(), "no longer reached, delete from SHELL_EVALUATOR_REACHES: {stale:?}");
}

/// Call tokens of a step or dispatch that blocks its thread for a reply (EXEC-CONC-9a, owner 2026-12-20, P-095 pillar 2).
const WAIT_IN_PLACE_TOKENS: &[&str] = &[
    ".drain_until(",
    "wait_in_place(",
    "await_entry(",
    "await_served_entry(",
    "wait_on_host(",
    "wait_posted(",
    ".run_entry(",
    ".run_here(",
    ".run_here_to(",
    ".run_event_to(",
    ".run_entry_event(",
    "serve_entry(",
    "send_and_serve(",
    "serve_until(",
    "serve_queue_until(",
    ".ready.wait(",
    ".ready.wait_for(",
    "woken.1.wait(",
    "answer.recv()",
    "TurnBudget::off(",
    "host_answer_scope(",
    "own_run_scope(",
    "atomic_unit_scope(",
    "start_later_scope(",
    "acting().unwrap_or(",
    "Condvar::wait",
    "drain_here_until(",
    ".wait()",
    "wait_for_a_child(",
];

/// `source` without its test code, `#[cfg(all(test, ..))]` modules included.
fn non_test(source: &str) -> String {
    let lines: Vec<&str> = source.lines().collect();
    let mut marked = String::with_capacity(source.len());
    for (i, line) in lines.iter().enumerate() {
        let t = line.trim();
        if t == "#[cfg(test)]" || t.starts_with("#[cfg(all(test,") {
            // a gated `mod x;` or `use` has no block; stripping from it would erase the next production block
            if !lines.get(i + 1).is_some_and(|next| next.trim_end().ends_with(';')) {
                marked.push_str("#[cfg(test)]\n");
            }
        } else {
            marked.push_str(line);
            marked.push('\n');
        }
    }
    strip_test_blocks(&marked)
}

/// The runtime's in-crate test tree: test code only while `lib.rs` declares it under `#[cfg(test)]`.
const STEP_TESTS: &str = "orbital-core/crates/runtime/src/step_tests/";

fn step_tests_are_gated() -> bool {
    let lib = Path::new(env!("CARGO_MANIFEST_DIR")).join("../orbital-core/crates/runtime/src/lib.rs");
    let text = fs::read_to_string(&lib).unwrap_or_else(|e| panic!("read {}: {e}", lib.display()));
    text.contains("#[cfg(test)]\nmod step_tests;") && text.matches("mod step_tests").count() == 1
}

/// Files that hold only tests.
pub(crate) fn is_test_file(rel: &str) -> bool {
    if rel.contains(STEP_TESTS) {
        assert!(step_tests_are_gated(), "runtime/src/lib.rs must declare `mod step_tests` under `#[cfg(test)]`");
        return true;
    }
    rel.ends_with("_tests.rs") || rel.ends_with("/tests.rs")
}

#[test]
fn the_step_tests_the_walls_skip_are_compiled_for_tests_only() {
    let runtime = Path::new(env!("CARGO_MANIFEST_DIR")).join("../orbital-core/crates/runtime/src/lib.rs");
    let source = fs::read_to_string(runtime).expect("the runtime's lib.rs reads");
    assert!(source.contains("#[cfg(test)]\nmod step_tests;"), "step_tests is test code");
    assert!(is_test_file("orbital-core/crates/runtime/src/step_tests/a.rs"));
    assert!(!is_test_file("orbital-core/crates/runtime/src/kernel/steps.rs"), "control: kernel code is walled");
}

fn waits_in_place(rel: &str, source: &str) -> Vec<String> {
    let src = non_test(source);
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for line in src.lines() {
        let t = line.trim();
        if t.starts_with("//") {
            continue;
        }
        if ["fn ", "pub fn ", "pub(crate) fn ", "pub(super) fn ", "pub(in"].iter().any(|p| t.starts_with(p)) {
            continue;
        }
        for token in WAIT_IN_PLACE_TOKENS {
            if !line.contains(token) {
                continue;
            }
            match counts.iter_mut().find(|(k, _)| k == token) {
                Some((_, n)) => *n += 1,
                None => counts.push((token, 1)),
            }
        }
    }
    counts.into_iter().map(|(token, n)| format!("{rel}: {token} x{n}")).collect()
}

/// Kernel paths that still wait in place, with the count of call lines: each a defect (G-CROSS-1270), converted to a park. Shrinks only.
const WAITS_IN_PLACE: &[&str] = &[];

#[test]
fn waits_in_place_flags_a_blocking_call_and_passes_a_definition_and_a_park() {
    assert_eq!(
        waits_in_place("a.rs", "    kernel.await_served_entry(reply);"),
        vec!["a.rs: await_served_entry( x1".to_string()]
    );
    assert!(waits_in_place("b.rs", "    pub(super) fn await_served_entry(&self) {").is_empty());
    assert!(waits_in_place("c.rs", "    pool.send_front(who, turn);").is_empty());
    assert_eq!(waits_in_place("e.rs", "    pool.drain_here_until(|| slot.ready());"), vec!["e.rs: drain_here_until( x1".to_string()]);
    assert_eq!(waits_in_place("f.rs", "    let landed = self.slot.wait();"), vec!["f.rs: .wait() x1".to_string()]);
    assert_eq!(waits_in_place("g.rs", "    self.wait_for_a_child(&waits)?;"), vec!["g.rs: wait_for_a_child( x1".to_string()]);
    assert!(waits_in_place("h.rs", "#[cfg(all(test, feature = \"std\"))]\nmod t {\n    fn f() { reply.wait(); }\n}").is_empty());
    assert_eq!(waits_in_place("i.rs", "#[cfg(test)]\nmod tests;\nfn f() {\n    reply.wait();\n}"), vec!["i.rs: .wait() x1".to_string()]);
    assert_eq!(
        waits_in_place("d.rs", "    a.await_served_entry(x);\n    b.await_served_entry(y);"),
        vec!["d.rs: await_served_entry( x2".to_string()]
    );
}

#[test]
fn nothing_waits_in_place_outside_the_scheduler() {
    fn walk(dir: &Path, crates: &Path, out: &mut Vec<String>) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let rel = path.strip_prefix(crates).unwrap().to_string_lossy().replace('\\', "/");
            if path.is_dir() {
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
                if !matches!(name, "tests" | "node_modules" | "target") && !rel.contains("/kernel/scheduler") {
                    walk(&path, crates, out);
                }
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs")
                && !is_test_file(&rel)
                && !rel.contains("/kernel/scheduler")
            {
                out.extend(waits_in_place(&rel, &fs::read_to_string(&path).unwrap_or_default()));
            }
        }
    }
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("crates dir").to_path_buf();
    let mut found = Vec::new();
    walk(&crates.join("orbital-core/crates/runtime/src"), &crates, &mut found);
    let unlisted: Vec<&String> = found.iter().filter(|f| !WAITS_IN_PLACE.contains(&f.as_str())).collect();
    assert!(unlisted.is_empty(), "waits in place (park it, EXEC-CONC-9a): {unlisted:?}");
    let stale: Vec<&&str> = WAITS_IN_PLACE.iter().filter(|r| !found.iter().any(|f| f == **r)).collect();
    assert!(stale.is_empty(), "no longer waits in place, delete from WAITS_IN_PLACE: {stale:?}");
}


/// What a host's request code may not do (pillar 2): sleep on its own timer or order asks on a promise tail. The host's one
/// wake timer lives in `hosts/node/src/wake-clock.ts`, armed at the instant the kernel names.
const HOST_TIMER_TOKENS: &[&str] = &["setTimeout(", "tail.then("];

/// Host request code that still orders its own asks: each a defect (G-CROSS-1280). Shrinks only.
const HOST_ORDERS_ASKS: &[&str] = &["orbital-shell-typescript/hosts/node/src/credential-rows.ts: tail.then( x1"];

fn host_timers(rel: &str, source: &str) -> Vec<String> {
    if rel.ends_with("/wake-clock.ts") {
        return Vec::new();
    }
    HOST_TIMER_TOKENS
        .iter()
        .filter_map(|token| {
            let n = source.lines().filter(|line| !line.trim_start().starts_with("//") && line.contains(token)).count();
            (n > 0).then(|| format!("{rel}: {token} x{n}"))
        })
        .collect()
}

#[test]
fn host_timers_flags_a_sleep_and_a_tail_and_passes_the_wake_clock() {
    assert_eq!(host_timers("a/x.ts", "await new Promise((done) => setTimeout(done, ms));"), vec!["a/x.ts: setTimeout( x1".to_string()]);
    assert_eq!(host_timers("a/y.ts", "tail = tail.then(() => run());"), vec!["a/y.ts: tail.then( x1".to_string()]);
    assert!(host_timers("a/wake-clock.ts", "this.timer = setTimeout(() => this.wake(), inMs);").is_empty());
    assert!(host_timers("a/z.ts", "// setTimeout( is named here only").is_empty());
}

#[test]
fn no_host_request_code_sleeps_or_orders_its_asks() {
    fn walk(dir: &Path, crates: &Path, out: &mut Vec<String>) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let rel = path.strip_prefix(crates).unwrap().to_string_lossy().replace('\\', "/");
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            if path.is_dir() {
                if name != "__tests__" && name != "node_modules" && name != "dist" {
                    walk(&path, crates, out);
                }
            } else if (name.ends_with(".ts") || name.ends_with(".tsx")) && !name.contains(".test.") {
                out.extend(host_timers(&rel, &fs::read_to_string(&path).unwrap_or_default()));
            }
        }
    }
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("crates dir").to_path_buf();
    let mut found = Vec::new();
    for dir in ["orbital-shell-typescript/hosts/node/src", "orbital-shell-typescript/renderers/web/src/providers", "orbital-shell-typescript/runtime/kernel/src/client"] {
        walk(&crates.join(dir), &crates, &mut found);
    }
    let unlisted: Vec<&String> = found.iter().filter(|f| !HOST_ORDERS_ASKS.contains(&f.as_str())).collect();
    assert!(unlisted.is_empty(), "a host sleeps or orders its own asks (post to the kernel, arm the one wake timer): {unlisted:?}");
    let stale: Vec<&&str> = HOST_ORDERS_ASKS.iter().filter(|r| !found.iter().any(|f| f == **r)).collect();
    assert!(stale.is_empty(), "no longer orders its asks, delete from HOST_ORDERS_ASKS: {stale:?}");
}

/// Tokens of state bound to the thread that runs it, which the Rust Guidelines refuse in the kernel outside
/// `kernel/scheduler` (owner 2026-12-21, P-097 Phase 1): per-run state rides in the `Turn`, program memos on the snapshot.
const THREAD_BOUND_TOKENS: &[&str] = &["thread_local!", "kernel_local!", "ThreadId"];

/// The thread-bound kernel state that stays, each with its reason (owner ruling "state + memos, exempt rest"). Shrinks only.
const THREAD_BOUND_STATE: &[&str] = &[
    // the macro itself and its thread-sharing primitives
    "orbital-core/crates/base/src/util/sync.rs: thread_local! x2",
    "orbital-core/crates/base/src/util/sync.rs: kernel_local! x4",
    "orbital-core/crates/base/src/util/sync.rs: ThreadId x1",
    // codec scratch: serde's seam passes no context ($def scope, intern table, nesting depth, held blobs)
    "orbital-core/crates/base/src/program/def_refs.rs: thread_local! x5",
    "orbital-core/crates/base/src/program/value.rs: thread_local! x1",
    "orbital-core/crates/base/src/program/value.rs: kernel_local! x2",
    "orbital-core/crates/base/src/program/value_deserialize.rs: thread_local! x1",
    "orbital-core/crates/base/src/program/intern.rs: thread_local! x1",
    "orbital-core/crates/base/src/wire/held_values.rs: kernel_local! x1",
    "orbital-core/crates/base/src/wire/blobs.rs: kernel_local! x1",
    // the global allocator hook and its per-thread peak window, and the logger: no context reaches them
    "orbital-core/crates/base/src/util/alloc_meter.rs: thread_local! x1",
    "orbital-core/crates/base/src/util/alloc_meter.rs: ThreadId x1",
    "orbital-core/crates/base/src/util/logging.rs: thread_local! x2",
    // counters the test-hooks feature reads
    "orbital-core/crates/base/src/program/schema/instantiate.rs: thread_local! x2",
    "orbital-core/crates/eval/src/type_scope/guaranteed_payload.rs: thread_local! x1",
    // immutable empty values
    "orbital-core/crates/eval/src/evaluator/context.rs: kernel_local! x1",
    // the TLS driver's seeded random source for one handshake
    "orbital-core/crates/runtime/src/drivers/tls/provider/random.rs: kernel_local! x1",
    // the scheduler's own budget
    "orbital-core/crates/runtime/src/kernel/scheduler.rs: thread_local! x1",
];

fn thread_bound(rel: &str, source: &str) -> Vec<String> {
    let src = strip_test_blocks(source);
    let mut out = Vec::new();
    for token in THREAD_BOUND_TOKENS {
        let n = src
            .lines()
            .filter(|line| !line.trim_start().starts_with("//") && !line.contains("macro_rules!") && line.contains(token))
            .count();
        if n > 0 {
            out.push(format!("{rel}: {token} x{n}"));
        }
    }
    out
}

#[test]
fn thread_bound_flags_a_thread_local_and_passes_a_test_block_and_a_comment() {
    assert_eq!(thread_bound("a.rs", "thread_local! {\n    static X: u8 = 0;\n}"), vec!["a.rs: thread_local! x1".to_string()]);
    assert!(thread_bound("b.rs", "#[cfg(test)]\nmod t {\n    thread_local! { static X: u8 = 0; }\n}").is_empty());
    assert!(thread_bound("c.rs", "// a thread_local! named here").is_empty());
}

#[test]
fn no_kernel_state_is_bound_to_a_thread_outside_the_scheduler() {
    fn walk(dir: &Path, crates: &Path, out: &mut Vec<String>) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let rel = path.strip_prefix(crates).unwrap().to_string_lossy().replace('\\', "/");
            if path.is_dir() {
                if !rel.contains("/kernel/scheduler") {
                    walk(&path, crates, out);
                }
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs") && !is_test_file(&rel) {
                out.extend(thread_bound(&rel, &fs::read_to_string(&path).unwrap_or_default()));
            }
        }
    }
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("crates dir").to_path_buf();
    let mut found = Vec::new();
    for layer in ["base", "eval", "runtime"] {
        walk(&crates.join(format!("orbital-core/crates/{layer}/src")), &crates, &mut found);
    }
    let unlisted: Vec<&String> = found.iter().filter(|f| !THREAD_BOUND_STATE.contains(&f.as_str())).collect();
    assert!(unlisted.is_empty(), "kernel state bound to a thread (move it to the Turn or the program snapshot): {unlisted:?}");
    let stale: Vec<&&str> = THREAD_BOUND_STATE.iter().filter(|r| !found.iter().any(|f| f == **r)).collect();
    assert!(stale.is_empty(), "no longer thread-bound, delete from THREAD_BOUND_STATE: {stale:?}");
}

/// EXEC-BOUND-2, G-ORBITAL-CORE-453: a serialize failure read as an empty, default or null value. Files and counts that
/// predate the wall; a count is lowered with the site it loses, never raised.
const SWALLOWED_SERIALIZE: &[&str] = &[
    "orbital-core/crates/base/src/host/agent_ports.rs: x3",
    "orbital-core/crates/base/src/lang/theme/mod.rs: x1",
    "orbital-core/crates/base/src/lang/theme/stylesheet/config.rs: x1",
    "orbital-core/crates/base/src/program/type_compat/compat_type.rs: x1",
    "orbital-core/crates/base/src/security/credential_grant.rs: x1",
    "orbital-core/crates/base/src/wire/host_ask.rs: x1",
    "orbital-core/crates/eval/src/evaluator/operators.rs: x2",
    "orbital-core/crates/eval/src/evaluator/operators/arg_types.rs: x1",
    "orbital-core/crates/eval/src/link/overrides.rs: x1",
    "orbital-core/crates/eval/src/proof/confirm.rs: x1",
    "orbital-core/crates/eval/src/proof/formula.rs: x1",
    "orbital-core/crates/eval/src/proof/obligations/helpers.rs: x1",
    "orbital-core/crates/eval/src/type_scope/declared_types.rs: x1",
    "orbital-core/crates/runtime/src/effects/response.rs: x1",
    "orbital-core/crates/runtime/src/host/agent_ports.rs: x1",
    "orbital-core/crates/runtime/src/host/kv_host.rs: x1",
    "orbital-core/crates/runtime/src/kernel/dispatch_run/entry.rs: x1",
    "orbital-core/crates/runtime/src/kernel/dispatch_trace.rs: x2",
    "orbital-core/crates/runtime/src/kernel/kernel_introspect.rs: x1",
    "orbital-core/crates/runtime/src/kernel/mounted_tree.rs: x1",
    "orbital-core/crates/runtime/src/kernel/program_machine.rs: x1",
    "orbital-core/crates/runtime/src/kernel/propositions.rs: x1",
    "orbital-core/crates/runtime/src/kernel/step_replay.rs: x8",
];

fn swallowed_serialize(rel: &str, source: &str) -> Option<String> {
    const WRITERS: &[&str] = &["serde_json::to_", "value_serialize::to_", "to_canonical_value("];
    const SWALLOWS: &[&str] = &[".ok()", ".unwrap_or(", ".unwrap_or_default()", ".unwrap_or_else(|_| "];
    let mut calls = String::new();
    for line in strip_test_blocks(source).lines().map(str::trim).filter(|line| !line.starts_with("//")) {
        if !line.starts_with('.') {
            calls.push('\n');
        }
        calls.push_str(line);
    }
    let n = calls
        .lines()
        .filter(|line| WRITERS.iter().filter_map(|w| line.find(w)).min().is_some_and(|at| SWALLOWS.iter().any(|s| line[at..].contains(s))))
        .count();
    (n > 0).then(|| format!("{rel}: x{n}"))
}

#[test]
fn swallowed_serialize_flags_a_dropped_failure_and_passes_a_returned_one() {
    assert_eq!(swallowed_serialize("a.rs", "let v = serde_json::to_value(x)\n    .unwrap_or_default();"), Some("a.rs: x1".to_string()));
    assert_eq!(swallowed_serialize("b.rs", "let v = serde_json::to_value(x)?;\nlet w = map.get(k).unwrap_or(&d);"), None);
    assert_eq!(swallowed_serialize("c.rs", "#[cfg(test)]\nmod t {\n    fn f() { serde_json::to_value(1).ok(); }\n}"), None);
}

#[test]
fn no_new_serialize_failure_is_read_as_an_empty_value() {
    fn walk(dir: &Path, crates: &Path, out: &mut Vec<String>) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let rel = path.strip_prefix(crates).unwrap().to_string_lossy().replace('\\', "/");
            if path.is_dir() {
                walk(&path, crates, out);
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs") && !is_test_file(&rel) {
                out.extend(swallowed_serialize(&rel, &fs::read_to_string(&path).unwrap_or_default()));
            }
        }
    }
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("crates dir").to_path_buf();
    let mut found = Vec::new();
    for root in ["orbital-core/crates/base/src", "orbital-core/crates/eval/src", "orbital-core/crates/runtime/src", "orbital-core/crates/tier/src"] {
        walk(&crates.join(root), &crates, &mut found);
    }
    found.sort();
    let unlisted: Vec<&String> = found.iter().filter(|f| !SWALLOWED_SERIALIZE.contains(&f.as_str())).collect();
    assert!(unlisted.is_empty(), "a serialize failure read as an empty value (return the error): {unlisted:#?}");
    let stale: Vec<&&str> = SWALLOWED_SERIALIZE.iter().filter(|r| !found.iter().any(|f| f == **r)).collect();
    assert!(stale.is_empty(), "lower or delete these entries of SWALLOWED_SERIALIZE: {stale:?}");
}

/// EXEC-BOUND-2, G-ORBITAL-CORE-453: a lock, serde or store/port result read as empty or absent. Shrinks only.
const BROKEN_STATE_READ_AS_EMPTY: &[&str] = &[
    "orbital-core/crates/runtime/src/effects/executor/in_memory.rs: x2",
    "orbital-core/crates/runtime/src/effects/executor/persist.rs: x1",
    "orbital-core/crates/runtime/src/effects/executor/run.rs: x1",
    "orbital-core/crates/runtime/src/effects/response.rs: x1",
    "orbital-core/crates/runtime/src/kernel/agent_ports.rs: x1",
    "orbital-core/crates/runtime/src/kernel/client_leg.rs: x2",
    "orbital-core/crates/runtime/src/kernel/envelope.rs: x1",
    "orbital-core/crates/runtime/src/kernel/here_runner.rs: x2",
    "orbital-core/crates/runtime/src/kernel/identity_session.rs: x2",
    "orbital-core/crates/runtime/src/kernel/kernel_introspect.rs: x1",
    "orbital-core/crates/runtime/src/kernel/owners/run.rs: x1",
    "orbital-core/crates/runtime/src/kernel/resumable/io_port.rs: x4",
    "orbital-core/crates/runtime/src/kernel/session_life.rs: x1",
    "orbital-core/crates/runtime/src/kernel/step_effects.rs: x1",
    "orbital-core/crates/runtime/src/kernel/step_replay.rs: x1",
    "orbital-core/crates/runtime/src/kernel/viewer_scope.rs: x1",
];

fn broken_state_read_as_empty(rel: &str, source: &str) -> Option<String> {
    const SOURCES: &[&str] = &[
        ".lock()", ".try_lock()", ".read()", ".write()", "serde_json::to_value", "serde_json::from_value", "from_json_value",
        ".store.", "_store.", "store().", ".port.", "_port.", "port().",
    ];
    const SWALLOWS: &[&str] = &[".unwrap_or_default()", ".ok()?"];
    let mut calls = String::new();
    for line in strip_test_blocks(source).lines().map(str::trim).filter(|line| !line.starts_with("//")) {
        if !line.starts_with('.') {
            calls.push('\n');
        }
        calls.push_str(line);
    }
    let n = calls
        .lines()
        .filter(|line| SOURCES.iter().filter_map(|s| line.find(s)).min().is_some_and(|at| SWALLOWS.iter().any(|s| line[at..].contains(s))))
        .count();
    (n > 0).then(|| format!("{rel}: x{n}"))
}

#[test]
fn broken_state_wall_flags_a_swallowed_read_and_passes_a_returned_one() {
    assert_eq!(broken_state_read_as_empty("a.rs", "let v = self.map.read()\n    .get(k).cloned().unwrap_or_default();"), Some("a.rs: x1".to_string()));
    assert_eq!(broken_state_read_as_empty("b.rs", "let v = serde_json::from_value(x).ok()?;"), Some("b.rs: x1".to_string()));
    assert_eq!(broken_state_read_as_empty("c.rs", "let v = serde_json::from_value(x)?;\nlet w = name.unwrap_or_default();"), None);
    assert_eq!(broken_state_read_as_empty("d.rs", "#[cfg(test)]\nmod t {\n    fn f() { m.lock().take().unwrap_or_default(); }\n}"), None);
}

#[test]
fn no_new_broken_state_is_read_as_empty_in_the_kernel() {
    let dirs = ["orbital-core/crates/runtime/src/kernel", "orbital-core/crates/runtime/src/effects"];
    let mut found: Vec<String> = sources_under(&dirs).iter().filter_map(|(rel, text)| broken_state_read_as_empty(&rel.replace('\\', "/"), text)).collect();
    found.sort();
    assert_ratchet(&found, BROKEN_STATE_READ_AS_EMPTY, "a lock, serde or store/port result read as empty (return the failure)");
}

/// `"rel: token xN"` per token found outside comment lines; a method chain split over lines is read as one line.
fn site_counts(rel: &str, source: &str, tokens: &[&str]) -> Vec<String> {
    let mut text = String::new();
    for line in source.lines().map(str::trim).filter(|line| !line.starts_with("//")) {
        if !line.starts_with('.') {
            text.push('\n');
        }
        text.push_str(line);
    }
    tokens
        .iter()
        .filter_map(|token| {
            let n = count(&text, token);
            (n > 0).then(|| format!("{rel}: {token} x{n}"))
        })
        .collect()
}

/// [`site_counts`] over every production `.rs` file of the workspace: no `tests/` tree, test file or `#[cfg(test)]` block.
fn rust_sites(tokens: &[&str]) -> Vec<String> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("crates dir").to_path_buf();
    let mut files = Vec::new();
    rust_sources(&crates, &crates, &mut files);
    files.sort();
    files
        .iter()
        .map(|(rel, text)| (rel.replace('\\', "/"), text))
        .filter(|(rel, _)| !rel.contains("/tests/") && !is_test_file(rel))
        .flat_map(|(rel, text)| site_counts(&rel, &strip_test_blocks(text), tokens))
        .collect()
}

/// [`site_counts`] over the TypeScript shell's production sources.
fn shell_ts_sites(tokens: &[&str]) -> Vec<String> {
    fn walk(dir: &Path, crates: &Path, tokens: &[&str], out: &mut Vec<String>) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            if path.is_dir() {
                if !matches!(name, "node_modules" | "dist" | "pkg" | "target" | "test" | "tests" | "__tests__") && !name.starts_with('.') {
                    walk(&path, crates, tokens, out);
                }
            } else if (name.ends_with(".ts") || name.ends_with(".tsx")) && !name.contains(".test.") {
                let rel = path.strip_prefix(crates).unwrap().to_string_lossy().replace('\\', "/");
                out.extend(site_counts(&rel, &fs::read_to_string(&path).unwrap_or_default(), tokens));
            }
        }
    }
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("crates dir").to_path_buf();
    let mut out = Vec::new();
    walk(&crates.join("orbital-shell-typescript"), &crates, tokens, &mut out);
    out
}

const AUXILIARY_WALK_TOKENS: &[&str] = &["auxiliary_entities.iter()", "auxiliary_entities.iter_mut()"];

/// G-ORBITAL-CORE-439: walks of an orbital's auxiliaries beside `Orbital::entity_refs()`. Shrinks only.
const AUXILIARY_WALKS: &[&str] = &[
    "orbital-compiler/src/phases/inline/context.rs: auxiliary_entities.iter() x1",
    "orbital-compiler/src/phases/inline/orbital.rs: auxiliary_entities.iter() x2",
    "orbital-compiler/src/phases/inline/sigil_types.rs: auxiliary_entities.iter() x1",
    "orbital-compiler/src/phases/inline/trait.rs: auxiliary_entities.iter() x1",
    "orbital-compiler/src/phases/validation/mod.rs: auxiliary_entities.iter() x1",
    "orbital-core/crates/eval/src/stamp.rs: auxiliary_entities.iter() x1",
    "orbital-core/crates/eval/src/type_scope/identity.rs: auxiliary_entities.iter() x1",
    "orbital-lolo/src/unlower/orbital.rs: auxiliary_entities.iter() x1",
];

#[test]
fn site_counts_reads_a_split_chain_and_passes_entity_refs_and_a_comment() {
    assert_eq!(
        site_counts("a.rs", "orbital\n    .auxiliary_entities\n    .iter()\n    .flatten();", AUXILIARY_WALK_TOKENS),
        vec!["a.rs: auxiliary_entities.iter() x1".to_string()]
    );
    assert!(site_counts("b.rs", "for e in orbital.entity_refs() {}\n// auxiliary_entities.iter()", AUXILIARY_WALK_TOKENS).is_empty());
}

#[test]
fn entity_refs_is_the_walk_of_an_orbitals_entities() {
    let found: Vec<String> = rust_sites(AUXILIARY_WALK_TOKENS)
        .into_iter()
        .filter(|f| !f.starts_with("orbital-core/crates/base/src/program/schema/"))
        .collect();
    assert_ratchet(&found, AUXILIARY_WALKS, "walk entities with Orbital::entity_refs()/entity_refs_mut()");
}

const TRAIT_SIGIL_TOKENS: &[&str] = &["strip_prefix(\"@trait.\")"];

#[test]
fn trait_sigil_control_flags_a_strip_and_passes_the_owner_call() {
    assert_eq!(site_counts("a.rs", "s.strip_prefix(\"@trait.\")?", TRAIT_SIGIL_TOKENS).len(), 1);
    assert!(site_counts("b.rs", "trait_ref_name(s)?", TRAIT_SIGIL_TOKENS).is_empty());
}

#[test]
fn the_trait_sigil_is_stripped_only_by_its_owner() {
    assert_ratchet(
        &rust_sites(TRAIT_SIGIL_TOKENS),
        &["orbital-core/crates/base/src/program/schema/trait_use.rs: strip_prefix(\"@trait.\") x1"],
        "read a trait reference with trait_ref_name/trait_ref_parts",
    );
}

const CONFIG_SIGIL_TOKENS: &[&str] = &["strip_prefix(\"@config.\")"];

/// Sites that strip the `@config.` sigil themselves. Shrinks only.
const CONFIG_SIGIL_STRIPS: &[&str] = &[
    "orbital-compiler/src/composition/compose_app.rs: strip_prefix(\"@config.\") x1",
    "orbital-compiler/src/phases/inline/orbital.rs: strip_prefix(\"@config.\") x2",
    "orbital-compiler/src/phases/inline/splice.rs: strip_prefix(\"@config.\") x1",
    "orbital-compiler/src/phases/inline/trait.rs: strip_prefix(\"@config.\") x3",
    "orbital-compiler/src/phases/program/await_render.rs: strip_prefix(\"@config.\") x2",
    "orbital-compiler/src/phases/validation/circuit/emit_payload.rs: strip_prefix(\"@config.\") x1",
    "orbital-compiler/src/phases/validation/expressions/effect/set.rs: strip_prefix(\"@config.\") x1",
    "orbital-compiler/src/phases/validation/types/config_type.rs: strip_prefix(\"@config.\") x1",
    "orbital-compiler/src/phases/validation/ui/page.rs: strip_prefix(\"@config.\") x1",
    "orbital-compiler/src/phases/validation/ui/render_ui/mod.rs: strip_prefix(\"@config.\") x1",
    "orbital-core/crates/base/src/program/schema/config_use.rs: strip_prefix(\"@config.\") x1",
    "orbital-core/crates/base/src/program/schema/instantiate.rs: strip_prefix(\"@config.\") x2",
    "orbital-core/crates/base/src/program/schema/types/events.rs: strip_prefix(\"@config.\") x1",
    "orbital-core/crates/base/src/security/secrets.rs: strip_prefix(\"@config.\") x2",
    "orbital-core/crates/eval/src/link/overrides.rs: strip_prefix(\"@config.\") x9",
    "orbital-core/crates/eval/src/proof/mod.rs: strip_prefix(\"@config.\") x1",
    "orbital-core/crates/eval/src/proof/obligations/exec.rs: strip_prefix(\"@config.\") x2",
    "orbital-core/crates/eval/src/proof/obligations/helpers.rs: strip_prefix(\"@config.\") x2",
    "orbital-core/crates/eval/src/type_scope/fired_events.rs: strip_prefix(\"@config.\") x1",
    "orbital-core/crates/eval/src/type_scope/trait_scopes.rs: strip_prefix(\"@config.\") x1",
    "orbital-core/crates/runtime/src/client/render_store.rs: strip_prefix(\"@config.\") x2",
    "orbital-core/crates/runtime/src/kernel/config_forward.rs: strip_prefix(\"@config.\") x1",
    "orbital-lolo/src/check/registry.rs: strip_prefix(\"@config.\") x1",
    "orbital-lolo/src/lower/checks.rs: strip_prefix(\"@config.\") x3",
    "orbital-lolo/src/lower/type_helpers.rs: strip_prefix(\"@config.\") x1",
    "orbital-shell-typescript/src/backend/shared.rs: strip_prefix(\"@config.\") x1",
    "orbital-shell-typescript/src/chrome/src/program.rs: strip_prefix(\"@config.\") x1",
];

#[test]
fn config_sigil_control_flags_a_strip_and_passes_the_owner_call() {
    assert_eq!(site_counts("a.rs", "s.strip_prefix(\"@config.\")?", CONFIG_SIGIL_TOKENS).len(), 1);
    assert!(site_counts("b.rs", "config_token_name(s)?", CONFIG_SIGIL_TOKENS).is_empty());
}

#[test]
fn no_new_site_strips_the_config_sigil() {
    assert_ratchet(&rust_sites(CONFIG_SIGIL_TOKENS), CONFIG_SIGIL_STRIPS, "a new @config. strip");
}

const HEAD_LIST_TOKENS: &[&str] = &[
    "const FIELD_BLOCK_HEADS",
    "const EVENT_BLOCK_HEADS",
    "const NAME_MAP_HEADS",
    "const NAME_VALUE_HEADS",
    "const NAME_INTRODUCING",
    "const BLOCK_KEYWORDS",
    "const TRAIT_END_HEADS",
    "const STATE_END_HEADS",
    "const ORBITAL_END_HEADS",
];

#[test]
fn head_list_control_flags_a_second_list_and_passes_a_use() {
    assert_eq!(site_counts("a.rs", "const NAME_MAP_HEADS: &[&str] = &[];", HEAD_LIST_TOKENS).len(), 1);
    assert!(site_counts("b.rs", "use lolo_roles::NAME_MAP_HEADS;", HEAD_LIST_TOKENS).is_empty());
}

#[test]
fn the_lolo_head_lists_live_in_lolo_roles() {
    let known: Vec<String> = HEAD_LIST_TOKENS
        .iter()
        .map(|token| format!("orbital-core/crates/base/src/lang/lolo_roles.rs: {token} x1"))
        .collect();
    let known: Vec<&str> = known.iter().map(String::as_str).collect();
    assert_ratchet(&rust_sites(HEAD_LIST_TOKENS), &known, "a lolo head list outside lolo_roles");
}

const THEME_BUNDLE_TOKENS: &[&str] = &["BundledFiles::from_theme_files"];

fn outside_base(found: Vec<String>) -> Vec<String> {
    found.into_iter().filter(|f| !f.starts_with("orbital-core/crates/base/")).collect()
}

#[test]
fn theme_bundle_control_flags_a_call_outside_base_and_passes_one_inside() {
    let call = "BundledFiles::from_theme_files(&files)";
    assert_eq!(outside_base(site_counts("orbital-cli/src/a.rs", call, THEME_BUNDLE_TOKENS)).len(), 1);
    assert!(outside_base(site_counts("orbital-core/crates/base/src/a.rs", call, THEME_BUNDLE_TOKENS)).is_empty());
}

#[test]
fn theme_files_are_bundled_by_base_alone() {
    let found = outside_base(rust_sites(THEME_BUNDLE_TOKENS));
    assert!(found.is_empty(), "take the files from base's NativeBundle: {found:#?}");
}

const OPERAND_HELPER_TOKENS: &[&str] = &["fn refuse(", "fn guest_option(", "fn readable(", "fn readable<"];

#[test]
fn operand_helper_control_flags_a_second_definition_and_passes_a_call() {
    assert_eq!(site_counts("a.rs", "fn refuse(message: String) {}", OPERAND_HELPER_TOKENS).len(), 1);
    assert!(site_counts("b.rs", "return Err(refuse(message));", OPERAND_HELPER_TOKENS).is_empty());
}

#[test]
fn eval_operand_helpers_have_one_home() {
    const HOME: &str = "orbital-core/crates/eval/src/evaluator/operators/util.rs";
    let found: Vec<String> = rust_sites(OPERAND_HELPER_TOKENS)
        .into_iter()
        .filter(|f| f.starts_with("orbital-core/crates/eval/src/"))
        .collect();
    let known: Vec<String> = ["fn refuse(", "fn guest_option(", "fn readable<"].iter().map(|token| format!("{HOME}: {token} x1")).collect();
    let known: Vec<&str> = known.iter().map(String::as_str).collect();
    assert_ratchet(&found, &known, "use operators::util");
}

const RECORD_BUILDER_TOKENS: &[&str] = &["fn record<const N"];

/// Copies of base's `Value::record`. Shrinks only.
const RECORD_BUILDERS: &[&str] = &[
    "orbital-canvas/crates/render/src/gpu/mod.rs: fn record<const N x1",
    "orbital-core/crates/base/src/program/value.rs: fn record<const N x1",
    "orbital-shell-os/templates/sel4-root-task/src/devices.rs: fn record<const N x1",
];

#[test]
fn record_builder_control_flags_a_copy_and_passes_a_call() {
    assert_eq!(site_counts("a.rs", "fn record<const N: usize>(f: [(&str, Value); N]) {}", RECORD_BUILDER_TOKENS).len(), 1);
    assert!(site_counts("b.rs", "Value::record([(\"a\", v)])", RECORD_BUILDER_TOKENS).is_empty());
}

#[test]
fn no_new_copy_of_the_record_builder() {
    assert_ratchet(&rust_sites(RECORD_BUILDER_TOKENS), RECORD_BUILDERS, "build a record with Value::record");
}

const SHELL_DECISION_TOKENS: &[&str] = &[
    "defaultPage",
    "notFoundPage",
    "nextViewerEpoch",
    "indexOf('{')",
    "indexOf(\"{\")",
    "includes('program-not-held')",
    "includes(\"program-not-held\")",
    "?? entityType",
];

/// G-CROSS-1284 (routing and viewer epoch) and the `.lolo` editor's brace search. Shrinks only.
const SHELL_DECISIONS: &[&str] = &[
    "orbital-shell-typescript/core/src/lolo-document/index.ts: indexOf('{') x2",
];

#[test]
fn shell_decision_control_flags_a_fallback_and_passes_a_plain_read() {
    assert_eq!(site_counts("a.ts", "const t = row.type ?? entityType;", SHELL_DECISION_TOKENS).len(), 1);
    assert!(site_counts("b.ts", "const t = row.type;", SHELL_DECISION_TOKENS).is_empty());
}

#[test]
fn the_typescript_shell_takes_no_new_decision_of_these_kinds() {
    let mut found = shell_ts_sites(SHELL_DECISION_TOKENS);
    found.sort();
    assert_ratchet(&found, SHELL_DECISIONS, "the kernel states this; the shell must not decide it");
}

const SHELL_RUST_CODEC_TOKENS: &[&str] = &["serde_json::from_str", "fn base64_encode"];

/// G-ORBITAL-CORE-206 in the Rust shell: direct parses that predate the wall. Shrinks only.
const SHELL_RUST_CODECS: &[&str] = &[
    "orbital-shell-rust/hosts/browser/src/lib.rs: serde_json::from_str x1",
    "orbital-shell-rust/renderers/dioxus/src/bin/orbital-native-preview.rs: serde_json::from_str x1",
    "orbital-shell-rust/runtime/dioxus/src/shell.rs: serde_json::from_str x1",
];

#[test]
fn shell_rust_codec_control_flags_a_direct_parse_and_passes_the_kernel_door() {
    assert_eq!(site_counts("a.rs", "serde_json::from_str(text)?", SHELL_RUST_CODEC_TOKENS).len(), 1);
    assert!(site_counts("b.rs", "json_value::from_json_str(text)?; codec::base64_encode(b)", SHELL_RUST_CODEC_TOKENS).is_empty());
}

#[test]
fn shell_rust_parses_and_encodes_through_the_kernel() {
    let found: Vec<String> = rust_sites(SHELL_RUST_CODEC_TOKENS)
        .into_iter()
        .filter(|f| f.starts_with("orbital-shell-rust/"))
        .collect();
    assert_ratchet(&found, SHELL_RUST_CODECS, "use json_value::from_json_* and orbital_core::codec");
}

const COMMANDS_DEREF_TOKENS: &[&str] = &["DerefMut for Commands"];

#[test]
fn commands_deref_control_flags_the_impl_and_passes_another_type() {
    assert_eq!(site_counts("a.rs", "impl std::ops::DerefMut for Commands {", COMMANDS_DEREF_TOKENS).len(), 1);
    assert!(site_counts("b.rs", "impl std::ops::DerefMut for Canvas {", COMMANDS_DEREF_TOKENS).is_empty());
}

#[test]
fn a_shared_command_list_is_mutated_only_through_make_mut() {
    let found = rust_sites(COMMANDS_DEREF_TOKENS);
    assert!(found.is_empty(), "call Commands::make_mut() where the list is changed: {found:#?}");
}

/// `(crates-relative path, text)` of every production Rust file under `dirs`.
fn sources_under(dirs: &[&str]) -> Vec<(String, String)> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("crates dir").to_path_buf();
    let mut files = Vec::new();
    for dir in dirs {
        rust_sources(&crates.join(dir), &crates, &mut files);
    }
    files.retain(|(rel, _)| !is_test_file(rel));
    assert!(!files.is_empty(), "nothing scanned under {dirs:?}");
    files
}

const RUNTIME_SRC: &str = "orbital-core/crates/runtime/src";

fn code_lines(source: &str) -> impl Iterator<Item = &str> {
    source.lines().filter(|line| !line.trim_start().starts_with("//"))
}

/// Exact-match ratchet: a new or grown site fails, and so does a listed one that shrank or is gone.
fn assert_ratchet(found: &[String], known: &[&str], rule: &str) {
    let unlisted: Vec<&String> = found.iter().filter(|f| !known.contains(&f.as_str())).collect();
    assert!(unlisted.is_empty(), "{rule}: {unlisted:?}");
    let stale: Vec<&&str> = known.iter().filter(|r| !found.iter().any(|f| f == **r)).collect();
    assert!(stale.is_empty(), "{rule}: fewer than listed, shrink the list: {stale:?}");
}

/// Handle fields assigned under their own lock (G-ORBITAL-CORE-469): `kernel/handle_slot.rs` owns that shape. Shrinks only.
const LOCKED_HANDLE_FIELDS: &[&str] = &[];

fn locked_handle_fields(rel: &str, source: &str) -> Option<String> {
    if rel.ends_with("/kernel/handle_slot.rs") {
        return None;
    }
    let n = code_lines(source)
        .filter(|line| line.contains("RwLock<Option<Arc<dyn ") || line.contains("Mutex<Option<Arc<dyn "))
        .count();
    (n > 0).then(|| format!("{rel} x{n}"))
}

#[test]
fn no_new_locked_handle_field_outside_handle_slot() {
    assert_eq!(locked_handle_fields("a.rs", "    h: Arc<RwLock<Option<Arc<dyn Host>>>>,"), Some("a.rs x1".to_string()));
    assert_eq!(locked_handle_fields("x/kernel/handle_slot.rs", "    h: RwLock<Option<Arc<dyn Host>>>,"), None);
    let found: Vec<String> = sources_under(&[RUNTIME_SRC]).iter().filter_map(|(rel, text)| locked_handle_fields(rel, text)).collect();
    assert_ratchet(&found, LOCKED_HANDLE_FIELDS, "a handle behind its own lock (use kernel/handle_slot.rs, G-ORBITAL-CORE-469)");
}

fn reads_a_scratch_id_apart(rel: &str, source: &str) -> bool {
    !rel.ends_with("/kernel/session_life.rs")
        && code_lines(source).any(|line| {
            let lower = line.to_ascii_lowercase();
            line.contains("strip_prefix(SCRATCH_PREFIX)")
                || line.contains("strip_prefix(\"scratch-\")")
                || (lower.contains("scratch") && (lower.contains("parse") || lower.contains("is_ascii_digit")))
        })
}

/// A scratch session is known by what `kernel/session_life.rs` recorded, never by taking its id apart.
#[test]
fn a_scratch_session_is_never_recognised_from_its_id() {
    assert!(reads_a_scratch_id_apart("a.rs", "let d = id.strip_prefix(SCRATCH_PREFIX);"));
    assert!(reads_a_scratch_id_apart("a.rs", "let d = id.strip_prefix(\"scratch-\");"));
    assert!(reads_a_scratch_id_apart("a.rs", "let n: u64 = scratch_digits.parse().ok()?;"));
    assert!(!reads_a_scratch_id_apart("x/kernel/session_life.rs", "let d = id.strip_prefix(SCRATCH_PREFIX);"));
    assert!(!reads_a_scratch_id_apart("a.rs", "self.session_lives.scratch_dropped(session)"));
    let found: Vec<String> =
        sources_under(&[RUNTIME_SRC]).into_iter().filter(|(rel, text)| reads_a_scratch_id_apart(rel, text)).map(|(rel, _)| rel).collect();
    assert!(found.is_empty(), "ask kernel/session_life.rs about a scratch session: {found:?}");
}

/// Direct deserializes in the kernel's production code, past `json_value`'s depth bound (plan 3.16). Shrinks only.
const KERNEL_DIRECT_DESERIALIZE: &[&str] = &[];

fn direct_deserialize(rel: &str, source: &str) -> Option<String> {
    if is_test_file(rel) || rel.ends_with("/json_value.rs") {
        return None;
    }
    let src = non_test(source);
    let n: usize = code_lines(&src)
        .map(|line| ["str", "slice", "value"].iter().map(|k| count(line, &format!("serde_json::from_{k}"))).sum::<usize>())
        .sum();
    (n > 0).then(|| format!("{rel} x{n}"))
}

#[test]
fn no_direct_deserialize_in_the_kernel() {
    assert_eq!(direct_deserialize("a.rs", "let v: T = serde_json::from_value::<T>(x)?;"), Some("a.rs x1".to_string()));
    assert_eq!(direct_deserialize("b.rs", "#[cfg(test)]\nmod t {\n    fn f() { serde_json::from_str(x); }\n}"), None);
    let found: Vec<String> = sources_under(&["orbital-core/crates/runtime/src/kernel"])
        .iter()
        .filter_map(|(rel, text)| direct_deserialize(rel, text))
        .collect();
    assert_ratchet(&found, KERNEL_DIRECT_DESERIALIZE, "use json_value::from_json_*");
}

/// Whether `line` holds `name` as whole identifiers, so `serve_guest_leg_later` is not `serve_guest`.
fn names_identifier(line: &str, name: &str) -> bool {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    line.match_indices(name).any(|(at, _)| !line[..at].ends_with(ident) && !line[at + name.len()..].starts_with(ident))
}

/// The second guest entry paths, removed for one process per guest (pillar 2).
const SECOND_GUEST_PATHS: &[&str] = &["post_guest_start", "post_guest_mount", "dispatch_served", "serve_guest", "GuestSession.served", "fn await_entry"];

fn second_guest_paths(rel: &str, source: &str) -> Vec<String> {
    let mut found: Vec<String> = code_lines(source)
        .flat_map(|line| SECOND_GUEST_PATHS.iter().filter(move |name| names_identifier(line, name)))
        .map(|name| format!("{rel}: {name}"))
        .collect();
    let served_field = code_lines(source)
        .skip_while(|line| !line.contains("struct GuestSession {"))
        .take_while(|line| *line != "}")
        .any(|line| {
            let field = line.trim_start();
            let field = field.strip_prefix("pub(crate) ").or_else(|| field.strip_prefix("pub(super) ")).or_else(|| field.strip_prefix("pub ")).unwrap_or(field);
            field.starts_with("served:")
        });
    if served_field {
        found.push(format!("{rel}: GuestSession field `served`"));
    }
    found
}

#[test]
fn no_second_guest_entry_path_returns() {
    assert_eq!(second_guest_paths("a.rs", "    self.serve_guest(x);"), vec!["a.rs: serve_guest".to_string()]);
    assert_eq!(second_guest_paths("b.rs", "    fn await_entry(&self) {"), vec!["b.rs: fn await_entry".to_string()]);
    assert_eq!(
        second_guest_paths("c.rs", "pub struct GuestSession {\n    pub(crate) served: bool,\n}"),
        vec!["c.rs: GuestSession field `served`".to_string()]
    );
    assert!(second_guest_paths("d.rs", "    crate::kernel::serve_guest_leg_later(s);\n    Ok(fork.served())").is_empty());
    let found: Vec<String> = sources_under(&[RUNTIME_SRC]).iter().flat_map(|(rel, text)| second_guest_paths(rel, text)).collect();
    assert!(found.is_empty(), "a second guest entry path (post to the guest's own process): {found:?}");
}

/// Plan 3.16: no callback runs a reply off its turn.
#[test]
fn then_off_turn_does_not_return() {
    let found: Vec<String> = sources_under(&[RUNTIME_SRC])
        .into_iter()
        .filter(|(_, text)| code_lines(text).any(|line| names_identifier(line, "fn then_off_turn")))
        .map(|(rel, _)| rel)
        .collect();
    assert!(found.is_empty(), "then_off_turn runs a reply outside its owner's turn (park and resume): {found:?}");
}

/// Tokens that start a thread or make a channel or Condvar: a second scheduler beside `kernel/scheduler` (pillar 2).
const SECOND_SCHEDULER_TOKENS: &[&str] = &["thread::spawn(", "mpsc::channel(", "mpsc::sync_channel(", "Condvar::new("];

/// The threads, channels and Condvars outside the scheduler and the OS host that exist today. Shrinks only.
const SECOND_SCHEDULERS: &[&str] = &[
    // the live feed's socket reader thread
    "orbital-core/crates/runtime/src/client/http.rs: thread::spawn( x1",
    // the channel carrying that reader's frames to the `LiveFeed`
    "orbital-core/crates/runtime/src/client/http.rs: mpsc::channel( x1",
    // `CallSlot::ready`, which a caller's thread blocks on for a call's reply
];

fn second_schedulers(rel: &str, source: &str) -> Vec<String> {
    if rel.contains("/runtime/src/kernel/scheduler/") || rel.contains("/runtime/src/host/os_host/") || is_test_file(rel) {
        return Vec::new();
    }
    let src = non_test(source);
    SECOND_SCHEDULER_TOKENS
        .iter()
        .filter_map(|token| {
            let n = src.lines().filter(|line| !line.trim_start().starts_with("//") && line.contains(token)).count();
            (n > 0).then(|| format!("{rel}: {token} x{n}"))
        })
        .collect()
}

#[test]
fn second_schedulers_flags_a_spawn_and_passes_the_scheduler_and_a_test_block() {
    assert_eq!(second_schedulers("a.rs", "std::thread::spawn(move || run());"), vec!["a.rs: thread::spawn( x1".to_string()]);
    assert!(second_schedulers("c/runtime/src/kernel/scheduler/pool.rs", "std::thread::spawn(f);").is_empty());
    assert!(second_schedulers("b.rs", "#[cfg(all(test, unix))]\nmod t {\n    fn f() { std::thread::spawn(g); }\n}").is_empty());
}

#[test]
fn no_thread_channel_or_condvar_outside_the_scheduler() {
    fn walk(dir: &Path, crates: &Path, out: &mut Vec<String>) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let rel = path.strip_prefix(crates).unwrap().to_string_lossy().replace('\\', "/");
            if path.is_dir() {
                if path.file_name().and_then(|n| n.to_str()) != Some("tests") {
                    walk(&path, crates, out);
                }
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs") && !is_test_file(&rel) {
                out.extend(second_schedulers(&rel, &fs::read_to_string(&path).unwrap_or_default()));
            }
        }
    }
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("crates dir").to_path_buf();
    let mut found = Vec::new();
    for layer in ["base", "eval", "runtime", "tier", "codegen"] {
        walk(&crates.join(format!("orbital-core/crates/{layer}/src")), &crates, &mut found);
    }
    let unlisted: Vec<&String> = found.iter().filter(|f| !SECOND_SCHEDULERS.contains(&f.as_str())).collect();
    assert!(unlisted.is_empty(), "a second scheduler (give the work to the kernel scheduler): {unlisted:?}");
    let stale: Vec<&&str> = SECOND_SCHEDULERS.iter().filter(|r| !found.iter().any(|f| f == **r)).collect();
    assert!(stale.is_empty(), "no longer there, delete from SECOND_SCHEDULERS: {stale:?}");
}

const SHELL_RUNTIME_SRC: &str = "orbital-shell-rust/runtime/src";

/// Files under `dirs` whose production code has a line `banned` matches.
fn banned_in(dirs: &[&str], banned: impl Fn(&str, &str) -> bool) -> Vec<String> {
    sources_under(dirs)
        .into_iter()
        .filter(|(rel, text)| code_lines(&non_test(text)).any(|line| banned(rel, line)))
        .map(|(rel, _)| rel)
        .collect()
}

/// Pillar 2: only the kernel scheduler knows what waits; no host condition count.
#[test]
fn no_host_condition_count_returns() {
    let found = banned_in(&[RUNTIME_SRC, SHELL_RUNTIME_SRC], |_, line| line.contains("fn parked_in("));
    assert!(found.is_empty(), "`parked_in` counts waits beside the scheduler: {found:?}");
}

/// Pillar 3: admission is the kernel's decision, never a shell gate.
#[test]
fn no_shell_made_admission_gate_returns() {
    let found = banned_in(&[SHELL_RUNTIME_SRC], |_, line| line.contains("after_pending_end"));
    assert!(found.is_empty(), "a shell admits or holds work itself: {found:?}");
}

/// EXEC-BOUND (one implementation): the owed-reply drop guard is the kernel's alone.
#[test]
fn no_shell_copy_of_the_owed_drop_guard() {
    let found = banned_in(&[SHELL_RUNTIME_SRC], |_, line| line.contains("struct Owed<"));
    assert!(found.is_empty(), "a second owed drop guard in the shell: {found:?}");
}

/// EXEC-BOUND (broken state is never read as empty): a failed secret read is not an absent secret.
#[test]
fn no_shell_secret_failure_is_read_as_absent() {
    let found = banned_in(&[SHELL_RUNTIME_SRC], |_, line| {
        line.split_once(".secret(").is_some_and(|(_, rest)| rest.contains(".ok().flatten()"))
    });
    assert!(found.is_empty(), "return the secret store's error: {found:?}");
}

/// Pillar 1: mailbox order belongs to the owner; only the owners' mailbox, parked, host-ask and host-door modules deposit at the front.
#[test]
fn only_owners_deposits_at_the_front() {
    let found = banned_in(&[RUNTIME_SRC, SHELL_RUNTIME_SRC], |rel, line| {
        !["/kernel/owners/mailbox.rs", "/kernel/owners/parked.rs", "/kernel/owners/host_asks.rs", "/kernel/owners/host_door.rs"].iter().any(|f| rel.ends_with(f)) && line.contains("Deposit::Front")
    });
    assert!(found.is_empty(), "a front deposit outside the mailbox's owner: {found:?}");
}

fn host_made_lineage_condition(rel: &str, line: &str) -> bool {
    (rel.ends_with("/kernel/mount_barrier.rs") && line.contains("Fn(usize"))
        || (rel.starts_with(SHELL_RUNTIME_SRC) && (line.contains("open <=") || line.contains("open() <=")))
}

/// Pillar 3: a lineage waits on a kernel-named `Until`, never on a host-made condition.
#[test]
fn no_host_made_lineage_condition_returns() {
    assert!(host_made_lineage_condition("x/kernel/mount_barrier.rs", "pub fn when(&self, ready: impl Fn(usize) -> bool, wake: Wake) {"));
    assert!(host_made_lineage_condition("orbital-shell-rust/runtime/src/runtime.rs", "if open <= held {"));
    assert!(!host_made_lineage_condition("x/kernel/mount_barrier.rs", "pub fn when(&self, until: Until, wake: Wake) {"));
    let found = banned_in(&[RUNTIME_SRC, SHELL_RUNTIME_SRC], host_made_lineage_condition);
    assert!(found.is_empty(), "name the condition in the kernel (`Until`): {found:?}");
}

/// Names the TypeScript shell dropped because it walked the program or decided for the kernel.
const DELETED_SHELL_WEB: &[&str] = &[
    "getAllPages", "isInlineOrbital", "isInlinePage", "buildOrbitalsByTrait", "loadLazyPage", "pagePathToOrbital",
    "collectTraitRefsFromEffects", "collectTraitRefsFromValue", "localFallbackTimeoutMs", "useQuerySingleton",
    "parseQueryBinding", "substituteLambdaBindings", "evaluateStandaloneCalls", "credentialModeFromEnv",
    "_targetTrait", "_activeTraits", "lazyPath", "useTraitListens", "SEGMENT_ENCODERS", "requestedScope",
];

fn deleted_shell_web_mechanism(line: &str) -> Option<&'static str> {
    DELETED_SHELL_WEB.iter().copied().find(|name| names_identifier(line, name))
}

fn typescript_shell_hits(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let file = entry.file_name();
        let file = file.to_string_lossy();
        if path.is_dir() {
            if !matches!(file.as_ref(), "node_modules" | "dist" | "target" | "test" | "tests" | "__tests__") {
                found.extend(typescript_shell_hits(&path));
            }
        } else if (file.ends_with(".ts") || file.ends_with(".tsx")) && !file.contains(".test.") {
            let text = fs::read_to_string(&path).unwrap_or_default();
            found.extend(code_lines(&text).filter_map(deleted_shell_web_mechanism).map(|name| format!("{}: {name}", path.display())));
        }
    }
    found
}

/// A mechanism deleted for the three pillars that `line` brings back.
fn deleted_mechanism(rel: &str, line: &str) -> Option<&'static str> {
    let shell = rel.starts_with(SHELL_RUNTIME_SRC);
    let kernel = rel.contains("/kernel/") || rel.ends_with("/kernel.rs");
    let code = line.trim_start();
    [
        (
            "Turn derefs to the kernel",
            kernel && code.starts_with("impl") && code.split_once("Deref for ").is_some_and(|(_, of)| names_identifier(of, "Turn")),
        ),
        ("Deref target RuntimeKernel", kernel && code.starts_with("type Target") && names_identifier(code, "RuntimeKernel")),
        ("fn callee_asks_host", kernel && names_identifier(line, "fn callee_asks_host")),
        ("fn callee_requests", kernel && names_identifier(line, "fn callee_requests")),
        ("fn answer_callee", kernel && names_identifier(line, "fn answer_callee")),
        ("fn wait_posted", kernel && names_identifier(line, "fn wait_posted")),
        ("HostWait", kernel && (names_identifier(line, "enum HostWait") || names_identifier(line, "struct HostWait"))),
        (
            "serve_queue_until outside the scheduler",
            kernel && !rel.contains("/kernel/scheduler/") && names_identifier(line, "serve_queue_until"),
        ),
        // a commit into a hosted guest parks, so the kernel makes no now-form guest work
        ("GuestWorkOnce::of", kernel && names_identifier(line, "GuestWorkOnce::of")),
        ("OsReads::AnswererReads", names_identifier(line, "AnswererReads")),
        ("fn call_unit", names_identifier(line, "fn call_unit")),
        ("PendingCall::wait", names_identifier(line, "PendingCall::wait")),
        ("shell fn tick_answer", shell && names_identifier(line, "fn tick_answer")),
        ("fn replay_hostless", names_identifier(line, "fn replay_hostless")),
        ("answer_store_ask_here", names_identifier(line, "answer_store_ask_here")),
        ("kernel-wide client_run slot", line.contains(".client_run") || (names_identifier(line, "client_run:") && line.contains("Mutex<"))),
        ("OnIdle::Block outside the scheduler", !rel.contains("/kernel/scheduler/") && line.contains("OnIdle::Block")),
        ("RouteFacts", names_identifier(line, "RouteFacts")),
        (
            "wait_in_place outside host_wait",
            line.contains("pub(crate) fn wait_in_place(")
                || line.contains("pub fn wait_in_place(")
                || (!rel.ends_with("/kernel/scheduler/host_wait.rs") && line.contains("fn wait_in_place("))
                || (!rel.contains("/kernel/scheduler/") && line.contains("wait_in_place(")),
        ),
        ("fn partition_later", names_identifier(line, "fn partition_later")),
        ("fn run_entry_later", names_identifier(line, "fn run_entry_later")),
        ("fn answer_in_due_order", names_identifier(line, "fn answer_in_due_order")),
        ("end_session_now without its reply", line.contains("end_session_now(&session)")),
        ("kernel releases live items", rel.ends_with("/kernel/dispatch_own.rs") && line.contains("live_release(")),
        (
            "abandoned flight releases one entry",
            rel.ends_with("/kernel/here_runner.rs") && line.contains("take_asked(token, |_| true).is_some()"),
        ),
        ("WakeOnEnd: woke every mailbox at a dispatch's end", names_identifier(line, "WakeOnEnd")),
        ("wake_postponed: walked every live mailbox", names_identifier(line, "wake_postponed")),
        ("held_seen: a mailbox field", names_identifier(line, "held_seen")),
        ("still_who_ran: compared who ran with the tab's identity", names_identifier(line, "still_who_ran")),
        ("LoadCheck::Off: skipped the load check", names_identifier(line, "LoadCheck::Off")),
        ("fn bind_held: a membership read that dropped a failure", names_identifier(line, "fn bind_held")),
        ("fn base_for: a path helper of the file gate", names_identifier(line, "fn base_for")),
        ("relay_tick: the tick relay", names_identifier(line, "relay_tick") || names_identifier(line, "relayTick")),
        ("max_entities_per_collection: a limit nothing enforced", names_identifier(line, "max_entities_per_collection")),
        ("enable_event_history: a switch nothing read", names_identifier(line, "enable_event_history")),
        ("max_event_history: a limit nothing enforced", names_identifier(line, "max_event_history")),
        ("shell tick_pass over an instant: a host's own tick pass", shell && line.contains("fn tick_pass(&self, now_ms")),
        ("fn tick_pass_ran: a host's own tick pass", names_identifier(line, "fn tick_pass_ran")),
        ("boot set read beside program_wide", kernel && !rel.ends_with("/kernel/viewer_scope.rs") && line.contains("program().boot_traits")),
        ("pool-wide asking turns: a park is its own process's record", line.contains("Vec<Asker>")),
        ("ParkedTurns: the pool-wide table of parked turns", names_identifier(line, "ParkedTurns")),
        ("RowAskers: a shared table of who asked for a row", names_identifier(line, "RowAskers") || names_identifier(line, "row_askers")),
        ("fn tick_schedulers: a tick's process worked out at run time", names_identifier(line, "tick_schedulers")),
        ("GUEST_VIEWER: a viewer the kernel invented for a guest", names_identifier(line, "GUEST_VIEWER")),
        ("request_locales: a shared table of each session's locale", names_identifier(line, "request_locales")),
        ("fn each_identity_mut: one write swept every session's record", names_identifier(line, "each_identity_mut")),
        (
            "session ends judged from a pass over every mailbox",
            ["sessions_with_mail", "sessions_with_owner_mail", "sessions_with_parked_turns", "quiet_now"].iter().any(|n| names_identifier(line, n)),
        ),
        ("DispatchVisits: a digest of every step that nothing read", names_identifier(line, "DispatchVisits") || names_identifier(line, "visit_digest")),
        ("fn deliver_to_listeners: the client leg delivered beside the mailbox", names_identifier(line, "deliver_to_listeners")),
        ("seed writer: a step admitted past policy for writing seeds", names_identifier(line, "step_is_seed_writer") || names_identifier(line, "set_seed_writer")),
        ("StoreCalls: one shared table of every driver's open asks", ["StoreCalls", "send_in_turn", "declare_serial", "declare_max_open"].iter().any(|name| names_identifier(line, name))),
        ("end_store_call: an asker closed the process of its store ask", ["end_store_call", "end_asking_frame", "fail_driver_pass"].iter().any(|name| names_identifier(line, name))),
    ]
    .into_iter()
    .find_map(|(name, hit)| hit.then_some(name))
}

#[test]
fn no_deleted_mechanism_returns() {
    let shell = "orbital-shell-rust/runtime/src/runtime.rs";
    for (rel, line, name) in [
        ("x/kernel/inbound.rs", "        session.filter(|_| !self.program().boot_traits.contains(&route.trait_name))", "boot set read beside program_wide"),
        ("x/kernel/dispatch_run/drive.rs", "        let boot = self.kernel().program().boot_traits.clone();", "boot set read beside program_wide"),
        ("a.rs", "    fn call_unit(&self) {", "fn call_unit"),
        ("x/kernel/a.rs", "    if os == OsReads::AnswererReads {", "OsReads::AnswererReads"),
        ("a.rs", "    PendingCall::wait(pending)", "PendingCall::wait"),
        (shell, "    fn tick_answer(&self) {", "shell fn tick_answer"),
        ("a.rs", "    fn replay_hostless(", "fn replay_hostless"),
        ("a.rs", "    self.answer_store_ask_here(&ask);", "answer_store_ask_here"),
        ("a.rs", "    *self.introspect.client_run.lock() = None;", "kernel-wide client_run slot"),
        ("a.rs", "    client_run: Mutex<Option<u8>>,", "kernel-wide client_run slot"),
        ("a.rs", "    OnIdle::Block(block)", "OnIdle::Block outside the scheduler"),
        ("a.rs", "    route: Option<Arc<RouteFacts>>,", "RouteFacts"),
        ("a.rs", "    wait_in_place(Some(pool), what, ready, block)", "wait_in_place outside host_wait"),
        ("x/kernel/scheduler/host_wait.rs", "pub(crate) fn wait_in_place(", "wait_in_place outside host_wait"),
        ("a.rs", "    fn partition_later(&self) {", "fn partition_later"),
        ("a.rs", "    fn run_entry_later(&self) {", "fn run_entry_later"),
        ("a.rs", "    fn answer_in_due_order(&self) {", "fn answer_in_due_order"),
        ("a.rs", "    kernel.end_session_now(&session)", "end_session_now without its reply"),
        ("x/kernel/dispatch_own.rs", "    kernel.live_release(item)", "kernel releases live items"),
        ("x/kernel/here_runner.rs", "    self.take_asked(token, |_| true).is_some()", "abandoned flight releases one entry"),
        ("x/kernel/viewer_scope/turn.rs", "impl std::ops::Deref for Turn<'_> {", "Turn derefs to the kernel"),
        ("x/kernel.rs", "impl<'k> Deref for crate::kernel::Turn<'k> {", "Turn derefs to the kernel"),
        ("x/kernel/a.rs", "    type Target = RuntimeKernel;", "Deref target RuntimeKernel"),
        ("x/kernel/here_runner.rs", "    pub(crate) fn callee_asks_host(&self) {", "fn callee_asks_host"),
        ("x/kernel/here_runner.rs", "    pub(crate) fn callee_requests(&self) {", "fn callee_requests"),
        ("x/kernel/here_runner.rs", "    pub(crate) fn answer_callee(&self) {", "fn answer_callee"),
        ("x/kernel/here_runner.rs", "    pub(crate) fn wait_posted(&self) {", "fn wait_posted"),
        ("x/kernel/viewer_dispatch.rs", "pub enum HostWait {", "HostWait"),
        ("x/kernel/viewer_dispatch.rs", "struct HostWait;", "HostWait"),
        ("x/kernel/dispatch_run.rs", "    super::scheduler::serve::serve_queue_until(q, &r, idle);", "serve_queue_until outside the scheduler"),
        ("x/kernel/kernel_introspect.rs", "    crate::resumable::GuestWorkOnce::of(Box::new(run))", "GuestWorkOnce::of"),
        ("a.rs", "    let _wake = WakeOnEnd(self);", "WakeOnEnd: woke every mailbox at a dispatch's end"),
        ("a.rs", "    self.wake_postponed();", "wake_postponed: walked every live mailbox"),
        ("a.rs", "    held_seen: u64,", "held_seen: a mailbox field"),
        ("a.rs", "    if self.still_who_ran(who) {", "still_who_ran: compared who ran with the tab's identity"),
        ("a.rs", "    load_check: LoadCheck::Off,", "LoadCheck::Off: skipped the load check"),
        ("a.rs", "    fn bind_held<'a>(&self) {", "fn bind_held: a membership read that dropped a failure"),
        ("a.rs", "    fn base_for(&self) {", "fn base_for: a path helper of the file gate"),
        ("a.rs", "    self.relay_tick(tick);", "relay_tick: the tick relay"),
        ("a.rs", "    pub max_entities_per_collection: usize,", "max_entities_per_collection: a limit nothing enforced"),
        ("a.rs", "    pub enable_event_history: bool,", "enable_event_history: a switch nothing read"),
        ("a.rs", "    pub max_event_history: usize,", "max_event_history: a limit nothing enforced"),
        (shell, "    pub fn tick_pass(&self, now_ms: u64, calendar: orbital_core::Calendar) {", "shell tick_pass over an instant: a host's own tick pass"),
        (shell, "    pub fn tick_pass_ran(&self, now_ms: u64) {", "fn tick_pass_ran: a host's own tick pass"),
        ("a.rs", "    askers: Mutex<Vec<Asker>>,", "pool-wide asking turns: a park is its own process's record"),
        ("a.rs", "    parked: ParkedTurns,", "ParkedTurns: the pool-wide table of parked turns"),
        ("a.rs", "    row_askers: Arc<RwLock<RowAskers>>,", "RowAskers: a shared table of who asked for a row"),
        ("a.rs", "    self.kernel().tick_schedulers(trait_name)", "fn tick_schedulers: a tick's process worked out at run time"),
        ("a.rs", "const GUEST_VIEWER: &str = \"guest-viewer\";", "GUEST_VIEWER: a viewer the kernel invented for a guest"),
        ("a.rs", "    request_locales: Mutex<HashMap<String, Arc<str>>>,", "request_locales: a shared table of each session's locale"),
        ("a.rs", "    pub(super) fn each_identity_mut(&self) {", "fn each_identity_mut: one write swept every session's record"),
        ("a.rs", "    fn sessions_with_mail(&self) {", "session ends judged from a pass over every mailbox"),
        ("a.rs", "    visits: DispatchVisits,", "DispatchVisits: a digest of every step that nothing read"),
        ("a.rs", "    self.deliver_to_listeners(emitted, true)", "fn deliver_to_listeners: the client leg delivered beside the mailbox"),
        ("a.rs", "    fn step_is_seed_writer(&self) {", "seed writer: a step admitted past policy for writing seeds"),
        ("a.rs", "    store_calls: StoreCalls,", "StoreCalls: one shared table of every driver's open asks"),
        ("a.rs", "    pub(crate) fn send_in_turn(&self, key: &str) {", "StoreCalls: one shared table of every driver's open asks"),
        ("a.rs", "    self.store_calls.declare_serial(entity_type, serial);", "StoreCalls: one shared table of every driver's open asks"),
        ("a.rs", "    self.store_calls.declare_max_open(driver, max_open);", "StoreCalls: one shared table of every driver's open asks"),
        ("a.rs", "    self.end_store_call(&ask.key);", "end_store_call: an asker closed the process of its store ask"),
        ("a.rs", "    fn end_asking_frame(&self, parked: &DispatchContinuation) {", "end_store_call: an asker closed the process of its store ask"),
        ("a.rs", "    self.fail_driver_pass(&call, down);", "end_store_call: an asker closed the process of its store ask"),
    ] {
        assert_eq!(deleted_mechanism(rel, line), Some(name), "{line}");
    }
    assert_eq!(deleted_mechanism("x/kernel/owners/clock_submit.rs", "fn tick_answer(t: String) -> Value {"), None);
    assert_eq!(deleted_mechanism("a.rs", "    fn send_unit_call(&self) { let client_run = true; }"), None);
    for (rel, line) in [
        ("x/kernel/a.rs", "impl Deref for TurnFrame<'_> {"),
        ("x/kernel/a.rs", "    type Target = KernelState;"),
        ("x/kernel/a.rs", "    turn.kernel().send(x);"),
        ("x/kernel/scheduler/serve.rs", "pub(crate) fn serve_queue_until("),
        ("x/kernel/a.rs", "    crate::resumable::GuestWorkOnce::own(start)"),
        ("orbital-shell-rust/runtime/src/runtime.rs", "    fn tick_pass(&self) -> Result<DispatchOutcomes, String> {"),
    ] {
        assert_eq!(deleted_mechanism(rel, line), None, "{line}");
    }
    let found: Vec<String> = sources_under(&[RUNTIME_SRC, SHELL_RUNTIME_SRC])
        .iter()
        .flat_map(|(rel, text)| {
            code_lines(&non_test(text))
                .filter_map(|line| deleted_mechanism(rel, line).map(|name| format!("{rel}: {name}")))
                .collect::<Vec<_>>()
        })
        .collect();
    assert!(found.is_empty(), "a deleted mechanism is back: {found:?}");
    // later work joins through `LaterJoin`; `start_later` itself stays on the answering hosts
    assert!(item_has("impl HostParked {\n    pub(crate) fn start_later(self) {}\n}", "impl HostParked {", "fn start_later("));
    assert!(!item_has("impl HostParked {\n}\nfn start_later() {}", "impl HostParked {", "fn start_later("));
    for (rel, text) in sources_under(&[RUNTIME_SRC]) {
        assert!(!item_has(&text, "impl HostParked {", "fn start_later("), "{rel}: HostParked::start_later is back (join through `LaterJoin`)");
    }
    for (rel, text) in sources_under(&[SHELL_RUNTIME_SRC]) {
        assert!(!item_has(&text, "fn hold_for_lolo", "lolo_ticks.is_some()"), "{rel}: hold_for_lolo routes due ticks by `lolo_ticks`");
    }
    // the TypeScript shell: walkers, evaluators and decisions that are the kernel's
    for (line, name) in [
        ("const pages = getAllPages(schema);", "getAllPages"),
        ("if (isInlineOrbital(o)) {", "isInlineOrbital"),
        ("if (isInlinePage(p)) {", "isInlinePage"),
        ("const by = buildOrbitalsByTrait(schema);", "buildOrbitalsByTrait"),
        ("await loadLazyPage(path);", "loadLazyPage"),
        ("const o = pagePathToOrbital.get(path);", "pagePathToOrbital"),
        ("collectTraitRefsFromEffects(effects, refs);", "collectTraitRefsFromEffects"),
        ("collectTraitRefsFromValue(value, refs);", "collectTraitRefsFromValue"),
        ("localFallbackTimeoutMs?: number;", "localFallbackTimeoutMs"),
        ("const rows = useQuerySingleton(entity);", "useQuerySingleton"),
        ("const q = parseQueryBinding(text);", "parseQueryBinding"),
        ("const body = substituteLambdaBindings(expr, scope);", "substituteLambdaBindings"),
        ("const v = evaluateStandaloneCalls(expr);", "evaluateStandaloneCalls"),
        ("const mode = credentialModeFromEnv();", "credentialModeFromEnv"),
        ("payload._targetTrait = name;", "_targetTrait"),
        ("payload._activeTraits = active;", "_activeTraits"),
        ("const file = lazyPath(orbital);", "lazyPath"),
        ("useTraitListens(bindings);", "useTraitListens"),
        ("const e = SEGMENT_ENCODERS[kind];", "SEGMENT_ENCODERS"),
        ("const s = requestedScope(req);", "requestedScope"),
    ] {
        assert_eq!(deleted_shell_web_mechanism(line), Some(name), "{line}");
    }
    assert_eq!(deleted_shell_web_mechanism("const all = getAllPagesCount;"), None);
    let found = typescript_shell_hits(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../orbital-shell-typescript"));
    assert!(found.is_empty(), "a deleted shell mechanism is back: {found:?}");
}

/// Whether the item opened by a line holding `opener`, up to the closing brace at that line's indent, has a line `banned` matches.
fn item_has(source: &str, opener: &str, banned: &str) -> bool {
    let mut close: Option<String> = None;
    for line in code_lines(source) {
        match &close {
            None if line.contains(opener) => {
                close = Some(format!("{}}}", &line[..line.len() - line.trim_start().len()]));
            }
            None => {}
            Some(end) if line == end => close = None,
            Some(_) if line.contains(banned) => return true,
            Some(_) => {}
        }
    }
    false
}

/// A caller parks on a sent call and reads it once landed; and whether an effect was settled as it ran is decided for every
/// effect by name, so a new one cannot inherit an answer.
#[test]
fn no_waiting_pending_call_and_no_catch_all_in_resolved_when_run() {
    assert!(item_has("impl PendingCall {\n    fn wait(self) {}\n}", "impl PendingCall {", "fn wait("));
    assert!(!item_has("impl PendingCall {\n}\nfn wait(self) {}", "impl PendingCall {", "fn wait("));
    assert!(item_has("fn resolved_when_run(e: &Effect) -> bool {\n    match e {\n        _ => true,\n    }\n}", "fn resolved_when_run", "_ =>"));
    assert!(!item_has("fn resolved_when_run() {\n}\nfn f() {\n    _ => 1\n}", "fn resolved_when_run", "_ =>"));
    let files = sources_under(&[RUNTIME_SRC]);
    assert!(files.iter().any(|(_, text)| text.contains("impl PendingCall {")), "PendingCall moved: move this wall with it");
    assert!(files.iter().any(|(_, text)| text.contains("fn resolved_when_run")), "resolved_when_run moved: move this wall with it");
    for (rel, text) in &files {
        assert!(!item_has(text, "impl PendingCall {", "fn wait("), "{rel}: PendingCall waits (park and resume)");
        assert!(!item_has(text, "fn resolved_when_run", "_ =>"), "{rel}: resolved_when_run has a catch-all arm");
    }
}

/// Code kept alive on wasm32 only by an `allow(dead_code)`. Shrinks only.
const WASM_DEAD_CODE: &[&str] = &[
    "orbital-core/crates/runtime/src/kernel/owners.rs x1",
    "orbital-core/crates/runtime/src/kernel/owners/host_door.rs x1",
];

fn wasm_dead_code(rel: &str, source: &str) -> Option<String> {
    let n = code_lines(source).filter(|line| line.contains("cfg_attr(target_arch = \"wasm32\", allow(dead_code))")).count();
    (n > 0).then(|| format!("{rel} x{n}"))
}

#[test]
fn no_new_dead_code_allowed_on_wasm() {
    assert_eq!(wasm_dead_code("a.rs", "#[cfg_attr(target_arch = \"wasm32\", allow(dead_code))]"), Some("a.rs x1".to_string()));
    let found: Vec<String> = sources_under(&[RUNTIME_SRC]).iter().filter_map(|(rel, text)| wasm_dead_code(rel, text)).collect();
    assert_ratchet(&found, WASM_DEAD_CODE, "gate the item to the targets that use it");
}

fn says_guard_failed(rel: &str, line: &str) -> bool {
    !rel.contains("/tests/") && line.to_ascii_lowercase().contains("guard failed")
}

/// A step that does not fire carries a structured rejection, never `guard failed` text to build or match.
#[test]
fn a_step_that_does_not_fire_is_never_told_by_text() {
    assert!(says_guard_failed("a.rs", "if error == \"Guard failed\" {"));
    assert!(!says_guard_failed("a.rs", "response.guard_failed = None;"));
    let found = banned_in(&[RUNTIME_SRC, "orbital-shell-rust"], says_guard_failed);
    assert!(found.is_empty(), "carry the structured rejection: {found:?}");
}

/// Lines that box a closure outside a `#[cfg(test)]` item or the test module.
fn boxed_closures(source: &str) -> usize {
    let production = source.split_once("#[cfg(test)]\nmod ").map_or(source, |(before, _)| before);
    let mut previous = "";
    let mut n = 0;
    for line in code_lines(production) {
        if line.contains("Box<dyn Fn") && previous.trim() != "#[cfg(test)]" {
            n += 1;
        }
        previous = line;
    }
    n
}

/// Pillar 2: a timer entry is plain data naming what to deliver, never a stored closure.
#[test]
fn a_timer_entry_is_plain_data() {
    assert_eq!(boxed_closures("enum Timer {\n    Run(Box<dyn FnOnce() + Send>),\n}"), 1);
    assert_eq!(boxed_closures("enum Timer {\n    #[cfg(test)]\n    Test(Box<dyn FnOnce() + Send>),\n}"), 0);
    const CLOCK: &str = "orbital-core/crates/runtime/src/kernel/scheduler/clock.rs";
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(CLOCK);
    let source = fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    assert_eq!(boxed_closures(&source), 0, "{CLOCK}: a timer entry stores a closure");
}

fn discards_a_read(_rel: &str, line: &str) -> bool {
    line.trim_start().starts_with("let _ = ") && ["apply_read_access", "walk(", "scan("].iter().any(|call| line.contains(call))
}

/// EXEC-BOUND (broken state is never read as empty): a failed read or walk is never discarded.
#[test]
fn a_failed_read_or_walk_is_never_discarded() {
    assert!(discards_a_read("a.rs", "    let _ = store.scan(table);"));
    assert!(!discards_a_read("a.rs", "    let rows = store.scan(table)?;"));
    let found = banned_in(&[RUNTIME_SRC], discards_a_read);
    assert!(found.is_empty(), "return the failure: {found:?}");
}

/// The text of one file under `crates/`; a moved file fails its wall rather than passing it.
fn crate_file(rel: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(rel);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// [`site_counts`] over one file's production code.
fn file_sites(rel: &str, tokens: &[&str]) -> Vec<String> {
    site_counts(rel, &non_test(&crate_file(rel)), tokens)
}

/// [`site_counts`] over the production code under `dirs`.
fn dir_sites(dirs: &[&str], tokens: &[&str]) -> Vec<String> {
    sources_under(dirs).iter().flat_map(|(rel, text)| site_counts(rel, &non_test(text), tokens)).collect()
}

/// G-ORBITAL-CORE-431: the kv store has one writer; no stamp guesses at another one from mtime and length.
#[test]
fn g_orbital_core_431_the_kv_store_reads_no_file_stamp() {
    let found = dir_sites(&["orbital-core/crates/runtime/src/host"], &["FileStamp"]);
    assert!(found.is_empty(), "the kernel is the store's one writer: {found:?}");
    let found = file_sites("orbital-core/crates/runtime/src/host/kv_host.rs", &[".modified()"]);
    assert!(found.is_empty(), "the kernel is the store's one writer: {found:?}");
}

/// G-ORBITAL-CORE-436: a serialize failure in the held-bytes meter is returned, never counted as 0 bytes.
#[test]
fn g_orbital_core_436_the_held_bytes_meter_returns_a_serialize_failure() {
    const HELD: &str = "orbital-core/crates/base/src/program/held.rs";
    let found = file_sites(HELD, &["unwrap_or", "map_or(", ".ok()"]);
    assert!(found.is_empty(), "return the failure: {found:?}");
    assert_eq!(
        file_sites(HELD, &["typed: &T) -> Result<(), serde_json::Error>"]).len(),
        1,
        "HeldBytes::serialized returns its failure"
    );
}

/// G-ORBITAL-CORE-437: the kernel has one build; no `test-support` feature forks it.
#[test]
fn g_orbital_core_437_no_test_support_feature_forks_the_kernel_build() {
    for manifest in [
        "orbital-core/crates/base/Cargo.toml",
        "orbital-core/crates/eval/Cargo.toml",
        "orbital-core/crates/runtime/Cargo.toml",
        "orbital-core/crates/tier/Cargo.toml",
        "orbital-core/crates/codegen/Cargo.toml",
    ] {
        assert!(!crate_file(manifest).contains("test-support"), "{manifest}: a test-only feature forks the kernel build");
    }
    let found = dir_sites(&["orbital-core/crates"], &["feature = \"test-support\"", "TurnSteps"]);
    assert!(found.is_empty(), "gate test helpers behind cfg(test): {found:?}");
}

/// G-ORBITAL-CORE-438: base has one value-slot walk (`walk_value_slots`) and one met-before guard (`def_refs::seen_before`).
#[test]
fn g_orbital_core_438_base_walks_value_slots_in_one_place() {
    const BASE: &str = "orbital-core/crates/base/src";
    let walks: Vec<String> = dir_sites(&[BASE], &[".value_source_slots("])
        .into_iter()
        .filter(|f| !f.starts_with("orbital-core/crates/base/src/program/schema/sexpr/"))
        .collect();
    assert!(walks.is_empty(), "walk value slots with SExpression::walk_value_slots: {walks:?}");
    let guards: Vec<String> = dir_sites(&[BASE], &["|| crate::def_refs::tallied_before(", "|| tallied_before("])
        .into_iter()
        .filter(|f| !f.starts_with("orbital-core/crates/base/src/program/def_refs.rs:"))
        .collect();
    assert!(guards.is_empty(), "ask def_refs::seen_before: {guards:?}");
}

/// G-ORBITAL-CORE-444: the linear local, the literal map callback, the control-fired insert and the binding test have one spelling.
#[test]
fn g_orbital_core_444_eval_helpers_are_not_respelled() {
    let context = crate_file("orbital-core/crates/eval/src/evaluator/context.rs");
    assert!(item_has(&context, "pub fn set_linear_local(", "self.set_counted_local("), "set_linear_local delegates");
    assert!(!item_has(&context, "pub fn set_linear_local(", "own_frame()"), "set_linear_local repeats set_counted_local");
    let mut found = dir_sites(&["orbital-core/crates/eval/src/type_scope"], &["\"array/map\" | \"array/pmap\"", "by_control.insert("]);
    found.sort();
    assert_eq!(
        found,
        vec![
            "orbital-core/crates/eval/src/type_scope/callback_kinds.rs: \"array/map\" | \"array/pmap\" x1".to_string(),
            "orbital-core/crates/eval/src/type_scope/fired_events.rs: by_control.insert( x1".to_string(),
        ],
        "use literal_map_callback and insert_control_leaves"
    );
    let found = file_sites("orbital-core/crates/eval/src/type_scope/fired_events.rs", &["if s.starts_with('@')"]);
    assert!(found.is_empty(), "ask SExpression::is_binding: {found:?}");
}

/// G-ORBITAL-CORE-448: a host reply is checked once, by `settle_against_reply_text`.
#[test]
fn g_orbital_core_448_a_host_reply_is_checked_once() {
    let found = file_sites("orbital-core/crates/runtime/src/kernel/host_contract.rs", &["fn check_reply(", "fn settle("]);
    assert!(found.is_empty(), "a second reply check: {found:?}");
    assert_eq!(
        dir_sites(&[RUNTIME_SRC], &["validate_event_payload_with_types(REPLY_EVENT"]),
        vec!["orbital-core/crates/runtime/src/kernel/host_contract.rs: validate_event_payload_with_types(REPLY_EVENT x1".to_string()]
    );
}

/// G-ORBITAL-CORE-451: one ordered-comparison loop (`ordered_against`), whatever the constant's kind.
#[test]
fn g_orbital_core_451_row_queries_have_one_ordered_comparison_loop() {
    const COMPILE: &str = "orbital-core/crates/runtime/src/stores/row_query/compile.rs";
    let found = dir_sites(&["orbital-core/crates/runtime/src/stores"], &["fn numeric_ordered", "fn text_ordered"]);
    assert!(found.is_empty(), "add a ConstKind to ordered_against: {found:?}");
    assert_eq!(
        dir_sites(&["orbital-core/crates/runtime/src/stores"], &["fn ordered_against(", "\"<\" | \"<=\" | \">\" | \">=\""]),
        vec![
            format!("{COMPILE}: fn ordered_against( x1"),
            format!("{COMPILE}: \"<\" | \"<=\" | \">\" | \">=\" x1"),
        ]
    );
}

/// G-ORBITAL-CORE-456: parameter structs, never an allow over a long parameter list.
#[test]
fn g_orbital_core_456_the_kernel_allows_no_long_parameter_list() {
    let found: Vec<String> = sources_under(&["orbital-core/crates"])
        .iter()
        .flat_map(|(rel, text)| site_counts(rel, text, &["clippy::too_many_arguments"]))
        .collect();
    assert!(found.is_empty(), "take a parameter struct: {found:?}");
}

/// G-ORBITAL-CORE-463: the forwarding `deliver_queued`, the twice-bound `items` guard and the wait inside a gated fs job stay gone.
#[test]
fn g_orbital_core_463_the_deleted_wrapper_guard_and_wait_stay_gone() {
    let found = file_sites("orbital-core/crates/runtime/src/embed/server.rs", &["fn deliver_queued("]);
    assert!(found.is_empty(), "call conclude_queued: {found:?}");
    let found = file_sites("orbital-core/crates/base/src/wire/tab_call.rs", &["as_boxed_or_empty().is_some()"]);
    assert!(found.is_empty(), "bind the items once: {found:?}");
    let found = file_sites("orbital-core/crates/runtime/src/host/os_host/fs/ops.rs", &[".wait()"]);
    assert!(found.is_empty(), "a gated job waits again: {found:?}");
}

/// Whether `line` imports a name under its own spelling (`use a::B as B;`).
fn renames_to_itself(line: &str) -> bool {
    line.trim()
        .strip_prefix("use ")
        .and_then(|l| l.strip_suffix(';'))
        .and_then(|l| l.split_once(" as "))
        .is_some_and(|(path, alias)| path.rsplit("::").next() == Some(alias))
}

/// G-CROSS-1288: the shell cleanups stay done (self renames, `Some(reply.wait())`, caller flags, the millisecond cast,
/// the value import of a type, `notLists`, the wake decode tail, the oracle `ThemeSheet`).
#[test]
fn g_cross_1288_the_shell_copies_and_idioms_stay_removed() {
    assert!(renames_to_itself("use a::b::IconRenderer as IconRenderer;"));
    assert!(!renames_to_itself("use a::b::ToastRenderer as NotificationRenderer;"));
    let register = crate_file("orbital-shell-rust/renderers/tui/src/components/core/register.rs");
    let renames: Vec<&str> = register.lines().filter(|l| renames_to_itself(l)).collect();
    assert!(renames.is_empty(), "drop the rename: {renames:?}");

    for (rel, banned) in [
        ("orbital-shell-rust/runtime/src/runtime.rs", "match Some(reply.wait())"),
        ("orbital-shell-typescript/bridges/node/src/lib.rs", "input: bool, wire: bool"),
        ("orbital-shell-typescript/bridges/node/src/lib.rs", ".max(0.0) as u64"),
        ("orbital-shell-typescript/core/src/builders.ts", "import { type OrbitalValue }"),
        ("orbital-shell-typescript/renderers/web/src/components/core/molecules/DataGrid.tsx", "const notLists = ["),
        ("orbital-shell-typescript/renderers/web/src/components/core/molecules/TableView.tsx", "const notLists = ["),
        ("orbital-shell-typescript/tests/kernel_host.rs", "fn oracle("),
        ("orbital-shell-typescript/tests/kernel_host.rs", "ThemeBlock {"),
    ] {
        assert_eq!(count(&crate_file(rel), banned), 0, "{rel}: `{banned}` is back");
    }
    assert_eq!(
        count(&crate_file("orbital-shell-typescript/runtime/kernel/src/kernel/decode.ts"), "const completions = value['completions'];"),
        1,
        "decodeWake and decodeDriveDue share decodeWakeTail"
    );
}
