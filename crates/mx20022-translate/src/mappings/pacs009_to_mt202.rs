//! Translation from pacs.009.001.10 to MT202 Bank-to-Bank Credit Transfer text.

use mx20022_model::generated::pacs::pacs_009_001_10 as pacs009;

use crate::mappings::{
    charset::wrap_lines,
    error::{TranslationError, TranslationResult, TranslationWarnings},
    helpers::{
        format_mt_message, format_swift_amount, is_valid_bic, iso_date_to_yymmdd, swift_text,
    },
};

/// SWIFT MT line length budget for name/address fields.
const MT_LINE_LEN: usize = 35;
/// SWIFT MT max line count for option-D name fields.
const MT_MAX_LINES: usize = 4;

/// Translate a `pacs.009.001.10` `Document` to an MT202 message string.
///
/// # Errors
///
/// Returns [`TranslationError::MissingField`] when required pacs.009 fields
/// are absent, or [`TranslationError::InvalidFieldValue`] when a value cannot
/// be represented safely in SWIFT FIN text.
pub fn pacs009_to_mt202(
    doc: &pacs009::Document,
) -> Result<TranslationResult<String>, TranslationError> {
    let mut warnings = TranslationWarnings::default();

    let fi_cdt_trf = &doc.fi_cdt_trf;

    if fi_cdt_trf.cdt_trf_tx_inf.len() > 1 {
        warnings.add(
            "CdtTrfTxInf",
            "document contains multiple transactions; only the first is translated",
        );
    }

    let tx = fi_cdt_trf
        .cdt_trf_tx_inf
        .first()
        .ok_or_else(|| TranslationError::MissingField {
            field: "CdtTrfTxInf".into(),
            context: "pacs009_to_mt202".into(),
        })?;

    // :20:
    let reference = swift_text("20", &tx.pmt_id.end_to_end_id.0, &mut warnings)?;

    // :21: related reference
    let related_ref = tx.pmt_id.tx_id.as_ref().map_or("NONREF", |t| t.0.as_str());
    let related_ref = swift_text("21", related_ref, &mut warnings)?;

    // :32A: value date is mandatory in MT202; refuse rather than invent one.
    let value_date_iso = tx
        .intr_bk_sttlm_dt
        .as_ref()
        .ok_or_else(|| TranslationError::MissingField {
            field: "IntrBkSttlmDt".into(),
            context: "pacs009_to_mt202 (:32A: value date)".into(),
        })?
        .0
        .as_str();
    let value_date_swift = iso_date_to_yymmdd(value_date_iso)?;
    let ccy = swift_text("32A", &tx.intr_bk_sttlm_amt.ccy.0, &mut warnings)?;
    let amt_swift = format_swift_amount(&tx.intr_bk_sttlm_amt.value.0)?;
    let field_32a = format!("{value_date_swift}{ccy}{amt_swift}");

    // Build the field list in MT202 sequence order.
    let mut fields: Vec<(String, String)> = vec![
        ("20".into(), reference),
        ("21".into(), related_ref),
        ("32A".into(), field_32a),
    ];

    // :52a: ordering institution (Dbtr)
    if let Some(f) = agent_field(&tx.dbtr, "52A", "52D", &mut warnings)? {
        fields.push(f);
    }

    // :56a: intermediary (IntrmyAgt1)
    if let Some(intrmy) = &tx.intrmy_agt1 {
        if let Some(f) = agent_field(intrmy, "56A", "56D", &mut warnings)? {
            fields.push(f);
        }
    }

    // :57a: account with institution (CdtrAgt)
    if let Some(cdtr_agt) = &tx.cdtr_agt {
        if let Some(f) = agent_field(cdtr_agt, "57A", "57D", &mut warnings)? {
            fields.push(f);
        }
    }

    // :58a: beneficiary institution (Cdtr + CdtrAcct)
    fields.push(beneficiary_field(
        &tx.cdtr,
        tx.cdtr_acct.as_ref(),
        &mut warnings,
    )?);

    // Sender/receiver BICs are required for the MT application header.
    // A bank name is not a SWIFT address; absence of a usable BICFI is a
    // translation error.
    let sender_bic =
        extract_bic_from_fi6(&tx.dbtr).ok_or_else(|| TranslationError::MissingField {
            field: "Dbtr/FinInstnId/BICFI".into(),
            context: "pacs009_to_mt202 (block 1 sender)".into(),
        })?;
    let receiver_bic =
        extract_bic_from_fi6(&tx.cdtr).ok_or_else(|| TranslationError::MissingField {
            field: "Cdtr/FinInstnId/BICFI".into(),
            context: "pacs009_to_mt202 (block 2 receiver)".into(),
        })?;

    let mt_text = format_mt_message("202", &sender_bic, &receiver_bic, &fields)?;

    Ok(TranslationResult {
        message: mt_text,
        warnings,
    })
}

