//! Translation from camt.053.001.11 to MT940 Customer Statement Message text.

use std::fmt::Write as _;

use mx20022_model::generated::camt::camt_053_001_11 as camt053;

use crate::mappings::error::{TranslationError, TranslationResult, TranslationWarnings};
use crate::mappings::helpers::{
    format_swift_amount, iso_date_to_yymmdd, pad_lt_address, swift_text, validate_mt_field,
};

/// Translate a `camt.053.001.11` `Document` to an MT940 message string.
///
/// Only the first `Stmt` entry is translated.  A warning is added when there
/// are multiple statements.
///
/// # Errors
///
/// Returns [`TranslationError::MissingField`] when a required camt.053 field
/// is absent.
pub fn camt053_to_mt940(
    doc: &camt053::Document,
) -> Result<TranslationResult<String>, TranslationError> {
    let mut warnings = TranslationWarnings::default();

    let stmts = &doc.bk_to_cstmr_stmt.stmt;
    if stmts.len() > 1 {
        warnings.add(
            "Stmt",
            "document contains multiple statements; only the first is translated",
        );
    }

    let stmt = stmts
        .first()
        .ok_or_else(|| TranslationError::MissingField {
            field: "Stmt".into(),
            context: "camt053_to_mt940".into(),
        })?;

    // :20: transaction reference
    let stmt_ref = swift_text("20", &stmt.id.0, &mut warnings)?;

    // :25: account identification
    let account_id = swift_text("25", &extract_account_id(&stmt.acct), &mut warnings)?;

    // :28C: sequence number
    let seq_num = stmt
        .elctrnc_seq_nb
        .as_ref()
        .map(|n| n.0.as_str())
        .or_else(|| stmt.lgl_seq_nb.as_ref().map(|n| n.0.as_str()))
        .unwrap_or("1");
    let seq_number = swift_text("28C", &format!("{seq_num}/1"), &mut warnings)?;

    // Find opening balance (OPBD or ITBD) and closing balance (CLBD or ITCL).
    // A statement without balances cannot be represented in MT940; refuse
    // rather than inventing placeholder amounts.
    let opening =
        find_balance(stmt, &["OPBD", "ITBD"]).ok_or_else(|| TranslationError::MissingField {
            field: "Bal[OPBD]".into(),
            context: "camt053_to_mt940".into(),
        })?;
    let closing =
        find_balance(stmt, &["CLBD", "ITCL"]).ok_or_else(|| TranslationError::MissingField {
            field: "Bal[CLBD]".into(),
            context: "camt053_to_mt940".into(),
        })?;

    let opening_balance = balance_to_mt(opening, &mut warnings)?;
    let closing_balance = balance_to_mt(closing, &mut warnings)?;

    // Build body — camt.053 statements do not carry sender/receiver BICs.
    warnings.add(
        "Stmt/Acct",
        "sender/receiver BIC not available in camt.053; using placeholder",
    );
    let sender_bic = "UNKNOWNXXXXX";

    let mt_text = format_mt940(
        sender_bic,
        &stmt_ref,
        &account_id,
        &seq_number,
        &opening_balance,
        &closing_balance,
        &stmt.ntry,
        find_balance(stmt, &["CLAV"]),
        &mut warnings,
    )?;

    Ok(TranslationResult {
        message: mt_text,
        warnings,
    })
}

