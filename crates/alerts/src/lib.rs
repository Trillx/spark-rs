//! What new mail, returning snoozes and reminders say in a notification, and
//! which new mail gets one, the same for alerts before events (`events`), and
//! when nothing notifies (`quiet`).
//! The desktop app shows these as Windows toasts (`notify.rs`, `alerts.rs`)
//! and the server pushes them to phones (`apps/server`).

pub mod events;
pub mod quiet;

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use spark_store::{Category, GatekeeperMode, Message, MessageState, Reminder, Store};

/// More new mail than this in one sync becomes a single "N new emails".
const MAX_SEPARATE: usize = 3;

/// How long after it arrives a sign-in code is worth a notification of its
/// own: they last minutes, and mail that comes in late (a laptop waking up)
/// is past it.
const CODE_FRESH_MS: i64 = 60 * 60 * 1000;

/// Which new mail shows a notification.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NotifyFor {
    /// Spark's smart notifications: mail from people, not notifications or
    /// newsletters.
    #[default]
    People,
    All,
    /// Only Priority mail: from Priority senders, or in Priority conversations.
    Priority,
    Off,
}

/// One notification.
#[derive(Debug, PartialEq, Eq)]
pub struct Alert {
    pub title: String,
    /// Up to two lines under the title.
    pub lines: Vec<String>,
    /// Small print at the bottom: the account, when there's more than one.
    pub attribution: Option<String>,
    /// The message a click opens.
    pub message: Option<i64>,
    /// Its sign-in code, which a button copies.
    pub code: Option<String>,
}

/// How many emails `Told` remembers.
const TOLD_KEPT: usize = 1000;

/// The emails notified about lately: when each is dated, and its id, which
/// another email can get once it's gone. A rule may say to notify about one
/// after it did, e.g. when its label came.
#[derive(Default)]
pub struct Told(BTreeSet<(i64, i64)>);

impl Told {
    pub const fn new() -> Self {
        Self(BTreeSet::new())
    }

    /// Of `arrived`, what `notifies` and hasn't been told of yet, which it
    /// is from now on.
    fn untold(
        &mut self,
        mut arrived: Vec<Message>,
        notifies: impl Fn(&Message) -> bool,
    ) -> Vec<Message> {
        arrived.retain(|m| notifies(m) && self.0.insert((m.date, m.id)));
        while self.0.len() > TOLD_KEPT {
            self.0.pop_first();
        }
        arrived
    }
}

/// What to show for mail that just arrived in an account, `ids`, each email
/// once: see `alerts`.
pub fn new_mail(
    store: &Store,
    told: &mut Told,
    account_id: i64,
    ids: &[i64],
    by_rule: &[i64],
    notify: NotifyFor,
    codes: Option<i64>,
) -> Vec<Alert> {
    // Inside the inbox, a new sender's mail is inbox mail like any other.
    let inside = store.gatekeeper_mode().ok() == Some(GatekeeperMode::InsideInbox);
    let arrived: Vec<Message> = ids
        .iter()
        .filter_map(|&id| store.message(id).ok().flatten())
        .map(|m| Message {
            screening: m.screening && !inside,
            ..m
        })
        .collect();
    let several = store.accounts().map(|a| a.len() > 1).unwrap_or(false);
    let account = several
        .then(|| store.account(account_id).ok().flatten())
        .flatten()
        .map(|a| a.label);
    let arrived = told.untold(arrived, |m| notifies(m, notify, codes, by_rule));
    alerts(&arrived, notify, codes, by_rule, account.as_deref())
}

/// Reminders that came due: one alert each, or one for all if there are many.
pub fn reminder_alerts(due: &[Reminder]) -> Vec<Alert> {
    if due.len() > MAX_SEPARATE {
        return vec![Alert {
            title: format!("{} reminders", due.len()),
            lines: vec!["Their emails are back in your Inbox.".into()],
            attribution: None,
            message: None,
            code: None,
        }];
    }
    due.iter()
        .map(|r| Alert {
            title: match (r.if_no_reply, r.on_received) {
                (true, true) => "You haven't replied yet",
                (true, false) => "No reply yet",
                (false, _) => "Reminder",
            }
            .into(),
            lines: vec![
                if r.subject.trim().is_empty() {
                    "(no subject)".to_owned()
                } else {
                    r.subject.clone()
                },
                format!("{} {}", if r.on_received { "From" } else { "To" }, r.to),
            ],
            attribution: None,
            message: r.message,
            code: None,
        })
        .collect()
}

