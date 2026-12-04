//! Presence typing (Track T, I3): a payload field an event does not mark `!` reads as `T?`, so validate refuses a set
//! the kernel would refuse or write as null at run time (G-CROSS-760).

use orbital_compiler::phases::validation::validate_comprehensive_without_services;

fn findings(listen: &str, effect: &str) -> Vec<String> {
    let source = format!(
        r#"
orbital Presence {{
  entity Doc [persistent] {{
    id : string!
    title : string! = ""
  }}
  trait Writer -> Doc {{
    initial: idle
    state idle {{
      EDIT -> idle
        {effect}
    }}
    listens {{
      EDIT {{
        {listen}
      }}
    }}
  }}
}}
"#
    );
    let schema = orbital_lolo::parse_and_lower_str(&source).expect("lowers");
    validate_comprehensive_without_services(&schema)
        .errors
        .iter()
        .map(|e| format!("{:?}: {}", e.code, e.message))
        .collect()
}

fn names_optional_title(found: &[String]) -> bool {
    found.iter().any(|f| f.contains("@entity.title") && f.contains("string?"))
}

#[test]
fn an_optional_payload_field_into_a_required_set_target_is_refused() {
    let found = findings("title : string", "(set @entity.title ?title)");
    assert!(names_optional_title(&found), "an unmarked payload field may be absent: {found:#?}");
}

#[test]
fn control_a_required_payload_field_into_a_required_set_target_is_admitted() {
    let found = findings("title : string!", "(set @entity.title ?title)");
    assert!(!names_optional_title(&found), "{found:#?}");
}

#[test]
fn control_an_optional_payload_field_set_under_its_presence_guard_is_admitted() {
    let found = findings("title : string", "(when (validate/required ?title) (set @entity.title ?title))");
    assert!(!names_optional_title(&found), "{found:#?}");
}
