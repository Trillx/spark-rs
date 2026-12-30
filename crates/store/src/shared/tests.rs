use std::collections::HashMap;

use crate::*;

const HOUR: i64 = 3_600_000;

/// The server's copy of a mailbox, and the desktop app's.
struct Pair {
    server: Store,
    app: Store,
    now: i64,
}

fn store() -> Store {
    let store = Store::open_in_memory().unwrap();
    for (kind, email) in [
        (AccountKind::Gmail, "me@gmail.com"),
        (AccountKind::Microsoft, "Me@Work.com"),
    ] {
        let label = email.split('@').next().unwrap();
        let (name, config) = ("Me", "{}");
        store
            .add_account(&NewAccount {
                kind,
                email,
                name,
                label,
                config,
            })
            .unwrap();
    }
    store
}

fn mail(n: u32, from: &str, replies_to: Option<u32>) -> Incoming {
    Incoming {
        account_id: 1,
        mailbox: Some("INBOX".into()),
        uid: Some(n),
        message_id: Some(format!("<{n}@example.com>")),
        in_reply_to: replies_to.map(|n| format!("<{n}@example.com>")),
        from_name: "Someone".into(),
        from_address: from.into(),
        subject: format!("About {}", replies_to.unwrap_or(n)),
        date: i64::from(n) * HOUR,
        unread: true,
        ..Default::default()
    }
}

fn put(store: &mut Store, m: &Incoming) -> i64 {
    match store.add_incoming(m, false).unwrap() {
        Added::New(id) | Added::Known(id) => id,
    }
}

fn state(state: MessageState) -> Patch {
    Patch {
        state: Some(state),
        ..Default::default()
    }
}

fn snooze(until: i64) -> Patch {
    Patch {
        snoozed_until: Some(until),
        ..state(MessageState::Snoozed)
    }
}

impl Pair {
    /// Two copies with the same emails, stored in another order so their ids
    /// differ, that haven't met.
    fn apart(emails: u32) -> Self {
        let mut pair = Self {
            server: store(),
            app: store(),
            now: now_ms(),
        };
        for n in 1..=emails {
            put(&mut pair.app, &mail(n, "ana@parts.com", None));
        }
        for n in (1..=emails).rev() {
            put(&mut pair.server, &mail(n, "ana@parts.com", None));
        }
        pair
    }

    fn new(emails: u32) -> Self {
        let mut pair = Self::apart(emails);
        pair.sync();
        pair
    }

    /// The app asks the server until neither has news. Returns how often.
    fn sync(&mut self) -> usize {
        for round in 1.. {
            assert!(round < 20, "they never agree");
            self.now += 1_000;
            self.app.note_shared(self.now).unwrap();
            let ask = self.app.shared_ask().unwrap();
            let answer = self.server.answer_shared(&ask, self.now).unwrap();
            // It goes over the wire.
            let answer: Answer = serde_json::from_str(&json(&answer)).unwrap();
            self.app.take_shared(&ask, &answer, self.now).unwrap();
            if ask.is_empty() && answer.is_empty() {
                return round;
            }
        }
        unreachable!()
    }

    fn on(&mut self, app: bool) -> &mut Store {
        match app {
            true => &mut self.app,
            false => &mut self.server,
        }
    }
}

/// Email `n`, as `store` has it.
fn email(store: &Store, n: u32) -> Message {
    let messages = store.messages().unwrap();
    let id: i64 = store
        .conn
        .query_row(
            "SELECT id FROM messages WHERE message_id = ?1",
            [format!("<{n}@example.com>")],
            |r| r.get(0),
        )
        .unwrap();
    messages.into_iter().find(|m| m.id == id).unwrap()
}

/// Everything the copies should agree on.
fn all(store: &Store) -> HashMap<String, String> {
    let here = super::here(&store.conn).unwrap();
    here.into_iter().map(|(k, h)| (k, h.value)).collect()
}

