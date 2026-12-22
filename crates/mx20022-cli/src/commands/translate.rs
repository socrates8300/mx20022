//! Implementation of the `translate` subcommand.
//!
//! Translates between SWIFT MT messages and ISO 20022 MX messages.
//!
//! Supported conversions:
//!
//! | `--to` value | Input         | Output           |
//! |---|---|---|
//! | `pacs008`    | MT103 text    | pacs.008.001.13 XML |
//! | `mt103`      | pacs.008 XML  | MT103 text       |
//! | `pacs009`    | MT202 text    | pacs.009.001.10 XML |
//! | `mt202`      | pacs.009 XML  | MT202 text       |
//! | `camt053`    | MT940 text    | camt.053.001.11 XML |
//! | `mt940`      | camt.053 XML  | MT940 text       |

use std::path::Path;

use super::{xml_extract::Payload, MAX_FILE_SIZE};
use mx20022_model::common::validate::IsoMessage;
use mx20022_model::generated::{
    camt::camt_053_001_11 as camt053,
    pacs::{pacs_008_001_13 as pacs008, pacs_009_001_10 as pacs009},
};
use mx20022_parse::envelope::detect_message_type;
use mx20022_translate::mappings::{
    camt053_to_mt940::camt053_to_mt940, mt103_to_pacs008::mt103_to_pacs008,
    mt202_to_pacs009::mt202_to_pacs009, mt940_to_camt053::mt940_to_camt053,
    pacs008_to_mt103::pacs008_to_mt103, pacs009_to_mt202::pacs009_to_mt202,
};
use mx20022_translate::mappings::{TranslationError, TranslationWarnings};
use mx20022_translate::mt::{
    fields::mt103::parse_mt103, fields::mt202::parse_mt202, fields::mt940::parse_mt940,
    parser::parse,
};
use serde::de::DeserializeOwned;

/// Error type returned by the translate command.
#[derive(Debug)]
pub enum TranslateError {
    /// An I/O error reading the input file.
    Io(std::io::Error),
    /// Translation failed.
    Translation(TranslationError),
    /// An XML parse or serialisation error.
    Xml(mx20022_parse::ParseError),
    /// The file exceeds the maximum allowed size.
    FileTooLarge { size: u64, max: u64 },
    /// The requested target format is not recognised.
    UnknownTarget(String),
    /// The input MX document is a different message version than the target.
    MessageTypeMismatch { expected: String, found: String },
}

impl std::fmt::Display for TranslateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TranslateError::Io(e) => write!(f, "I/O error: {e}"),
            TranslateError::Translation(e) => write!(f, "translation error: {e}"),
            TranslateError::Xml(e) => write!(f, "XML error: {e}"),
            TranslateError::FileTooLarge { size, max } => {
                write!(
                    f,
                    "file is too large ({size} bytes); maximum allowed is {max} bytes"
                )
            }
            TranslateError::UnknownTarget(t) => write!(
                f,
                "unknown target format '{t}' — valid values: pacs008, mt103, pacs009, mt202, camt053, mt940"
            ),
            TranslateError::MessageTypeMismatch { expected, found } => write!(
                f,
                "input is {found}, but this translation requires {expected}"
            ),
        }
    }
}

impl std::error::Error for TranslateError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            TranslateError::Io(e) => Some(e),
            TranslateError::Translation(e) => Some(e),
            TranslateError::Xml(e) => Some(e),
            TranslateError::FileTooLarge { .. }
            | TranslateError::UnknownTarget(_)
            | TranslateError::MessageTypeMismatch { .. } => None,
        }
    }
}

impl From<std::io::Error> for TranslateError {
    fn from(e: std::io::Error) -> Self {
        TranslateError::Io(e)
    }
}

impl From<TranslationError> for TranslateError {
    fn from(e: TranslationError) -> Self {
        TranslateError::Translation(e)
    }
}

impl From<mx20022_parse::ParseError> for TranslateError {
    fn from(e: mx20022_parse::ParseError) -> Self {
        TranslateError::Xml(e)
    }
}

/// Print any warnings to stderr.
fn print_warnings(warnings: &TranslationWarnings) {
    for w in &warnings.warnings {
        eprintln!("warning [{}]: {}", w.field, w.message);
    }
}

/// Produce a deterministic message-ID from the input path stem.
fn derive_msg_id(file: &Path) -> String {
    file.file_stem()
        .and_then(|s| s.to_str())
        .map_or_else(|| "MSG001".to_owned(), str::to_uppercase)
}

/// Reject MX input whose namespace is not the version the target expects.
fn read_message<T: DeserializeOwned + IsoMessage>(
    input: &str,
    expected: &str,
) -> Result<T, TranslateError> {
    let detected = detect_message_type(input)?;
    let found = detected.dotted();
    if found != expected {
        return Err(TranslateError::MessageTypeMismatch {
            expected: expected.to_owned(),
            found,
        });
    }
    let view = mx20022_parse::de::strip_opaque_envelopes(input)?;
    let payload = Payload::read(&view, expected)?;
    let doc: T = payload.deserialize()?;
    check_constraints(&doc)?;
    if let Some(error) = super::validate::check_fields(&payload)
        .errors
        .into_iter()
        .find(|error| error.severity == mx20022_validate::Severity::Error)
    {
        return Err(TranslationError::InvalidFieldValue {
            field: error.path,
            detail: error.message,
        }
        .into());
    }
    Ok(doc)
}

fn check_constraints(message: &impl IsoMessage) -> Result<(), TranslateError> {
    if let Some(error) = message.validate_message().first() {
        return Err(TranslationError::InvalidFieldValue {
            field: error.path.clone(),
            detail: error.message.clone(),
        }
        .into());
    }
    Ok(())
}