/// Spark's "Snoozed message returned to your Inbox", with sender and subject:
/// one per conversation (its newest email), as the Inbox shows them.
pub fn returned_alerts(returned: &[Message]) -> Vec<Alert> {
    let mut newest: Vec<&Message> = Vec::new();
    for m in returned {
        match newest
            .iter_mut()
            .find(|x| x.account_id == m.account_id && x.conversation == m.conversation)
        {
            Some(kept) if kept.date < m.date => *kept = m,
            Some(_) => {}
            None => newest.push(m),
        }
    }
    let returned = newest;
    if returned.len() > MAX_SEPARATE {
        return vec![Alert {
            title: format!("{} snoozed emails returned to your Inbox", returned.len()),
            lines: vec![senders(&returned)],
            attribution: None,
            message: None,
            code: None,
        }];
    }
    returned
        .into_iter()
        .map(|m| Alert {
            title: "Snoozed message returned to your Inbox".into(),
            lines: vec![
                sender(m).to_owned(),
                if m.subject.trim().is_empty() {
                    "(no subject)".into()
                } else {
                    m.subject.clone()
                },
            ],
            attribution: None,
            message: Some(m.id),
            code: None,
        })
        .collect()
}

/// What to show for the mail that arrived in one sync of one account.
/// Mail waiting in New Senders (`screening`) or blocked shows none. With
/// `codes` (the time now), mail with a fresh sign-in code shows anyway, from
/// any sender but a muted conversation's, in an alert of its own: it's mail
/// the user is waiting for, often from a service they're signing up to,
/// whose sender is new. Mail in `by_rule` shows too: a rule of the user's
/// says so about it, whatever it did to it and wherever it is now.
pub fn alerts(
    arrived: &[Message],
    notify: NotifyFor,
    codes: Option<i64>,
    by_rule: &[i64],
    account: Option<&str>,
) -> Vec<Alert> {
    let (mut with_codes, mut wanted): (Vec<&Message>, Vec<&Message>) = arrived
        .iter()
        .filter(|m| notifies(m, notify, codes, by_rule))
        .partition(|m| fresh_code(m, notify, codes));
    // The newest few, the newest last so its alert is on top.
    with_codes.sort_by_key(|m| (m.date, m.id));
    // Include overflow in the summary instead of silently dropping it.
    let (overflow, with_codes) = with_codes.split_at(with_codes.len().saturating_sub(MAX_SEPARATE));
    wanted.extend_from_slice(overflow);
    let mut shown = if wanted.len() > MAX_SEPARATE || !overflow.is_empty() {
        vec![Alert {
            title: match wanted.len() {
                1 => "1 new email".into(),
                n => format!("{n} new emails"),
            },
            lines: vec![senders(&wanted)],
            attribution: account.map(str::to_owned),
            message: None,
            code: None,
        }]
    } else {
        wanted.into_iter().map(|m| one_alert(m, account)).collect()
    };
    shown.extend(with_codes.iter().map(|m| one_alert(m, account)));
    shown
}

/// Whether new email `m` shows a notification: see `alerts`.
fn notifies(m: &Message, notify: NotifyFor, codes: Option<i64>, by_rule: &[i64]) -> bool {
    if notify != NotifyFor::Off && by_rule.contains(&m.id) {
        return true;
    }
    m.unread
        && m.state == MessageState::Inbox
        && !m.muted
        && (fresh_code(m, notify, codes)
            || !m.screening
                && match notify {
                    NotifyFor::People => m.category == Category::People,
                    NotifyFor::All => true,
                    NotifyFor::Priority => m.priority,
                    NotifyFor::Off => false,
                })
}

