//! Implementation of the `validate` subcommand.
//!
//! Reads an ISO 20022 XML file, detects its message type, and runs
//! IBAN, BIC, currency, LEI, and date/time validation rules against
//! well-known field paths extracted from the raw XML.
//!
//! When `--scheme` is provided (one of `fednow`, `sepa`, `cbpr`), scheme-
//! specific rules are applied in addition to the generic rule checks.
//!
//! Generic checks use command-private XML extraction because the CLI does not
//! statically know every message version. Scheme validation is different:
//! `SchemeValidator::validate` unwraps the payment `Document`, routes by its
//! namespace, and delegates supported versions to typed field rules.

use std::path::Path;

use super::schema_check;
use super::xml_extract::Payload;
use super::MAX_FILE_SIZE;
use mx20022_parse::envelope::detect_message_type;
use mx20022_validate::schemes::{
    cbpr::CbprPlusValidator, fednow::FedNowValidator, sepa::SepaValidator, SchemeValidator,
};
use mx20022_validate::{RuleRegistry, Severity, ValidationResult};

/// Error type returned by the validate command.
#[derive(Debug)]
pub enum ValidateError {
    /// The file could not be read.
    Io(std::io::Error),
    /// The XML does not contain a valid ISO 20022 envelope.
    Parse(mx20022_parse::ParseError),
    /// The file exceeds the maximum allowed size.
    FileTooLarge { size: u64, max: u64 },
    /// An unknown scheme was specified with `--scheme`.
    UnknownScheme(String),
    /// The scheme has no field rules for the detected message type.
    SchemeNoRules { scheme: String, message: String },
    /// Validation completed but errors were found.
    ValidationFailed { error_count: usize },
}

impl std::fmt::Display for ValidateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ValidateError::Io(e) => write!(f, "I/O error: {e}"),
            ValidateError::Parse(e) => write!(f, "parse error: {e}"),
            ValidateError::FileTooLarge { size, max } => {
                write!(
                    f,
                    "file is too large ({size} bytes); maximum allowed is {max} bytes"
                )
            }
            ValidateError::UnknownScheme(s) => {
                write!(
                    f,
                    "unknown scheme `{s}`; expected one of: fednow, sepa, cbpr"
                )
            }
            ValidateError::SchemeNoRules { scheme, message } => {
                write!(
                    f,
                    "scheme `{scheme}` has no field rules for message `{message}`"
                )
            }
            ValidateError::ValidationFailed { error_count } => {
                write!(f, "{error_count} validation error(s) found")
            }
        }
    }
}

impl From<std::io::Error> for ValidateError {
    fn from(e: std::io::Error) -> Self {
        ValidateError::Io(e)
    }
}

impl From<mx20022_parse::ParseError> for ValidateError {
    fn from(e: mx20022_parse::ParseError) -> Self {
        ValidateError::Parse(e)
    }
}

impl std::error::Error for ValidateError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ValidateError::Io(e) => Some(e),
            ValidateError::Parse(e) => Some(e),
            ValidateError::FileTooLarge { .. }
            | ValidateError::UnknownScheme(_)
            | ValidateError::SchemeNoRules { .. }
            | ValidateError::ValidationFailed { .. } => None,
        }
    }
}

/// Resolve a scheme name string to a boxed `SchemeValidator`.
///
/// Returns `None` if `scheme` is `None`, or an error for an unrecognised name.
fn resolve_scheme(scheme: Option<&str>) -> Result<Option<Box<dyn SchemeValidator>>, ValidateError> {
    match scheme {
        None => Ok(None),
        Some("fednow") => Ok(Some(Box::new(FedNowValidator::new()))),
        Some("sepa") => Ok(Some(Box::new(SepaValidator::new()))),
        Some("cbpr") => Ok(Some(Box::new(CbprPlusValidator::new()))),
        Some(other) => Err(ValidateError::UnknownScheme(other.to_owned())),
    }
}