/// Current UTC time as an ISO 8601 datetime (second precision, `Z` suffix).
fn utc_now_iso() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format!("{}Z", iso_from_unix(secs))
}

/// Format Unix seconds as `YYYY-MM-DDTHH:MM:SS` in UTC.
fn iso_from_unix(secs: u64) -> String {
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let hours = rem / 3600;
    let minutes = (rem % 3600) / 60;
    let seconds = rem % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hours:02}:{minutes:02}:{seconds:02}")
}

/// Convert days since 1970-01-01 to a civil (year, month, day) date.
///
/// Howard Hinnant's `civil_from_days` algorithm. All intermediate values
/// are bounded by the 400-year era cycle (day-of-era ≤ 146096, year-of-era
/// ≤ 399, day ≤ 31, month ≤ 12), and `u64::MAX / 86400` days fits `i64`,
/// so the narrowing casts below cannot truncate or wrap.
#[allow(
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_possible_truncation
)]
fn civil_from_days(days_since_epoch: u64) -> (i64, u32, u32) {
    let z = days_since_epoch as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32; // [1, 12]
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// Run the `translate` subcommand.
///
/// # Arguments
///
/// * `file` — path to the input message file (MT text or MX XML)
/// * `to` — target format identifier (e.g. `"pacs008"`, `"mt103"`)
/// * `output` — optional path to write the result; stdout if `None`
/// * `msg_id` — optional message ID override; derived from filename if `None`
/// * `creation_time` — optional ISO-8601 creation timestamp for MT→MX
///   conversions when `msg_id` is supplied
///
/// # Errors
///
/// Returns an error if the file cannot be read, the translation fails, or the
/// target format is not recognised.
pub fn run(
    file: &Path,
    to: &str,
    output: Option<&Path>,
    msg_id: Option<&str>,
    creation_time: Option<&str>,
) -> Result<(), TranslateError> {
    let meta = std::fs::metadata(file)?;
    if meta.len() > MAX_FILE_SIZE {
        return Err(TranslateError::FileTooLarge {
            size: meta.len(),
            max: MAX_FILE_SIZE,
        });
    }
    let input = std::fs::read_to_string(file)?;
    let effective_msg_id = msg_id.map_or_else(|| derive_msg_id(file), str::to_owned);
    let effective_ts = creation_time.map_or_else(utc_now_iso, str::to_owned);

    let output_text = match to {
        // ----------------------------------------------------------------
        // MT → MX
        // ----------------------------------------------------------------
        "pacs008" => {
            let msg = parse(&input).map_err(TranslationError::MtParse)?;
            let mt103 = parse_mt103(&msg.block4).map_err(TranslationError::MtParse)?;
            let result = mt103_to_pacs008(&mt103, &effective_msg_id, &effective_ts)?;
            check_constraints(&result.message)?;
            print_warnings(&result.warnings);
            mx20022_parse::ser::to_string_message_with_declaration(&result.message)?
        }
        "pacs009" => {
            let msg = parse(&input).map_err(TranslationError::MtParse)?;
            let mt202 = parse_mt202(&msg.block4).map_err(TranslationError::MtParse)?;
            let result = mt202_to_pacs009(&mt202, &effective_msg_id, &effective_ts)?;
            check_constraints(&result.message)?;
            print_warnings(&result.warnings);
            mx20022_parse::ser::to_string_message_with_declaration(&result.message)?
        }
        "camt053" => {
            let msg = parse(&input).map_err(TranslationError::MtParse)?;
            let mt940 = parse_mt940(&msg.block4).map_err(TranslationError::MtParse)?;
            let result = mt940_to_camt053(&mt940, &effective_msg_id, &effective_ts)?;
            check_constraints(&result.message)?;
            print_warnings(&result.warnings);
            mx20022_parse::ser::to_string_message_with_declaration(&result.message)?
        }
        // ----------------------------------------------------------------
        // MX → MT
        // ----------------------------------------------------------------
        "mt103" => {
            let doc: pacs008::Document = read_message(&input, "pacs.008.001.13")?;
            let result = pacs008_to_mt103(&doc)?;
            print_warnings(&result.warnings);
            result.message
        }
        "mt202" => {
            let doc: pacs009::Document = read_message(&input, "pacs.009.001.10")?;
            let result = pacs009_to_mt202(&doc)?;
            print_warnings(&result.warnings);
            result.message
        }
        "mt940" => {
            let doc: camt053::Document = read_message(&input, "camt.053.001.11")?;
            let result = camt053_to_mt940(&doc)?;
            print_warnings(&result.warnings);
            result.message
        }
        other => return Err(TranslateError::UnknownTarget(other.to_owned())),
    };

    match output {
        Some(path) => std::fs::write(path, &output_text)?,
        None => print!("{output_text}"),
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{civil_from_days, iso_from_unix};

    #[test]
    fn iso_from_unix_epoch() {
        assert_eq!(iso_from_unix(0), "1970-01-01T00:00:00");
    }

    #[test]
    fn iso_from_unix_known_timestamp() {
        assert_eq!(iso_from_unix(1_700_000_000), "2023-11-14T22:13:20");
    }

    #[test]
    fn iso_from_unix_leap_day() {
        assert_eq!(iso_from_unix(1_709_164_800), "2024-02-29T00:00:00");
    }

    #[test]
    fn civil_from_days_century_boundary() {
        // 2000-03-01 is day 11017 after 1970-01-01.
        assert_eq!(civil_from_days(11_017), (2000, 3, 1));
    }
}
