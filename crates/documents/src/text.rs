//! Files that are text already, or mail: plain text, CSV, HTML and .eml.

use mail_parser::decoders::html::html_to_text;
use mail_parser::{MessageParser, MimeHeaders};

/// Text files that are no use to read: drawings and models are thousands
/// of lines of coordinates.
const CAD: &[&str] = &[
    "dxf", "step", "stp", "igs", "iges", "stl", "obj", "x_t", "nc", "gcode",
];

pub fn read(ext: &str, mime: &str, bytes: &[u8]) -> Result<String, String> {
    if CAD.contains(&ext) {
        return Err(format!(
            "It's a CAD file (.{ext}), which can't be read here. A PDF of the drawing can be."
        ));
    }
    if ext == "eml" || mime == "message/rfc822" {
        return email(bytes).ok_or_else(|| "The attached email is unreadable.".into());
    }
    // An ISO media file: "ftyp" and its brand.
    if bytes.get(4..8) == Some(b"ftyp") {
        let brand = bytes.get(8..12).unwrap_or_default();
        return Err(match brand {
            b"heic" | b"heix" | b"hevc" | b"heim" | b"heis" | b"mif1" | b"msf1" => {
                "It's a HEIC photo, the iPhone's own format, which can't be read here. Sent as a JPEG it can be.".into()
            }
            b"avif" | b"avis" => "It's an AVIF picture, which can't be read here.".into(),
            _ => "It's a video or a recording, which can't be read here.".into(),
        });
    }
    if bytes.starts_with(b"{\\rtf") {
        return Err("It's a rich text (.rtf) document, which can't be read here. Saved as .docx or PDF it can be.".into());
    }
    let text = decode(bytes).ok_or_else(|| match ext {
        "" => "It isn't a kind of file that can be read here.".to_owned(),
        ext => format!(".{ext} files can't be read here."),
    })?;
    Ok(
        if matches!(ext, "htm" | "html" | "xhtml") || mime == "text/html" {
            html_to_text(&text)
        } else {
            text
        },
    )
}

/// The text in `bytes`: Unicode, or Windows' Western characters when it
/// isn't. `None` when they aren't text.
fn decode(bytes: &[u8]) -> Option<String> {
    if let Some((encoding, _)) = encoding_rs::Encoding::for_bom(bytes) {
        return Some(encoding.decode(bytes).0.into_owned());
    }
    if bytes.contains(&0) {
        return None;
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(text.to_owned()),
        Err(_) => {
            // Text has few control characters whatever its encoding.
            let odd = bytes
                .iter()
                .filter(|&&b| b < 32 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0C))
                .count();
            (odd * 100 < bytes.len())
                .then(|| encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned())
        }
    }
}

fn email(bytes: &[u8]) -> Option<String> {
    let m = MessageParser::default().parse(bytes)?;
    let mut out = String::new();
    for name in ["From", "To", "Cc", "Date", "Subject"] {
        if name == "Subject" {
            if let Some(subject) = m.subject() {
                out.push_str(&format!("Subject: {subject}\n"));
            }
        } else if let Some(value) = m.header_raw(name) {
            out.push_str(&format!("{name}: {}\n", value.trim()));
        }
    }
    let files: Vec<&str> = m
        .attachments()
        .filter_map(|a| a.attachment_name())
        .collect();
    if !files.is_empty() {
        out.push_str(&format!(
            "Attachments, which can't be opened from here: {}\n",
            files.join(", ")
        ));
    }
    out.push('\n');
    out.push_str(&m.body_text(0).unwrap_or_default());
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_read_whatever_its_encoding() {
        let read = |bytes: &[u8]| read("csv", "text/csv", bytes);
        assert_eq!(read("Café,1".as_bytes()).unwrap(), "Café,1");
        assert_eq!(read(b"Caf\xe9,1").unwrap(), "Café,1");
        let utf16: Vec<u8> = "\u{feff}Café,1"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(read(&utf16).unwrap(), "Café,1");
        assert!(read(b"\x01\x02\xff\x03\x04").is_err());
    }

    #[test]
    fn web_pages_and_emails_come_as_their_words() {
        let page =
            b"<html><head><style>p{}</style></head><body><p>Total: <b>$42</b></p></body></html>";
        let text = read("html", "", page).unwrap();
        assert!(text.contains("Total: $42") && !text.contains('<'), "{text}");

        let eml = b"From: Ana <ana@example.com>\r\nTo: me@work.example\r\nSubject: =?utf-8?q?Caf=C3=A9?=\r\n\
            Content-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nSee attached.\r\n\
            --b\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"q.pdf\"\r\n\r\nx\r\n--b--\r\n";
        let text = read("eml", "message/rfc822", eml).unwrap();
        for part in [
            "From: Ana <ana@example.com>",
            "Subject: Café",
            "q.pdf",
            "See attached.",
        ] {
            assert!(text.contains(part), "{part} in {text}");
        }
    }

    #[test]
    fn a_phones_photo_is_named_for_what_it_is() {
        let why = read("heic", "image/heic", b"\0\0\0\x18ftypheic\0\0\0\0").unwrap_err();
        assert!(why.contains("HEIC"), "{why}");
    }
}