/// Whether `m` has a sign-in code worth showing at `codes`, the time now.
fn fresh_code(m: &Message, notify: NotifyFor, codes: Option<i64>) -> bool {
    notify != NotifyFor::Off
        && m.sign_in_code.is_some()
        && codes.is_some_and(|now| now - m.date < CODE_FRESH_MS)
}

/// The alert for one new email: who, the subject and its start; a button for
/// its sign-in code.
fn one_alert(m: &Message, attribution: Option<&str>) -> Alert {
    let subject = if m.subject.trim().is_empty() {
        "(no subject)"
    } else {
        m.subject.as_str()
    };
    Alert {
        title: sender(m).to_owned(),
        lines: [subject, m.snippet.as_str()]
            .into_iter()
            .filter(|line| !line.trim().is_empty())
            .map(str::to_owned)
            .collect(),
        attribution: attribution.map(str::to_owned),
        message: Some(m.id),
        code: m.sign_in_code.clone(),
    }
}

fn sender(m: &Message) -> &str {
    if m.from_name.trim().is_empty() {
        &m.from_address
    } else {
        &m.from_name
    }
}

/// "From Ana Ruiz, Bob and 3 others".
fn senders(messages: &[&Message]) -> String {
    let mut names: Vec<&str> = Vec::new();
    for m in messages {
        let name = sender(m);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    let shown = names.len().min(2);
    let rest = names.len() - shown;
    let list = names[..shown].join(", ");
    match rest {
        0 => format!("From {list}"),
        1 => format!("From {list} and 1 other"),
        n => format!("From {list} and {n} others"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_790_000_000_000;

    /// Mail with a sign-in code, a minute old, from a sender `notify` leaves out.
    fn code_mail(id: i64) -> Message {
        Message {
            category: Category::Notifications,
            screening: true,
            date: NOW - 60_000,
            sign_in_code: Some(format!("48291{id}")),
            ..message(id, "Fernway", "Your sign-in code")
        }
    }

    fn message(id: i64, from: &str, subject: &str) -> Message {
        Message {
            id,
            account_id: 1,
            category: Category::People,
            state: MessageState::Inbox,
            snoozed_until: None,
            unread: true,
            pinned: false,
            priority: false,
            screening: false,
            from_name: from.into(),
            from_address: format!("{}@x.com", from.to_lowercase()),
            reply_to: Vec::new(),
            subject: subject.into(),
            snippet: format!("About {subject}"),
            date: 0,
            attachment: None,
            folders: Vec::new(),
            folder: None,
            to: Vec::new(),
            conversation: id,
            returned_at: None,
            aside_at: None,
            muted: false,
            reminder: None,
            invite_kind: None,
            auto_label: None,
            labels: Vec::new(),
            auto_draft: None,
            content_rev: 0,
            unsubscribe: None,
            sign_in_code: None,
        }
    }

    #[test]
    fn mail_a_rule_says_to_notify_about_shows_wherever_it_put_it() {
        let filed = Message {
            state: MessageState::Filed,
            category: Category::Newsletters,
            unread: false,
            ..message(1, "Reports", "PO 17")
        };
        let moved = Message {
            state: MessageState::Filed,
            ..message(2, "Ana", "Lunch?")
        };
        let arrived = [filed, moved];
        for notify in [NotifyFor::People, NotifyFor::Priority, NotifyFor::All] {
            let shown = alerts(&arrived, notify, None, &[1], None);
            assert_eq!(shown.len(), 1, "not the one a rule only moved");
            assert_eq!(shown[0].message, Some(1));
        }
        // Off is off.
        assert!(alerts(&arrived, NotifyFor::Off, None, &[1], None).is_empty());
    }

    #[test]
    fn each_email_notifies_once() {
        let mut told = Told::new();
        let news = Message {
            category: Category::Newsletters,
            ..message(2, "News", "Weekly digest")
        };
        let arrived = || vec![message(1, "Ana", "Lunch?"), news.clone()];
        let mut ids = |by_rule: &[i64]| -> Vec<i64> {
            told.untold(arrived(), |m| notifies(m, NotifyFor::People, None, by_rule))
                .iter()
                .map(|m| m.id)
                .collect()
        };
        assert_eq!(ids(&[]), [1]);
        // Its label came, and a rule says to notify about both.
        assert_eq!(ids(&[1, 2]), [2]);
        assert!(ids(&[1, 2]).is_empty());
        // Another email with the id of one that's gone is another email.
        let another = Message {
            date: 5,
            ..message(1, "Bob", "Hi")
        };
        assert_eq!(told.untold(vec![another], |_| true).len(), 1);

        let many = (0..TOLD_KEPT as i64 * 2).map(|id| Message {
            date: 10 + id,
            ..message(id, "Ana", "Hi")
        });
        told.untold(many.collect(), |_| true);
        assert_eq!(told.0.len(), TOLD_KEPT);
        assert!(!told.0.contains(&(5, 1)));
    }

    #[test]
    fn one_toast_per_message_from_people() {
        let arrived = [
            message(1, "Ana", "Lunch?"),
            Message {
                category: Category::Newsletters,
                ..message(2, "News", "Weekly digest")
            },
        ];
        assert_eq!(
            alerts(&arrived, NotifyFor::People, None, &[], None),
            [Alert {
                title: "Ana".into(),
                lines: vec!["Lunch?".into(), "About Lunch?".into()],
                attribution: None,
                message: Some(1),
                code: None,
            }]
        );
        assert_eq!(
            alerts(&arrived, NotifyFor::All, None, &[], Some("Work")).len(),
            2
        );
        assert!(alerts(&arrived, NotifyFor::Off, None, &[], None).is_empty());
    }

    #[test]
    fn priority_notifies_only_about_priority_mail() {
        let arrived = [
            message(1, "Ana", "Lunch?"),
            Message {
                priority: true,
                category: Category::Notifications,
                ..message(2, "Boss", "Budget")
            },
        ];
        let shown = alerts(&arrived, NotifyFor::Priority, None, &[], None);
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].message, Some(2));
    }

    #[test]
    fn skips_mail_already_read_screened_or_blocked() {
        let arrived = [
            Message {
                unread: false,
                ..message(1, "Ana", "Read elsewhere")
            },
            Message {
                screening: true,
                ..message(2, "Stranger", "Hi there")
            },
            Message {
                state: MessageState::Blocked,
                ..message(3, "Spam", "Win")
            },
        ];
        assert!(alerts(&arrived, NotifyFor::All, None, &[], None).is_empty());
    }

    #[test]
    fn due_reminders_say_who_hasnt_replied() {
        let reminder = Reminder {
            id: 1,
            account_id: 1,
            subject: "Lease".into(),
            to: "Ana <ana@x.com>".into(),
            remind_at: 0,
            if_no_reply: true,
            due: true,
            message: Some(9),
            on_received: false,
        };
        let alerts = reminder_alerts(std::slice::from_ref(&reminder));
        assert_eq!(alerts[0].title, "No reply yet");
        assert_eq!(alerts[0].lines, ["Lease", "To Ana <ana@x.com>"]);
        assert_eq!(alerts[0].message, Some(9));
        let received = reminder_alerts(&[Reminder {
            on_received: true,
            ..reminder.clone()
        }]);
        assert_eq!(received[0].title, "You haven't replied yet");
        assert_eq!(received[0].lines, ["Lease", "From Ana <ana@x.com>"]);
        assert_eq!(reminder_alerts(&vec![reminder; 5]).len(), 1);
    }

    #[test]
    fn a_returning_conversation_is_one_toast_and_muted_mail_none() {
        let thread = |id, date| Message {
            conversation: 1,
            date,
            ..message(id, "Ana", "Plan")
        };
        let returned = returned_alerts(&[thread(1, 10), thread(2, 30), thread(3, 20)]);
        assert_eq!(returned.len(), 1);
        assert_eq!(returned[0].message, Some(2));
        let muted = Message {
            muted: true,
            ..message(4, "Bob", "Quiet")
        };
        assert!(alerts(&[muted], NotifyFor::All, None, &[], None).is_empty());
    }

    #[test]
    fn many_at_once_become_one_toast() {
        let arrived: Vec<Message> = ["Ana", "Bob", "Ana", "Cy", "Dee"]
            .into_iter()
            .enumerate()
            .map(|(i, from)| message(i as i64, from, "Hello"))
            .collect();
        assert_eq!(
            alerts(&arrived, NotifyFor::People, None, &[], Some("Work")),
            [Alert {
                title: "5 new emails".into(),
                lines: vec!["From Ana, Bob and 2 others".into()],
                attribution: Some("Work".into()),
                message: None,
                code: None,
            }]
        );
    }

    #[test]
    fn falls_back_to_the_address_and_a_placeholder_subject() {
        let arrived = [Message {
            from_name: String::new(),
            snippet: String::new(),
            ..message(1, "Ana", " ")
        }];
        let alert = &alerts(&arrived, NotifyFor::People, None, &[], None)[0];
        assert_eq!(alert.title, "ana@x.com");
        assert_eq!(alert.lines, ["(no subject)"]);
    }

    #[test]
    fn fresh_sign_in_codes_notify_from_any_sender_with_a_copy_button() {
        let shown = alerts(&[code_mail(1)], NotifyFor::People, Some(NOW), &[], None);
        assert_eq!(shown.len(), 1);
        assert_eq!(
            (shown[0].message, shown[0].code.as_deref()),
            (Some(1), Some("482911"))
        );
        // Not with the setting off, nor once it's stale, muted, blocked, or
        // with notifications off.
        assert!(alerts(&[code_mail(1)], NotifyFor::People, None, &[], None).is_empty());
        let stale = Message {
            date: NOW - CODE_FRESH_MS - 1,
            ..code_mail(1)
        };
        assert!(alerts(&[stale], NotifyFor::People, Some(NOW), &[], None).is_empty());
        let muted = Message {
            muted: true,
            ..code_mail(1)
        };
        let blocked = Message {
            state: MessageState::Blocked,
            ..code_mail(2)
        };
        assert!(alerts(&[muted, blocked], NotifyFor::All, Some(NOW), &[], None).is_empty());
        assert!(alerts(&[code_mail(1)], NotifyFor::Off, Some(NOW), &[], None).is_empty());
        // Mail that notifies anyway still gets its button.
        let from_people = Message {
            category: Category::People,
            screening: false,
            date: 0,
            ..code_mail(3)
        };
        assert_eq!(
            alerts(&[from_people], NotifyFor::People, None, &[], None)[0]
                .code
                .as_deref(),
            Some("482913")
        );
    }

    #[test]
    fn a_burst_of_codes_keeps_the_newest_buttons_and_counts_every_email() {
        let arrived = [code_mail(4), code_mail(1), code_mail(3), code_mail(2)];
        let shown = alerts(&arrived, NotifyFor::People, Some(NOW), &[], None);
        assert_eq!(shown[0].title, "1 new email");
        assert_eq!(shown[0].lines, ["From Fernway"]);
        assert_eq!(
            shown.iter().filter_map(|a| a.message).collect::<Vec<_>>(),
            [2, 3, 4]
        );
    }

    #[test]
    fn a_code_keeps_its_own_toast_among_many_and_shows_last() {
        let mut arrived: Vec<Message> = ["Ana", "Bob", "Cy", "Dee"]
            .into_iter()
            .enumerate()
            .map(|(i, from)| message(i as i64 + 10, from, "Hello"))
            .collect();
        arrived.insert(1, code_mail(1));
        let shown = alerts(&arrived, NotifyFor::People, Some(NOW), &[], None);
        assert_eq!(shown.len(), 2);
        assert_eq!(shown[0].title, "4 new emails");
        assert_eq!(shown[1].code.as_deref(), Some("482911"));
    }
}
