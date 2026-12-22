//! Public command regressions for payment and statement integrity.

use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

const MT103: &str = include_str!("../../../testdata/translation/mt103_pacs008/input.txt");
const MT202: &str = include_str!("../../../testdata/translation/mt202_pacs009/input.txt");
const MT940: &str = include_str!("../../../testdata/translation/mt940_camt053/input.txt");
const PAYMENT: &str =
    include_str!("../../../testdata/translation/mt103_pacs008/expected_pacs008.xml");
const STATEMENT: &str =
    include_str!("../../../testdata/translation/mt940_camt053/expected_camt053.xml");
const HEADER: &str = include_str!("../../../testdata/xml/head/head_001_001_04_minimal.xml");
const NS: &str = "urn:iso:std:iso:20022:tech:xsd:pacs.008.001.13";

fn run(input: &str, options: &[&str]) -> Output {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("mx20022-integrity-{}-{id}", std::process::id()));
    std::fs::write(&path, input).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_mx20022-cli"))
        .args(options)
        .arg(&path)
        .output();
    std::fs::remove_file(path).unwrap();
    result.unwrap()
}

fn success(input: &str, options: &[&str]) -> String {
    let result = run(input, options);
    assert!(result.status.success(), "{result:?}");
    String::from_utf8(result.stdout).unwrap()
}

fn rejected(input: &str, target: &str) {
    let result = run(input, &["translate", "--to", target]);
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(
        result.stdout.is_empty(),
        "partial message returned: {result:?}"
    );
}

fn invalid(input: &str, rule: &str) {
    let result = run(input, &["validate"]);
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stdout).contains(rule),
        "{result:?}"
    );
}

fn round_trip(input: &str, mx: &str, mt: &str) -> (String, String) {
    let xml = success(
        input,
        &[
            "translate",
            "--to",
            mx,
            "--creation-time",
            "2023-06-15T10:00:00",
        ],
    );
    success(&xml, &["validate"]);
    let text = success(&xml, &["translate", "--to", mt]);
    (xml, text)
}

#[test]
fn statement_errors_are_atomic() {
    let undated = STATEMENT.replace("<ValDt><Dt>2023-06-15</Dt></ValDt>", "");
    assert!(success(&undated, &["translate", "--to", "mt940"]).contains(":61:230615"));
    let undated = undated.replace("<BookgDt><Dt>2023-06-15</Dt></BookgDt>", "");
    let start = STATEMENT.find("<Ntry>").unwrap();
    let end = STATEMENT.find("</Ntry>").unwrap() + "</Ntry>".len();
    rejected(
        &undated.replace("<Ntry>", &format!("{}<Ntry>", &STATEMENT[start..end])),
        "mt940",
    );
    for (before, after) in [
        ("REF103-001", "A{B}"),
        ("REF103-001", "A\nEXTRA"),
        ("INSTREF001", "A\nEXTRA"),
        ("Payment to supplier", "-CREDIT"),
        ("Ccy=\"EUR\">1000.50", "Ccy=\"USD\">1000.50"),
        ("Ccy=\"EUR\">8999.50", "Ccy=\"GBP\">8999.50"),
    ] {
        rejected(&STATEMENT.replace(before, after), "mt940");
    }
    rejected(&MT940.replace("EUR8999", "USD8999"), "camt053");
}

#[test]
fn intermediate_balances_sequence_and_all_forward_balances_survive() {
    let input = MT940
        .replace(":28C:1/1", ":28C:9/3")
        .replace(":60F:", ":60M:")
        .replace(":62F:", ":62M:")
        .replace(
            "-}",
            ":64:C230615EUR120,\n:65:D230616EUR100,\n:65:C230617EUR110,\n-}",
        );
    let (xml, back) = round_trip(&input, "camt053", "mt940");
    assert!(xml.contains("<PgNb>3</PgNb><LastPgInd>false</LastPgInd>"));
    for original in input.lines().filter(|line| {
        [":28C:", ":60M:", ":62M:", ":64:", ":65:"]
            .iter()
            .any(|prefix| line.starts_with(prefix))
    }) {
        assert!(back.contains(original), "{back}");
    }
}

