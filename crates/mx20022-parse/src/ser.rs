//! Serialization of ISO 20022 message types to XML.
//!
//! Thin wrappers around [`quick_xml::se`] that translate errors into
//! [`ParseError`].
//!
//! # Examples
//!
//! ```no_run
//! # use mx20022_parse::ser::to_string;
//! # use mx20022_model::generated::head::BusinessApplicationHeaderV04;
//! # let hdr: BusinessApplicationHeaderV04 = unimplemented!();
//! let xml = to_string(&hdr).unwrap();
//! ```

use mx20022_model::common::validate::IsoMessage;
use serde::Serialize;

use crate::ParseError;

/// XML declaration prepended when using [`to_string_with_declaration`].
const XML_DECLARATION: &str = r#"<?xml version="1.0" encoding="UTF-8"?>"#;

/// Serialize an ISO 20022 message type to an XML string.
///
/// The root element name is derived from the struct name (or `#[serde(rename)]`).
/// No XML declaration is prepended; use [`to_string_with_declaration`] if needed.
///
/// # Errors
///
/// Returns [`ParseError::Serialize`] if the value cannot be serialized.
pub fn to_string<T: Serialize>(value: &T) -> Result<String, ParseError> {
    quick_xml::se::to_string(value).map_err(ParseError::Serialize)
}

/// Serialize an ISO 20022 message type to an XML string with an XML declaration.
///
/// Prepends `<?xml version="1.0" encoding="UTF-8"?>` before the XML body.
///
/// # Errors
///
/// Returns [`ParseError::Serialize`] if the value cannot be serialized.
pub fn to_string_with_declaration<T: Serialize>(value: &T) -> Result<String, ParseError> {
    let body = quick_xml::se::to_string(value).map_err(ParseError::Serialize)?;
    Ok(format!("{XML_DECLARATION}{body}"))
}

/// Serialize a complete ISO 20022 message, writing its schema namespace on
/// the root element.
///
/// The namespace comes from [`IsoMessage::xml_namespace`], so the output is
/// a namespace-carrying ISO 20022 document that envelope detection and
/// schema validation accept. Prefer this over [`to_string`] for message
/// types.
///
/// # Errors
///
/// Returns [`ParseError::Serialize`] if the value cannot be serialized, or
/// [`ParseError::InvalidEnvelope`] if the serialized root element is
/// malformed.
pub fn to_string_message<T: Serialize + IsoMessage>(value: &T) -> Result<String, ParseError> {
    let body = quick_xml::se::to_string(value).map_err(ParseError::Serialize)?;
    inject_root_namespace(&body, value.xml_namespace())
}

/// Serialize a complete ISO 20022 message with an XML declaration and its
/// schema namespace on the root element.
///
/// Combines [`to_string_message`] with the
/// `<?xml version="1.0" encoding="UTF-8"?>` declaration.
///
/// # Errors
///
/// Returns [`ParseError::Serialize`] if the value cannot be serialized, or
/// [`ParseError::InvalidEnvelope`] if the serialized root element is
/// malformed.
pub fn to_string_message_with_declaration<T: Serialize + IsoMessage>(
    value: &T,
) -> Result<String, ParseError> {
    Ok(format!("{XML_DECLARATION}{}", to_string_message(value)?))
}

