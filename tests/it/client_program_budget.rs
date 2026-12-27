//! G-CROSS-1067: the browser reads the boot program at every page load, so its size and the time the kernel takes to read
//! it are held to a budget. The boot program is the compiled program without its lazy pages, which load separately when
//! their page opens (`resolve_program_with_path` returns it apart from them). A reference app whose boot program grows
//! past the budget fails here, before a release.

use orbital_core::client::client_kernel::PortDriver;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// The boot-program size budget. Project Friday's whole `program.<hash>.orb` was 17.6 MB when its load measured 839 ms in
/// `kernel_new` (2026-12-09); the boot program is the part left once the lazy pages are split out, so it must stay inside
/// the whole program's old figure.
const FRIDAY_BOOT_PROGRAM_BYTES: usize = 18_500_000;

/// The boot-program load budget: reading it here, natively in a debug test build, with the same room over the browser's 839 ms.
const FRIDAY_BOOT_LOAD: Duration = Duration::from_millis(3_500);

fn friday_boot_program() -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../packages/almadar-behaviors/behaviors/lolo/project-friday/organisms/project-friday.lolo");
    orbital_compiler::loader::register_source_lowerer(|path, loader, _| orbital_test_support::lower_lolo_file_in(path, loader.reads()));
    let options = orbital_compiler::CompilerOptions::from_env();
    let lowered = orbital_test_support::lower_lolo_file(&path).unwrap_or_else(|e| panic!("lower project-friday: {e}"));
    let (schema, _lazy_pages_load_separately, _) = orbital_compiler::phases::lazy::resolve_program_with_path(lowered, &options, Some(&path))
        .unwrap_or_else(|e| panic!("resolve project-friday: {e}"));
    orbital_shell_typescript::client_program_orb(&schema).unwrap_or_else(|e| panic!("project-friday client program: {e}"))
}

#[test]
#[ignore = "G-BEHAVIORS-255: project-friday does not resolve until Person.role and Staff.role agree"]
fn project_friday_boot_program_stays_inside_its_size_and_load_budget() {
    let text = friday_boot_program();
    eprintln!("project-friday boot program: {} bytes", text.len());
    assert!(
        text.len() <= FRIDAY_BOOT_PROGRAM_BYTES,
        "project-friday's boot program is {} bytes, over its budget of {FRIDAY_BOOT_PROGRAM_BYTES} (G-CROSS-1067)",
        text.len()
    );
    let started = Instant::now();
    let schema = orbital_core::json_value::program_from_json(text.as_bytes()).unwrap_or_else(|e| panic!("parse: {e}"));
    PortDriver::new(schema, "test-client", None, None, orbital_core::runtime::config::HostScheduler::CallingThread).unwrap_or_else(|e| panic!("load: {e}"));
    let loaded = started.elapsed();
    eprintln!("project-friday boot load: {loaded:?}");
    assert!(
        loaded <= FRIDAY_BOOT_LOAD,
        "project-friday's boot program took {loaded:?} to read, over its budget of {FRIDAY_BOOT_LOAD:?} (G-CROSS-1067)"
    );
}