#[test]
fn accounts_are_kept_with_their_institutions() {
    for (raw, mx, mt) in [(MT103, "pacs008", "mt103"), (MT202, "pacs009", "mt202")] {
        let input = raw
            .replace(":52A:", ":52A:/11111111\n")
            .replace(":57A:BANKDEFFXXX\n", "")
            .replace(":58A:", ":57A:/33333333\nBANKDEFFXXX\n:58A:/44444444\n")
            .replace(":59:", ":57A:/33333333\nBANKDEFFXXX\n:59:")
            .replace(":57A:", ":56A:/22222222\nCHASUS33\n:57A:");
        let (_, back) = round_trip(&input, mx, mt);
        for field in [
            ":52A:/11111111\nBANKBEBBXXX",
            ":56A:/22222222\nCHASUS33",
            ":57A:/33333333\nBANKDEFFXXX",
        ] {
            assert!(back.contains(field), "{back}");
        }
        if mt == "mt202" {
            assert!(back.contains(":58A:/44444444\nCHASUS33XXX"), "{back}");
        }
        let named = input.replace(
            ":56A:/22222222\nCHASUS33",
            ":56D:/22222222\nINTERBANK\n10 ROAD\nTOWN",
        );
        let (_, back) = round_trip(&named, mx, mt);
        assert!(
            back.contains(":56D:/22222222\nINTERBANK\n10 ROAD\nTOWN"),
            "{back}"
        );
    }
}

#[test]
fn customer_identifiers_and_names_survive_the_round_trip() {
    let input = MT103
        .replace(":50K:", ":50A:")
        .replace("JOHN DOE\n123 MAIN STREET", "CHASUS33")
        .replace(":59:", ":59A:")
        .replace("JANE SMITH\n456 HIGH STREET", "NWBKGB2L");
    let (xml, back) = round_trip(&input, "pacs008", "mt103");
    assert_eq!(xml.matches("<Id><OrgId><AnyBIC>").count(), 2);
    assert!(back.contains(":50A:/DE89370400440532013000\nCHASUS33"));
    assert!(back.contains(":59A:/GB29NWBK60161331926819\nNWBKGB2L"));
    let input = MT103.replace("123 MAIN STREET", "STREET\nCITY\nCOUNTRY");
    let (_, back) = round_trip(&input, "pacs008", "mt103");
    assert!(back.contains("/DE89370400440532013000\nJOHN DOE\nSTREET\nCITY\nCOUNTRY"));
    rejected(&PAYMENT.replace("<Nm>JOHN DOE</Nm>", ""), "mt103");
}

#[test]
fn rates_and_reporting_lines_keep_their_wire_format() {
    let lines = ["A", "B", "C"].map(|v| v.repeat(35)).join("\n");
    let input = MT103
        .replace(":52A:", ":36:1,1\n:52A:")
        .replace("-}", &format!(":77B:{lines}\n-}}"));
    let (xml, back) = round_trip(&input, "pacs008", "mt103");
    assert!(xml.contains("<XchgRate>1.1</XchgRate>"));
    assert!(back.contains(":36:1,1\n"));
    assert_eq!(xml.matches("<Inf>").count(), 3);
    assert!(back.contains(&format!(":77B:{lines}\n-}}")));
    rejected(&input.replace(":36:1,1", ":36:1.1"), "pacs008");
    rejected(&input.replace(":77B:", ":77B:EXTRA\n"), "pacs008");
    for amount in ["", "1,2,3", ",5", "1.1"] {
        rejected(&MT940.replace("1000,50", amount), "camt053");
    }
}

#[test]
fn unsafe_or_invalid_fields_return_an_error_without_panicking() {
    let branch = PAYMENT.replace("BANKDEFFXXX", "BANKDEFF123");
    assert!(success(&branch, &["translate", "--to", "mt103"]).contains("{2:I103BANKDEFFX123N}"));
    rejected(&MT103.replace("BANKDEFFXXX\n", "BANKDEFFXXXX\n"), "pacs008");
    rejected(&MT202.replace("CHASUS33XXX", "CHASUS33XXXX"), "pacs009");
    rejected(&MT103.replace("230615EUR", "230231EUR"), "pacs008");
    for date in ["1é2-06-15", "20AB-XX-YY", "2023-02-29"] {
        let bad = PAYMENT.replace(
            "2023-06-15</IntrBkSttlmDt>",
            &format!("{date}</IntrBkSttlmDt>"),
        );
        rejected(&bad, "mt103");
        invalid(&bad, "DATE_CHECK");
    }
    rejected(&PAYMENT.replace("INVOICE 12345", ":72:FORGED"), "mt103");
    rejected(
        &PAYMENT.replace(
            "<IBAN>DE89370400440532013000</IBAN>",
            "<Othr><Id>1122\nOTHER</Id></Othr>",
        ),
        "mt103",
    );
    let result = run(
        MT103,
        &[
            "translate",
            "--to",
            "pacs008",
            "--creation-time",
            "2023-02-31T10:00:00",
        ],
    );
    assert_eq!(result.status.code(), Some(1));
    assert!(result.stdout.is_empty());
}

