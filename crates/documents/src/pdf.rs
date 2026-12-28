//! PDFs: a few pages at a time, for the model to look at or as their text.

use std::panic::{AssertUnwindSafe, catch_unwind};

use pdf_extract::{Document, PlainTextOutput, output_doc_page};

use crate::{PART_CHARS, Reading, Request, Shown};

/// Pages shown at a time. Each costs the model a picture and its text.
const PAGES: usize = 20;
/// The most a run of pages may weigh; heavier ones come as text.
const MAX_BYTES: usize = 12 * 1024 * 1024;

pub fn read(request: &Request, bytes: &[u8]) -> Result<Reading, String> {
    let mut doc = Document::load_mem(bytes)
        .map_err(|e| format!("The PDF is damaged and couldn't be opened: {e}."))?;
    let locked = doc.is_encrypted();
    if locked && doc.decrypt("").is_err() {
        return Err("The PDF needs a password to open.".into());
    }
    let count = doc.get_pages().len();
    if count == 0 {
        return Err("The PDF has no pages.".into());
    }
    let start = request.start;
    if start >= count {
        return Err(format!("The PDF has only {count} pages."));
    }
    if request.pdfs {
        // A scan's pages are heavy: fewer of them then.
        let mut run = PAGES.min(count - start);
        while run > 0 {
            let end = start + run;
            let shown = if run == count && !locked {
                Some(bytes.to_vec())
            } else {
                only(&doc, start, end)
            };
            if let Some(shown) = shown.filter(|s| s.len() <= MAX_BYTES) {
                return Ok(Reading {
                    text: format!("A PDF: {}.", pages(start, end, count)),
                    file: Some(Shown::new("application/pdf", &shown)),
                    next: (end < count).then_some(end),
                });
            }
            run /= 2;
        }
    }
    as_text(&doc, start, count)
}

fn pages(start: usize, end: usize, count: usize) -> String {
    match (count, end - start) {
        (1, _) => "the one page".into(),
        (_, n) if n == count => format!("all {count} pages"),
        (_, 1) => format!("page {end} of {count}"),
        _ => format!("pages {}–{end} of {count}", start + 1),
    }
}

/// A PDF of just pages `start..end`.
fn only(doc: &Document, start: usize, end: usize) -> Option<Vec<u8>> {
    let mut doc = doc.clone();
    let others: Vec<u32> = (1..=doc.get_pages().len())
        .filter(|&n| n <= start || n > end)
        .map(|n| n as u32)
        .collect();
    if !others.is_empty() {
        doc.delete_pages(&others);
        // What leads to other pages would keep them in the file.
        if let Ok(catalog) = doc.catalog_mut() {
            for key in [
                &b"Outlines"[..],
                b"Dests",
                b"Names",
                b"StructTreeRoot",
                b"PageLabels",
            ] {
                catalog.remove(key);
            }
        }
        doc.prune_objects();
    }
    let mut out = Vec::new();
    doc.save_to(&mut out).ok()?;
    // Still a PDF with those pages, and open, or it isn't worth sending.
    let kept = Document::load_mem(&out).ok()?;
    (kept.get_pages().len() == end - start && !kept.is_encrypted()).then_some(out)
}

/// The text of the pages from `start` on, until there's enough for a part.
fn as_text(doc: &Document, start: usize, count: usize) -> Result<Reading, String> {
    let mut text = String::new();
    let mut end = start;
    let mut found = false;
    while end < count && (end - start) < PAGES * 5 && text.chars().count() < PART_CHARS {
        end += 1;
        let page = page_text(doc, end as u32);
        found |= !page.trim().is_empty();
        text.push_str(&format!("[Page {end} of {count}]\n{}\n\n", page.trim()));
    }
    if !found {
        return Err(format!(
            "There's no text on {} of the PDF: it's likely a scan, which is only pictures.",
            pages(start, end, count)
        ));
    }
    if text.chars().count() > PART_CHARS * 2 {
        text = text.chars().take(PART_CHARS * 2).collect();
        text.push_str("\n[The rest of this page is left out.]");
    }
    Ok(Reading {
        text,
        file: None,
        next: (end < count).then_some(end),
    })
}

