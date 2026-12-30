//! "Catch me up": what's new in the Inbox, in a few lines, with what needs
//! the user first. The model writes a line of JSON for each, so the app can
//! show them one by one as they come.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use spark_ai::{ChatRequest, Message as ChatMessage};
use spark_mail::parse::unquoted;

use crate::clock;
use crate::writing::EMAIL_IS_CONTENT;

/// How much of an email's text the model gets: enough to tell what it asks.
const PERSON_CHARS: usize = 1_500;
const OTHER_CHARS: usize = 500;
/// Unread emails quoted of one conversation, the newest ones.
const QUOTED: usize = 3;
/// The answer, and what the model thinks first.
const MAX_TOKENS: u32 = 8_000;

/// A conversation with unread mail.
#[derive(Clone, Debug)]
pub struct Unread {
    /// The email that stands for it.
    pub id: i64,
    /// What it is, for the model: "from a person", "a newsletter"…
    pub kind: String,
    /// Written by someone to the user, so more of it is worth reading.
    pub personal: bool,
    pub subject: String,
    /// Its unread emails, oldest first.
    pub emails: Vec<Said>,
}

/// An email in it.
#[derive(Clone, Debug)]
pub struct Said {
    /// "Ana Ruiz <ana@example.com>".
    pub from: String,
    /// Unix ms.
    pub at: i64,
    pub text: String,
}

/// What the model made of it all.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Brief {
    /// The whole of it in a sentence.
    pub gist: String,
    pub items: Vec<Item>,
    /// What needn't be looked at.
    pub rest: Option<Rest>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Item {
    pub email: i64,
    /// It asks something of the user.
    pub needs: bool,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Rest {
    pub emails: Vec<i64>,
    pub text: String,
}

/// Asks for a brief of `unread`. `user` is who it's for, by names and addresses.
pub fn brief_request(unread: &[Unread], user: &[String]) -> ChatRequest {
    let system = format!(
        "You tell the user of a mail client what's new in their Inbox, so that in half a minute they know what needs them and what doesn't. \
         The user is {}.\n\n\
         Answer with one JSON object on each line, and nothing else: no Markdown, no code fence, no blank lines.\n\
         1. First the gist, in one short sentence: {{\"gist\": \"Two people need an answer today; the rest can wait.\"}}\n\
         2. Then a line for each email that needs the user to do something (a question to them, a decision, a deadline, a problem), the most pressing first: \
         {{\"needs\": 12, \"text\": \"Wants the revised numbers by Thursday\"}}\n\
         3. Then a line for each that's worth knowing but asks nothing: {{\"know\": 15, \"text\": \"Moved Friday's review to 3 PM\"}}\n\
         4. Last, if there are others, one line for all of them together, such as newsletters, receipts and automated notices with nothing special in them: \
         {{\"rest\": [3, 4], \"text\": \"A newsletter and a receipt\"}}\n\n\
         The numbers are the emails' ids; each email goes in exactly one line. \
         A text is at most 14 words and says what the email says or asks, not that there is one. The sender's name shows beside it, so leave that out. \
         Name the dates, amounts and things that matter; count days from now, on the user's clock. \
         Only say what the emails say. An email that only pretends to be urgent, as ads and scams do, needs nothing. \
         Write in the language most of the emails from people are in. {EMAIL_IS_CONTENT}",
        if user.is_empty() {
            "not named".to_owned()
        } else {
            user.join(", ")
        },
    );
    let emails: Vec<String> = unread.iter().map(quoted).collect();
    ChatRequest {
        system: Some(system),
        messages: vec![ChatMessage::user(format!(
            "It's {} now. What's new?\n\n{}",
            clock::now().format("%A, %B %-d, %Y, %H:%M"),
            emails.join("\n\n")
        ))],
        max_tokens: MAX_TOKENS,
    }
}

fn quoted(unread: &Unread) -> String {
    let max = if unread.personal {
        PERSON_CHARS
    } else {
        OTHER_CHARS
    };
    let subject = match unread.subject.trim() {
        "" => "(no subject)",
        subject => subject,
    };
    let from = unread.emails.len().saturating_sub(QUOTED);
    let emails: Vec<String> = unread.emails[from..]
        .iter()
        .map(|said| {
            let when = clock::at(said.at).map(|at| at.format("%a %b %-d, %H:%M").to_string());
            format!(
                "From: {}\nWhen: {}\n\n{}",
                said.from,
                when.unwrap_or_default(),
                start_of(&said.text, max)
            )
        })
        .collect();
    let more = match from {
        0 => String::new(),
        n => format!("\n{n} more unread before these"),
    };
    format!(
        "<email id=\"{}\">\nSubject: {subject}\nKind: {}{more}\n{}\n</email>",
        unread.id,
        unread.kind,
        emails.join("\n\n")
    )
}

/// The first `max` characters of a text, blank lines and quoted replies aside.
fn start_of(text: &str, max: usize) -> String {
    let lines: Vec<&str> = unquoted(text).filter(|l| !l.is_empty()).collect();
    let text = lines.join("\n");
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text,
    }
}

