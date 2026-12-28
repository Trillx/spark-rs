//! Word, Excel, PowerPoint and OpenDocument files, which are zips of XML,
//! and other zips, whose contents are listed.

use std::io::{Cursor, Read};

use calamine::{Data, DataRef, Reader as _, Xls, XlsOptions, Xlsx};
use quick_xml::events::Event;
use zip::ZipArchive;

use crate::MAX_CHARS;

/// What a zip may unpack to: a few kilobytes can hold gigabytes.
const MAX_UNPACKED: u64 = 300 * 1024 * 1024;
/// Cells an old .xls may have across its sheets, empty ones included.
const MAX_XLS_CELLS: usize = 4_000_000;
/// Files listed of a zip.
const MAX_LISTED: usize = 200;
/// Empty columns kept between two cells of a row.
const MAX_GAP: u32 = 20;

type Zip<'a> = ZipArchive<Cursor<&'a [u8]>>;

pub fn read_zip(bytes: &[u8]) -> Result<String, String> {
    let mut zip = ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| format!("The file is damaged and couldn't be opened: {e}."))?;
    let has = |zip: &Zip, name: &str| zip.index_for_name(name).is_some();
    if has(&zip, "word/document.xml") {
        check_size(&mut zip, MAX_UNPACKED)?;
        word(&mut zip)
    } else if has(&zip, "xl/workbook.xml") {
        check_size(&mut zip, MAX_UNPACKED)?;
        excel(bytes)
    } else if has(&zip, "ppt/presentation.xml") {
        check_size(&mut zip, MAX_UNPACKED)?;
        slides(&mut zip)
    } else if has(&zip, "mimetype") && has(&zip, "content.xml") {
        check_size(&mut zip, MAX_UNPACKED)?;
        let mut out = String::new();
        words(&entry(&mut zip, "content.xml")?, &OPEN_DOCUMENT, &mut out)?;
        Ok(out)
    } else if has(&zip, "xl/workbook.bin") {
        Err("It's a binary Excel workbook (.xlsb), which can't be read here. Saved as .xlsx it can be.".into())
    } else {
        list(&mut zip)
    }
}

/// Unpacks every file to nowhere, since what a zip says of its sizes needn't
/// be so.
fn check_size(zip: &mut Zip, max: u64) -> Result<(), String> {
    let mut left = max;
    for i in 0..zip.len() {
        let Ok(file) = zip.by_index(i) else { continue };
        let read = std::io::copy(&mut file.take(left), &mut std::io::sink()).unwrap_or(0);
        left -= read;
        if left == 0 {
            return Err("The document is too big to read here once it's unpacked.".into());
        }
    }
    Ok(())
}

fn entry(zip: &mut Zip, name: &str) -> Result<String, String> {
    let mut bytes = Vec::new();
    zip.by_name(name)
        .map_err(|e| format!("The document is damaged: {e}."))?
        .take(MAX_UNPACKED)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("The document is damaged: {e}."))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn list(zip: &mut Zip) -> Result<String, String> {
    let mut out = format!(
        "A zip archive of {} files, which can't be opened from here:\n",
        zip.len()
    );
    for i in 0..zip.len().min(MAX_LISTED) {
        if let Ok(file) = zip.by_index_raw(i) {
            let name = file.name().unwrap_or("(unreadable name)".into());
            out.push_str(&format!("{name} ({} bytes)\n", file.size()));
        }
    }
    if zip.len() > MAX_LISTED {
        out.push_str(&format!("and {} more\n", zip.len() - MAX_LISTED));
    }
    Ok(out)
}

/// Which elements of a kind of document hold its words, by local name.
struct Tags {
    /// Text counts only inside one of these.
    text: &'static [&'static str],
    paragraph: &'static [&'static str],
    cell: &'static str,
    row: &'static str,
    tab: &'static str,
    line: &'static [&'static str],
    /// Left out with everything in them.
    skip: &'static [&'static str],
}

/// Word and PowerPoint. `Fallback` repeats what's beside it for old
/// versions; the properties list tab stops, which aren't tabs.
const OFFICE: Tags = Tags {
    text: &["t"],
    paragraph: &["p"],
    cell: "tc",
    row: "tr",
    tab: "tab",
    line: &["br", "cr"],
    skip: &["pPr", "rPr", "Fallback"],
};

const OPEN_DOCUMENT: Tags = Tags {
    text: &["p", "h"],
    paragraph: &["p", "h"],
    cell: "table-cell",
    row: "table-row",
    tab: "tab",
    line: &["line-break"],
    skip: &["tracked-changes"],
};