#[test]
fn what_the_user_does_with_mail_shows_in_the_other_copy() {
    for from_app in [true, false] {
        let mut pair = Pair::new(6);
        let until = pair.now + 5 * HOUR;
        let id = |pair: &mut Pair, n| email(pair.on(from_app), n).id;
        let (a, b, c, d) = (
            id(&mut pair, 1),
            id(&mut pair, 2),
            id(&mut pair, 3),
            id(&mut pair, 4),
        );
        let now = pair.now;
        let store = pair.on(from_app);
        store.update(a, &snooze(until), now).unwrap();
        store.update(b, &state(MessageState::Aside), now).unwrap();
        let priority = Patch {
            priority: Some(true),
            ..Default::default()
        };
        store.update(c, &priority, now).unwrap();
        let conversation = store.message(d).unwrap().unwrap().conversation;
        store.set_muted(conversation, true).unwrap();
        pair.sync();

        let other = pair.on(!from_app);
        let there = email(other, 1);
        assert_eq!(there.state, MessageState::Snoozed);
        assert_eq!(there.snoozed_until, Some(until));
        assert_eq!(email(other, 2).state, MessageState::Aside);
        assert!(email(other, 2).aside_at.is_some());
        assert!(email(other, 3).priority && !email(other, 1).priority);
        assert!(email(other, 4).muted && !email(other, 5).muted);
        assert!(other.pending(1, i64::MAX, 0).unwrap().is_empty());

        // Taken back over there.
        let now = pair.now;
        let other = pair.on(!from_app);
        for n in [1, 2] {
            let id = email(other, n).id;
            other.update(id, &state(MessageState::Inbox), now).unwrap();
        }
        let conversation = email(other, 4).conversation;
        other.set_muted(conversation, false).unwrap();
        pair.sync();
        let store = pair.on(from_app);
        for n in 1..=6 {
            assert_eq!(email(store, n).state, MessageState::Inbox);
            assert!(!email(store, n).muted);
        }
        assert_eq!(pair.sync(), 1, "nothing more to say");
    }
}

#[test]
fn a_senders_mail_follows_what_was_decided_elsewhere() {
    let mut pair = Pair::new(3);
    let ana = || Screen::Sender("Ana@Parts.com".into());
    let block = |screen| Change {
        screen,
        decision: Some(Decision::Blocked),
    };
    pair.server.decide(&[block(ana())], pair.now).unwrap();
    pair.server
        .decide(&[block(Screen::Domain("ads.com".into()))], pair.now)
        .unwrap();
    pair.app
        .set_gatekeeper_mode(GatekeeperMode::InsideInbox)
        .unwrap();
    let boss = ["boss@else.com".to_owned()];
    pair.app.prioritize_senders(&boss, true).unwrap();
    pair.app
        .set_sender_category("list@else.com", Some(Category::Newsletters))
        .unwrap();
    pair.sync();
    assert_eq!(all(&pair.app), all(&pair.server));
    for n in 1..=3 {
        assert_eq!(email(&pair.app, n).state, MessageState::Blocked);
    }
    assert_eq!(pair.server.priority_senders().unwrap(), boss);
    assert_eq!(
        pair.server.gatekeeper_mode().unwrap(),
        GatekeeperMode::InsideInbox
    );
    // Both move mail to Blocked, whichever is on.
    put(&mut pair.server, &mail(4, "x@ads.com", None));
    put(&mut pair.app, &mail(4, "x@ads.com", None));
    assert_eq!(pair.server.blocked_here(1).unwrap().len(), 4);

    let accept = Change {
        screen: ana(),
        decision: Some(Decision::Accepted),
    };
    pair.app.decide(&[accept], pair.now).unwrap();
    pair.app.prioritize_senders(&boss, false).unwrap();
    pair.sync();
    assert_eq!(email(&pair.server, 1).state, MessageState::Inbox);
    assert!(pair.server.priority_senders().unwrap().is_empty());
    assert_eq!(all(&pair.app), all(&pair.server));
}

#[test]
fn priority_of_one_email_is_told_apart_from_its_senders() {
    let mut pair = Pair::new(3);
    let ana = ["ana@parts.com".to_owned()];
    pair.app.prioritize_senders(&ana, true).unwrap();
    let not = Patch {
        priority: Some(false),
        ..Default::default()
    };
    let second = email(&pair.app, 2).id;
    pair.app.update(second, &not, pair.now).unwrap();
    pair.sync();
    let priority = |store: &Store| [1, 2, 3].map(|n| email(store, n).priority);
    assert_eq!(priority(&pair.server), [true, false, true]);
    pair.server.prioritize_senders(&ana, false).unwrap();
    pair.sync();
    assert_eq!(priority(&pair.app), [false; 3]);
    assert_eq!(all(&pair.app), all(&pair.server));
}