/// Run the `validate` subcommand.
///
/// Exits with code 0 on success and 1 if validation errors are found.
/// The exit code is communicated via the caller in `main.rs`.
///
/// When `scheme` is `Some("fednow")`, `Some("sepa")`, or `Some("cbpr")`,
/// scheme-specific validation is performed after the generic rule checks.
///
/// # Errors
///
/// Returns an error if the file cannot be read, has no recognisable ISO 20022
/// namespace, or an unknown scheme is requested.
pub fn run(file: &Path, scheme: Option<&str>) -> Result<(), ValidateError> {
    let meta = std::fs::metadata(file)?;
    if meta.len() > MAX_FILE_SIZE {
        return Err(ValidateError::FileTooLarge {
            size: meta.len(),
            max: MAX_FILE_SIZE,
        });
    }
    let xml = std::fs::read_to_string(file)?;
    let scheme_validator = resolve_scheme(scheme)?;

    // Namespace detection reads the complete stream so a Document can inherit
    // its namespace from a transport wrapper. The detector still gives the
    // Document namespace precedence over AppHdr metadata.
    let msg_id = match detect_message_type(&xml) {
        Ok(message_id) => message_id,
        Err(error) => {
            let Some(validator) = scheme_validator.as_deref() else {
                return Err(error.into());
            };

            // All built-in scheme validators support pacs.008. When namespace
            // detection itself fails, route through that supported adapter so
            // it can report independent raw findings alongside SCHEME_PARSE.
            println!("Validating: {} (message type unresolved)", file.display());
            println!("Scheme:     {}", scheme.unwrap_or_else(|| validator.name()));
            println!();
            return print_result(&validator.validate(&xml, "pacs.008"));
        }
    };
    println!("Validating: {} ({})", file.display(), msg_id.dotted());
    if let Some(s) = scheme {
        println!("Scheme:     {s}");
    }
    println!();

    let message_type = msg_id.dotted();
    let mut result = ValidationResult::default();

    let checked = mx20022_parse::de::strip_opaque_envelopes(&xml).and_then(|view| {
        let payload = Payload::read(&view, &message_type)?;
        result
            .errors
            .extend(schema_check::schema_findings(&payload, &message_type));
        result.merge(check_fields(&payload));
        Ok(())
    });
    if let Err(error) = checked {
        result.errors.push(schema_check::parse_finding(&error));
    }

    // --- Scheme-specific validation ----------------------------------------
    if let Some(validator) = scheme_validator {
        result.merge(validator.validate(&xml, &message_type));
        if !validator.has_field_rules(&message_type) {
            // Keep independent size and envelope findings. Unlisted types
            // have no scheme findings, so avoid printing a false success.
            if !result.errors.is_empty() {
                print_findings(&result);
            }
            return Err(ValidateError::SchemeNoRules {
                scheme: validator.name().to_owned(),
                message: message_type,
            });
        }
    }

    print_result(&result)
}

pub(super) fn check_fields(payload: &Payload<'_>) -> ValidationResult {
    let registry = RuleRegistry::with_defaults();
    let mut result = ValidationResult::default();
    for (tag, rule) in [
        ("BICFI", "BIC_CHECK"),
        ("BIC", "BIC_CHECK"),
        ("AnyBIC", "BIC_CHECK"),
        ("IBAN", "IBAN_CHECK"),
        ("Ccy", "CURRENCY_CHECK"),
        ("@Ccy", "CURRENCY_CHECK"),
        ("LEI", "LEI_CHECK"),
        ("CreDtTm", "DATETIME_CHECK"),
        ("IntrBkSttlmDt", "DATE_CHECK"),
    ] {
        if let Some(values) = payload.fields.get(tag) {
            for (index, value) in values.iter().enumerate() {
                let path = format!("//{tag}[{}]", index + 1);
                result
                    .errors
                    .extend(registry.validate_field(value.trim(), &path, &[rule]));
            }
        }
    }
    if !payload.fields.contains_key("BizMsgIdr") && !payload.fields.contains_key("MsgId") {
        result.errors.push(mx20022_validate::ValidationError::new(
            "//GrpHdr/MsgId",
            Severity::Warning,
            "MSG_ID_MISSING",
            "No message identifier (BizMsgIdr / MsgId) found in document",
        ));
    }
    result
}

/// Print validation findings and convert Error-severity results into the
/// command's non-zero outcome.
fn print_result(result: &ValidationResult) -> Result<(), ValidateError> {
    print_findings(result);
    if !result.is_valid() {
        return Err(ValidateError::ValidationFailed {
            error_count: result.error_count(),
        });
    }
    Ok(())
}

fn print_findings(result: &ValidationResult) {
    let error_count = result.error_count();
    let warning_count = result.warning_count();

    if result.errors.is_empty() {
        println!("Result: OK — no findings");
    } else {
        for finding in &result.errors {
            let level = match finding.severity {
                Severity::Error => "ERROR  ",
                Severity::Warning => "WARNING",
                Severity::Info => "INFO   ",
            };
            println!(
                "[{level}] {} — {} ({})",
                finding.path, finding.message, finding.rule_id
            );
        }
        println!();
        println!("Result: {error_count} error(s), {warning_count} warning(s)");
    }
}
