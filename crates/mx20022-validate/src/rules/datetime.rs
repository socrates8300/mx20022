//! ISO 8601 date and datetime validation rules for ISO 20022 messages.
//!
//! ISO 20022 uses two date-like types:
//! - `ISODateTime`: `YYYY-MM-DDThh:mm:ss[.sss][Z|+hh:mm|-hh:mm]`
//! - `ISODate`:     `YYYY-MM-DD`
//!
//! Calendar dates include leap years. The time zone is optional.

use crate::error::{Severity, ValidationError};
use crate::rules::Rule;
use mx20022_model::common::datetime::{validate_iso_date, validate_iso_datetime};

// ---------------------------------------------------------------------------
// IsoDateTimeRule
// ---------------------------------------------------------------------------

/// Validates a value as an ISO 8601 datetime string in the format used by
/// ISO 20022: `YYYY-MM-DDThh:mm:ss[.sss][Z|+hh:mm|-hh:mm]`.
///
/// # Examples
///
/// ```
/// use mx20022_validate::rules::datetime::IsoDateTimeRule;
/// use mx20022_validate::rules::Rule;
///
/// let rule = IsoDateTimeRule;
///
/// let errors = rule.validate("2024-01-01T12:00:00Z", "/path");
/// assert!(errors.is_empty(), "Valid datetime should produce no errors");
///
/// let errors = rule.validate("2024-13-01T00:00:00Z", "/path");
/// assert!(!errors.is_empty(), "Month 13 should be rejected");
///
/// let errors = rule.validate("not-a-date", "/path");
/// assert!(!errors.is_empty(), "Non-date string should be rejected");
/// ```
pub struct IsoDateTimeRule;

impl Rule for IsoDateTimeRule {
    fn id(&self) -> &'static str {
        "DATETIME_CHECK"
    }

    fn validate(&self, value: &str, path: &str) -> Vec<ValidationError> {
        match validate_iso_datetime(value) {
            Ok(()) => vec![],
            Err(msg) => {
                vec![ValidationError::new(
                    path,
                    Severity::Error,
                    "DATETIME_CHECK",
                    msg,
                )]
            }
        }
    }
}

// ---------------------------------------------------------------------------
// IsoDateRule
// ---------------------------------------------------------------------------

/// Validates a value as an ISO 8601 date string in the format used by
/// ISO 20022: `YYYY-MM-DD`.
///
/// # Examples
///
/// ```
/// use mx20022_validate::rules::datetime::IsoDateRule;
/// use mx20022_validate::rules::Rule;
///
/// let rule = IsoDateRule;
///
/// let errors = rule.validate("2024-01-15", "/path");
/// assert!(errors.is_empty(), "Valid date should produce no errors");
///
/// let errors = rule.validate("2024-00-15", "/path");
/// assert!(!errors.is_empty(), "Month 00 should be rejected");
/// ```
pub struct IsoDateRule;

