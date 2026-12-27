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

/// G-BEHAVIORS-224: the `@read` policy `std-realtime-chat` declares on `ChannelMember`, taken from the installed
/// package's own source and run by the kernel's row-read gate over seeded rows for a chosen viewer.
mod channel_member_read_policy {
    use orbital_core::json_value::from_json_value;
    use orbital_core::runtime::entity_access::{Policy, apply_read_access, bind_held_read};
    use orbital_core::runtime::{EntitySource, InMemoryEntityCache};
    use orbital_core::{BindingContextBuilder, EntityRef, Value};
    use serde_json::json;
    use std::path::Path;

    fn v(value: serde_json::Value) -> Value {
        from_json_value(&value).expect("a JSON value")
    }

    fn declared_read_policy() -> Value {
        let schema = orbital_test_support::installed_schema(
            "almadar-behaviors",
            Path::new(env!("CARGO_MANIFEST_DIR")),
            "std-realtime-chat",
        );
        let policy = schema
            .orbitals
            .iter()
            .find_map(|orbital| match &orbital.entity {
                EntityRef::Inline(def) if def.name == "ChannelMember" => def.read_policy.clone(),
                _ => None,
            })
            .expect("std-realtime-chat declares a @read policy on ChannelMember");
        v(serde_json::to_value(&policy).expect("the policy serializes"))
    }

    fn row(id: &str, channel: &str, member: &str, is_direct: bool, channel_private: bool) -> Value {
        v(json!({ "id": id, "channel": channel, "member": member, "isDirect": is_direct, "channelPrivate": channel_private }))
    }

    fn rows() -> Vec<Value> {
        vec![
            row("public-ann", "pub", "ann", false, false),
            row("public-bob", "pub", "bob", false, false),
            row("direct-ann", "dm", "ann", true, false),
            row("direct-bob", "dm", "bob", true, false),
            row("private-ann", "priv", "ann", false, true),
            row("private-bob", "priv", "bob", false, true),
        ]
    }

    fn ids_read_by(user: serde_json::Value) -> Vec<String> {
        let ctx = BindingContextBuilder::new().user(v(user)).build();
        let policy = declared_read_policy();
        let store = InMemoryEntityCache::new();
        for row in rows() {
            store.create("ChannelMember", &row).expect("the member row is stored");
        }
        let identity_fields = [("ChannelMember".to_string(), "member".to_string())].into_iter().collect();
        let (ctx, fault) = bind_held_read(&[&policy], &identity_fields, &store, &ctx);
        assert!(fault.is_none(), "the viewer's memberships are read");
        let mut rows = rows();
        apply_read_access(&mut rows, Some(&Policy::new(policy)), None, &ctx, "ChannelMember").expect("the rule is judged");
        rows.iter().filter_map(|r| r.get("id").and_then(|id| id.as_str()).map(str::to_string)).collect()
    }

    #[test]
    fn an_anonymous_viewer_reads_no_member_row_of_a_public_channel_of_the_chat() {
        assert!(ids_read_by(json!({ "id": "anonymous", "role": "anonymous" })).is_empty());
    }

    #[test]
    fn a_signed_in_member_reads_every_member_row_of_a_public_channel_and_of_their_own_direct_and_private_ones() {
        assert_eq!(
            ids_read_by(json!({ "id": "ann", "role": "member" })),
            vec!["public-ann", "public-bob", "direct-ann", "direct-bob", "private-ann", "private-bob"]
        );
    }

    #[test]
    fn control_a_signed_in_viewer_outside_a_channel_reads_only_the_member_rows_of_public_channels() {
        assert_eq!(ids_read_by(json!({ "id": "cy", "role": "member" })), vec!["public-ann", "public-bob"]);
    }
}