#[test]
fn reminders_templates_and_signatures_come_along() {
    let mut pair = Pair::new(2);
    let (now, at) = (pair.now, pair.now + 9 * HOUR);
    let first = email(&pair.server, 1).id;
    pair.server.remind_about(first, at, true, now).unwrap();
    let html = "<p>Hi {name}, \u{e9}</p>";
    let new = NewTemplate {
        name: "Hello",
        subject: "",
        html,
        text: "Hi",
    };
    let template = pair.app.add_template(new).unwrap();
    let signature = pair.app.add_signature("<b>Me</b>", "Me", now).unwrap();
    let default = DefaultSignature::Custom(signature.id);
    pair.app
        .set_default_signature("me@gmail.com", default)
        .unwrap();
    pair.app
        .set_default_signature("me@work.com", DefaultSignature::None)
        .unwrap();
    pair.sync();

    let reminder = pair.app.reminders().unwrap().remove(0);
    assert_eq!((reminder.remind_at, reminder.if_no_reply), (at, true));
    assert!(reminder.on_received && !reminder.due);
    let there = pair.server.templates().unwrap().remove(0);
    assert_eq!((there.name.as_str(), there.html.as_str()), ("Hello", html));
    let work = pair.server.signature_for("me@work.com").unwrap();
    let own = pair.server.signature_for("me@gmail.com").unwrap();
    assert_eq!((work, own.unwrap().text), (None, "Me".into()));

    // It's found, and comes, in both; Done in one is Done in the other.
    pair.now = at + 1;
    let synced = HashMap::from([(1, at + 1)]);
    for app in [true, false] {
        let woken = pair.on(app).wake_reminders(at + 1, &synced).unwrap();
        assert_eq!(woken.due.len(), 1);
        assert!(email(pair.on(app), 1).reminder.is_some());
    }
    let due = pair.app.reminders().unwrap()[0].id;
    pair.app.finish_reminder(due, true).unwrap();
    pair.app.remove_template(template.id).unwrap();
    pair.app.remove_signature(signature.id).unwrap();
    pair.sync();
    assert!(pair.server.reminders().unwrap().is_empty());
    assert!(pair.server.templates().unwrap().is_empty());
    assert!(pair.server.signatures().unwrap().is_empty());
    // And its undo puts it back without another word.
    pair.app.finish_reminder(due, false).unwrap();
    pair.sync();
    assert!(pair.server.reminders().unwrap()[0].due);
    let woken = pair.server.wake_reminders(at + 2, &synced).unwrap();
    assert!(woken.due.is_empty());
    assert_eq!(all(&pair.app), all(&pair.server));
}

#[test]
fn an_account_removed_here_stays_as_it_was_there() {
    let mut pair = Pair::new(2);
    let (now, at) = (pair.now, pair.now + 9 * HOUR);
    let (first, second) = (email(&pair.app, 1).id, email(&pair.app, 2).id);
    pair.app.remind_about(first, at, true, now).unwrap();
    pair.app.update(second, &snooze(at), now).unwrap();
    pair.sync();
    let before = all(&pair.server);
    assert_eq!(before.len(), 2 + 1, "and who's accepted");

    pair.app.remove_account(1).unwrap();
    pair.sync();
    assert_eq!(all(&pair.server), before);

    // Added again, it has them as its mail comes.
    let config = pair.server.accounts().unwrap().remove(0).config;
    let account = pair.app.add_account(&NewAccount {
        kind: AccountKind::Gmail,
        email: "me@gmail.com",
        name: "Me",
        label: "me",
        config: &config,
    });
    for n in [1, 2] {
        let mut mail = mail(n, "ana@parts.com", None);
        mail.account_id = account.as_ref().unwrap().id;
        put(&mut pair.app, &mail);
    }
    pair.sync();
    assert_eq!(all(&pair.app), before);
}

#[test]
fn an_answer_to_an_invitation_shows_in_both() {
    let mut pair = Pair::new(1);
    let id = email(&pair.server, 1).id;
    pair.server.set_rsvp(id, "accepted").unwrap();
    pair.sync();
    let id = email(&pair.app, 1).id;
    let content = pair.app.content(id).unwrap().unwrap();
    assert_eq!(content.rsvp.as_deref(), Some("accepted"));
}