/// Format a complete MT940 message string.
///
/// # Errors
///
/// Returns [`TranslationError::InvalidFieldValue`] when any field value is
/// unsafe for SWIFT (forged field lines, braces, newlines in single-line
/// fields).
#[allow(clippy::too_many_arguments)]
fn format_mt940(
    sender_bic: &str,
    stmt_ref: &str,
    account_id: &str,
    seq_number: &str,
    opening_balance: &str,
    closing_balance: &str,
    entries: &[camt053::ReportEntry13],
    closing_avail: Option<&camt053::CashBalance8>,
    warnings: &mut crate::mappings::error::TranslationWarnings,
) -> Result<String, TranslationError> {
    let sender_lt = pad_lt_address(sender_bic);

    let mut fields: Vec<(String, String)> = vec![
        ("20".into(), stmt_ref.to_string()),
        ("25".into(), account_id.to_string()),
        ("28C".into(), seq_number.to_string()),
        ("60F".into(), opening_balance.to_string()),
    ];

    for ntry in entries {
        match entry_to_mt61(ntry, warnings) {
            Ok(line_61) => {
                fields.push(("61".into(), line_61));
                if let Some(info) = &ntry.addtl_ntry_inf {
                    if !info.0.is_empty() {
                        fields.push(("86".into(), swift_text("86", &info.0, warnings)?));
                    }
                }
            }
            Err(e) => {
                warnings.add(":61:", format!("skipped entry: {e}"));
            }
        }
    }

    fields.push(("62F".into(), closing_balance.to_string()));

    if let Some(ca) = closing_avail {
        match balance_to_mt(ca, warnings) {
            Ok(s) => fields.push(("64".into(), s)),
            Err(e) => warnings.add(":64:", format!("could not format closing available: {e}")),
        }
    }

    let mut body = String::new();
    for (tag, value) in &fields {
        validate_mt_field(tag, value)?;
        let _ = writeln!(body, ":{tag}:{value}");
    }

    Ok(format!(
        "{{1:F01{sender_lt}0000000000}}{{2:O9400000000000{sender_lt}00000000000000000000N}}{{4:\n{body}-}}{{5:{{CHK:000000000000}}}}"
    ))
}

/// Extract a usable account ID string from a [`camt053::CashAccount41`].
fn extract_account_id(acct: &camt053::CashAccount41) -> String {
    if let Some(wrapper) = &acct.id {
        match &wrapper.inner {
            camt053::AccountIdentification4Choice::IBAN(iban) => iban.0.clone(),
            camt053::AccountIdentification4Choice::Othr(othr) => othr.id.0.clone(),
        }
    } else {
        String::new()
    }
}

/// Find the first balance entry matching one of the provided type codes.
fn find_balance<'a>(
    stmt: &'a camt053::AccountStatement12,
    type_codes: &[&str],
) -> Option<&'a camt053::CashBalance8> {
    stmt.bal.iter().find(|b| {
        if let camt053::BalanceType10Choice::Cd(code) = &b.tp.cd_or_prtry.inner {
            type_codes.contains(&code.0.as_str())
        } else {
            false
        }
    })
}

/// Format a balance as an MT940 field value string.
///
/// Output: `{D|C}{YYMMDD}{CCY}{amount,decimal}`
fn balance_to_mt(
    bal: &camt053::CashBalance8,
    warnings: &mut TranslationWarnings,
) -> Result<String, TranslationError> {
    let dc = match &bal.cdt_dbt_ind {
        camt053::CreditDebitCode::Crdt => 'C',
        camt053::CreditDebitCode::Dbit => 'D',
    };

    let date_iso = extract_balance_date(bal);
    let date_swift = iso_date_to_yymmdd(&date_iso)?;
    let ccy = swift_text("60F", &bal.amt.ccy.0, warnings)?;
    let amt_swift = format_swift_amount(&bal.amt.value.0)?;

    Ok(format!("{dc}{date_swift}{ccy}{amt_swift}"))
}

/// Extract the ISO date portion from a `DateAndDateTime2Choice`.
fn date_from_choice(choice: &camt053::DateAndDateTime2Choice) -> String {
    match choice {
        camt053::DateAndDateTime2Choice::Dt(d) => d.0.clone(),
        camt053::DateAndDateTime2Choice::DtTm(dt) => {
            dt.0.split('T').next().unwrap_or("").to_string()
        }
    }
}

