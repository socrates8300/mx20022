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
pub(super) fn schema_findings(
    payload: &super::xml_extract::Payload<'_>,
    message_type: &str,
) -> Vec<ValidationError> {
    let violations = match message_type {
        "pacs.002.001.10" => typed_violations::<pacs_002_001_10::Document>(payload),
        "pacs.002.001.12" => typed_violations::<pacs_002_001_12::Document>(payload),
        "pacs.002.001.14" => typed_violations::<pacs_002_001_14::Document>(payload),
        "pacs.004.001.11" => typed_violations::<pacs_004_001_11::Document>(payload),
        "pacs.008.001.08" => typed_violations::<pacs_008_001_08::Document>(payload),
        "pacs.008.001.10" => typed_violations::<pacs_008_001_10::Document>(payload),
        "pacs.008.001.13" => typed_violations::<pacs_008_001_13::Document>(payload),
        "pacs.009.001.10" => typed_violations::<pacs_009_001_10::Document>(payload),
        "pacs.028.001.05" => typed_violations::<pacs_028_001_05::Document>(payload),
        "pain.001.001.11" => typed_violations::<pain_001_001_11::Document>(payload),
        "pain.002.001.13" => typed_violations::<pain_002_001_13::Document>(payload),
        "pain.013.001.09" => typed_violations::<pain_013_001_09::Document>(payload),
        "camt.029.001.12" => typed_violations::<camt_029_001_12::Document>(payload),
        "camt.053.001.11" => typed_violations::<camt_053_001_11::Document>(payload),
        "camt.054.001.11" => typed_violations::<camt_054_001_11::Document>(payload),
        "camt.056.001.11" => typed_violations::<camt_056_001_11::Document>(payload),
        "head.001.001.04" => {
            typed_violations::<head_001_001_04::BusinessApplicationHeaderV04>(payload)
        }
        _ => {
            return vec![ValidationError::new(
                "/",
                Severity::Error,
                "SCHEMA_UNSUPPORTED",
                format!("no generated schema for {message_type}"),
            )]
        }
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
    payload: &super::xml_extract::Payload<'_>,
) -> Result<Vec<ConstraintViolation>, ParseError> {
    let doc: T = payload.deserialize()?;
    Ok(doc.validate_message())
}

pub(super) fn parse_finding(error: &ParseError) -> ValidationError {
    ValidationError::new(
        "/Document",
        Severity::Error,
        "SCHEMA_PARSE",
        error.to_string(),
    )
}
