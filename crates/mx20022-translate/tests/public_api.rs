//! Exercise the public migration instructions from a downstream crate.

use mx20022_model::common::validate::{ConstraintViolation, IsoMessage, Validatable};
use mx20022_translate::{mappings::helpers::format_mt_message, mt::fields::mt202::Mt202};

struct CustomMessage;

impl Validatable for CustomMessage {
    fn validate_constraints(&self, _: &str, _: &mut Vec<ConstraintViolation>) {}
}

impl IsoMessage for CustomMessage {
    fn message_type(&self) -> &'static str {
        "pacs.008.001.13"
    }
    fn root_path(&self) -> &'static str {
        "/Document"
    }
    fn xml_namespace(&self) -> &'static str {
        "urn:iso:std:iso:20022:tech:xsd:pacs.008.001.13"
    }
}

#[test]
fn downstream_migration() -> Result<(), Box<dyn std::error::Error>> {
    assert!(CustomMessage
        .xml_namespace()
        .ends_with(CustomMessage.message_type()));
    let transfer = Mt202 {
        transaction_reference: "R".into(),
        related_reference: "X".into(),
        value_date: "2023-06-15".into(),
        currency: "EUR".into(),
        amount: "1".into(),
        beneficiary_institution: Default::default(),
        time_indication: None,
        ordering_institution: None,
        senders_correspondent: None,
        receivers_correspondent: None,
        intermediary: None,
        account_with_institution: None,
        sender_to_receiver_info: None,
    };
    let fields = [("20".into(), transfer.transaction_reference)];
    let output: String = format_mt_message("202", "BANKBEBB", "BANKDEFF123", &fields)?;
    assert!(output.contains("{2:I202BANKDEFFX123N}"));
    Ok(())
}

#[test]
fn malformed_header_and_field_parts_cannot_create_extra_fields() {
    for bad in ["BANKDEFF1", "BANKDEFF12", "BANKDEFFXXXX", "BANKDEFFé"] {
        assert!(format_mt_message("103", bad, "BANKBEBB", &[]).is_err());
        assert!(format_mt_message("103", "BANKBEBB", bad, &[]).is_err());
    }
    assert!(format_mt_message("103}\n{4:", "BANKBEBB", "BANKDEFF", &[]).is_err());
    for (tag, value) in [
        ("20:X\n:21", "Y"),
        ("5a", "X"),
        ("70", ":72:FAKE"),
        ("86", "-END"),
    ] {
        assert!(
            format_mt_message("103", "BANKBEBB", "BANKDEFF", &[(tag.into(), value.into())])
                .is_err()
        );
    }
}
