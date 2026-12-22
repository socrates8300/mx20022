//! Shared field-mapping helpers used across MT↔MX translation modules.
//!
//! The generated MX types are version-specific (e.g.
//! `pacs_008_001_13::PartyIdentification272` vs
//! `pacs_009_001_10::PartyIdentification135`), so helpers that work with
//! pacs.008 types are typed to that module.  Callers dealing with pacs.009
//! or camt.053 can adapt them as needed since the field layout is identical.

use mx20022_model::common::ChoiceWrapper;
use mx20022_model::generated::pacs::pacs_008_001_13 as pacs008;

use crate::mappings::charset::to_swift_charset;
use crate::mappings::error::{TranslationError, TranslationWarnings};
use crate::mt::fields::common::{Account, PartyInfo};

// ---------------------------------------------------------------------------
// Party helpers (pacs.008 types — same layout as pacs.009/camt)
// ---------------------------------------------------------------------------

/// Convert an MT [`PartyInfo`] to a `pacs.008` `PartyIdentification272`.
///
/// The name is mapped to `Nm` and any address lines to `PstlAdr/AdrLine`.
pub fn party_to_party_id(party: &PartyInfo) -> pacs008::PartyIdentification272 {
    let nm = party
        .name
        .as_deref()
        .map(|n| pacs008::Max140Text(n.to_string()));

    let id = party
        .account
        .as_ref()
        .and_then(|a| a.bic.as_ref())
        .map(|bic| {
            ChoiceWrapper::new(pacs008::Party52Choice::OrgId(
                pacs008::OrganisationIdentification39 {
                    any_bic: Some(pacs008::AnyBICDec2014Identifier(bic.clone())),
                    lei: None,
                    othr: vec![],
                },
            ))
        });
    pacs008::PartyIdentification272 {
        nm,
        pstl_adr: postal_address(party),
        id,
        ctry_of_res: None,
        ctct_dtls: None,
    }
}

fn postal_address(party: &PartyInfo) -> Option<pacs008::PostalAddress27> {
    if party.address_lines.is_empty() {
        None
    } else {
        let adr_line = party
            .address_lines
            .iter()
            .map(|l| pacs008::Max70Text(l.clone()))
            .collect();
        pacs008::PostalAddress27::builder()
            .adr_line(adr_line)
            .build()
            .ok()
    }
}

/// Convert an MT [`PartyInfo`] (representing a financial institution) to a
/// `pacs.008` `BranchAndFinancialInstitutionIdentification8`.
///
/// The account's BIC field is used for `BICFI` if present; otherwise the
/// name is mapped to the FI's `Nm` field.
pub fn party_to_fi_id(party: &PartyInfo) -> pacs008::BranchAndFinancialInstitutionIdentification8 {
    let mut bicfi: Option<pacs008::BICFIDec2014Identifier> = None;
    let mut nm: Option<pacs008::Max140Text> = None;

    if let Some(acct) = &party.account {
        if let Some(bic) = &acct.bic {
            bicfi = Some(pacs008::BICFIDec2014Identifier(bic.clone()));
        }
    }

    if bicfi.is_none() {
        if let Some(n) = &party.name {
            nm = Some(pacs008::Max140Text(n.clone()));
        }
    }

    let fin_instn_id = pacs008::FinancialInstitutionIdentification23 {
        bicfi,
        clr_sys_mmb_id: None,
        lei: None,
        nm,
        pstl_adr: postal_address(party),
        othr: None,
    };

    pacs008::BranchAndFinancialInstitutionIdentification8 {
        fin_instn_id,
        brnch_id: None,
    }
}

/// Build a minimal `BranchAndFinancialInstitutionIdentification8` with no
/// identification (placeholder / unknown agent).
pub fn empty_fi_id() -> pacs008::BranchAndFinancialInstitutionIdentification8 {
    pacs008::BranchAndFinancialInstitutionIdentification8 {
        fin_instn_id: pacs008::FinancialInstitutionIdentification23 {
            bicfi: None,
            clr_sys_mmb_id: None,
            lei: None,
            nm: None,
            pstl_adr: None,
            othr: None,
        },
        brnch_id: None,
    }
}