/// Adds the words of an XML part to `out`: a line for each paragraph, and
/// for each row of a table, its cells apart by tabs.
fn words(xml: &str, tags: &Tags, out: &mut String) -> Result<(), String> {
    let mut reader = quick_xml::Reader::from_str(xml);
    reader.config_mut().check_end_names = false;
    // How deep in elements of each kind the reader is.
    let (mut text, mut cell, mut skip) = (0usize, 0usize, 0usize);
    let mut room = MAX_CHARS.saturating_sub(out.len());
    loop {
        if room == 0 {
            return Ok(());
        }
        let before = out.len();
        match reader
            .read_event()
            .map_err(|e| format!("The document is damaged: {e}."))?
        {
            Event::Start(e) => {
                let name = e.local_name();
                let name: &str = name.as_ref();
                if skip > 0 || tags.skip.contains(&name) {
                    skip += 1;
                    continue;
                }
                text += usize::from(tags.text.contains(&name));
                cell += usize::from(name == tags.cell);
                gap(name, tags, out);
            }
            Event::Empty(e) if skip == 0 => {
                let name = e.local_name();
                let name: &str = name.as_ref();
                gap(name, tags, out);
                // OpenDocument's runs of spaces, and Word's own kind of dash.
                match name {
                    "s" if text > 0 => out.push(' '),
                    "noBreakHyphen" => out.push('-'),
                    _ if name == tags.cell => out.push('\t'),
                    _ => {}
                }
            }
            Event::End(e) => {
                if skip > 0 {
                    skip -= 1;
                    continue;
                }
                let name = e.local_name();
                let name: &str = name.as_ref();
                if tags.text.contains(&name) {
                    text = text.saturating_sub(1);
                }
                if name == tags.cell {
                    cell = cell.saturating_sub(1);
                    trim_end(out, ' ');
                    out.push(if cell > 0 { ' ' } else { '\t' });
                } else if name == tags.row {
                    trim_end(out, '\t');
                    out.push(if cell > 0 { ' ' } else { '\n' });
                } else if tags.paragraph.contains(&name) {
                    // A cell's paragraphs stay on its row's line.
                    out.push(if cell > 0 { ' ' } else { '\n' });
                }
            }
            Event::Text(e) if text > 0 && skip == 0 => out.push_str(&e.xml10_content()),
            Event::CData(e) if text > 0 && skip == 0 => out.push_str(&e.xml10_content()),
            Event::GeneralRef(e) if text > 0 && skip == 0 => {
                if let Ok(Some(c)) = e.resolve_char_ref() {
                    out.push(c);
                } else {
                    let name = e.xml10_content();
                    out.push_str(quick_xml::escape::resolve_predefined_entity(&name).unwrap_or(""));
                }
            }
            Event::Eof => return Ok(()),
            _ => {}
        }
        room = room.saturating_sub(out.len().saturating_sub(before));
    }
}

fn gap(name: &str, tags: &Tags, out: &mut String) {
    if name == tags.tab {
        out.push('\t');
    } else if tags.line.contains(&name) {
        out.push('\n');
    }
}

fn trim_end(out: &mut String, c: char) {
    out.truncate(out.trim_end_matches(c).len());
}

fn word(zip: &mut Zip) -> Result<String, String> {
    let mut out = String::new();
    words(&entry(zip, "word/document.xml")?, &OFFICE, &mut out)?;
    for (part, title) in [
        ("word/footnotes.xml", "Footnotes"),
        ("word/endnotes.xml", "Endnotes"),
        ("word/comments.xml", "Comments"),
    ] {
        let mut notes = String::new();
        if let Ok(xml) = entry(zip, part)
            && words(&xml, &OFFICE, &mut notes).is_ok()
            && !notes.trim().is_empty()
        {
            out.push_str(&format!("\n[{title}]\n{}\n", notes.trim()));
        }
    }
    note_pictures(zip, "word/media/", &mut out);
    Ok(out)
}

fn slides(zip: &mut Zip) -> Result<String, String> {
    let mut numbers: Vec<usize> = zip
        .file_names()
        .filter_map(|n| {
            n.ok()?
                .strip_prefix("ppt/slides/slide")?
                .strip_suffix(".xml")?
                .parse()
                .ok()
        })
        .collect();
    numbers.sort_unstable();
    let mut out = String::new();
    for n in numbers {
        let mut slide = String::new();
        words(
            &entry(zip, &format!("ppt/slides/slide{n}.xml"))?,
            &OFFICE,
            &mut slide,
        )?;
        out.push_str(&format!("[Slide {n}]\n{}\n\n", slide.trim()));
        if out.len() > MAX_CHARS {
            break;
        }
    }
    note_pictures(zip, "ppt/media/", &mut out);
    Ok(out)
}

/// Says that there are pictures, which the text doesn't show.
fn note_pictures(zip: &Zip, folder: &str, out: &mut String) {
    let n = zip
        .file_names()
        .filter(|f| f.as_ref().is_ok_and(|f| f.starts_with(folder)))
        .count();
    if n > 0 {
        out.push_str(&format!(
            "\n[The document also has pictures ({n}), which aren't shown here.]\n"
        ));
    }
}

