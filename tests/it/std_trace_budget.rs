//! EXEC-EVAL-13 on the real std trace recorder: a hop batch folded over a full edge table stays inside a served unit's
//! step budget, which goldens (run under the command line budget) cannot show.

use orbital_core::runtime::config::{HostScheduler, KernelRole};
use orbital_core::runtime::{EntitySource, InMemoryEntityCache, KernelConfig, RuntimeKernel};
use orbital_core::RuntimeEnvironment;
use serde_json::json;
use std::path::Path;
use std::sync::Arc;

fn served_recorder() -> Arc<RuntimeKernel> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../packages/almadar-std/behaviors/lolo/dev/atoms/std-trace-cost.lolo");
    let lowered = orbital_test_support::lower_lolo_file(&path).unwrap_or_else(|e| panic!("lower std-trace-cost: {e}"));
    orbital_compiler::loader::register_source_lowerer(|path, loader, _| orbital_test_support::lower_lolo_file_in(path, loader.reads()));
    let resolved = orbital_compiler::phases::lazy::resolve_program_with_path(lowered, &orbital_compiler::CompilerOptions::from_env(), Some(&path))
        .unwrap_or_else(|e| panic!("std-trace-cost resolves: {e}"))
        .0;
    let store: Arc<dyn EntitySource> = Arc::new(InMemoryEntityCache::new());
    let kernel = RuntimeKernel::new(RuntimeEnvironment::Server, store, KernelConfig::for_role(KernelRole::Served, HostScheduler::CallingThread));
    kernel.register_schema(resolved).unwrap_or_else(|e| panic!("register std-trace-cost: {e:?}"));
    kernel
}

/// Folds `hops` new edges of one full behavior over `behaviors` behaviors of 100 kept edges each; answers the failure,
/// the dropped count and the row count.
fn folded(behaviors: usize, hops: usize) -> (Option<String>, Option<f64>, Option<usize>) {
    let kernel = served_recorder();
    let kept: Vec<serde_json::Value> = (0..behaviors)
        .flat_map(|b| (0..100).map(move |e| (b, e)))
        .map(|(b, e)| {
            let behavior = if b == 0 { "game".to_string() } else { format!("app{b}") };
            json!({ "key": format!("{behavior}|Kept{e}|store|persist"), "side": "server", "behavior": behavior,
                "from": format!("Kept{e}"), "to": "store", "kind": "persist", "count": 1, "totalNs": 1000, "worstNs": 1000,
                "buckets": [1], "failed": 0, "since": "2025-01-01T00:00:00.000Z" })
        })
        .collect();
    let batch: Vec<serde_json::Value> = (0..hops)
        .map(|n| {
            json!({ "seq": n + 1, "op": { "kernel": 1, "n": 9 }, "boot": "b", "kind": "effect",
                "process": { "kind": "program", "ordinal": 0 }, "trait": format!("New{n}"), "event": "SAVED", "name": "persist",
                "tInNs": 1000000, "tOutNs": 1300000, "outcome": "ok", "replay": 0, "declaredBy": { "kind": "none" } })
        })
        .collect();
    let step = |event: &str, payload: serde_json::Value| {
        let payload = orbital_core::json_value::from_json_value(&payload).unwrap();
        orbital_test_support::door::run(&kernel.program_turn(), "OpEdges", None, event, payload)
            .expect(event)
            .into_iter()
            .find(|(t, _)| t == "OpEdges")
            .expect("OpEdges stepped")
            .1
    };
    assert_eq!(step("EDGES_LOAD", json!({ "rows": kept })).failure, None);
    let result = step("HOPS_FOLD", json!({ "behavior": "game", "at": "2025-10-15T12:30:45.678Z", "side": "server", "hops": batch }));
    let entity = result.entity_data.to_value().as_object().cloned().unwrap_or_default();
    (
        result.failure,
        entity.get("dropped").and_then(|d| d.number().ok()),
        entity.get("rows").and_then(|r| r.as_object().map(|rows| rows.len())),
    )
}

#[test]
fn a_hop_batch_over_eight_thousand_kept_edges_folds_inside_the_served_budget() {
    assert_eq!(folded(80, 200), (None, Some(200.0), Some(8001)));
}

#[test]
fn control_the_same_batch_over_one_hundred_kept_edges_folds() {
    assert_eq!(folded(1, 200), (None, Some(200.0), Some(101)));
}
