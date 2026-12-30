//! Starting an answer to an email: who it goes to, its subject, and what it
//! quotes, as the app's Reply, Reply All and Forward do.

use spark_store::{Content, Message};

use crate::draft::{Draft, OutgoingAttachment};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Reply,
    ReplyAll,
    Forward,
}

impl Answer {
    /// Fills in the recipients, subject, threading and quote of `draft`, an
    /// answer from `own` to `m`, which says `content`. A forward has the
    /// original's files too, and says it's from `date`.
    pub fn start(self, draft: &mut Draft, m: &Message, content: &Content, own: &str, date: &str) {
        let lower = m.subject.to_lowercase();
        if self != Self::Forward {
            draft.reply_to = Some(m.id);
            let (to, cc) = recipients(m, content, own, self == Self::ReplyAll);
            draft.to = to.join(", ");
            draft.cc = cc.join(", ");
            draft.subject = if lower.starts_with("re:") {
                m.subject.clone()
            } else {
                format!("Re: {}", m.subject)
            };
            return;
        }
        // Not a reply: the composer leaves `reply_to` out too.
        draft.subject = if lower.starts_with("fwd:") || lower.starts_with("fw:") {
            m.subject.clone()
        } else {
            format!("Fwd: {}", m.subject)
        };
        let to: Vec<&str> = content.to.iter().map(String::as_str).collect();
        let to: Vec<&str> = to.into_iter().filter(|t| *t != "You").collect();
        let mut header = vec![
            "---------- Forwarded message ----------".to_owned(),
            format!("From: {} <{}>", m.from_name, m.from_address),
            format!("Date: {date}"),
            format!("Subject: {}", m.subject),
        ];
        if !to.is_empty() {
            header.push(format!("To: {}", to.join(", ")));
        }
        draft.quote = Some(format!("{}\n\n{}", header.join("\n"), content.text));
        draft.attachments = content
            .attachments
            .iter()
            .enumerate()
            .map(|(index, a)| OutgoingAttachment::Message {
                message: m.id,
                index,
                name: a.name.clone(),
                size: a.size,
            })
            .collect();
    }
}

/// Who a reply goes to: the Reply-To addresses, else the sender; on your
/// own email, its recipients. Reply All adds everyone else on To and Cc,
/// leaving out your own address.
pub fn recipients(
    m: &Message,
    content: &Content,
    own: &str,
    all: bool,
) -> (Vec<String>, Vec<String>) {
    let own = own.trim().to_lowercase();
    let sender = m.from_address.to_lowercase();
    let from_you = sender == own;
    let mut seen: Vec<String> = vec![String::new(), "you".into(), own.clone()];
    let mut take = |list: &[String], exclude_sender: bool| -> Vec<String> {
        let mut out = Vec::new();
        for entry in list {
            let address = address_of(entry).to_lowercase();
            if seen.contains(&address) || (exclude_sender && address == sender) {
                continue;
            }
            seen.push(address);
            out.push(entry_for(entry));
        }
        out
    };
    let from = mailbox_entry(&m.from_name, &m.from_address);
    let targets = if content.reply_to.is_empty() {
        vec![from]
    } else {
        content.reply_to.clone()
    };
    let mut to = take(if from_you { &content.to } else { &targets }, false);
    if all && !from_you {
        to.extend(take(&content.to, true));
    }
    let cc = if all {
        take(&content.cc, true)
    } else {
        Vec::new()
    };
    (to, cc)
}

/// `Name <address>` written so it parses back: a name with a comma or
/// other specials quoted, as `"Ruiz, Ana" <ana@example.com>`.
pub fn mailbox_entry(name: &str, address: &str) -> String {
    let name = name.trim().trim_matches('"').trim();
    if name.is_empty() || name.eq_ignore_ascii_case(address) {
        return address.to_owned();
    }
    if name.chars().any(|c| ",;<>\"@:()[]\\".contains(c)) {
        format!(
            "\"{}\" <{address}>",
            name.replace('\\', "\\\\").replace('"', "\\\"")
        )
    } else {
        format!("{name} <{address}>")
    }
}

/// A stored display entry (`Ruiz, Ana <ana@example.com>`) written so it
/// parses back.
fn entry_for(entry: &str) -> String {
    let address = address_of(entry);
    let name = match entry.rfind('<') {
        Some(at) => &entry[..at],
        None => "",
    };
    mailbox_entry(name, address)
}

/// The address in `Name <address>`, or the entry itself.
pub fn address_of(entry: &str) -> &str {
    match (entry.rfind('<'), entry.rfind('>')) {
        (Some(start), Some(end)) if start < end => entry[start + 1..end].trim(),
        _ => entry.trim(),
    }
}