/// Cells as lines of tab-separated values under each sheet's name.
#[derive(Default)]
struct Sheets {
    out: String,
    /// The last cell written, in the sheet being written.
    at: Option<(u32, u32)>,
}

impl Sheets {
    fn sheet(&mut self, name: &str) {
        if !self.out.is_empty() {
            self.out.push_str("\n\n");
        }
        self.out.push_str(&format!("[Sheet: {name}]"));
        self.at = None;
    }

    /// Cells come row by row. False once there's enough.
    fn cell(&mut self, (row, column): (u32, u32), value: &Data) -> bool {
        let value = shown(value);
        if value.is_empty() {
            return true;
        }
        let from = match self.at {
            Some((r, c)) if r == row => c,
            _ => {
                self.out.push('\n');
                0
            }
        };
        for _ in 0..column.saturating_sub(from).min(MAX_GAP) {
            self.out.push('\t');
        }
        // One line for each row.
        self.out.push_str(&value.replace(['\n', '\r', '\t'], " "));
        self.at = Some((row, column));
        self.out.len() < MAX_CHARS
    }
}

fn shown(value: &Data) -> String {
    match value {
        Data::DateTime(d) if d.is_datetime() => {
            let (y, mo, d, h, mi, s, _) = d.to_ymd_hms_milli();
            // A time of day alone is counted from day 0.
            match (y, h, mi, s) {
                (..1900, ..) => format!("{h:02}:{mi:02}"),
                (_, 0, 0, 0) => format!("{y}-{mo:02}-{d:02}"),
                _ => format!("{y}-{mo:02}-{d:02} {h:02}:{mi:02}"),
            }
        }
        other => other.to_string(),
    }
}

fn excel(bytes: &[u8]) -> Result<String, String> {
    let bad = |e: calamine::XlsxError| format!("The workbook couldn't be opened: {e}.");
    let mut book = Xlsx::new(Cursor::new(bytes)).map_err(bad)?;
    let mut sheets = Sheets::default();
    'sheets: for name in book.sheet_names() {
        sheets.sheet(&name);
        // Cell by cell: a table of the sheet has every empty cell up to the
        // last one, wherever that is. A chart's sheet has no cells.
        let Ok(mut cells) = book.worksheet_cells_reader(&name) else {
            continue;
        };
        while let Some(cell) = cells.next_cell().map_err(bad)? {
            let value: DataRef = cell.get_value().clone();
            if !sheets.cell(cell.get_position(), &value.into()) {
                break 'sheets;
            }
        }
    }
    Ok(sheets.out)
}

