//! Select the payment or standalone header using the full namespace context.
//! The caller keeps the original XML for independent scheme checks.

use std::collections::BTreeMap;

use mx20022_parse::{de::document_xml, ParseError};
use quick_xml::{events::Event, name::ResolveResult, reader::NsReader, XmlVersion};
use serde::de::DeserializeOwned;

pub(super) struct Payload<'a> {
    xml: &'a str,
    pub fields: BTreeMap<String, Vec<String>>,
}

fn invalid(error: impl std::fmt::Display) -> ParseError {
    ParseError::InvalidEnvelope(error.to_string())
}

impl<'a> Payload<'a> {
    /// The view has already had opaque supplementary content removed.
    pub fn read(view: &'a str, message_type: &str) -> Result<Self, ParseError> {
        let header = message_type.starts_with("head.");
        let xml = if header { view } else { document_xml(view)? };
        let root = if header { "AppHdr" } else { "Document" };
        let expected = format!("urn:iso:std:iso:20022:tech:xsd:{message_type}");
        let mut fields: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut reader = NsReader::from_str(view);
        reader.config_mut().expand_empty_elements = true;
        let mut depth = 0usize;
        let mut payload_depth = None;
        let mut current = None;
        loop {
            let (namespace, event) = reader.read_resolved_event().map_err(invalid)?;
            match event {
                Event::Start(element) => {
                    depth += 1;
                    let local = element.local_name();
                    let tag = local.as_ref();
                    if header && depth == 1 && tag != root {
                        return Err(invalid("expected AppHdr as the header root"));
                    }
                    if tag == root && payload_depth.is_none() {
                        payload_depth = Some(depth);
                    }
                    if payload_depth.is_none() {
                        continue;
                    }
                    if !matches!(namespace, ResolveResult::Bound(ns) if ns.as_ref() == expected) {
                        return Err(invalid(format!(
                            "unexpected namespace for {tag}, expected {expected}"
                        )));
                    }
                    for attr in element.attributes() {
                        let attr = attr.map_err(invalid)?;
                        if attr.key.as_namespace_binding().is_some() {
                            continue;
                        }
                        // The schemas declare Ccy as an unqualified attribute.
                        // Serde would otherwise match a foreign x:Ccy by local name.
                        if attr.key.local_name().as_ref() == "Ccy" {
                            if attr.key.prefix().is_some() {
                                return Err(invalid("Ccy must be an unqualified attribute"));
                            }
                            let value = attr
                                .normalized_value(XmlVersion::Explicit1_0)
                                .map_err(invalid)?;
                            fields
                                .entry("@Ccy".into())
                                .or_default()
                                .push(value.into_owned());
                        }
                    }
                    if current.is_some() {
                        return Err(invalid(format!("unexpected child {tag} in scalar field")));
                    }
                    if matches!(
                        tag,
                        "BICFI"
                            | "AnyBIC"
                            | "BIC"
                            | "IBAN"
                            | "Ccy"
                            | "LEI"
                            | "CreDtTm"
                            | "IntrBkSttlmDt"
                            | "BizMsgIdr"
                            | "MsgId"
                    ) {
                        current = Some((tag.to_owned(), String::new()));
                    }
                }
                Event::Text(text) => {
                    if let Some((_, value)) = &mut current {
                        value.push_str(text.as_ref());
                    }
                }
                Event::CData(text) => {
                    if let Some((_, value)) = &mut current {
                        value.push_str(text.as_ref());
                    }
                }
                Event::GeneralRef(entity) => {
                    if let Some((_, value)) = &mut current {
                        let reference = format!("&{};", entity.as_ref());
                        value.push_str(&quick_xml::escape::unescape(&reference).map_err(invalid)?);
                    }
                }
                Event::End(_) => {
                    if let Some((tag, value)) = current.take() {
                        fields.entry(tag).or_default().push(value);
                    }
                    if payload_depth == Some(depth) {
                        payload_depth = None;
                    }
                    depth = depth
                        .checked_sub(1)
                        .ok_or_else(|| invalid("unexpected closing element"))?;
                }
                Event::Eof => break,
                _ => {}
            }
        }
        Ok(Self { xml, fields })
    }

    /// Serde normally discards unrecognised children. Namespace declarations
    /// are metadata and may appear on any element.
    pub fn deserialize<T: DeserializeOwned>(&self) -> Result<T, ParseError> {
        let mut de = quick_xml::de::Deserializer::from_str(self.xml);
        let mut unexpected = None;
        let message = serde_ignored::deserialize(&mut de, |path| {
            let path = path.to_string();
            let key = path.rsplit('.').next().unwrap_or_default();
            if key != "@xmlns" && !key.starts_with("@xmlns:") && unexpected.is_none() {
                unexpected = Some(path);
            }
        })?;
        if let Some(path) = unexpected {
            return Err(invalid(format!("unexpected field {path}")));
        }
        Ok(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_generic_elements_and_attributes() {
        let xml = r#"<Document xmlns="urn:iso:std:iso:20022:tech:xsd:pacs.008.001.13">
            <IBAN>one</IBAN><IBAN>tw&#111;</IBAN><Amt Ccy='EUR'>1</Amt></Document>"#;
        let payload = Payload::read(xml, "pacs.008.001.13").unwrap();
        assert_eq!(payload.fields["IBAN"].first().unwrap(), "one");
        assert_eq!(payload.fields["IBAN"], ["one", "two"]);
        assert_eq!(payload.fields["@Ccy"], ["EUR"]);
    }
}