#[test]
fn schema_checks_cover_decimal_syntax_bounds_and_cardinality() {
    for value in ["pizza", "1,1", "1.2.3", "-1", "."] {
        invalid(&PAYMENT.replace("1000.50", value), "SCHEMA_CONSTRAINT");
    }
    let start = PAYMENT.find("<CdtTrfTxInf>").unwrap();
    let end = PAYMENT.find("</CdtTrfTxInf>").unwrap() + "</CdtTrfTxInf>".len();
    invalid(
        &format!("{}{}", &PAYMENT[..start], &PAYMENT[end..]),
        "SCHEMA_CONSTRAINT",
    );
    let many = "<AdrLine>line</AdrLine>".repeat(8);
    invalid(
        &PAYMENT.replace("<AdrLine>123 MAIN STREET</AdrLine>", &many),
        "SCHEMA_CONSTRAINT",
    );
    invalid(&PAYMENT.replace(".001.13", ".001.99"), "SCHEMA_UNSUPPORTED");
}

#[test]
fn generic_rules_resolve_names_and_ignore_opaque_payloads() {
    let bad = PAYMENT.replace("GB29NWBK60161331926819", "GB97nwbk60161331926819");
    invalid(&bad, "IBAN_CHECK");
    let prefixed = bad
        .replace("<IBAN>", &format!("<p:IBAN xmlns:p=\"{NS}\">"))
        .replace("</IBAN>", "</p:IBAN>");
    invalid(&prefixed, "IBAN_CHECK");
    rejected(&prefixed, "mt103");
    let currency = PAYMENT.replace(r#"Ccy="EUR""#, "Ccy='QQQ'");
    invalid(&currency, "CURRENCY_CHECK");
    rejected(&currency, "mt103");
    let foreign = PAYMENT.replace(r#"Ccy="EUR""#, r#"xmlns:x="urn:foreign" x:Ccy="EUR""#);
    invalid(&foreign, "SCHEMA_PARSE");
    rejected(&foreign, "mt103");
    let opaque = PAYMENT.replace("</CdtTrfTxInf>", "<SplmtryData><Envlp><IBAN xmlns=\"other\">opaque</IBAN></Envlp></SplmtryData></CdtTrfTxInf>");
    success(&opaque, &["validate"]);
    let (xml, _) = round_trip(
        &MT103.replace("DE89370400440532013000", "GB97nwbk60161331926819"),
        "pacs008",
        "mt103",
    );
    assert!(xml.contains("<Othr><Id>GB97nwbk60161331926819</Id>"));
    assert!(xml.contains("<IBAN>GB29NWBK60161331926819</IBAN>"));
}

#[test]
fn validation_and_translation_select_the_same_document() {
    let body = PAYMENT.split_once("?>").unwrap().1;
    let inherited = body.replace(&format!(" xmlns=\"{NS}\""), "");
    let wrapper = format!("<Envelope xmlns=\"{NS}\">{inherited}</Envelope>");
    success(&wrapper, &["validate"]);
    assert_eq!(
        success(&wrapper, &["translate", "--to", "mt103"]),
        success(PAYMENT, &["translate", "--to", "mt103"])
    );
    for xml in [
        PAYMENT.replace("Document", "Envelope"),
        PAYMENT.replace("<CdtTrfTxInf>", "<CdtTrfTxInf xmlns=\"urn:foreign\">"),
        PAYMENT.replace("</GrpHdr>", "<Unknown/></GrpHdr>"),
        format!("<Envelope>{body}{body}</Envelope>"),
    ] {
        invalid(&xml, "SCHEMA_PARSE");
        rejected(&xml, "mt103");
    }
    invalid(&HEADER.replace("AppHdr", "AnyHeader"), "SCHEMA_PARSE");
}

#[test]
fn required_lists_are_checked_in_statements_notifications_and_requests() {
    for (fixture, tag) in [
        (
            include_str!("../../../testdata/xml/camt/camt_053_001_11_minimal.xml"),
            "Stmt",
        ),
        (
            include_str!("../../../testdata/xml/camt/camt_054_001_11_minimal.xml"),
            "Ntfctn",
        ),
        (
            include_str!("../../../testdata/xml/camt/camt_056_001_11_minimal.xml"),
            "Undrlyg",
        ),
        (
            include_str!("../../../testdata/xml/pain/pain_013_001_09_minimal.xml"),
            "CdtTrfTx",
        ),
    ] {
        success(fixture, &["validate"]);
        let (before, rest) = fixture.split_once(&format!("<{tag}>")).unwrap();
        let (_, after) = rest.split_once(&format!("</{tag}>")).unwrap();
        invalid(&format!("{before}{after}"), "SCHEMA_CONSTRAINT");
    }
}
