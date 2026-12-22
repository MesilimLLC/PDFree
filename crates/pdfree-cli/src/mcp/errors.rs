//! Failures as JSON-RPC errors. `data` is the same error body the commands
//! report, so clients can act on its `code`.

use pdfree_automation::AutoError;
use pdfree_protocol::{ERR_INVALID_INPUT, ErrorBody};
use rmcp::ErrorData;
use rmcp::model::ErrorCode;

/// The document operation itself failed.
const OPERATION_FAILED: ErrorCode = ErrorCode(-32000);

pub fn operation_error(error: AutoError) -> ErrorData {
    let body = ErrorBody::from(error);
    let code = if body.code == ERR_INVALID_INPUT {
        ErrorCode::INVALID_PARAMS
    } else {
        OPERATION_FAILED
    };
    ErrorData::new(code, body.message.clone(), serde_json::to_value(body).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_errors_are_invalid_params_and_the_rest_are_operation_errors() {
        let error = operation_error(AutoError::invalid_input("bad page"));
        assert_eq!(error.code, ErrorCode::INVALID_PARAMS);
        assert_eq!(error.data.unwrap()["code"], "invalid_input");

        let error = operation_error(AutoError::output_exists("taken"));
        assert_eq!(error.code, OPERATION_FAILED);
        assert_eq!(error.message, "taken");
        assert_eq!(error.data.unwrap()["code"], "output_exists");
    }
}
