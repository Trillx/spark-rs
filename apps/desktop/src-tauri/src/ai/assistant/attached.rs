//! Files the user attaches to a question: from their computer, pasted, or
//! off an email. They're numbered through the chat, so the model can go
//! back to one with read_attachment.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use spark_mail::attachment::mime_for;

use super::sessions::{Session, Sessions};
use super::tools::FileRef;

/// Files with one question.
const MAX_AT_ONCE: usize = 10;

/// A file to attach, as the panel names it.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Attach {
    /// One on this computer.
    File { path: String },
    /// One off the clipboard, in base64.
    Pasted { name: String, data: String },
    /// Attachment `index` of an email.
    Email { email: i64, index: usize },
}

/// A file attached to the chat.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatFile {
    /// From 1, through the chat.
    pub number: usize,
    pub name: String,
    pub mime: String,
    pub size: u64,
    /// The email it's attached to, and which of its attachments it is. The
    /// others are copied into the chat, as they may move or change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<usize>,
}

/// Attaches `files` to `chat`, keeping copies of the ones that aren't an
/// email's; `in_email` finds those. All of them or, with why, none.
pub async fn take(
    sessions: &Sessions,
    chat: &mut Session,
    files: Vec<Attach>,
    in_email: impl Fn(i64, usize) -> Option<FileRef>,
) -> Result<Vec<ChatFile>, String> {
    if files.len() > MAX_AT_ONCE {
        return Err(format!("Attach up to {MAX_AT_ONCE} files at a time."));
    }
    let mut taken: Vec<ChatFile> = Vec::new();
    for file in files {
        let number = chat.attached.len() + taken.len() + 1;
        let file = match file {
            Attach::Email { email, index } => {
                let found =
                    in_email(email, index).ok_or("That attachment isn't in the email anymore.")?;
                fits(&found.name, found.size)?;
                ChatFile {
                    number,
                    name: found.name,
                    mime: found.mime,
                    size: found.size,
                    email: Some(email),
                    index: Some(index),
                }
            }
            Attach::File { path } => {
                let name = std::path::Path::new(&path)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let failed = |e: std::io::Error| format!("Couldn't read {name}: {e}");
                // Not read only to be turned down.
                let about = tokio::fs::metadata(&path).await.map_err(failed)?;
                fits(&name, about.len())?;
                let bytes = tokio::fs::read(&path).await.map_err(failed)?;
                copy(sessions, chat, number, name, &bytes)?
            }
            Attach::Pasted { name, data } => {
                let bytes = STANDARD
                    .decode(data)
                    .map_err(|_| format!("Couldn't paste {name}."))?;
                copy(sessions, chat, number, name, &bytes)?
            }
        };
        taken.push(file);
    }
    chat.attached.extend(taken.iter().cloned());
    Ok(taken)
}

fn copy(
    sessions: &Sessions,
    chat: &Session,
    number: usize,
    name: String,
    bytes: &[u8],
) -> Result<ChatFile, String> {
    fits(&name, bytes.len() as u64)?;
    sessions.keep(&chat.id, number, bytes)?;
    Ok(ChatFile {
        number,
        mime: mime_for(&name).into(),
        size: bytes.len() as u64,
        name,
        email: None,
        index: None,
    })
}

fn fits(name: &str, size: u64) -> Result<(), String> {
    if size > spark_documents::MAX_FILE as u64 {
        return Err(format!("{name}: {}", spark_documents::too_big()));
    }
    Ok(())
}

/// What the model is told of the files a question came with.
pub fn note(files: &[ChatFile]) -> String {
    if files.is_empty() {
        return String::new();
    }
    let list: Vec<String> = files
        .iter()
        .map(|f| format!("file {} is {:?}", f.number, f.name))
        .collect();
    format!(
        "\nThe user attached files to this message: {}. They're above, as far as they fit; read_attachment with only the file's number, no id, opens one again or goes on in it.",
        list.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sessions(name: &str) -> (Sessions, std::path::PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("spark-attached-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        (Sessions::new(dir.join("chats")), dir)
    }

    #[test]
    fn files_are_numbered_through_the_chat_and_copied_into_it() {
        let (sessions, dir) = sessions("take");
        let path = dir.join("quote.txt");
        std::fs::write(&path, "Net 30").unwrap();
        let mut chat = Session::new("c1".into(), String::new(), "?", 1);
        let in_email = |email, index| {
            (index == 0).then(|| FileRef {
                email,
                index: Some(index),
                name: "invoice.pdf".into(),
                mime: "application/pdf".into(),
                size: 9,
            })
        };
        let attach = |files, chat: &mut Session| {
            tauri::async_runtime::block_on(take(&sessions, chat, files, in_email))
        };
        let on_disk = Attach::File {
            path: path.to_string_lossy().into_owned(),
        };
        let email = Attach::Email { email: 7, index: 0 };
        let first = attach(vec![on_disk.clone(), email], &mut chat).unwrap();
        assert_eq!((first[0].number, first[0].size), (1, 6));
        assert_eq!(first[1].email, Some(7));
        // The copy stays as it was.
        std::fs::remove_file(&path).unwrap();
        assert_eq!(sessions.kept("c1", 1).unwrap(), b"Net 30");

        let pasted = Attach::Pasted {
            name: "Pasted picture.png".into(),
            data: "QUJD".into(),
        };
        let second = attach(vec![pasted], &mut chat).unwrap();
        assert_eq!(
            (second[0].number, second[0].mime.as_str()),
            (3, "image/png")
        );
        assert_eq!(sessions.kept("c1", 3).unwrap(), b"ABC");
        assert!(note(&second).contains("file 3 is \"Pasted picture.png\""));

        // One that can't be had stops them all.
        let gone = Attach::Email { email: 7, index: 4 };
        assert!(attach(vec![gone], &mut chat).is_err());
        let why = attach(vec![on_disk], &mut chat).unwrap_err();
        assert!(why.starts_with("Couldn't read quote.txt"), "{why}");
        assert!(attach(vec![Attach::Email { email: 7, index: 0 }; 11], &mut chat).is_err());
        assert_eq!(chat.attached.len(), 3);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