impl Rule for IsoDateRule {
    fn id(&self) -> &'static str {
        "DATE_CHECK"
    }

    fn validate(&self, value: &str, path: &str) -> Vec<ValidationError> {
        match validate_iso_date(value) {
            Ok(()) => vec![],
            Err(msg) => {
                vec![ValidationError::new(
                    path,
                    Severity::Error,
                    "DATE_CHECK",
                    msg,
                )]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::Rule;

    // ----- IsoDateTimeRule -------------------------------------------------

    const VALID_DATETIMES: &[&str] = &[
        "2024-01-01T12:00:00Z",
        "2024-01-01T00:00:00",
        "2024-02-29T12:34:56.123",
        "2024-01-15T23:59:59Z",
        "1900-01-01T00:00:00Z",
        "2099-12-31T23:59:59Z",
        "2024-06-15T08:30:00+05:30",
        "2024-06-15T08:30:00-07:00",
        "2024-01-01T12:00:00.000Z",
        "2024-01-01T12:00:00.123Z",
        "2024-01-01T12:00:00.123456789Z",
        "2024-01-01T00:00:00+00:00",
    ];

    const INVALID_DATETIMES: &[&str] = &[
        "2024-13-01T00:00:00Z", // month 13
        "2024-00-01T00:00:00Z", // month 0
        "2024-01-32T00:00:00Z", // day 32
        "2024-01-00T00:00:00Z", // day 0
        "2024-01-01T24:00:00Z", // hour 24
        "2024-01-01T00:60:00Z", // minute 60
        "2024-01-01T00:00:60Z", // second 60
        "1899-12-31T00:00:00Z", // year out of range
        "2100-01-01T00:00:00Z", // year out of range
        "2024-01-01T00:00:00+", // incomplete offset
        "2023-02-29T12:00:00Z",
        "2024-02-30T00:00:00",
        "2024-01-01T12:00:00+14:01",
        "2024-01-01 00:00:00Z",      // space instead of T
        "not-a-date",                // garbage
        "",                          // empty
        "2024-01-01T12:00:00.Z",     // trailing dot before Z
        "2024-01-01T12:00:00+25:00", // tz hour 25
    ];

    #[test]
    fn valid_datetimes_pass() {
        let rule = IsoDateTimeRule;
        for dt in VALID_DATETIMES {
            let errors = rule.validate(dt, "/test");
            assert!(
                errors.is_empty(),
                "Expected no errors for `{dt}`, got: {errors:?}"
            );
        }
    }

    #[test]
    fn invalid_datetimes_fail() {
        let rule = IsoDateTimeRule;
        for dt in INVALID_DATETIMES {
            let errors = rule.validate(dt, "/test");
            assert!(!errors.is_empty(), "Expected errors for `{dt}`");
        }
    }

    #[test]
    fn datetime_error_has_correct_rule_id() {
        let rule = IsoDateTimeRule;
        let errors = rule.validate("not-a-date", "/Document/CreDtTm");
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].rule_id, "DATETIME_CHECK");
        assert_eq!(errors[0].path, "/Document/CreDtTm");
        assert_eq!(errors[0].severity, Severity::Error);
    }

    #[test]
    fn datetime_rule_id_is_datetime_check() {
        assert_eq!(IsoDateTimeRule.id(), "DATETIME_CHECK");
    }

    // ----- IsoDateRule -----------------------------------------------------

    const VALID_DATES: &[&str] = &[
        "2024-01-01",
        "2024-12-31",
        "1900-01-01",
        "2099-12-31",
        "2024-02-29", // structural only — no calendar check
        "2024-06-15",
    ];

    const INVALID_DATES: &[&str] = &[
        "2024-13-01",  // month 13
        "2024-00-01",  // month 0
        "2024-01-32",  // day 32
        "2024-01-00",  // day 0
        "1899-12-31",  // year out of range
        "2100-01-01",  // year out of range
        "2024/01/01",  // wrong separator
        "24-01-01",    // 2-digit year
        "2024-1-1",    // no zero-padding
        "not-a-date",  // garbage
        "",            // empty
        "2024-01-01T", // has time component
        "20240101",    // no separators
    ];

    #[test]
    fn valid_dates_pass() {
        let rule = IsoDateRule;
        for d in VALID_DATES {
            let errors = rule.validate(d, "/test");
            assert!(
                errors.is_empty(),
                "Expected no errors for `{d}`, got: {errors:?}"
            );
        }
    }

    #[test]
    fn invalid_dates_fail() {
        let rule = IsoDateRule;
        for d in INVALID_DATES {
            let errors = rule.validate(d, "/test");
            assert!(!errors.is_empty(), "Expected errors for `{d}`");
        }
    }

    #[test]
    fn date_error_has_correct_rule_id() {
        let rule = IsoDateRule;
        let errors = rule.validate("not-a-date", "/Document/IntrBkSttlmDt");
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].rule_id, "DATE_CHECK");
        assert_eq!(errors[0].path, "/Document/IntrBkSttlmDt");
        assert_eq!(errors[0].severity, Severity::Error);
    }

    #[test]
    fn date_rule_id_is_date_check() {
        assert_eq!(IsoDateRule.id(), "DATE_CHECK");
    }
}