#[test]
fn the_later_change_holds_whoever_is_away() {
    let mut pair = Pair::new(1);
    let (app, server) = (email(&pair.app, 1).id, email(&pair.server, 1).id);
    let (morning, evening) = (pair.now + 12 * HOUR, pair.now + 24 * HOUR);
    let until = |store: &Store| email(store, 1).snoozed_until;

    // The app is away: it's changed there, then on the phone.
    pair.app.update(app, &snooze(morning), pair.now).unwrap();
    pair.app.note_shared(pair.now).unwrap();
    pair.now += HOUR;
    pair.server
        .update(server, &snooze(evening), pair.now)
        .unwrap();
    // The server only looks when it's asked, or a second after.
    pair.server.note_shared(pair.now).unwrap();
    pair.sync();
    assert_eq!(until(&pair.app), Some(evening));

    // And the other way around.
    pair.server
        .update(server, &state(MessageState::Inbox), pair.now)
        .unwrap();
    pair.server.note_shared(pair.now).unwrap();
    pair.now += HOUR;
    pair.app.update(app, &snooze(morning), pair.now).unwrap();
    pair.sync();
    assert_eq!(until(&pair.server), Some(morning));
}

#[test]
fn a_change_made_while_the_app_asks_isnt_lost() {
    let mut pair = Pair::new(1);
    let id = email(&pair.app, 1).id;
    let (first, second) = (pair.now + 5 * HOUR, pair.now + 6 * HOUR);
    pair.app.update(id, &snooze(first), pair.now).unwrap();
    pair.app.note_shared(pair.now).unwrap();
    let ask = pair.app.shared_ask().unwrap();
    let answer = pair.server.answer_shared(&ask, pair.now).unwrap();
    pair.app.update(id, &snooze(second), pair.now + 1).unwrap();
    pair.app.take_shared(&ask, &answer, pair.now + 2).unwrap();
    assert_eq!(email(&pair.app, 1).snoozed_until, Some(second));
    pair.sync();
    assert_eq!(email(&pair.server, 1).snoozed_until, Some(second));
}

#[test]
fn what_is_said_about_mail_that_isnt_here_yet_holds_as_it_comes() {
    let mut pair = Pair::new(1);
    let now = pair.now;
    let new = mail(2, "ana@parts.com", Some(1));
    let id = put(&mut pair.server, &new);
    let until = now + 9 * HOUR;
    pair.server.update(id, &snooze(until), now).unwrap();
    let first = email(&pair.server, 1).id;
    pair.server.update(first, &snooze(until), now).unwrap();
    pair.sync();
    assert_eq!(email(&pair.app, 1).state, MessageState::Snoozed);

    // It's snoozed from the start, and brings nothing back that was
    // snoozed after it came.
    put(&mut pair.app, &new);
    for n in [1, 2] {
        assert_eq!(email(&pair.app, n).snoozed_until, Some(until), "{n}");
    }
    assert_eq!(pair.sync(), 1);
}

#[test]
fn coming_back_by_itself_is_no_later_change() {
    let mut pair = Pair::new(1);
    let (app, server) = (email(&pair.app, 1).id, email(&pair.server, 1).id);
    let (nine, tomorrow) = (pair.now + HOUR, pair.now + 24 * HOUR);
    pair.app.update(app, &snooze(nine), pair.now).unwrap();
    pair.sync();
    // The app is off. It comes back on the phone, and is snoozed again.
    pair.server.wake_snoozed(nine).unwrap();
    pair.server
        .update(server, &snooze(tomorrow), nine + 5)
        .unwrap();
    pair.server.note_shared(nine + 5).unwrap();
    // On again, the app finds the first snooze over.
    pair.now = nine + 2 * HOUR;
    assert_eq!(pair.app.wake_snoozed(pair.now).unwrap(), [app]);
    pair.sync();
    assert_eq!(email(&pair.app, 1).snoozed_until, Some(tomorrow));
    assert_eq!(email(&pair.server, 1).snoozed_until, Some(tomorrow));
}