// ---------------------------------------------------------------------------
// Account helpers
// ---------------------------------------------------------------------------

/// Convert an MT [`Account`] to a `pacs.008` `CashAccount40`.
///
/// Returns `None` when the account carries no usable identifier.
pub fn account_to_cash_account(acct: &Account) -> Option<pacs008::CashAccount40> {
    let id_choice = acct
        .iban
        .as_ref()
        .map(|iban| {
            ChoiceWrapper::new(pacs008::AccountIdentification4Choice::IBAN(
                pacs008::IBAN2007Identifier(iban.clone()),
            ))
        })
        .or_else(|| {
            acct.account.as_ref().map(|raw| {
                ChoiceWrapper::new(pacs008::AccountIdentification4Choice::Othr(
                    pacs008::GenericAccountIdentification1 {
                        id: pacs008::Max34Text(raw.clone()),
                        schme_nm: None,
                        issr: None,
                    },
                ))
            })
        });

    id_choice.map(|id| pacs008::CashAccount40 {
        id: Some(id),
        tp: None,
        ccy: None,
        nm: None,
        prxy: None,
    })
}

// ---------------------------------------------------------------------------
// Charge-bearer helpers
// ---------------------------------------------------------------------------

/// Map an MT `:71A:` charge code to a `pacs.008` `ChargeBearerType1Code`.
///
/// * `SHA` → `Shar` (shared)
/// * `OUR` → `Debt` (debtor bears all charges)
/// * `BEN` → `Cred` (creditor bears all charges)
/// * anything else → `Shar` (default)
#[allow(clippy::match_same_arms)] // explicit SHA arm for readability
pub fn charges_to_code(charges: &str) -> pacs008::ChargeBearerType1Code {
    match charges.trim() {
        "SHA" => pacs008::ChargeBearerType1Code::Shar,
        "OUR" => pacs008::ChargeBearerType1Code::Debt,
        "BEN" => pacs008::ChargeBearerType1Code::Cred,
        _ => pacs008::ChargeBearerType1Code::Shar,
    }
}

/// Map a `pacs.008` `ChargeBearerType1Code` back to an MT `:71A:` value.
///
/// All arms are explicit so that new codegen variants cause a compile error
/// instead of silently defaulting to `"SHA"`.
#[allow(clippy::match_same_arms)] // exhaustive so codegen additions produce compile errors
pub fn code_to_charges(code: &pacs008::ChargeBearerType1Code) -> &'static str {
    match code {
        pacs008::ChargeBearerType1Code::Debt => "OUR",
        pacs008::ChargeBearerType1Code::Cred => "BEN",
        pacs008::ChargeBearerType1Code::Shar => "SHA",
        pacs008::ChargeBearerType1Code::Slev => "SHA", // no MT equivalent
    }
}

// ---------------------------------------------------------------------------
// Date format helpers
// ---------------------------------------------------------------------------

/// Convert an ISO date string (`YYYY-MM-DD`) to the SWIFT six-digit format
/// (`YYMMDD`).
///
/// # Errors
///
/// Returns [`TranslationError::InvalidFieldValue`] when the string is not a
/// well-formed `YYYY-MM-DD` date.
pub fn iso_date_to_yymmdd(iso: &str) -> Result<String, TranslationError> {
    mx20022_model::common::datetime::validate_iso_date(iso).map_err(|detail| {
        TranslationError::InvalidFieldValue {
            field: "date".into(),
            detail,
        }
    })?;
    Ok(format!("{}{}{}", &iso[2..4], &iso[5..7], &iso[8..10]))
}

// ---------------------------------------------------------------------------
// Amount formatting
// ---------------------------------------------------------------------------

