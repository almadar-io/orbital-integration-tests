//! P-086 E3a: the kernel reads an emitted program to the same per-expression types the compiler computes.

use orbital_core::OrbitalSchema;

const FIXTURES: [&str; 3] = [
    r#"
orbital Counter {
  entity Tally [persistent] {
    id : string!
    count : number! = 0
  }
  trait Bump -> Tally {
    initial: idle
    state idle {
      BUMP -> idle
        (set @entity.count (+ @entity.count 1))
    }
  }
}
"#,
    r#"
orbital Notes {
  entity Doc [persistent] {
    id : string!
    title : string! = ""
  }
  trait Writer -> Doc {
    initial: idle
    state idle {
      EDIT -> idle
        (when (validate/required ?title) (set @entity.title ?title))
    }
    listens {
      EDIT {
        title : string
      }
    }
  }
}
"#,
    r#"
orbital Flags {
  entity Switch [persistent] {
    id : string!
    on : boolean! = false
    label : string! = ""
  }
  trait Toggle -> Switch {
    initial: off
    state off {
      FLIP -> on
        (set @entity.on true)
    }
    state on {
      FLIP -> off
        (set @entity.on false)
    }
  }
}
"#,
];

#[test]
fn the_kernel_reads_a_program_to_the_same_expression_types_the_compiler_computes() {
    for source in FIXTURES {
        let compiled = orbital_lolo::parse_and_lower_str(source).expect("the fixture lowers");
        let compiler_types = orbital_compiler::phases::validation::effect::expression_types(&compiled);
        let emitted = serde_json::to_string(&compiled).expect("the program emits as JSON");
        let read: OrbitalSchema = orbital_core::json_value::program_from_json(emitted.as_bytes()).expect("the kernel reads the emitted program");
        let kernel_types = orbital_core_eval::type_scope::expr_types::expression_types(&read);
        assert!(!compiler_types.is_empty(), "the compiler types nothing in {source}");
        assert!(!kernel_types.is_empty(), "the kernel types nothing in {source}");
        assert_eq!(compiler_types, kernel_types, "the kernel's read types differently in {source}");
    }
}