#[test]
fn a_snooze_over_in_one_copy_ends_by_itself_in_the_other() {
    let mut pair = Pair::new(1);
    let app = email(&pair.app, 1).id;
    let nine = pair.now + HOUR;
    pair.app.update(app, &snooze(nine), pair.now).unwrap();
    pair.sync();
    pair.server.wake_snoozed(nine).unwrap();
    pair.now = nine;
    pair.sync();
    // It's still for the app to notice, and tell the user.
    assert_eq!(email(&pair.app, 1).state, MessageState::Snoozed);
    assert_eq!(pair.app.wake_snoozed(nine + 9_000).unwrap(), [app]);
    assert_eq!(email(&pair.app, 1).returned_at, Some(nine + 9_000));
    pair.sync();
    assert_eq!(email(&pair.server, 1).state, MessageState::Inbox);
}

#[test]
fn mail_moved_on_is_left_to_the_mail_server() {
    let mut pair = Pair::new(1);
    let (app, server) = (email(&pair.app, 1).id, email(&pair.server, 1).id);
    let until = pair.now + 9 * HOUR;
    pair.app.update(app, &snooze(until), pair.now).unwrap();
    pair.sync();
    pair.server
        .update(server, &state(MessageState::Done), pair.now)
        .unwrap();
    pair.sync();
    // It doesn't show in the Inbox in between.
    assert_eq!(email(&pair.app, 1).state, MessageState::Snoozed);
    pair.app
        .conn
        .execute("UPDATE messages SET state = 'done'", [])
        .unwrap();
    pair.sync();
    assert_eq!(email(&pair.server, 1).state, MessageState::Done);
    assert_eq!(pair.sync(), 1);
}

#[test]
fn copies_that_meet_have_what_either_had() {
    let mut pair = Pair::apart(3);
    let until = pair.now + 9 * HOUR;
    let new = |name| NewTemplate {
        name,
        subject: "",
        html: "<p>x</p>",
        text: "x",
    };
    for store in [&mut pair.app, &mut pair.server] {
        store.add_template(new("Same")).unwrap();
        store.add_signature("Me", "Me", 5).unwrap();
        let first = email(store, 1).id;
        store.remind_about(first, until, false, 7).unwrap();
    }
    pair.app.add_template(new("Only here")).unwrap();
    let (a, b) = (email(&pair.app, 1).id, email(&pair.server, 2).id);
    pair.app.update(a, &snooze(until), pair.now).unwrap();
    pair.server.update(b, &snooze(until), pair.now).unwrap();
    // Both have the third, for another time: the app's is the newer copy.
    for (app, at) in [(true, until + 1), (false, until + 2)] {
        let now = pair.now;
        let store = pair.on(app);
        let id = email(store, 3).id;
        store.update(id, &snooze(at), now).unwrap();
    }
    pair.sync();
    for store in [&pair.app, &pair.server] {
        assert_eq!(store.templates().unwrap().len(), 2);
        assert_eq!(store.signatures().unwrap().len(), 1);
        assert_eq!(store.reminders().unwrap().len(), 1);
        for (n, at) in [(1, until), (2, until), (3, until + 1)] {
            assert_eq!(email(store, n).snoozed_until, Some(at), "{n}");
        }
    }
    assert_eq!(all(&pair.app), all(&pair.server));
}

#[test]
fn another_mailbox_on_the_server_is_told_everything() {
    let mut pair = Pair::new(2);
    let until = pair.now + 9 * HOUR;
    let id = email(&pair.app, 1).id;
    pair.app.update(id, &snooze(until), pair.now).unwrap();
    pair.sync();
    let other = Pair::apart(2);
    pair.server = other.server;
    pair.sync();
    assert_eq!(email(&pair.server, 1).snoozed_until, Some(until));

    pair.app.stop_sharing().unwrap();
    assert!(!pair.app.is_shared().unwrap());
    assert_eq!(email(&pair.app, 1).snoozed_until, Some(until));
    pair.sync();
    assert!(pair.app.is_shared().unwrap() && pair.server.is_shared().unwrap());
    assert_eq!(all(&pair.app), all(&pair.server));
}