/// Format an ISO decimal amount string for a SWIFT field.
///
/// SWIFT requires a comma as the decimal separator, even for whole amounts
/// (`1000` → `1000,`). The value must be a non-negative decimal number.
///
/// # Errors
///
/// Returns [`TranslationError::InvalidFieldValue`] when the value is not a
/// plain non-negative decimal number.
pub fn format_swift_amount(value: &str) -> Result<String, TranslationError> {
    let invalid = || TranslationError::InvalidFieldValue {
        field: "amount".into(),
        detail: format!("invalid ISO amount '{value}'"),
    };
    if value.is_empty() || value.matches('.').count() > 1 {
        return Err(invalid());
    }
    let (int_part, frac_part) = match value.split_once('.') {
        Some((i, f)) => (i, f),
        None => (value, ""),
    };
    if int_part.is_empty()
        || !int_part.bytes().all(|b| b.is_ascii_digit())
        || !frac_part.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(invalid());
    }
    Ok(format!("{int_part},{frac_part}"))
}

// ---------------------------------------------------------------------------
// SWIFT text sanitisation and field-injection guards
// ---------------------------------------------------------------------------

/// Field tags whose values may legitimately span multiple lines.
const MULTILINE_TAG_BASES: &[&str] = &[
    "50", "52", "53", "54", "56", "57", "58", "59", "61", "70", "72", "77", "86",
];

/// Whether a field tag may carry a multi-line value.
fn is_multiline_tag(tag: &str) -> bool {
    let base = tag.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    MULTILINE_TAG_BASES.contains(&base)
}

/// Reject field values that could forge SWIFT fields or break block structure.
///
/// Rules:
/// - Values must be ASCII (SWIFT FIN character set).
/// - Braces are never allowed (they delimit blocks).
/// - Carriage returns are never allowed (output uses `\n` only).
/// - Single-line fields must not contain newlines.
/// - In multi-line fields, no line may start with `:` (forges a field tag)
///   or `-` (forges the block-4 terminator).
///
/// # Errors
///
/// Returns [`TranslationError::InvalidFieldValue`] on any violation.
pub fn validate_mt_field(tag: &str, value: &str) -> Result<(), TranslationError> {
    let field = format!(":{tag}:");
    let reject = |detail: &str| TranslationError::InvalidFieldValue {
        field: field.clone(),
        detail: detail.to_string(),
    };

    if !matches!(
        tag.as_bytes(),
        [b'0'..=b'9', b'0'..=b'9'] | [b'0'..=b'9', b'0'..=b'9', b'A'..=b'Z']
    ) {
        return Err(reject(
            "expected two digits and an optional uppercase letter",
        ));
    }
    if !value.is_ascii() {
        return Err(reject(
            "non-ASCII characters are not allowed in SWIFT fields",
        ));
    }
    if value.contains('{') || value.contains('}') {
        return Err(reject("braces are not allowed in SWIFT field values"));
    }
    if value.contains('\r') {
        return Err(reject(
            "carriage returns are not allowed in SWIFT field values",
        ));
    }
    if value.contains('\n') && !is_multiline_tag(tag) {
        return Err(reject("newlines are not allowed in single-line fields"));
    }
    if is_multiline_tag(tag) && value.lines().any(|line| line.starts_with([':', '-'])) {
        return Err(reject(
            "lines starting with ':' or '-' would forge SWIFT fields",
        ));
    }
    Ok(())
}

/// Convert text to the SWIFT character set and validate it for a field.
///
/// Non-SWIFT characters are replaced with ASCII approximations and a
/// data-loss warning is recorded. The result is then checked by
/// [`validate_mt_field`], so injection attempts fail the translation.
///
/// # Errors
///
/// Returns [`TranslationError::InvalidFieldValue`] when the converted text
/// is unsafe for the field.
pub fn swift_text(
    tag: &str,
    value: &str,
    warnings: &mut TranslationWarnings,
) -> Result<String, TranslationError> {
    let (converted, replaced) = to_swift_charset(value);
    if replaced {
        warnings.add(
            format!(":{tag}:"),
            "non-SWIFT characters replaced with ASCII approximations",
        );
    }
    validate_mt_field(tag, &converted)?;
    Ok(converted)
}

