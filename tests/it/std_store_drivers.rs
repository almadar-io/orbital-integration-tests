//! EXEC-STORE-6 on the real std store drivers: each atom is lowered and resolved, a program entity is bound to it with
//! `@index` paths, and the kernel must read the driver's capabilities from its `RowStoreDriver` trait and want the paths
//! sent (the hand-built drivers of the kernel's own tests declare them on the orbital config instead).

use orbital_core::runtime::{EntitySource, InMemoryEntityCache, KernelConfig, RuntimeKernel};
use orbital_core::{OrbitalSchema, RuntimeEnvironment};
use serde_json::json;
use std::path::Path;
use std::sync::Arc;

fn bound_to(atom: &str, driver_orbital: &str) -> OrbitalSchema {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../packages/almadar-std/behaviors/lolo/store/atoms")
        .join(format!("{atom}.lolo"));
    let lowered = orbital_test_support::lower_lolo_file(&path).unwrap_or_else(|e| panic!("lower {atom}: {e}"));
    orbital_compiler::loader::register_source_lowerer(|path, loader, _| orbital_test_support::lower_lolo_file_in(path, loader.reads()));
    let resolved = orbital_compiler::phases::lazy::resolve_program_with_path(lowered, &orbital_compiler::CompilerOptions::from_env(), Some(&path))
        .unwrap_or_else(|e| panic!("{atom} resolves: {e}"))
        .0;
    let mut program = serde_json::to_value(&resolved).unwrap();
    program["orbitals"].as_array_mut().unwrap().push(json!({
        "name": "Tickets", "pages": [], "traits": [],
        "entity": {
            "name": "Ticket", "persistence": "persistent", "store": driver_orbital,
            "read_policy": true, "create_policy": true, "update_policy": true, "delete_policy": true,
            "fields": [{ "name": "id", "type": "string" }, { "name": "status", "type": "string" }],
            "indexes": [{ "fields": ["status"] }]
        }
    }));
    orbital_core::json_value::from_json_value(&program).unwrap_or_else(|e| panic!("{atom} with a bound entity: {e}"))
}

fn kernel_over(atom: &str, driver_orbital: &str) -> Arc<RuntimeKernel> {
    let store: Arc<dyn EntitySource> = Arc::new(InMemoryEntityCache::new());
    let kernel = RuntimeKernel::new(RuntimeEnvironment::Server, store, KernelConfig::new(orbital_core::runtime::config::HostScheduler::CallingThread));
    kernel.register_schema(bound_to(atom, driver_orbital)).unwrap_or_else(|e| panic!("register {atom}: {e:?}"));
    kernel
}

#[test]
fn every_std_store_driver_declares_capabilities_the_kernel_reads_and_wants_the_index_paths() {
    for (atom, driver_orbital) in [("std-firestore", "FirestoreOrbital"), ("std-couchdb", "CouchdbOrbital"), ("std-row-store-postgres", "RowStorePostgresOrbital")] {
        let capabilities = kernel_over(atom, driver_orbital)
            .query_capabilities("Ticket")
            .unwrap_or_else(|| panic!("{atom}: the kernel read no queryCapabilities from the driver's RowStoreDriver trait"));
        assert!(
            capabilities.indexes.is_some_and(|realization| realization.wants_paths()),
            "{atom}: its declared index realization is {:?}, so the kernel sends no ROWS_ENSURE_INDEXES",
            capabilities.indexes
        );
    }
}