/// Build the `:58a:` beneficiary field.
///
/// A valid BIC produces `:58A:` (with the `CdtrAcct` account line when
/// present); a name-only identification produces `:58D:`.
fn beneficiary_field(
    cdtr: &pacs009::BranchAndFinancialInstitutionIdentification6,
    cdtr_acct: Option<&pacs009::CashAccount40>,
    warnings: &mut TranslationWarnings,
) -> Result<(String, String), TranslationError> {
    if let Some(bic) = extract_bic_from_fi6(cdtr) {
        let bic = swift_text("58A", &bic, warnings)?;
        if let Some(id) = cdtr_acct.and_then(|a| a.id.as_ref()) {
            let acct_line = match &id.inner {
                pacs009::AccountIdentification4Choice::IBAN(iban) => format!("/{}", iban.0),
                pacs009::AccountIdentification4Choice::Othr(othr) => format!("/{}", othr.id.0),
            };
            let acct_line = swift_text("58A", &acct_line, warnings)?;
            return Ok(("58A".into(), format!("{acct_line}\n{bic}")));
        }
        return Ok(("58A".into(), bic));
    }
    if let Some(nm) = &cdtr.fin_instn_id.nm {
        let text = swift_text("58D", &nm.0, warnings)?;
        let wrapped = match wrap_lines(&text, MT_LINE_LEN, MT_MAX_LINES) {
            Ok(lines) => lines,
            Err(e) => {
                warnings.add(
                    ":58D:",
                    format!(
                        "beneficiary name truncated: {} chars dropped (max {}x{})",
                        e.overflow_chars, MT_MAX_LINES, MT_LINE_LEN
                    ),
                );
                e.truncated
            }
        };
        return Ok(("58D".into(), wrapped.join("\n")));
    }
    Err(TranslationError::MissingField {
        field: "Cdtr/FinInstnId/BICFI".into(),
        context: "pacs009_to_mt202 (:58a: beneficiary)".into(),
    })
}

/// Build an agent field (`:52a:`, `:56a:`, `:57a:`) from a financial
/// institution identification. BIC → option A; name → option D.
fn agent_field(
    fi: &pacs009::BranchAndFinancialInstitutionIdentification6,
    tag_a: &str,
    tag_d: &str,
    warnings: &mut TranslationWarnings,
) -> Result<Option<(String, String)>, TranslationError> {
    if let Some(bic) = extract_bic_from_fi6(fi) {
        let bic = swift_text(tag_a, &bic, warnings)?;
        return Ok(Some((tag_a.to_string(), bic)));
    }
    if let Some(nm) = &fi.fin_instn_id.nm {
        let text = swift_text(tag_d, &nm.0, warnings)?;
        let wrapped = match wrap_lines(&text, MT_LINE_LEN, MT_MAX_LINES) {
            Ok(lines) => lines,
            Err(e) => {
                warnings.add(
                    format!(":{tag_d}:"),
                    format!(
                        "agent name truncated: {} chars dropped (max {}x{})",
                        e.overflow_chars, MT_MAX_LINES, MT_LINE_LEN
                    ),
                );
                e.truncated
            }
        };
        return Ok(Some((tag_d.to_string(), wrapped.join("\n"))));
    }
    Ok(None)
}