/// Check that a BIC has the SWIFT shape: 8 or 11 uppercase alphanumeric
/// characters, with a two-letter country code in positions 5–6.
#[must_use]
pub fn is_valid_bic(bic: &str) -> bool {
    let bytes = bic.as_bytes();
    if bytes.len() != 8 && bytes.len() != 11 {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && bytes[4].is_ascii_uppercase()
        && bytes[5].is_ascii_uppercase()
}

// ---------------------------------------------------------------------------
// MT message formatter
// ---------------------------------------------------------------------------

/// Format a complete MT message string from its constituent parts.
///
/// Produces the standard SWIFT FIN block structure:
/// ```text
/// {1:F01{sender}0000000000}{2:I{msg_type}{receiver}N}{4:
/// :tag:value
/// ...
/// -}{5:{CHK:000000000000}}
/// ```
///
/// Every field value is checked by [`validate_mt_field`] so message text
/// cannot forge fields or break the block structure.
///
/// # Errors
///
/// Returns [`TranslationError::InvalidFieldValue`] when a field value is
/// unsafe (newlines in single-line fields, forged field lines, braces).
pub fn format_mt_message(
    msg_type: &str,
    sender_bic: &str,
    receiver_bic: &str,
    fields: &[(String, String)],
) -> Result<String, TranslationError> {
    if msg_type.len() != 3 || !msg_type.bytes().all(|b| b.is_ascii_digit()) {
        return Err(TranslationError::InvalidFieldValue {
            field: "message type".into(),
            detail: "expected three digits".into(),
        });
    }
    let sender_lt = pad_lt_address(sender_bic)?;
    let receiver_lt = pad_lt_address(receiver_bic)?;
    let mut body = String::new();
    for (tag, value) in fields {
        validate_mt_field(tag, value)?;
        body.push(':');
        body.push_str(tag);
        body.push(':');
        body.push_str(value);
        body.push('\n');
    }

    Ok(format!(
        "{{1:F01{sender_lt}0000000000}}{{2:I{msg_type}{receiver_lt}N}}{{4:\n{body}-}}{{5:{{CHK:000000000000}}}}"
    ))
}

/// The optional account precedes either the BIC or four name and address lines.
pub(crate) fn party_field<'a>(
    text_tag: &str,
    bic: Option<&str>,
    account: Option<&str>,
    name: Option<&str>,
    address: impl Iterator<Item = &'a str>,
    warnings: &mut TranslationWarnings,
) -> Result<(String, String), TranslationError> {
    let tag = if bic.is_some() {
        format!("{}A", &text_tag[..2])
    } else {
        text_tag.to_owned()
    };
    let invalid = |detail: &str| TranslationError::InvalidFieldValue {
        field: format!(":{tag}:"),
        detail: detail.into(),
    };
    let mut lines = Vec::new();
    if let Some(raw) = account {
        let line = swift_line(&tag, &format!("/{raw}"), warnings)?;
        if raw.is_empty() || line.len() > 35 {
            return Err(invalid(
                "account must fit on one line of 1 to 34 characters",
            ));
        }
        lines.push(line);
    }
    if let Some(code) = bic {
        if !is_valid_bic(code) {
            return Err(invalid("invalid option A BIC"));
        }
        lines.push(code.into());
    } else {
        let name = name.filter(|n| !n.trim().is_empty()).ok_or_else(|| {
            TranslationError::MissingField {
                field: format!(":{tag}:"),
                context: "party name or BIC".into(),
            }
        })?;
        let name = swift_line(&tag, name, warnings)?;
        if name.trim().is_empty() {
            return Err(invalid("name contains no representable characters"));
        }
        if name.trim_start().starts_with('/') {
            return Err(invalid(
                "a name starting with '/' would be read as an account",
            ));
        }
        let wrapped = crate::mappings::charset::wrap_lines(&name, 35, 4)
            .map_err(|_| invalid("name exceeds four 35-character lines"))?;
        let remaining = 4 - wrapped.len();
        lines.extend(wrapped);
        for (index, value) in address.enumerate() {
            let mut line = swift_line(&tag, value, warnings)?;
            if index >= remaining {
                warnings.add(
                    format!(":{tag}:"),
                    "address truncated after four name and address lines",
                );
                break;
            }
            if line.len() > 35 {
                warnings.add(
                    format!(":{tag}:"),
                    "address line truncated to 35 characters",
                );
                line.truncate(35);
            }
            lines.push(line);
        }
    }
    Ok((tag, lines.join("\n")))
}

