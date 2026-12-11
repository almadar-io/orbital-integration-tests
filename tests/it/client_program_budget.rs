//! G-CROSS-1067: the browser reads the whole client program at every page load, so its size and the time the kernel takes
//! to read it are held to a budget. A reference app that grows past it fails here, before a release.

use orbital_core::client::ClientKernel;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Project Friday's `program.<hash>.orb` was 17.6 MB when its load measured 839 ms in `kernel_new` (2026-12-09).
const FRIDAY_CLIENT_PROGRAM_BYTES: usize = 18_500_000;

/// Reading that program here, natively in a debug test build, with the same room over the browser's 839 ms.
const FRIDAY_CLIENT_LOAD: Duration = Duration::from_millis(3_500);

fn friday_client_program() -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../packages/almadar-behaviors/behaviors/lolo/project-friday/organisms/project-friday.lolo");
    orbital_compiler::loader::register_source_lowerer(|path, _, _| orbital_test_support::lower_lolo_file(path));
    let options = orbital_compiler::CompilerOptions::from_env();
    let lowered = orbital_test_support::lower_lolo_file(&path).unwrap_or_else(|e| panic!("lower project-friday: {e}"));
    let (schema, _) = orbital_compiler::phases::lazy::resolve_program_with_path(lowered, &options, Some(&path))
        .unwrap_or_else(|e| panic!("resolve project-friday: {e}"));
    orbital_shell_typescript::client_program_orb(&schema).unwrap_or_else(|e| panic!("project-friday client program: {e}"))
}

#[test]
#[ignore = "G-BEHAVIORS-255: project-friday does not resolve until Person.role and Staff.role agree"]
fn project_friday_client_program_stays_inside_its_size_and_load_budget() {
    let text = friday_client_program();
    eprintln!("project-friday client program: {} bytes", text.len());
    assert!(
        text.len() <= FRIDAY_CLIENT_PROGRAM_BYTES,
        "project-friday's client program is {} bytes, over its budget of {FRIDAY_CLIENT_PROGRAM_BYTES} (G-CROSS-1067)",
        text.len()
    );
    let started = Instant::now();
    let schema = orbital_core::json_value::program_from_json(text.as_bytes()).unwrap_or_else(|e| panic!("parse: {e}"));
    ClientKernel::new(schema, None).unwrap_or_else(|e| panic!("load: {e}"));
    let loaded = started.elapsed();
    eprintln!("project-friday client load: {loaded:?}");
    assert!(
        loaded <= FRIDAY_CLIENT_LOAD,
        "project-friday's client program took {loaded:?} to read, over its budget of {FRIDAY_CLIENT_LOAD:?} (G-CROSS-1067)"
    );
}