/// Extract the ISO date string from a `CashBalance8`.
fn extract_balance_date(bal: &camt053::CashBalance8) -> String {
    date_from_choice(&bal.dt.inner)
}

/// Convert a `ReportEntry13` to a MT940 `:61:` field value string.
///
/// Format: `YYMMDD[MMDD]D/C[letter]amount,NtypeREF[//InstREF]`
///
/// A reversal (`RvslInd=true`) flips the mark: a reversed credit becomes
/// `RC`, a reversed debit becomes `RD`.
///
/// # Errors
///
/// Returns [`TranslationError::MissingField`] when neither `ValDt` nor
/// `BookgDt` is present, or [`TranslationError::InvalidFieldValue`] when the
/// date or amount cannot be converted.
fn entry_to_mt61(
    entry: &camt053::ReportEntry13,
    warnings: &mut TranslationWarnings,
) -> Result<String, TranslationError> {
    let base_dc = match &entry.cdt_dbt_ind {
        camt053::CreditDebitCode::Crdt => 'C',
        camt053::CreditDebitCode::Dbit => 'D',
    };
    let reversed = entry.rvsl_ind.as_ref().is_some_and(|r| r.0);
    // CdtDbtInd carries the net sign after reversal: a reversed credit is
    // a net debit (RC), a reversed debit is a net credit (RD).
    let dc: String = match (base_dc, reversed) {
        ('D', true) => "RC".into(),
        ('C', true) => "RD".into(),
        (c, false) => c.to_string(),
        _ => unreachable!("base_dc is only C or D"),
    };

    // Value date is mandatory in :61:. Fall back to the booking date when
    // ValDt is absent; refuse rather than inventing a date.
    let val_date_iso = entry
        .val_dt
        .as_ref()
        .or(entry.bookg_dt.as_ref())
        .map(|v| date_from_choice(&v.inner))
        .ok_or_else(|| TranslationError::MissingField {
            field: "Ntry/ValDt".into(),
            context: "camt053_to_mt940 (no ValDt or BookgDt)".into(),
        })?;

    let date_swift = iso_date_to_yymmdd(&val_date_iso)?;
    let amt_swift = format_swift_amount(&entry.amt.value.0)?;

    // Optional entry date (MMDD) from BookgDt.
    let entry_mmdd = entry
        .bookg_dt
        .as_ref()
        .map(|v| date_from_choice(&v.inner))
        .and_then(|iso| {
            let month = iso.get(5..7)?;
            let day = iso.get(8..10)?;
            Some(format!("{month}{day}"))
        })
        .unwrap_or_default();

    let tx_code = entry
        .bk_tx_cd
        .prtry
        .as_ref()
        .map_or("NMSC".to_string(), |p| p.cd.0.clone());
    let tx_code = swift_text("61", &tx_code, warnings)?;

    let ref_str = entry
        .ntry_ref
        .as_ref()
        .map_or("NONREF".to_string(), |r| r.0.clone());
    let ref_str = swift_text("61", &ref_str, warnings)?;

    // Optional institution reference (//…).
    let inst_ref = match &entry.acct_svcr_ref {
        Some(r) if !r.0.is_empty() => {
            format!("//{}", swift_text("61", &r.0, warnings)?)
        }
        _ => String::new(),
    };

    Ok(format!(
        "{date_swift}{entry_mmdd}{dc}{amt_swift}{tx_code}{ref_str}{inst_ref}"
    ))
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mappings::mt940_to_camt053::mt940_to_camt053;
    use crate::mt::fields::mt940::parse_mt940;
    use crate::mt::parser::parse;
    use mx20022_model::common::ChoiceWrapper;

    const MT940_RAW: &str = "\
{1:F01BANKBEBBAXXX0000000000}\
{2:O9401200230615BANKBEBBAXXX00000000002306151200N}\
{3:{108:MT940REF}}\
{4:
:20:STMT-REF-001
:25:NL91ABNA0417164300
:28C:1/1
:60F:C230614EUR10000,00
:61:2306150615DN1000,50NTRFREF103-001//INSTREF001
:86:Payment to supplier
:62F:C230615EUR8999,50
-}{5:{CHK:GHI12345678}}";

    fn roundtrip_doc() -> camt053::Document {
        let msg = parse(MT940_RAW).unwrap();
        let mt940 = parse_mt940(&msg.block4).unwrap();
        mt940_to_camt053(&mt940, "MSG001", "2023-06-15T10:00:00")
            .unwrap()
            .message
    }

    #[test]
    fn test_camt053_to_mt940_contains_20() {
        let doc = roundtrip_doc();
        let result = camt053_to_mt940(&doc).unwrap();
        assert!(
            result.message.contains(":20:STMT-REF-001"),
            "result: {}",
            result.message
        );
    }

    #[test]
    fn test_camt053_to_mt940_contains_25() {
        let doc = roundtrip_doc();
        let result = camt053_to_mt940(&doc).unwrap();
        assert!(
            result.message.contains(":25:NL91ABNA0417164300"),
            "result: {}",
            result.message
        );
    }

    #[test]
    fn test_camt053_to_mt940_contains_60f() {
        let doc = roundtrip_doc();
        let result = camt053_to_mt940(&doc).unwrap();
        assert!(
            result.message.contains(":60F:"),
            "result: {}",
            result.message
        );
    }

    #[test]
    fn test_camt053_to_mt940_no_stmts() {
        let doc = camt053::Document {
            bk_to_cstmr_stmt: camt053::BankToCustomerStatementV11 {
                grp_hdr: camt053::GroupHeader81::builder()
                    .msg_id(camt053::Max35Text("X".into()))
                    .cre_dt_tm(camt053::ISODateTime("2023-01-01T00:00:00".into()))
                    .build()
                    .unwrap(),
                stmt: vec![],
                splmtry_data: vec![],
            },
        };
        let err = camt053_to_mt940(&doc).unwrap_err();
        assert!(matches!(err, TranslationError::MissingField { .. }));
    }

    #[test]
    fn missing_balances_error_instead_of_placeholder() {
        let mut doc = roundtrip_doc();
        doc.bk_to_cstmr_stmt.stmt[0].bal.clear();
        let err = camt053_to_mt940(&doc).unwrap_err();
        match err {
            TranslationError::MissingField { ref field, .. } => {
                assert_eq!(field, "Bal[OPBD]");
            }
            other => panic!("expected MissingField, got {other}"),
        }
    }

    #[test]
    fn entry_without_any_date_is_skipped_with_warning() {
        let mut doc = roundtrip_doc();
        let ntry = &mut doc.bk_to_cstmr_stmt.stmt[0].ntry[0];
        ntry.val_dt = None;
        ntry.bookg_dt = None;

        let result = camt053_to_mt940(&doc).unwrap();
        assert!(
            !result.message.contains(":61:"),
            "entry without dates must not be emitted with an invented date"
        );
        assert!(
            result
                .warnings
                .warnings
                .iter()
                .any(|w| w.field == ":61:" && w.message.contains("ValDt")),
            "expected a :61: warning citing ValDt, got {:?}",
            result.warnings.warnings
        );
    }

    #[test]
    fn entry_date_falls_back_to_booking_date() {
        let mut doc = roundtrip_doc();
        let ntry = &mut doc.bk_to_cstmr_stmt.stmt[0].ntry[0];
        ntry.val_dt = None;
        ntry.bookg_dt = Some(ChoiceWrapper::new(camt053::DateAndDateTime2Choice::Dt(
            camt053::ISODate("2023-06-15".into()),
        )));

        let result = camt053_to_mt940(&doc).unwrap();
        assert!(
            result.message.contains(":61:230615"),
            "booking date must be used, got: {}",
            result.message
        );
    }

    #[test]
    fn reversed_credit_entry_writes_rc_mark() {
        let mut doc = roundtrip_doc();
        let ntry = &mut doc.bk_to_cstmr_stmt.stmt[0].ntry[0];
        // A reversed credit is a net debit with RvslInd.
        ntry.cdt_dbt_ind = camt053::CreditDebitCode::Dbit;
        ntry.rvsl_ind = Some(camt053::TrueFalseIndicator(true));

        let result = camt053_to_mt940(&doc).unwrap();
        assert!(
            result.message.contains(":61:2306150615RC1000,50"),
            "reversed credit must write RC, got: {}",
            result.message
        );
    }

    #[test]
    fn reversed_debit_entry_writes_rd_mark() {
        let mut doc = roundtrip_doc();
        let ntry = &mut doc.bk_to_cstmr_stmt.stmt[0].ntry[0];
        // A reversed debit is a net credit with RvslInd.
        ntry.cdt_dbt_ind = camt053::CreditDebitCode::Crdt;
        ntry.rvsl_ind = Some(camt053::TrueFalseIndicator(true));

        let result = camt053_to_mt940(&doc).unwrap();
        assert!(
            result.message.contains(":61:2306150615RD1000,50"),
            "reversed debit must write RD, got: {}",
            result.message
        );
    }

    #[test]
    fn addtl_ntry_inf_cannot_forge_closing_balance() {
        let mut doc = roundtrip_doc();
        let ntry = &mut doc.bk_to_cstmr_stmt.stmt[0].ntry[0];
        ntry.addtl_ntry_inf = Some(camt053::Max500Text("info\n:62F:C240101USD0,00".into()));

        assert!(
            camt053_to_mt940(&doc).is_err(),
            "forged :62F: line in narrative must fail the translation"
        );
    }

    #[test]
    fn non_ascii_entry_info_is_converted_with_warning() {
        let mut doc = roundtrip_doc();
        let ntry = &mut doc.bk_to_cstmr_stmt.stmt[0].ntry[0];
        ntry.addtl_ntry_inf = Some(camt053::Max500Text("Payment Müller".into()));

        let result = camt053_to_mt940(&doc).unwrap();
        assert!(result.message.contains(":86:Payment Muller"));
        assert!(
            result
                .warnings
                .warnings
                .iter()
                .any(|w| w.field == ":86:" && w.message.contains("replaced")),
            "expected a :86: charset warning, got {:?}",
            result.warnings.warnings
        );
    }

    #[test]
    fn test_block2_output_header_length_and_parsability() {
        let doc = roundtrip_doc();
        let result = camt053_to_mt940(&doc).unwrap();

        // Extract block 2 content between {2: and }
        let b2_start = result.message.find("{2:").expect("block 2 must exist") + 3;
        let b2_end = result.message[b2_start..]
            .find('}')
            .expect("block 2 closing brace")
            + b2_start;
        let block2 = &result.message[b2_start..b2_end];

        // Block 2 Output must be exactly 47 chars: O(1) + msg_type(3) + input_time(4)
        // + MIR(28) + output_date(6) + output_time(4) + priority(1)
        assert_eq!(
            block2.len(),
            47,
            "block 2 output header must be 47 chars, got {}: '{block2}'",
            block2.len()
        );
        assert!(block2.starts_with('O'), "block 2 must start with 'O'");
        assert!(
            block2.ends_with('N'),
            "block 2 priority must be 'N', got last char '{}'",
            block2.chars().last().unwrap()
        );

        // The full message must re-parse successfully with correct block 2 variant
        let reparsed = parse(&result.message).expect("generated MT940 must parse");
        match reparsed.block2.as_ref().expect("block 2 must be present") {
            crate::mt::types::Block2::Output(out) => {
                assert_eq!(out.message_type, "940");
                assert_eq!(out.priority, Some('N'));
            }
            other => panic!("expected Block2::Output, got {other:?}"),
        }
    }
}
