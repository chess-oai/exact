use exact_core_plan::vocab::NodeType;
use exact_plan_fields::{field_slot, single};
use std::collections::BTreeSet;

#[test]
fn seeded_only_a_display_can_reset_other_state_after_an_edit() {
    let source = r#"component App:
  state query = ""
  state row = 1
  action update(value: string):
    query = value
    row = 0
  view:
    column:
      input value=query input=update aria-label="Filter" maxlength=80
      text row
"#;
    for (tail, display, form) in [
        ("", true, true),
        ("row = 0", true, false),
        (r#"query = "other""#, false, false),
    ] {
        let plan = contract::compile(&source.replace("row = 0", tail)).unwrap();
        let field = plan
            .nodes
            .iter()
            .find(|n| n.node_type == NodeType::TextInput as u8)
            .unwrap();
        let slot = field_slot(
            &plan,
            field,
            false,
            false,
            &mut BTreeSet::new(),
            &mut Vec::new(),
        );
        assert_eq!(matches!(slot, Ok(Some(_))), form, "{tail}");
        assert_eq!(single(&plan).is_ok(), display, "{tail}");
    }
}