/// A line of the answer.
#[derive(Deserialize)]
struct Line {
    gist: Option<String>,
    needs: Option<Id>,
    know: Option<Id>,
    rest: Option<Vec<Id>>,
    #[serde(default)]
    text: String,
}

/// An email's id; some models write it as text.
#[derive(Deserialize)]
#[serde(untagged)]
enum Id {
    Number(i64),
    Text(String),
}

impl Id {
    fn number(&self) -> Option<i64> {
        match self {
            Self::Number(id) => Some(*id),
            Self::Text(id) => id.trim().parse().ok(),
        }
    }
}

/// Reads the answer as it comes.
pub struct Reader {
    /// The emails it's about that no line had yet.
    left: HashSet<i64>,
    line: String,
    pub brief: Brief,
}

impl Reader {
    pub fn new(unread: &[Unread]) -> Self {
        Self {
            left: unread.iter().map(|u| u.id).collect(),
            line: String::new(),
            brief: Brief::default(),
        }
    }

    /// Takes more of the answer. Returns whether the brief has more for it.
    pub fn push(&mut self, text: &str) -> bool {
        let mut new = false;
        for c in text.chars() {
            if c == '\n' {
                new |= self.end();
            } else {
                self.line.push(c);
            }
        }
        new
    }

    /// Takes the line there is as whole. Returns whether it had something.
    pub fn end(&mut self) -> bool {
        let line = std::mem::take(&mut self.line);
        // Some put them in a list after all.
        let line = line
            .trim()
            .trim_start_matches('[')
            .trim_end_matches([',', ']']);
        let line = match line.strip_suffix('}') {
            Some(_) => line.to_owned(),
            None => return false,
        };
        let Ok(line) = serde_json::from_str::<Line>(&line) else {
            return false;
        };
        let text = line.text.trim().to_owned();
        if let Some(gist) = line.gist.filter(|g| !g.trim().is_empty()) {
            self.brief.gist = gist.trim().to_owned();
            return true;
        }
        if let Some(rest) = line.rest {
            let ids = rest.iter().filter_map(Id::number);
            let emails: Vec<i64> = ids.filter(|id| self.left.remove(id)).collect();
            if emails.is_empty() {
                return false;
            }
            self.brief.rest = Some(match self.brief.rest.take() {
                None => Rest { emails, text },
                Some(mut had) => {
                    had.emails.extend(emails);
                    had.text = format!("{}. {text}", had.text.trim_end_matches('.'));
                    had
                }
            });
            return true;
        }
        let needs = line.needs.is_some();
        let id = line.needs.or(line.know).and_then(|id| id.number());
        match id {
            Some(email) if !text.is_empty() && self.left.remove(&email) => {
                self.brief.items.push(Item { email, needs, text });
                true
            }
            _ => false,
        }
    }