pub fn read_xls(bytes: &[u8]) -> Result<String, String> {
    let mut options = XlsOptions::default();
    options.max_cells = MAX_XLS_CELLS;
    let mut book = Xls::new_with_options(Cursor::new(bytes), options).map_err(|_| {
        "It's a file of an old Office version (.doc or .ppt), or an Outlook message (.msg), or a damaged .xls. Of these only .xls can be read here; saved as .docx, .pptx or PDF the others can be.".to_owned()
    })?;
    let mut sheets = Sheets::default();
    'sheets: for (name, range) in book.worksheets() {
        sheets.sheet(&name);
        let (top, left) = range.start().unwrap_or_default();
        for (row, column, value) in range.used_cells() {
            if !sheets.cell((top + row as u32, left + column as u32), value) {
                break 'sheets;
            }
        }
    }
    Ok(sheets.out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn zipped(files: &[(&str, &str)]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in files {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn a_word_document_comes_as_its_paragraphs_tables_and_comments() {
        let document = r#"<?xml version="1.0"?><w:document xmlns:w="w" xmlns:mc="mc"><w:body>
            <w:p><w:pPr><w:tabs><w:tab w:val="left"/></w:tabs></w:pPr><w:r><w:t>Smith &amp; Sons</w:t></w:r><w:r><w:tab/><w:t xml:space="preserve"> Net&#160;30</w:t></w:r></w:p>
            <w:p><w:r><w:delText>struck out</w:delText></w:r><w:r><w:t>Signed</w:t><w:br/><w:t>by Ana</w:t></w:r></w:p>
            <w:tbl><w:tr><w:tc><w:p><w:r><w:t>Part</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Qty</w:t></w:r></w:p></w:tc></w:tr>
            <w:tr><w:tc><w:p><w:r><w:t>Bracket</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>40</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
            <mc:AlternateContent><mc:Choice><w:p><w:r><w:t>Box</w:t></w:r></w:p></mc:Choice><mc:Fallback><w:p><w:r><w:t>Box</w:t></w:r></w:p></mc:Fallback></mc:AlternateContent>
            </w:body></w:document>"#;
        let comments = r#"<w:comments xmlns:w="w"><w:comment><w:p><w:r><w:t>Can we do Net 45?</w:t></w:r></w:p></w:comment></w:comments>"#;
        let text = read_zip(&zipped(&[
            ("word/document.xml", document),
            ("word/comments.xml", comments),
            ("word/media/image1.png", "x"),
        ]))
        .unwrap();
        assert_eq!(
            text,
            "Smith & Sons\t Net\u{a0}30\nSigned\nby Ana\nPart\tQty\nBracket\t40\nBox\n\n\
             [Comments]\nCan we do Net 45?\n\n\
             [The document also has pictures (1), which aren't shown here.]\n"
        );
    }

    #[test]
    fn a_presentation_comes_slide_by_slide() {
        let slide = |text: &str| {
            format!(
                r#"<p:sld xmlns:p="p" xmlns:a="a"><a:p><a:r><a:t>{text}</a:t></a:r></a:p></p:sld>"#
            )
        };
        let text = read_zip(&zipped(&[
            ("ppt/presentation.xml", "<p/>"),
            ("ppt/slides/slide10.xml", &slide("Last")),
            ("ppt/slides/slide2.xml", &slide("First")),
        ]))
        .unwrap();
        assert_eq!(text, "[Slide 2]\nFirst\n\n[Slide 10]\nLast\n\n");
    }

    #[test]
    fn an_open_document_comes_as_its_text() {
        let content = r#"<office:document-content xmlns:office="o" xmlns:text="t" xmlns:table="b">
            <text:h>Quote</text:h><text:p>Two<text:s/>words<text:line-break/>here</text:p>
            <table:table-row><table:table-cell><text:p>A</text:p></table:table-cell><table:table-cell/><table:table-cell><text:p>C</text:p></table:table-cell></table:table-row>
            </office:document-content>"#;
        let text = read_zip(&zipped(&[("mimetype", "x"), ("content.xml", content)])).unwrap();
        assert_eq!(text, "Quote\nTwo words\nhere\nA\t\tC\n");
    }

    fn workbook(sheet: &str) -> Vec<u8> {
        zipped(&[
            (
                "[Content_Types].xml",
                r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>"#,
            ),
            (
                "_rels/.rels",
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
            ),
            (
                "xl/workbook.xml",
                r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Orders" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
            ),
            (
                "xl/styles.xml",
                r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cellXfs><xf numFmtId="0"/><xf numFmtId="14"/></cellXfs></styleSheet>"#,
            ),
            (
                "xl/sharedStrings.xml",
                r#"<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><si><t>PO</t></si><si><t>Due</t></si></sst>"#,
            ),
            (
                "xl/worksheets/sheet1.xml",
                &format!(
                    r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{sheet}</sheetData></worksheet>"#
                ),
            ),
        ])
    }

    #[test]
    fn a_workbook_comes_as_rows_with_its_dates_as_dates() {
        let text = read_zip(&workbook(
            r#"<row r="1"><c r="A1" t="s"><v>0</v></c><c r="C1" t="s"><v>1</v></c></row>
               <row r="3"><c r="A3"><v>1042.5</v></c><c r="C3" s="1"><v>46023</v></c></row>"#,
        ))
        .unwrap();
        assert_eq!(text, "[Sheet: Orders]\nPO\t\tDue\n1042.5\t\t2026-01-01");
    }

    #[test]
    fn cells_far_apart_cost_nothing() {
        let text = read_zip(&workbook(
            r#"<row r="1"><c r="A1"><v>1</v></c></row><row r="1048576"><c r="XFD1048576"><v>2</v></c></row>"#,
        ))
        .unwrap();
        assert!(text.len() < 100, "{text}");
        assert!(text.ends_with("\t2"), "{text}");
    }

    #[test]
    fn a_zip_is_listed() {
        let text = read_zip(&zipped(&[("parts/a.dxf", "12"), ("b.pdf", "345")])).unwrap();
        assert!(text.contains("2 files"), "{text}");
        assert!(
            text.contains("parts/a.dxf (2 bytes)\nb.pdf (3 bytes)"),
            "{text}"
        );
    }

    #[test]
    fn a_zip_bomb_is_refused() {
        let spaces = " ".repeat(3_000_000);
        let bytes = zipped(&[("word/document.xml", &spaces), ("b.xml", &spaces)]);
        assert!(bytes.len() < 20_000);
        let mut zip = ZipArchive::new(Cursor::new(&bytes[..])).unwrap();
        assert!(check_size(&mut zip, 6_000_001).is_ok());
        let why = check_size(&mut zip, 5_000_000).unwrap_err();
        assert!(why.contains("too big"), "{why}");
    }

    #[test]
    fn an_old_word_file_says_what_to_do() {
        let why = read_xls(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]).unwrap_err();
        assert!(why.contains(".docx"), "{why}");
    }
}