pub(crate) fn check_reporting_lines(lines: &[&str]) -> Result<(), TranslationError> {
    if lines.is_empty()
        || lines.len() > 3
        || lines
            .iter()
            .any(|s| s.is_empty() || s.chars().count() > 35 || s.contains(['\n', '\r']))
    {
        return Err(TranslationError::InvalidFieldValue {
            field: ":77B:".into(),
            detail: "expected one to three lines of 1 to 35 characters".into(),
        });
    }
    Ok(())
}

/// A logical terminal address inserts the terminal letter before the branch.
fn pad_lt_address(bic: &str) -> Result<String, TranslationError> {
    if !is_valid_bic(bic) {
        return Err(TranslationError::InvalidFieldValue {
            field: "BIC".into(),
            detail: "expected an 8- or 11-character BIC".into(),
        });
    }
    Ok(format!(
        "{}X{}",
        &bic[..8],
        if bic.len() == 8 { "XXX" } else { &bic[8..] }
    ))
}

/// Validate a scalar component before joining it into a multiline field.
pub(crate) fn swift_line(
    tag: &str,
    value: &str,
    warnings: &mut TranslationWarnings,
) -> Result<String, TranslationError> {
    if value.contains(['\n', '\r']) {
        return Err(TranslationError::InvalidFieldValue {
            field: format!(":{tag}:"),
            detail: "expected a single line".into(),
        });
    }
    swift_text(tag, value, warnings)
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_iso_date_to_yymmdd() {
        assert_eq!(iso_date_to_yymmdd("2023-06-15").unwrap(), "230615");
        assert_eq!(iso_date_to_yymmdd("1999-12-31").unwrap(), "991231");
    }

    #[test]
    fn test_iso_date_to_yymmdd_invalid() {
        assert!(iso_date_to_yymmdd("2023-6-15").is_err());
        assert!(iso_date_to_yymmdd("20230615").is_err());
    }

    #[test]
    fn test_charges_to_code() {
        assert!(matches!(
            charges_to_code("SHA"),
            pacs008::ChargeBearerType1Code::Shar
        ));
        assert!(matches!(
            charges_to_code("OUR"),
            pacs008::ChargeBearerType1Code::Debt
        ));
        assert!(matches!(
            charges_to_code("BEN"),
            pacs008::ChargeBearerType1Code::Cred
        ));
    }

    #[test]
    fn test_code_to_charges() {
        assert_eq!(
            code_to_charges(&pacs008::ChargeBearerType1Code::Shar),
            "SHA"
        );
        assert_eq!(
            code_to_charges(&pacs008::ChargeBearerType1Code::Debt),
            "OUR"
        );
        assert_eq!(
            code_to_charges(&pacs008::ChargeBearerType1Code::Cred),
            "BEN"
        );
    }

    #[test]
    fn test_party_to_party_id_name() {
        let party = PartyInfo {
            name: Some("JOHN DOE".into()),
            ..Default::default()
        };
        let id = party_to_party_id(&party);
        assert_eq!(id.nm.as_ref().map(|n| n.0.as_str()), Some("JOHN DOE"));
    }

    #[test]
    fn party_to_party_id_maps_address_lines() {
        let party = PartyInfo {
            name: Some("JOHN DOE".into()),
            address_lines: vec!["123 MAIN ST".into(), "ANYTOWN".into()],
            ..Default::default()
        };
        let id = party_to_party_id(&party);
        let adr = id.pstl_adr.expect("address must be mapped");
        let lines: Vec<&str> = adr.adr_line.iter().map(|l| l.0.as_str()).collect();
        assert_eq!(lines, vec!["123 MAIN ST", "ANYTOWN"]);
    }

    #[test]
    fn format_swift_amount_always_writes_comma() {
        assert_eq!(format_swift_amount("1000").unwrap(), "1000,");
        assert_eq!(format_swift_amount("1000.00").unwrap(), "1000,00");
        assert_eq!(format_swift_amount("1000.5").unwrap(), "1000,5");
    }

    #[test]
    fn format_swift_amount_rejects_non_numeric() {
        assert!(format_swift_amount("").is_err());
        assert!(format_swift_amount("-1").is_err());
        assert!(format_swift_amount("10€0").is_err());
        assert!(format_swift_amount("1.2.3").is_err());
        assert!(format_swift_amount("abc").is_err());
    }

    #[test]
    fn validate_mt_field_rejects_newline_in_single_line_field() {
        let err = validate_mt_field("20", "REF1\n:32A:240101USD999999,00").unwrap_err();
        assert!(matches!(err, TranslationError::InvalidFieldValue { .. }));
    }

    #[test]
    fn validate_mt_field_rejects_forged_field_line_in_narrative() {
        assert!(validate_mt_field("86", "info\n:62F:C240101USD0,00").is_err());
        assert!(validate_mt_field("70", "info\n-}").is_err());
    }

    #[test]
    fn validate_mt_field_rejects_braces() {
        assert!(validate_mt_field("20", "REF{1}").is_err());
        assert!(validate_mt_field("70", "info }{4:").is_err());
    }

    #[test]
    fn validate_mt_field_allows_multiline_party() {
        assert!(validate_mt_field("50K", "/DE89370400440532013000\nJOHN DOE\n123 MAIN ST").is_ok());
        assert!(validate_mt_field("61", "2306150615DN1000,50NTRFREF\nsupplementary").is_ok());
    }

    #[test]
    fn swift_text_replaces_non_swift_chars_and_warns() {
        let mut warnings = TranslationWarnings::default();
        let out = swift_text("50K", "Müller", &mut warnings).unwrap();
        assert_eq!(out, "Muller");
        assert_eq!(warnings.warnings.len(), 1);
        assert!(warnings.warnings[0].message.contains("replaced"));
    }

    #[test]
    fn swift_text_rejects_injection_after_conversion() {
        let mut warnings = TranslationWarnings::default();
        assert!(swift_text("20", "REF\n:32A:fake", &mut warnings).is_err());
    }

    #[test]
    fn is_valid_bic_shape() {
        assert!(is_valid_bic("CHASUS33"));
        assert!(is_valid_bic("CHASUS33XXX"));
        assert!(!is_valid_bic("Deutsche Bank AG"));
        assert!(!is_valid_bic("CHASUS3"));
        assert!(!is_valid_bic("CHAS1S33")); // country must be letters
    }

    #[test]
    fn format_mt_message_rejects_injected_field() {
        let fields = vec![("20".to_string(), "REF\n:32A:240101USD999999,00".to_string())];
        let err = format_mt_message("103", "BANKBEBBXXX", "BANKDEFFXXX", &fields).unwrap_err();
        assert!(matches!(err, TranslationError::InvalidFieldValue { .. }));
    }

    #[test]
    fn test_account_to_cash_account_iban() {
        let acct = Account {
            iban: Some("DE89370400440532013000".into()),
            bic: None,
            account: None,
        };
        let ca = account_to_cash_account(&acct).unwrap();
        if let Some(ChoiceWrapper {
            inner: pacs008::AccountIdentification4Choice::IBAN(iban),
        }) = ca.id
        {
            assert_eq!(iban.0, "DE89370400440532013000");
        } else {
            panic!("expected IBAN variant");
        }
    }

    #[test]
    fn test_account_to_cash_account_empty() {
        let acct = Account {
            iban: None,
            bic: None,
            account: None,
        };
        assert!(account_to_cash_account(&acct).is_none());
    }
}