#[cfg(test)]
mod tests {
    use spark_store::{AccountKind, Attachment, Incoming, NewAccount, Store};

    use super::*;

    /// What answering `incoming` from me@example.com starts with.
    fn started(answer: Answer, incoming: Incoming) -> Draft {
        let mut store = Store::open_in_memory().unwrap();
        let account = store
            .add_account(&NewAccount {
                kind: AccountKind::Imap,
                email: "me@example.com",
                name: "Me",
                label: "Work",
                config: "{}",
            })
            .unwrap();
        let incoming = Incoming {
            account_id: account.id,
            ..incoming
        };
        store.add_incoming(&incoming, false).unwrap();
        let id = store.newest_message().unwrap();
        let (m, content) = (
            store.message(id).unwrap().unwrap(),
            store.content(id).unwrap().unwrap(),
        );
        let mut draft = Draft::default();
        answer.start(&mut draft, &m, &content, &account.email, "Tuesday");
        assert_eq!(draft.reply_to.is_some(), answer != Answer::Forward);
        draft
    }

    fn from_ana() -> Incoming {
        Incoming {
            from_name: "Ruiz, Ana".into(),
            from_address: "ana@example.com".into(),
            to: vec!["Me <ME@example.com>".into(), "Bo <bo@example.com>".into()],
            cc: vec!["cy@example.com".into(), "ana@example.com".into()],
            subject: "Lunch".into(),
            text: "At noon?".into(),
            attachments: vec![Attachment {
                name: "menu.pdf".into(),
                mime: "application/pdf".into(),
                size: 9,
                remote_id: None,
            }],
            ..Default::default()
        }
    }

    #[test]
    fn a_reply_goes_to_the_sender_or_everyone_but_you() {
        let reply = started(Answer::Reply, from_ana());
        assert_eq!(reply.to, "\"Ruiz, Ana\" <ana@example.com>");
        assert_eq!(
            (reply.cc.as_str(), reply.subject.as_str()),
            ("", "Re: Lunch")
        );
        assert!(reply.attachments.is_empty() && reply.quote.is_none());

        let all = started(Answer::ReplyAll, from_ana());
        assert_eq!(
            all.to,
            "\"Ruiz, Ana\" <ana@example.com>, Bo <bo@example.com>"
        );
        assert_eq!(all.cc, "cy@example.com");

        let list = Incoming {
            reply_to: Some(vec!["list@example.com".into()]),
            subject: "RE: Lunch".into(),
            ..from_ana()
        };
        let reply = started(Answer::Reply, list);
        assert_eq!(reply.to, "list@example.com");
        assert_eq!(reply.subject, "RE: Lunch");
    }

    #[test]
    fn a_reply_to_your_own_email_follows_it_up() {
        let mine = Incoming {
            from_address: "me@example.com".into(),
            ..from_ana()
        };
        assert_eq!(started(Answer::Reply, mine).to, "Bo <bo@example.com>");
    }

    #[test]
    fn a_forward_quotes_the_email_and_brings_its_files() {
        let forward = started(Answer::Forward, from_ana());
        assert_eq!(
            (forward.to.as_str(), forward.subject.as_str()),
            ("", "Fwd: Lunch")
        );
        assert_eq!(
            forward.quote.unwrap(),
            "---------- Forwarded message ----------\n\
             From: Ruiz, Ana <ana@example.com>\n\
             Date: Tuesday\n\
             Subject: Lunch\n\
             To: Me <ME@example.com>, Bo <bo@example.com>\n\n\
             At noon?"
        );
        assert!(matches!(
            &forward.attachments[..],
            [OutgoingAttachment::Message { index: 0, name, .. }] if name == "menu.pdf"
        ));
    }

    #[test]
    fn names_with_commas_are_quoted_so_they_parse() {
        let entry = mailbox_entry("Ruiz, Ana", "ana@example.com");
        assert_eq!(entry, "\"Ruiz, Ana\" <ana@example.com>");
        assert_eq!(entry_for("Ruiz, Ana <ana@example.com>"), entry);
        assert_eq!(
            entry_for("Bo Lind <bo@example.com>"),
            "Bo Lind <bo@example.com>"
        );
        assert_eq!(entry_for("bo@example.com"), "bo@example.com");
        let both = format!("{entry}, {}", entry_for("Say \"Hi\" <hi@example.com>"));
        assert_eq!(crate::draft::recipients(&both).unwrap().len(), 2);
    }

    #[test]
    fn addresses_come_out_of_entries() {
        assert_eq!(address_of("Ana Ruiz <ana@example.com>"), "ana@example.com");
        assert_eq!(address_of(" bo@example.com "), "bo@example.com");
    }
}