/// Extract a usable BIC. A bank name is never substituted for a SWIFT
/// address.
fn extract_bic_from_fi6(
    fi: &pacs009::BranchAndFinancialInstitutionIdentification6,
) -> Option<String> {
    fi.fin_instn_id
        .bicfi
        .as_ref()
        .map(|b| b.0.clone())
        .filter(|b| is_valid_bic(b))
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mappings::mt202_to_pacs009::mt202_to_pacs009;
    use crate::mt::fields::mt202::parse_mt202;
    use crate::mt::parser::parse;

    const MT202_RAW: &str = "\
{1:F01BANKBEBBAXXX0000000000}\
{2:I202BANKDEFFXXXXN}\
{3:{108:MT202REF}}\
{4:
:20:TXN-REF-202-001
:21:REL-REF-001
:32A:230615USD50000,00
:52A:BANKBEBBXXX
:58A:CHASUS33XXX
-}{5:{CHK:DEF12345678}}";

    fn roundtrip_doc() -> pacs009::Document {
        let msg = parse(MT202_RAW).unwrap();
        let mt202 = parse_mt202(&msg.block4).unwrap();
        mt202_to_pacs009(&mt202, "MSG001", "2023-06-15T10:00:00")
            .unwrap()
            .message
    }

    fn fi6(
        bic: Option<&str>,
        nm: Option<&str>,
    ) -> pacs009::BranchAndFinancialInstitutionIdentification6 {
        pacs009::BranchAndFinancialInstitutionIdentification6 {
            fin_instn_id: pacs009::FinancialInstitutionIdentification18 {
                bicfi: bic.map(|b| pacs009::BICFIDec2014Identifier(b.into())),
                clr_sys_mmb_id: None,
                lei: None,
                nm: nm.map(|n| pacs009::Max140Text(n.into())),
                pstl_adr: None,
                othr: None,
            },
            brnch_id: None,
        }
    }

    #[test]
    fn test_pacs009_to_mt202_contains_reference() {
        let doc = roundtrip_doc();
        let result = pacs009_to_mt202(&doc).unwrap();
        assert!(
            result.message.contains(":20:TXN-REF-202-001"),
            "result: {}",
            result.message
        );
    }

    #[test]
    fn test_pacs009_to_mt202_contains_32a() {
        let doc = roundtrip_doc();
        let result = pacs009_to_mt202(&doc).unwrap();
        assert!(
            result.message.contains(":32A:230615USD50000,00"),
            "result: {}",
            result.message
        );
    }

    #[test]
    fn test_pacs009_to_mt202_contains_21() {
        let doc = roundtrip_doc();
        let result = pacs009_to_mt202(&doc).unwrap();
        // :21: carries the related reference (from :21:REL-REF-001 in the MT source),
        // which is stored in tx_id and roundtrips correctly.
        assert!(
            result.message.contains(":21:REL-REF-001"),
            "result: {}",
            result.message
        );
    }

    #[test]
    fn test_pacs009_to_mt202_missing_sender_bic_errors() {
        let mut doc = roundtrip_doc();
        let tx = &mut doc.fi_cdt_trf.cdt_trf_tx_inf[0];
        tx.dbtr.fin_instn_id.bicfi = None;
        tx.dbtr.fin_instn_id.nm = None;

        let err = pacs009_to_mt202(&doc).unwrap_err();
        match err {
            TranslationError::MissingField { ref field, .. } => {
                assert!(
                    field.starts_with("Dbtr/"),
                    "expected Dbtr missing-field error, got: {field}"
                );
            }
            _ => panic!("expected MissingField, got: {err}"),
        }
    }

    #[test]
    fn test_pacs009_to_mt202_missing_receiver_bic_errors() {
        let mut doc = roundtrip_doc();
        let tx = &mut doc.fi_cdt_trf.cdt_trf_tx_inf[0];
        tx.cdtr.fin_instn_id.bicfi = None;
        tx.cdtr.fin_instn_id.nm = None;

        let err = pacs009_to_mt202(&doc).unwrap_err();
        match err {
            TranslationError::MissingField { ref field, .. } => {
                assert!(
                    field.starts_with("Cdtr/"),
                    "expected Cdtr missing-field error, got: {field}"
                );
            }
            _ => panic!("expected MissingField, got: {err}"),
        }
    }

    #[test]
    fn bank_name_is_not_a_swift_address() {
        let mut doc = roundtrip_doc();
        let tx = &mut doc.fi_cdt_trf.cdt_trf_tx_inf[0];
        tx.dbtr = fi6(None, Some("Deutsche Bank AG"));

        let err = pacs009_to_mt202(&doc).unwrap_err();
        assert!(
            matches!(err, TranslationError::MissingField { ref field, .. } if field.starts_with("Dbtr/")),
            "name-only Dbtr must fail, got: {err}"
        );
    }

    #[test]
    fn intrmy_agt1_maps_to_56a() {
        let mut doc = roundtrip_doc();
        let tx = &mut doc.fi_cdt_trf.cdt_trf_tx_inf[0];
        tx.intrmy_agt1 = Some(fi6(Some("CHASUS33XXX"), None));

        let result = pacs009_to_mt202(&doc).unwrap();
        assert!(
            result.message.contains(":56A:CHASUS33XXX"),
            "result: {}",
            result.message
        );
    }

    #[test]
    fn cdtr_agt_maps_to_57a() {
        let mut doc = roundtrip_doc();
        let tx = &mut doc.fi_cdt_trf.cdt_trf_tx_inf[0];
        tx.cdtr_agt = Some(fi6(Some("BANKDEFFXXX"), None));

        let result = pacs009_to_mt202(&doc).unwrap();
        assert!(
            result.message.contains(":57A:BANKDEFFXXX"),
            "result: {}",
            result.message
        );
    }

    #[test]
    fn cdtr_acct_maps_to_58a_account_line() {
        let mut doc = roundtrip_doc();
        let tx = &mut doc.fi_cdt_trf.cdt_trf_tx_inf[0];
        tx.cdtr_acct = Some(pacs009::CashAccount40 {
            id: Some(mx20022_model::common::ChoiceWrapper::new(
                pacs009::AccountIdentification4Choice::Othr(
                    pacs009::GenericAccountIdentification1 {
                        id: pacs009::Max34Text("12345678".into()),
                        schme_nm: None,
                        issr: None,
                    },
                ),
            )),
            tp: None,
            ccy: None,
            nm: None,
            prxy: None,
        });

        let result = pacs009_to_mt202(&doc).unwrap();
        assert!(
            result.message.contains(":58A:/12345678\nCHASUS33XXX"),
            "result: {}",
            result.message
        );
    }

    #[test]
    fn whole_amount_writes_decimal_comma() {
        let mut doc = roundtrip_doc();
        let tx = &mut doc.fi_cdt_trf.cdt_trf_tx_inf[0];
        tx.intr_bk_sttlm_amt.value = pacs009::ActiveCurrencyAndAmountSimpleType("1000".into());

        let result = pacs009_to_mt202(&doc).unwrap();
        assert!(
            result.message.contains(":32A:230615USD1000,"),
            "result: {}",
            result.message
        );
    }

    #[test]
    fn end_to_end_id_newline_cannot_forge_field() {
        let mut doc = roundtrip_doc();
        let tx = &mut doc.fi_cdt_trf.cdt_trf_tx_inf[0];
        tx.pmt_id.end_to_end_id = pacs009::Max35Text("REF1\n:32A:240101USD999999,00".into());

        assert!(
            pacs009_to_mt202(&doc).is_err(),
            "newline in EndToEndId must fail the translation"
        );
    }
}
