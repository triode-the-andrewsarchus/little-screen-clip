use super::*;
use std::path::Path;
const MSG: &[u8] = include_bytes!("../../../tests/fixtures/harbor.msg");
const TEMPLATE: &[u8] = include_bytes!("../../../tests/fixtures/harbor.oft");
const TNEF: &[u8] = include_bytes!("../../../tests/fixtures/winmail.dat");

#[test]
fn messages_templates_and_tnef_are_inert_and_preserve_envelope_fields() {
    let token = AtomicBool::new(false);
    let message = Document::from_file(Path::new("Harbor.MSG"), MSG, &token).unwrap();
    assert_eq!(message.subject, "Harbor inspection · Pier 4");
    assert!(message.excerpt().contains("survey crew"));
    for (label, expected) in [
        ("From", "office@example.org"),
        ("To", "pier@example.org"),
        ("In-Reply-To", "survey@harbor"),
        ("Message-ID", "east@harbor"),
    ] {
        assert!(
            message
                .headers
                .iter()
                .any(|(k, v)| k == label && v.contains(expected)),
            "{label}"
        );
    }
    let template = read(MailKind::Template, TEMPLATE, &token).unwrap();
    assert!(template.subject.contains("template"));
    let tnef = Document::from_file(Path::new("WINMAIL.DAT"), TNEF, &token).unwrap();
    assert!(tnef.excerpt().contains("east gate"));
    for doc in [message, template, tnef] {
        assert_eq!(doc.attachments.len(), 1);
        assert_eq!(doc.attachments[0].name, "plan.txt");
        assert_eq!(doc.attachments[0].bytes, 15);
        assert!(!doc.source.contains("Berths A and B"));
        assert!(doc.problems.is_empty());
    }
}

#[test]
fn unrelated_compound_files_and_invalid_lengths_are_rejected() {
    let mut damaged = TNEF.to_vec();
    damaged[15] ^= 1;
    for bytes in [&damaged[..], &TNEF[..11], MSG] {
        assert!(read(MailKind::Tnef, bytes, &false.into()).is_err());
    }
    assert!(read(MailKind::Message, TNEF, &false.into()).is_err());
    assert!(read(MailKind::Message, MSG, &true.into()).is_err());
    assert!(Document::from_file(Path::new("other.dat"), TNEF, &false.into()).is_err());
    assert!(
        tnef::read(
            b"\x78\x9f\x3e\x22\x01\x02\x01\x03\x90\x06\x00\xff\xff\xff\xff",
            &false.into()
        )
        .is_err()
    );
}

#[test]
fn unicode_named_and_multivalue_properties_do_not_shift_the_next_field() {
    let mut props = 2u32.to_le_bytes().to_vec();
    props.extend(0x80011003u32.to_le_bytes());
    props.extend([0; 16]);
    props.extend(1u32.to_le_bytes());
    props.extend(4u32.to_le_bytes());
    props.extend(b"X\0\0\0");
    props.extend(2u32.to_le_bytes());
    props.extend([0; 8]);
    props.extend(0x3707001fu32.to_le_bytes());
    props.extend(1u32.to_le_bytes());
    props.extend(4u32.to_le_bytes());
    props.extend([0xe9, 0, 0, 0]);
    let mut input = TNEF.to_vec();
    input.push(2);
    input.extend(0x069005u32.to_le_bytes());
    input.extend((props.len() as u32).to_le_bytes());
    input.extend(&props);
    input.extend(props.iter().map(|&v| v as u16).sum::<u16>().to_le_bytes());
    let doc = read(MailKind::Tnef, &input, &false.into()).unwrap();
    assert_eq!(doc.attachments[0].name, "é");
}

#[test]
#[ignore = "requires bubblewrap and clip-design-worker"]
fn compressed_rich_text_is_extracted_in_the_document_sandbox() {
    let rtf = compressed_rtf::compress_rtf(r"{\rtf1\ansi Pier \b four\b0 .}").unwrap();
    let (text, _) = crate::inspection::outlook_text(&rtf, &false.into()).unwrap();
    assert!(text.contains("Pier four"));
    let mut damaged = rtf;
    damaged[4..8].fill(0xff);
    assert!(crate::inspection::outlook_text(&damaged, &false.into()).is_err());
}
