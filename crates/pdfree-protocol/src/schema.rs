pub fn report_schema() -> serde_json::Value {
    serde_json::to_value(schemars::schema_for!(crate::Report<serde_json::Value>))
        .expect("report schema must serialize")
}

pub fn ops_schema() -> serde_json::Value {
    serde_json::to_value(schemars::schema_for!(crate::OpBatch)).expect("ops schema must serialize")
}
