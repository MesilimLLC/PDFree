use pdfree_protocol::{OpBatch, ops_schema, parse_annotation_id, parse_field_id, success};
use std::path::PathBuf;

#[test]
fn report_envelope_roundtrips_and_pins_protocol_version() {
    let report = success(
        "text",
        Some(PathBuf::from("in.pdf")),
        None,
        serde_json::json!({"pages": []}),
        vec![],
    );
    let text = serde_json::to_string(&report).unwrap();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["protocol_version"], "1");
    assert_eq!(value["command"], "text");
    assert_eq!(value["ok"], true);
    assert_eq!(value["cancelled"], false);
    assert!(value["error"].is_null());
}

#[test]
fn textual_identity_formats_are_strict() {
    assert_eq!(parse_annotation_id("1:0").unwrap(), (1, 0));
    assert_eq!(parse_field_id("2:123:456").unwrap(), (2, 123, 456));
    for bad in ["", "0:0", "1", "1:a", "1:2:3", "1:2:3:4", "-1:0"] {
        assert!(
            parse_annotation_id(bad).is_err(),
            "annotation accepted {bad}"
        );
    }
    for bad in ["", "0:1:2", "1", "1:a:2", "1:2", "1:2:3:4", "-1:2:3"] {
        assert!(parse_field_id(bad).is_err(), "field accepted {bad}");
    }
}

#[test]
fn operation_batch_uses_version_one_and_schema_contains_all_variants() {
    let batch: OpBatch = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "operations": [
            {"type":"add_note","page":1,"x":72.0,"y":72.0,"text":"hello"},
            {"type":"rotate_pages","pages":[1,2],"degrees":90},
            {"type":"undo"}
        ]
    }))
    .unwrap();
    assert_eq!(batch.schema_version, 1);
    assert_eq!(batch.operations.len(), 3);
    let schema = ops_schema().to_string();
    for name in [
        "add_note",
        "update_note",
        "delete_annotation",
        "add_highlight",
        "set_highlight_color",
        "set_field_value",
        "create_field",
        "update_field",
        "delete_field",
        "confirm_field",
        "rotate_pages",
        "move_page",
        "delete_pages",
        "insert_blank",
        "insert_pdf",
        "merge_pdf",
        "place_visual_signature",
        "undo",
        "redo",
    ] {
        assert!(schema.contains(name), "missing {name}");
    }
}

#[test]
fn wrong_operation_schema_version_is_rejected_by_validation() {
    let batch: OpBatch = serde_json::from_value(serde_json::json!({
        "schema_version": 2,
        "operations": [{"type":"undo"}]
    }))
    .unwrap();
    let message = batch.validate().unwrap_err().to_string();
    assert!(message.contains("schema_version"), "{message}");
}

#[test]
fn undo_cannot_be_mixed_with_document_operations() {
    let batch: OpBatch = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "operations": [
            {"type":"add_note","page":1,"x":72.0,"y":72.0,"text":"hello"},
            {"type":"undo"}
        ]
    }))
    .unwrap();
    assert!(batch.validate().is_err());
}

#[test]
fn highlight_creation_validates_opacity_and_accepts_optional_color() {
    let valid: OpBatch = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "operations": [
            {"type":"add_highlight","page":1,"rects":[{"left":0.0,"top":0.0,"right":10.0,"bottom":10.0}],
             "rgb":[255,200,0],"opacity":0.5}
        ]
    }))
    .unwrap();
    valid.validate().unwrap();

    for bad_opacity in [0.0, -0.1, 1.1] {
        let batch: OpBatch = serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "operations": [
                {"type":"add_highlight","page":1,"rects":[{"left":0.0,"top":0.0,"right":10.0,"bottom":10.0}],
                 "opacity":bad_opacity}
            ]
        }))
        .unwrap();
        assert!(
            batch.validate().is_err(),
            "opacity {bad_opacity} must be rejected"
        );
    }

    // Non-finite values cannot cross the wire as JSON numbers but can be
    // constructed programmatically; the validation must reject them too.
    for non_finite in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let batch = OpBatch {
            schema_version: 1,
            operations: vec![pdfree_protocol::EditOp::AddHighlight {
                page: 1,
                rects: vec![pdfree_protocol::RectWire {
                    left: 0.0,
                    top: 0.0,
                    right: 10.0,
                    bottom: 10.0,
                }],
                rgb: None,
                opacity: Some(non_finite),
            }],
        };
        assert!(
            batch.validate().is_err(),
            "non-finite opacity must be rejected"
        );
    }
}