/// Insert `xmlns="..."` into the root start tag of freshly serialized XML.
///
/// The input is produced by [`quick_xml::se::to_string`], so it always
/// begins with `<RootElementName` followed by attributes, `>`, or `/>`.
fn inject_root_namespace(xml: &str, namespace: &str) -> Result<String, ParseError> {
    let rest = xml.strip_prefix('<').ok_or_else(|| {
        ParseError::InvalidEnvelope("serialized XML does not start with a root element".to_owned())
    })?;
    let name_end = rest
        .find(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/')
        .ok_or_else(|| {
            ParseError::InvalidEnvelope("serialized XML root element is not terminated".to_owned())
        })?;
    let (name, tail) = rest.split_at(name_end);
    if name.is_empty() {
        return Err(ParseError::InvalidEnvelope(
            "serialized XML root element has no name".to_owned(),
        ));
    }
    Ok(format!("<{name} xmlns=\"{namespace}\"{tail}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_string_with_declaration_prepends_declaration() {
        #[derive(serde::Serialize)]
        struct Msg {
            value: u32,
        }

        let result = to_string_with_declaration(&Msg { value: 42 }).unwrap();
        assert!(
            result.starts_with(r#"<?xml version="1.0" encoding="UTF-8"?>"#),
            "expected XML declaration at start, got: {result}"
        );
        assert!(
            result.contains("<value>42</value>"),
            "expected body in output"
        );
    }

    #[test]
    fn to_string_no_declaration() {
        #[derive(serde::Serialize)]
        struct Msg {
            value: u32,
        }

        let result = to_string(&Msg { value: 7 }).unwrap();
        assert!(
            !result.starts_with("<?xml"),
            "to_string must not include XML declaration"
        );
        assert!(result.contains("<value>7</value>"));
    }

    #[test]
    fn to_string_message_writes_schema_namespace_on_root() {
        use mx20022_model::generated::pacs::pacs_008_001_13 as pacs008;

        let doc = pacs008::Document {
            fi_to_fi_cstmr_cdt_trf: pacs008::FIToFICustomerCreditTransferV13::builder()
                .grp_hdr(
                    pacs008::GroupHeader131::builder()
                        .msg_id(pacs008::Max35Text("MSG001".into()))
                        .cre_dt_tm(pacs008::ISODateTime("2023-06-15T10:00:00".into()))
                        .nb_of_txs(pacs008::Max15NumericText("1".into()))
                        .sttlm_inf(pacs008::SettlementInstruction15 {
                            sttlm_mtd: pacs008::SettlementMethod1Code::Inda,
                            sttlm_acct: None,
                            clr_sys: None,
                            instg_rmbrsmnt_agt: None,
                            instg_rmbrsmnt_agt_acct: None,
                            instd_rmbrsmnt_agt: None,
                            instd_rmbrsmnt_agt_acct: None,
                            thrd_rmbrsmnt_agt: None,
                            thrd_rmbrsmnt_agt_acct: None,
                        })
                        .build()
                        .unwrap(),
                )
                .cdt_trf_tx_inf(vec![])
                .build()
                .unwrap(),
        };

        let xml = to_string_message(&doc).unwrap();
        assert!(
            xml.starts_with("<Document xmlns=\"urn:iso:std:iso:20022:tech:xsd:pacs.008.001.13\">"),
            "root must carry the schema namespace, got: {xml}"
        );
        let detected = crate::envelope::detect_message_type(&xml).unwrap();
        assert_eq!(detected.dotted(), "pacs.008.001.13");
    }

    #[test]
    fn to_string_message_with_declaration_prepends_declaration_and_namespace() {
        use mx20022_model::generated::camt::camt_053_001_11 as camt053;

        let doc = camt053::Document {
            bk_to_cstmr_stmt: camt053::BankToCustomerStatementV11 {
                grp_hdr: camt053::GroupHeader81::builder()
                    .msg_id(camt053::Max35Text("MSG001".into()))
                    .cre_dt_tm(camt053::ISODateTime("2023-06-15T10:00:00".into()))
                    .build()
                    .unwrap(),
                stmt: vec![],
                splmtry_data: vec![],
            },
        };

        let xml = to_string_message_with_declaration(&doc).unwrap();
        assert!(xml.starts_with(r#"<?xml version="1.0" encoding="UTF-8"?><Document xmlns="urn:iso:std:iso:20022:tech:xsd:camt.053.001.11">"#));
    }

    #[test]
    fn inject_root_namespace_keeps_existing_attributes() {
        let xml = inject_root_namespace("<Root a=\"1\"><x/></Root>", "urn:test").unwrap();
        assert_eq!(xml, "<Root xmlns=\"urn:test\" a=\"1\"><x/></Root>");
    }

    #[test]
    fn inject_root_namespace_handles_empty_root() {
        let xml = inject_root_namespace("<Root/>", "urn:test").unwrap();
        assert_eq!(xml, "<Root xmlns=\"urn:test\"/>");
    }

    #[test]
    fn inject_root_namespace_rejects_missing_root() {
        assert!(inject_root_namespace("no root", "urn:test").is_err());
        assert!(inject_root_namespace("<", "urn:test").is_err());
    }
}
