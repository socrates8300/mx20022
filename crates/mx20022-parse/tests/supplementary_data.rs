//! Structured supplementary data (`SplmtryData/Envlp`) must not break parsing.
//!
//! The generated model represents the opaque envelope payload as a string,
//! so `from_str` drops the nested XML content (documented data loss) instead
//! of failing with a mixed-content deserialization error.

use mx20022_model::generated::pacs::pacs_008_001_13 as pacs008;
use mx20022_parse::de::{from_str, strip_opaque_envelopes};

fn fixture() -> String {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/xml/pacs/pacs_008_001_13_minimal.xml"
    );
    std::fs::read_to_string(path).expect("fixture must exist")
}

#[test]
fn from_str_parses_message_with_structured_supplementary_data() {
    let xml = fixture().replace(
        "</FIToFICstmrCdtTrf>",
        "<SplmtryData><Envlp><Foo>bar</Foo></Envlp></SplmtryData></FIToFICstmrCdtTrf>",
    );

    let doc: pacs008::Document =
        from_str(&xml).expect("structured supplementary data must not break parsing");

    assert_eq!(doc.fi_to_fi_cstmr_cdt_trf.splmtry_data.len(), 1);
}

#[test]
fn from_str_parses_message_with_nested_document_in_supplementary_data() {
    let xml = fixture().replace(
        "</FIToFICstmrCdtTrf>",
        "<SplmtryData><Envlp><Document><Value>opaque</Value></Document></Envlp></SplmtryData></FIToFICstmrCdtTrf>",
    );

    let doc: pacs008::Document =
        from_str(&xml).expect("nested Document inside Envlp must stay opaque");

    assert_eq!(doc.fi_to_fi_cstmr_cdt_trf.splmtry_data.len(), 1);
}

#[test]
fn strip_opaque_envelopes_borrows_when_no_supplementary_data() {
    let xml = "<Document><Value/></Document>";
    let view = strip_opaque_envelopes(xml).unwrap();
    assert!(matches!(view, std::borrow::Cow::Borrowed(_)));
    assert_eq!(view, xml);
}

#[test]
fn strip_opaque_envelopes_replaces_only_envlp_content() {
    let xml = "<Document><SplmtryData><PlcAndNm>X</PlcAndNm><Envlp><Foo>bar</Foo></Envlp></SplmtryData><Keep>1</Keep></Document>";
    let view = strip_opaque_envelopes(xml).unwrap();
    assert!(view.contains("<PlcAndNm>X</PlcAndNm>"));
    assert!(view.contains("<Keep>1</Keep>"));
    assert!(!view.contains("<Foo>"));
    assert!(view.contains("<Envlp>supplementary-data-omitted</Envlp>"));
}

#[test]
fn strip_opaque_envelopes_rejects_unmatched_closing_element() {
    let err = strip_opaque_envelopes("<Document></Wrong>").unwrap_err();
    assert!(matches!(err, mx20022_parse::ParseError::InvalidEnvelope(_)));
}
