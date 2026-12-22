//! The android and ios shells carry one native bundle: the same asset names, each under its own directory.

use orbital_core_base::generate::Backend;
use orbital_core_base::ir::OirModule;
use orbital_core_base::schema::OrbitalSchema;
use orbital_core_base::shell_protocol::LazyProgram;
use orbital_core_base::theme::ThemeSheet;

fn sheet() -> ThemeSheet {
    ThemeSheet { css: "/* themes */".to_string(), files: Vec::new(), blocks: Vec::new(), themes: Vec::new(), definitions: Vec::new() }
}

fn names(backend: &dyn Backend, prefix: &str) -> Vec<String> {
    backend
        .generate(&OirModule::new("test", "1.0.0"))
        .files
        .into_iter()
        .map(|file| file.path.strip_prefix(prefix).unwrap_or_else(|| panic!("{} is outside {prefix:?}", file.path)).to_string())
        .collect()
}

#[test]
fn android_and_ios_emit_the_same_bundle_names_under_their_own_prefix() {
    let program: OrbitalSchema = orbital_core_base::json_value::from_json_str(
        r#"{"name":"App","typeContractVersion":1,"orbitals":[{"name":"Home","entity":{"name":"Row","fields":[{"name":"id","type":"string"}]},"traits":[],"pages":[{"name":"HomePage","path":"/","traits":[]}]}]}"#,
    )
    .unwrap();
    let lazy = [LazyProgram { orb_ref: "lazy/Blog.orb".into(), program: program.clone() }];
    let android = orbital_shell_android::native_gpu::NativeGpuBackend::new(&program, "{}".into(), None, &lazy, sheet()).unwrap();
    let ios = orbital_shell_ios::native_gpu::NativeGpuBackend::new(&program, "{}".into(), None, &lazy, sheet()).unwrap();
    let android_names = names(&android, "app/src/main/assets/");
    assert_eq!(android_names, names(&ios, ""));
    assert!(android_names.contains(&"lazy/Blog.orb".to_string()), "control: the lazy page is among them: {android_names:?}");
}
