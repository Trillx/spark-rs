//! Reads the files that come with email into what an AI model takes: a
//! picture or a PDF for it to look at, or the text of a document.
//!
//! The files are strangers', and some of the parsers here can be made to
//! overflow the stack, run for ever or fill the memory. So the app reads
//! each file in a process of its own ([`serve`]), which can be ended and
//! whose crash is only a file that couldn't be read.

mod office;
mod pdf;
mod picture;
mod text;

use std::io::{BufRead, BufReader, Read, Write};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};

/// Bigger files aren't read.
pub const MAX_FILE: usize = 40 * 1024 * 1024;
/// Characters of a document read at a time; the rest comes in further parts.
const PART_CHARS: usize = 40_000;
/// Text past this many characters is left out of a document altogether.
const MAX_CHARS: usize = 4_000_000;
/// The stack a file is read on: documents nest.
const STACK: usize = 64 * 1024 * 1024;

/// What to read. The file's bytes go beside it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub name: String,
    pub mime: String,
    /// Where to go on: an earlier [`Reading::next`], else 0.
    pub start: usize,
    /// The model takes PDFs, so it sees their pages; else it gets their text.
    pub pdfs: bool,
}

/// What a file holds, as far as it was read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    /// The document's text, or a line on what `file` shows.
    pub text: String,
    /// For the model to look at.
    pub file: Option<Shown>,
    /// Where the next part starts, when there's more.
    pub next: Option<usize>,
}

/// A picture or a PDF as the model gets it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shown {
    /// `image/jpeg`, `image/png`, `image/gif`, `image/webp` or
    /// `application/pdf`.
    pub mime: String,
    /// Base64.
    pub data: String,
}

impl Shown {
    fn new(mime: &str, bytes: &[u8]) -> Self {
        Self {
            mime: mime.into(),
            data: STANDARD.encode(bytes),
        }
    }
}

/// Reads a file by what's in it, going by its name and type only where that
/// doesn't say. An error says why it can't be read, for the model to pass on.
pub fn read(request: &Request, bytes: &[u8]) -> Result<Reading, String> {
    if bytes.is_empty() {
        return Err("The file is empty.".into());
    }
    if bytes.len() > MAX_FILE {
        return Err(too_big());
    }
    let ext = extension(&request.name);
    let head = &bytes[..bytes.len().min(1024)];
    if head.windows(5).any(|w| w == b"%PDF-") {
        return pdf::read(request, bytes);
    }
    if let Some(format) = picture::format(bytes) {
        return picture::read(bytes, format);
    }
    let whole = if bytes.starts_with(b"PK\x03\x04") {
        office::read_zip(bytes)?
    } else if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        office::read_xls(bytes)?
    } else {
        text::read(&ext, &request.mime, bytes)?
    };
    part(&whole, request.start)
}

pub fn too_big() -> String {
    format!(
        "The file is bigger than {} MB, too big to read here.",
        MAX_FILE / 1024 / 1024
    )
}

/// The part of `whole` from character `start` on.
fn part(whole: &str, start: usize) -> Result<Reading, String> {
    if whole.trim().is_empty() {
        return Err("There's no text in the file.".into());
    }
    let text: String = whole.chars().skip(start).take(PART_CHARS).collect();
    if text.is_empty() {
        return Err("The file ends before that: there's no more to read.".into());
    }
    let next = start + PART_CHARS;
    Ok(Reading {
        text,
        file: None,
        next: whole.chars().nth(next).is_some().then_some(next),
    })
}

/// `name`'s extension, lowercase, without its dot.
fn extension(name: &str) -> String {
    name.trim_end_matches(['.', ' '])
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default()
}

/// Writes what [`serve`] reads.
pub fn ask(request: &Request, bytes: &[u8]) -> Vec<u8> {
    let mut input = serde_json::to_vec(request).expect("a request serializes");
    input.push(b'\n');
    input.extend_from_slice(bytes);
    input
}

/// What [`serve`] wrote. It's the last line: a parser may have printed
/// something of its own before it. `None` when it didn't get to it.
pub fn answer(output: &[u8]) -> Option<Result<Reading, String>> {
    let line = output.trim_ascii_end();
    let line = line.rsplit(|&b| b == b'\n').next()?;
    serde_json::from_slice(line).ok()
}

/// The reading process: takes one file ([`ask`]) from `input` and writes
/// what it holds to `output`, for [`answer`].
pub fn serve(input: impl Read, mut output: impl Write) -> std::io::Result<()> {
    let mut input = BufReader::new(input);
    let mut line = String::new();
    input.read_line(&mut line)?;
    let request: Request = serde_json::from_str(&line)?;
    let mut bytes = Vec::new();
    input.take(MAX_FILE as u64 + 1).read_to_end(&mut bytes)?;
    let result = std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || read(&request, &bytes))?
        .join()
        .unwrap_or_else(|_| {
            Err("The file is damaged, or written in a way spark-rs can't read.".into())
        });
    output.write_all(b"\n")?;
    serde_json::to_writer(&mut output, &result)?;
    output.write_all(b"\n")?;
    output.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> Request {
        Request {
            name: name.into(),
            ..Request::default()
        }
    }

    #[test]
    fn long_text_comes_in_parts() {
        let long: String = "é".repeat(PART_CHARS + 5);
        let first = read(&named("notes.txt"), long.as_bytes()).unwrap();
        assert_eq!(first.text.chars().count(), PART_CHARS);
        assert_eq!(first.next, Some(PART_CHARS));
        let rest = Request {
            start: PART_CHARS,
            ..named("notes.txt")
        };
        let last = read(&rest, long.as_bytes()).unwrap();
        assert_eq!((last.text.as_str(), last.next), ("ééééé", None));
        let past = Request {
            start: PART_CHARS * 2,
            ..named("notes.txt")
        };
        assert!(read(&past, long.as_bytes()).is_err());
    }

    #[test]
    fn empty_and_unknown_files_say_why() {
        assert!(read(&named("a.pdf"), b"").unwrap_err().contains("empty"));
        assert!(
            read(&named("a.txt"), b"  \n")
                .unwrap_err()
                .contains("no text")
        );
        let unknown = read(&named("part.step"), b"ISO-10303-21;").unwrap_err();
        assert!(unknown.contains("CAD"), "{unknown}");
        let binary = read(&named("a.bin"), &[1, 0, 2, 0, 3]).unwrap_err();
        assert!(binary.contains(".bin"), "{binary}");
    }

    #[test]
    fn a_served_file_comes_back_as_it_was_read() {
        let request = named("notes.txt");
        let mut output = b"a parser's own words\n".to_vec();
        serve(&ask(&request, b"Two\nlines")[..], &mut output).unwrap();
        let reading = answer(&output).unwrap().unwrap();
        assert_eq!(reading.text, "Two\nlines");

        let mut output = Vec::new();
        serve(&ask(&named("a.bin"), &[0, 1])[..], &mut output).unwrap();
        assert!(answer(&output).unwrap().is_err());
        // It crashed, or was ended.
        assert!(answer(b"").is_none());
        assert!(answer(b"\n{\"Ok\":{\"te").is_none());
    }
}