/// A page's text, laid out if the better reader manages it: it panics on
/// fonts it doesn't know.
fn page_text(doc: &Document, page: u32) -> String {
    let laid_out = catch_unwind(AssertUnwindSafe(|| {
        let mut text = String::new();
        output_doc_page(doc, &mut PlainTextOutput::new(&mut text), page)
            .ok()
            .map(|()| text)
    }));
    match laid_out {
        Ok(Some(text)) if !text.trim().is_empty() => text,
        _ => catch_unwind(AssertUnwindSafe(|| doc.extract_text(&[page]).ok()))
            .ok()
            .flatten()
            .unwrap_or_default(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use pdf_extract::content::{Content, Operation};
    use pdf_extract::{Object, Stream, dictionary};

    /// A PDF with a page for each text; an empty one is a blank page.
    pub(crate) fn pdf(texts: &[&str]) -> Vec<u8> {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let font = doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
            "Encoding" => "WinAnsiEncoding",
        });
        let kids: Vec<Object> = texts
            .iter()
            .map(|text| {
                let mut operations = Vec::new();
                if !text.is_empty() {
                    operations = vec![
                        Operation::new("BT", vec![]),
                        Operation::new("Tf", vec!["F1".into(), 12.into()]),
                        Operation::new("Td", vec![72.into(), 700.into()]),
                        Operation::new("Tj", vec![Object::string_literal(*text)]),
                        Operation::new("ET", vec![]),
                    ];
                }
                let content = Content { operations }.encode().unwrap();
                let content = doc.add_object(Stream::new(dictionary! {}, content));
                doc.add_object(dictionary! {
                    "Type" => "Page", "Parent" => pages_id, "Contents" => content,
                    "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
                    "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
                })
                .into()
            })
            .collect();
        let count = kids.len() as i64;
        doc.objects.insert(
            pages_id,
            dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }.into(),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", catalog);
        let mut out = Vec::new();
        doc.save_to(&mut out).unwrap();
        out
    }

    fn request(start: usize, pdfs: bool) -> Request {
        Request {
            name: "q.pdf".into(),
            start,
            pdfs,
            ..Request::default()
        }
    }

    #[test]
    fn a_short_pdf_is_shown_as_it_came() {
        let bytes = pdf(&["Invoice 42", "Total $1,280.00"]);
        let reading = read(&request(0, true), &bytes).unwrap();
        assert_eq!(reading.text, "A PDF: all 2 pages.");
        assert_eq!(reading.next, None);
        let file = reading.file.unwrap();
        assert_eq!(file.mime, "application/pdf");
        assert_eq!(STANDARD.decode(file.data).unwrap(), bytes);
    }

    #[test]
    fn a_long_pdf_is_shown_a_run_of_pages_at_a_time() {
        let texts: Vec<String> = (1..=45).map(|n| format!("Sheet {n}")).collect();
        let bytes = pdf(&texts.iter().map(String::as_str).collect::<Vec<_>>());
        let mut start = 0;
        for (said, first, last) in [
            ("pages 1–20 of 45", "Sheet 1", "Sheet 20"),
            ("pages 21–40 of 45", "Sheet 21", "Sheet 40"),
            ("pages 41–45 of 45", "Sheet 41", "Sheet 45"),
        ] {
            let reading = read(&request(start, true), &bytes).unwrap();
            assert_eq!(reading.text, format!("A PDF: {said}."));
            let part = STANDARD.decode(reading.file.unwrap().data).unwrap();
            let part = Document::load_mem(&part).unwrap();
            assert_eq!(page_text(&part, 1).trim(), first);
            let count = part.get_pages().len() as u32;
            assert_eq!(page_text(&part, count).trim(), last);
            start = reading.next.unwrap_or(45);
        }
        assert_eq!(start, 45);
        assert!(read(&request(45, true), &bytes).is_err());
    }

    #[test]
    fn a_heavy_scan_is_shown_fewer_pages_at_a_time() {
        let mut doc = Document::load_mem(&pdf(&[""; 8])).unwrap();
        for page in doc.get_pages().into_values() {
            // Noise, which doesn't pack.
            let mut seed = page.0;
            let scan: Vec<u8> = (0..5 * 1024 * 1024)
                .map(|_| {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    (seed >> 16) as u8
                })
                .collect();
            let scan = doc.add_object(Stream::new(dictionary! {}, scan));
            doc.get_object_mut(page)
                .and_then(Object::as_dict_mut)
                .unwrap()
                .set("Contents", scan);
        }
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        let reading = read(&request(0, true), &bytes).unwrap();
        assert_eq!(reading.text, "A PDF: pages 1–2 of 8.");
        assert_eq!(reading.next, Some(2));
    }

    #[test]
    fn a_provider_without_pdfs_gets_the_text() {
        let bytes = pdf(&["Invoice 42", "Total due Friday"]);
        let reading = read(&request(0, false), &bytes).unwrap();
        assert!(reading.file.is_none());
        assert!(
            reading.text.contains("[Page 1 of 2]\nInvoice 42"),
            "{}",
            reading.text
        );
        assert!(
            reading.text.contains("Total due Friday"),
            "{}",
            reading.text
        );

        let scan = read(&request(0, false), &pdf(&["", ""])).unwrap_err();
        assert!(scan.contains("scan"), "{scan}");
    }

    #[test]
    fn a_damaged_pdf_is_an_error() {
        assert!(read(&request(0, true), b"%PDF-1.7\nnothing").is_err());
    }
}