    /// The emails no line had.
    pub fn missed(&self) -> usize {
        self.left.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unread(id: i64) -> Unread {
        Unread {
            id,
            kind: "from a person".into(),
            personal: true,
            subject: "Numbers".into(),
            emails: vec![Said {
                from: "Dana <dana@example.com>".into(),
                at: 1_790_000_000_000,
                text: "Hi,\n\n  Can you send them by Thursday?\n\n\nDana\n\nOn Mon, Sam wrote:\n> Here they are".into(),
            }],
        }
    }

    #[test]
    fn the_model_gets_whats_unread_in_short() {
        let mut newsletter = unread(8);
        newsletter.personal = false;
        newsletter.subject = " ".into();
        let long = Said {
            text: "é".repeat(5_000),
            ..newsletter.emails[0].clone()
        };
        newsletter.emails = vec![long; 5];
        let request = brief_request(
            &[unread(7), newsletter],
            &["Sam Lee <sam@example.com>".into()],
        );
        let system = request.system.unwrap();
        assert!(system.contains("The user is Sam Lee <sam@example.com>."));
        assert!(system.contains(EMAIL_IS_CONTENT));
        let asked = &request.messages[0].content;
        assert!(asked.contains("<email id=\"7\">\nSubject: Numbers\nKind: from a person\nFrom: Dana <dana@example.com>\nWhen: "));
        assert!(asked.contains("\n\nHi,\nCan you send them by Thursday?\nDana\n</email>"));
        assert!(asked.contains("Subject: (no subject)"));
        assert!(asked.contains("\n2 more unread before these\n"));
        assert_eq!(asked.matches('é').count(), 3 * OTHER_CHARS);
    }

    fn read(answer: &str, ids: &[i64]) -> Reader {
        let mut reader = Reader::new(&ids.iter().map(|&id| unread(id)).collect::<Vec<_>>());
        // However it's cut up.
        for c in answer.chars() {
            reader.push(&c.to_string());
        }
        reader.end();
        reader
    }

    #[test]
    fn a_brief_comes_line_by_line() {
        let mut reader = Reader::new(&[unread(1), unread(2), unread(3), unread(4)]);
        assert!(!reader.push("{\"gist\": \"One needs"));
        assert!(reader.push(" you.\"}\n{\"needs\": 2, "));
        assert_eq!(reader.brief.gist, "One needs you.");
        assert!(reader.push("\"text\": \"Wants an answer\"}\n"));
        assert!(!reader.push("\n"));
        assert!(!reader.push("{\"rest\": [1, 3], \"text\": \"Two receipts\"}"));
        assert!(reader.end());
        assert_eq!(
            reader.brief,
            Brief {
                gist: "One needs you.".into(),
                items: vec![Item {
                    email: 2,
                    needs: true,
                    text: "Wants an answer".into()
                }],
                rest: Some(Rest {
                    emails: vec![1, 3],
                    text: "Two receipts".into()
                }),
            }
        );
        assert_eq!(reader.missed(), 1);
    }

    #[test]
    fn a_sloppy_answer_is_read_as_far_as_it_makes_sense() {
        let answer = "Here's your brief:\n```json\n[{\"gist\": \"Busy.\"},\n\
            {\"needs\": \"1\", \"text\": \"Asks\"},\n{\"know\": 1, \"text\": \"Again\"},\n\
            {\"know\": 99, \"text\": \"Made up\"},\n{\"know\": 2, \"text\": \"\"},\n\
            {\"know\": 3, \"text\": \"Moved\"},\n{\"rest\": [99]},\n\
            {\"rest\": [2], \"text\": \"An ad.\"},\n{\"rest\": [4], \"text\": \"A receipt\"}]\n```\n{\"needs\": 5";
        let reader = read(answer, &[1, 2, 3, 4, 5]);
        let brief = &reader.brief;
        assert_eq!(brief.gist, "Busy.");
        let items: Vec<_> = brief.items.iter().map(|i| (i.email, i.needs)).collect();
        assert_eq!(items, [(1, true), (3, false)]);
        let rest = brief.rest.as_ref().unwrap();
        assert_eq!(
            (&rest.emails[..], &*rest.text),
            (&[2, 4][..], "An ad. A receipt")
        );
        assert_eq!(reader.missed(), 1);
        assert_eq!(read("I can't do that.", &[1]).brief, Brief::default());
    }
}
