//! XSD schema-constraint checks for the `validate` subcommand.
//!
//! Deserializes the message into its generated model type (when the version
//! is one this build knows) and runs [`IsoMessage::validate_message`], so
//! length, pattern, and range violations are reported instead of silently
//! passing.

use mx20022_model::common::validate::{ConstraintViolation, IsoMessage};
use mx20022_model::generated::{
    camt::{camt_029_001_12, camt_053_001_11, camt_054_001_11, camt_056_001_11},
    head::head_001_001_04,
    pacs::{
        pacs_002_001_10, pacs_002_001_12, pacs_002_001_14, pacs_004_001_11, pacs_008_001_08,
        pacs_008_001_10, pacs_008_001_13, pacs_009_001_10, pacs_028_001_05,
    },
    pain::{pain_001_001_11, pain_002_001_13, pain_013_001_09},
};
use mx20022_parse::ParseError;
use mx20022_validate::{Severity, ValidationError};
use serde::de::DeserializeOwned;

/// Validate XSD constraints for a known message type.
///
/// Returns schema findings for the detected message type. Unknown versions
/// produce no findings (no typed model is available); a message that cannot
/// be deserialized into its known type produces a `SCHEMA_PARSE` error.
pub fn schema_findings(xml: &str, message_type: &str) -> Vec<ValidationError> {
    // head messages are rooted at AppHdr; payment messages at Document,
    // possibly below a transport wrapper.
    let doc_xml = if message_type.starts_with("head.") {
        xml
    } else {
        match mx20022_parse::de::document_xml(xml) {
            Ok(document) => document,
            Err(error) => return vec![parse_finding(&error)],
        }
    };

    let violations = match message_type {
        "pacs.002.001.10" => typed_violations::<pacs_002_001_10::Document>(doc_xml),
        "pacs.002.001.12" => typed_violations::<pacs_002_001_12::Document>(doc_xml),
        "pacs.002.001.14" => typed_violations::<pacs_002_001_14::Document>(doc_xml),
        "pacs.004.001.11" => typed_violations::<pacs_004_001_11::Document>(doc_xml),
        "pacs.008.001.08" => typed_violations::<pacs_008_001_08::Document>(doc_xml),
        "pacs.008.001.10" => typed_violations::<pacs_008_001_10::Document>(doc_xml),
        "pacs.008.001.13" => typed_violations::<pacs_008_001_13::Document>(doc_xml),
        "pacs.009.001.10" => typed_violations::<pacs_009_001_10::Document>(doc_xml),
        "pacs.028.001.05" => typed_violations::<pacs_028_001_05::Document>(doc_xml),
        "pain.001.001.11" => typed_violations::<pain_001_001_11::Document>(doc_xml),
        "pain.002.001.13" => typed_violations::<pain_002_001_13::Document>(doc_xml),
        "pain.013.001.09" => typed_violations::<pain_013_001_09::Document>(doc_xml),
        "camt.029.001.12" => typed_violations::<camt_029_001_12::Document>(doc_xml),
        "camt.053.001.11" => typed_violations::<camt_053_001_11::Document>(doc_xml),
        "camt.054.001.11" => typed_violations::<camt_054_001_11::Document>(doc_xml),
        "camt.056.001.11" => typed_violations::<camt_056_001_11::Document>(doc_xml),
        "head.001.001.04" => {
            typed_violations::<head_001_001_04::BusinessApplicationHeaderV04>(doc_xml)
        }
        _ => return vec![],
    };

    match violations {
        Ok(violations) => violations
            .iter()
            .map(|v| {
                ValidationError::new(
                    v.path.clone(),
                    Severity::Error,
                    "SCHEMA_CONSTRAINT",
                    v.message.clone(),
                )
            })
            .collect(),
        Err(error) => vec![parse_finding(&error)],
    }
}

fn typed_violations<T: DeserializeOwned + IsoMessage>(
    xml: &str,
) -> Result<Vec<ConstraintViolation>, ParseError> {
    let doc: T = mx20022_parse::de::from_str(xml)?;
    Ok(doc.validate_message())
}

fn parse_finding(error: &ParseError) -> ValidationError {
    ValidationError::new(
        "/Document",
        Severity::Error,
        "SCHEMA_PARSE",
        error.to_string(),
    )
}