#[test]
fn a_mailbox_put_back_from_a_backup_catches_up() {
    let mut pair = Pair::new(2);
    let until = pair.now + 9 * HOUR;
    let id = email(&pair.app, 1).id;
    pair.app.update(id, &snooze(until), pair.now).unwrap();
    pair.sync();
    // As it was before: neither the snooze nor word of it.
    pair.server
        .conn
        .execute_batch(
            "DELETE FROM shared WHERE key LIKE 'where%';
             UPDATE messages SET state = 'inbox', snoozed_until = NULL;",
        )
        .unwrap();
    pair.sync();
    assert_eq!(email(&pair.server, 1).snoozed_until, Some(until));
}

#[test]
fn a_kind_from_a_newer_version_waits() {
    let mut pair = Pair::new(1);
    let ask = Ask::default();
    let mut answer = pair.server.answer_shared(&ask, pair.now).unwrap();
    for (key, value) in [("tomorrow\nx", "{}"), ("gatekeeper", "\"newMode\"")] {
        answer.changes.push(Shared {
            key: key.into(),
            at: pair.now,
            value: Some(value.into()),
        });
    }
    pair.app.take_shared(&ask, &answer, pair.now).unwrap();
    assert_eq!(
        pair.app.gatekeeper_mode().unwrap(),
        GatekeeperMode::BeforeInbox
    );
    pair.app.note_shared(pair.now).unwrap();
    assert!(pair.app.shared_ask().unwrap().is_empty());
}

#[test]
fn looking_reads_only_the_few_emails_it_is_about() {
    let store = store();
    let plan: Vec<String> = store
        .conn
        .prepare(&format!("EXPLAIN QUERY PLAN {}", super::HERE))
        .unwrap()
        .query_map([], |r| r.get(3))
        .unwrap()
        .collect::<Result<_>>()
        .unwrap();
    let whole = |step: &&String| step.starts_with("SCAN m") && !step.contains("INDEX");
    assert_eq!(plan.iter().find(whole), None, "{plan:#?}");
}

/// Two people at random, one of them now and then away: once both are back,
/// the copies are the same, and what each says ends.
#[test]
fn whatever_happens_the_copies_agree_in_the_end() {
    for seed in 1..=12u64 {
        let mut random = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let mut pick = |n: u64| {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            random % n
        };
        let mut pair = Pair::new(5);
        let mut next = 6;
        for _ in 0..60 {
            pair.now += 60_000;
            let (now, app) = (pair.now, pick(2) == 0);
            let n = 1 + pick(5) as u32;
            let what = pick(13);
            let later = now + (1 + pick(5) as i64) * 600_000;
            if what < 2 {
                pair.sync();
                continue;
            }
            if what == 12 {
                // New mail, which both get, one of them a little later.
                let new = mail(next, "bo@parts.com", Some(n));
                next += 1;
                put(pair.on(app), &new);
                if pick(2) == 0 {
                    pair.sync();
                }
                put(pair.on(!app), &new);
                continue;
            }
            let store = pair.on(app);
            let m = email(store, n);
            match what {
                2 => drop(store.update(m.id, &snooze(later), now).unwrap()),
                3 => drop(store.update(m.id, &state(MessageState::Aside), now)),
                4 => drop(store.update(m.id, &state(MessageState::Inbox), now)),
                5 => store.set_muted(m.conversation, !m.muted).unwrap(),
                6 => {
                    let patch = Patch {
                        priority: Some(!m.priority),
                        ..Default::default()
                    };
                    drop(store.update(m.id, &patch, now).unwrap());
                }
                7 => {
                    let ana = ["ana@parts.com".to_owned()];
                    drop(store.prioritize_senders(&ana, pick(2) == 0).unwrap());
                }
                8 => drop(store.remind_about(m.id, later, false, now).unwrap()),
                9 => drop(store.wake_snoozed(now).unwrap()),
                10 => {
                    let decision = [None, Some(Decision::Accepted)][pick(2) as usize];
                    let screen = Screen::Sender("cy@else.com".into());
                    drop(store.decide(&[Change { screen, decision }], now).unwrap());
                }
                _ => {
                    store.note_shared(now).unwrap();
                }
            }
        }
        let now = pair.now + HOUR;
        pair.sync();
        for app in [true, false] {
            pair.on(app).wake_snoozed(now).unwrap();
        }
        pair.now = now;
        pair.sync();
        assert_eq!(all(&pair.app), all(&pair.server), "seed {seed}");
        assert_eq!(pair.sync(), 1, "seed {seed}");
    }
}
