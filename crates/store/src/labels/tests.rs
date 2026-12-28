use super::*;
use crate::{
    Added, AutomationSettings, FolderRole, Incoming, LabelPush, MessageState, NewAccount,
    RemoteFolder,
};

const NOW: i64 = 1_800_000_000_000;

fn account(store: &Store, kind: AccountKind) -> i64 {
    store
        .add_account(&NewAccount {
            kind,
            email: &format!("{kind:?}@example.com").to_lowercase(),
            name: "Me",
            label: "Mail",
            config: "{}",
        })
        .unwrap()
        .id
}

fn gmail() -> (Store, i64) {
    let store = Store::open_in_memory().unwrap();
    let id = account(&store, AccountKind::Gmail);
    (store, id)
}

fn incoming(account_id: i64, mailbox: &str, uid: u32, message_id: &str) -> Incoming {
    Incoming {
        account_id,
        mailbox: Some(mailbox.into()),
        uid: Some(uid),
        message_id: Some(format!("{message_id}@example.com")),
        from_name: "Sender".into(),
        from_address: "sender@example.com".into(),
        subject: format!("Message {message_id}"),
        date: NOW,
        ..Default::default()
    }
}

fn add(store: &mut Store, account_id: i64, uid: u32) -> i64 {
    let m = incoming(account_id, "INBOX", uid, &uid.to_string());
    id_of(store.add_incoming(&m, false).unwrap())
}

fn id_of(added: Added) -> i64 {
    let (Added::New(id) | Added::Known(id)) = added;
    id
}

fn draft(name: &str) -> LabelDraft {
    LabelDraft {
        name: name.into(),
        color: "#3366ff".into(),
        description: String::new(),
        ai: false,
    }
}

fn make(store: &mut Store, name: &str) -> i64 {
    store.save_label(None, &draft(name), NOW).unwrap().label.id
}

fn on(store: &Store, id: i64) -> Vec<i64> {
    store.message(id).unwrap().unwrap().labels
}

fn queued(store: &Store, account: i64) -> Vec<(i64, String, bool)> {
    let mut pushes: Vec<_> = store
        .label_pushes(account)
        .unwrap()
        .into_iter()
        .map(|p| (p.message_id, p.name, p.adding))
        .collect();
    pushes.sort();
    pushes
}

fn push(id: i64, name: &str, adding: bool) -> (i64, String, bool) {
    (id, name.into(), adding)
}

/// The server hears all that's queued.
fn pushed(store: &Store, account: i64) {
    for p in store.label_pushes(account).unwrap() {
        store.label_pushed(&p).unwrap();
    }
}

fn server(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| (*n).to_string()).collect()
}

/// The account's folders, all at the top and without a role but Gmail's own.
fn list(store: &mut Store, account: i64, names: &[&str]) -> Vec<i64> {
    let listed: Vec<RemoteFolder> = names
        .iter()
        .map(|name| RemoteFolder {
            remote_id: (*name).into(),
            parent: None,
            name: name.rsplit('/').next().unwrap().into(),
            role: (*name == "[Gmail]/All Mail").then_some(FolderRole::Archive),
            selectable: true,
        })
        .collect();
    store.replace_folders(account, &listed).unwrap();
    let folders = store.folders().unwrap();
    names
        .iter()
        .map(|name| {
            folders
                .iter()
                .find(|f| f.account_id == account && f.remote_id == *name)
                .unwrap()
                .id
        })
        .collect()
}

fn why(result: Result<SavedLabel>) -> String {
    result.unwrap_err().to_string()
}

#[test]
fn labels_are_listed_in_the_order_made_and_keep_what_was_set() {
    let (mut store, account) = gmail();
    assert!(store.labels().unwrap().is_empty());
    let clients = LabelDraft {
        name: "  Clients ".into(),
        color: "#AABBCC".into(),
        description: " From a client ".into(),
        ai: true,
    };
    let saved = store.save_label(None, &clients, NOW).unwrap().label;
    let admin = make(&mut store, "Admin");
    assert_eq!(
        saved.draft,
        LabelDraft {
            name: "Clients".into(),
            color: "#aabbcc".into(),
            description: "From a client".into(),
            ai: true,
        }
    );
    let ids: Vec<i64> = store.labels().unwrap().iter().map(|l| l.id).collect();
    assert_eq!(ids, [saved.id, admin]);

    // Changing one keeps its place.
    store
        .save_label(Some(saved.id), &draft("Zebra"), NOW)
        .unwrap();
    let names = store.label_names(account).unwrap();
    assert_eq!(names, ["Zebra", "Admin"]);
    let imap = self::account(&store, AccountKind::Imap);
    assert!(store.label_names(imap).unwrap().is_empty());
    assert!(why(store.save_label(Some(99), &draft("Gone"), NOW)).contains("deleted"));
}

#[test]
fn ai_goes_by_when_it_was_turned_on() {
    let (mut store, _) = gmail();
    let ai = |ai| LabelDraft {
        ai,
        ..draft("Clients")
    };
    let id = store.save_label(None, &ai(true), NOW).unwrap().label.id;
    assert_eq!(store.label_ai_since(id).unwrap(), Some(NOW));
    store.save_label(Some(id), &ai(true), NOW + 5).unwrap();
    assert_eq!(store.label_ai_since(id).unwrap(), Some(NOW));
    store.save_label(Some(id), &ai(false), NOW + 6).unwrap();
    assert_eq!(store.label_ai_since(id).unwrap(), None);
    store.save_label(Some(id), &ai(true), NOW + 7).unwrap();
    assert_eq!(store.label_ai_since(id).unwrap(), Some(NOW + 7));
}

#[test]
fn names_a_server_would_refuse_or_read_differently_arent_taken() {
    let (mut store, _) = gmail();
    make(&mut store, "Müller");
    let long = "x".repeat(51);
    for name in [
        "",
        "   ",
        &long,
        "Inbox",
        "SENT",
        "spam",
        "Trash",
        "Starred",
        "Important",
        "Drafts",
        "All Mail",
        "Blocked",
        "[Gmail]",
        "[gmail] things",
        "[Google Mail]/x",
        "^i",
        "Work/Clients",
        "One, two",
        "One; two",
        "50%",
        "a*",
        "say \"hi\"",
        "back\\slash",
        "two\nlines",
        "To Respond",
        "MÜLLER",
    ] {
        let refused = why(store.save_label(None, &draft(name), NOW));
        assert!(!refused.contains("constraint"), "{name:?}: {refused}");
    }
    for auto in AutoLabel::ALL {
        let name = auto.name().to_uppercase();
        assert!(why(store.save_label(None, &draft(&name), NOW)).contains("Auto-Labels"));
    }
    for color in ["", "red", "#12345", "#12345g", "123456", "#1234567"] {
        let wrong = LabelDraft {
            color: color.into(),
            ..draft("Fine")
        };
        assert!(why(store.save_label(None, &wrong, NOW)).contains("color"));
    }
    assert_eq!(store.labels().unwrap().len(), 1);

    for name in ["Fine", "R&D (2026)", "請求書", &"é".repeat(50)] {
        make(&mut store, name);
    }
    // Its own name isn't taken by itself, whatever the case.
    let id = store.labels().unwrap()[0].id;
    store.save_label(Some(id), &draft("müller"), NOW).unwrap();
    assert!(why(store.save_label(Some(id), &draft("fine"), NOW)).contains("Fine"));
}

#[test]
fn a_label_goes_on_and_off_and_servers_with_labels_hear_of_it() {
    let (mut store, gmail) = gmail();
    let microsoft = account(&store, AccountKind::Microsoft);
    let imap = account(&store, AccountKind::Imap);
    let [a, b, c] = [gmail, microsoft, imap].map(|account| add(&mut store, account, 1));
    let label = make(&mut store, "Clients");

    let changed = store.set_label(&[a, b, c, 999], label, true).unwrap();
    assert_eq!(changed.messages, [a, b, c]);
    assert_eq!(changed.accounts, [gmail, microsoft]);
    for id in [a, b, c] {
        assert_eq!(on(&store, id), [label]);
    }
    assert_eq!(queued(&store, gmail), [push(a, "Clients", true)]);
    assert_eq!(queued(&store, microsoft), [push(b, "Clients", true)]);
    assert!(queued(&store, imap).is_empty());

    // On already: nothing to do.
    pushed(&store, gmail);
    assert_eq!(
        store.set_label(&[a], label, true).unwrap(),
        Relabeled::default()
    );
    assert!(queued(&store, gmail).is_empty());

    let changed = store.set_label(&[a, c], label, false).unwrap();
    assert_eq!(changed.messages, [a, c]);
    assert_eq!(changed.accounts, [gmail]);
    assert!(on(&store, a).is_empty());
    assert_eq!(queued(&store, gmail), [push(a, "Clients", false)]);
    assert!(store.set_label(&[a], 99, true).is_err());
}

#[test]
fn an_add_and_a_remove_before_a_push_leave_the_last_of_them() {
    let (mut store, account) = gmail();
    let id = add(&mut store, account, 1);
    let label = make(&mut store, "Clients");
    store.set_label(&[id], label, true).unwrap();
    // On its way to the server when the user changes their mind.
    let sent = LabelPush {
        message_id: id,
        name: "Clients".into(),
        adding: true,
    };
    store.set_label(&[id], label, false).unwrap();
    store.label_pushed(&sent).unwrap();
    assert_eq!(queued(&store, account), [push(id, "Clients", false)]);
    store.set_label(&[id], label, true).unwrap();
    assert_eq!(queued(&store, account), [push(id, "Clients", true)]);
}

#[test]
fn what_the_user_took_off_isnt_put_back_by_itself() {
    let (mut store, account) = gmail();
    let id = add(&mut store, account, 1);
    let label = make(&mut store, "Clients");
    assert!(store.add_label_automatically(id, label).unwrap());
    assert!(!store.add_label_automatically(id, label).unwrap());
    assert_eq!(on(&store, id), [label]);
    assert_eq!(queued(&store, account), [push(id, "Clients", true)]);

    store.set_label(&[id], label, false).unwrap();
    assert!(!store.add_label_automatically(id, label).unwrap());
    assert!(on(&store, id).is_empty());

    // By hand it goes back on, and from then on it's as if never taken off.
    store.set_label(&[id], label, true).unwrap();
    assert_eq!(on(&store, id), [label]);

    assert!(!store.add_label_automatically(999, label).unwrap());
    assert!(!store.add_label_automatically(id, 999).unwrap());
    // Taking off one that was never on says nothing about it.
    let other = make(&mut store, "Other");
    store.set_label(&[id], other, false).unwrap();
    assert!(store.add_label_automatically(id, other).unwrap());
}

#[test]
fn a_deleted_label_comes_off_its_mail_everywhere() {
    let (mut store, account) = gmail();
    let ids: Vec<i64> = (1..=3).map(|uid| add(&mut store, account, uid)).collect();
    let label = make(&mut store, "Clients");
    store.set_label(&ids, label, true).unwrap();
    store.set_label(&ids[2..], label, false).unwrap();
    pushed(&store, account);

    let changed = store.delete_label(label).unwrap();
    assert_eq!(changed.messages, ids[..2]);
    assert_eq!(changed.accounts, [account]);
    assert!(store.labels().unwrap().is_empty());
    assert!(ids.iter().all(|id| on(&store, *id).is_empty()));
    assert_eq!(
        queued(&store, account),
        [
            push(ids[0], "Clients", false),
            push(ids[1], "Clients", false)
        ]
    );
    assert_eq!(store.delete_label(label).unwrap(), Relabeled::default());

    // One of the same name made next, before the server hears: what goes on
    // stands, in the one spelling.
    let again = make(&mut store, "clients");
    store.set_label(&ids[..1], again, true).unwrap();
    assert_eq!(
        queued(&store, account),
        [
            push(ids[0], "clients", true),
            push(ids[1], "Clients", false)
        ]
    );
}

#[test]
fn a_renamed_labels_server_copies_follow() {
    let (mut store, account) = gmail();
    let imap = self::account(&store, AccountKind::Imap);
    let id = add(&mut store, account, 1);
    let elsewhere = add(&mut store, imap, 1);
    let label = make(&mut store, "Clients");
    store.set_label(&[id, elsewhere], label, true).unwrap();
    pushed(&store, account);

    // A color is only here.
    let recolored = LabelDraft {
        color: "#000000".into(),
        ..draft("Clients")
    };
    let saved = store.save_label(Some(label), &recolored, NOW).unwrap();
    assert_eq!(saved.changed, Relabeled::default());
    assert!(queued(&store, account).is_empty());

    // Servers don't tell case.
    let saved = store
        .save_label(Some(label), &draft("CLIENTS"), NOW)
        .unwrap();
    assert_eq!(saved.changed, Relabeled::default());
    assert!(queued(&store, account).is_empty());

    let saved = store
        .save_label(Some(label), &draft("Customers"), NOW)
        .unwrap();
    assert_eq!(saved.changed.accounts, [account]);
    assert_eq!(on(&store, id), [label]);
    assert_eq!(
        queued(&store, account),
        [push(id, "CLIENTS", false), push(id, "Customers", true)]
    );
    assert!(queued(&store, imap).is_empty());

    // Back again before a push: the server ends up as it was.
    store
        .save_label(Some(label), &draft("Clients"), NOW)
        .unwrap();
    assert_eq!(
        queued(&store, account),
        [push(id, "Clients", true), push(id, "Customers", false)]
    );
}

#[test]
fn renaming_and_deleting_a_label_on_thousands_of_emails_is_quick() {
    let (mut store, account) = gmail();
    let ids: Vec<i64> = store
        .batch(|b| {
            (1..=5000)
                .map(|uid| {
                    let m = incoming(account, "INBOX", uid, &uid.to_string());
                    Ok(id_of(b.add_incoming(&m, false)?))
                })
                .collect()
        })
        .unwrap();
    let label = make(&mut store, "Clients");
    let started = std::time::Instant::now();
    store.set_label(&ids, label, true).unwrap();
    store
        .save_label(Some(label), &draft("Customers"), NOW)
        .unwrap();
    let changed = store.delete_label(label).unwrap();
    assert_eq!(changed.messages.len(), 5000);
    assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
    assert!(queued(&store, account).iter().all(|(_, _, adding)| !adding));
}

#[test]
fn labels_put_on_and_off_elsewhere_show_here() {
    let (mut store, account) = gmail();
    let id = add(&mut store, account, 1);
    assert!(
        !store
            .observe_labels(id, &server(&["Clients"]), false)
            .unwrap()
    );
    let clients = make(&mut store, "Clients");
    let admin = make(&mut store, "Admin");

    let there = server(&["\\Important", "CLIENTS", "Holiday", "To Respond"]);
    assert!(store.observe_labels(id, &there, false).unwrap());
    assert_eq!(on(&store, id), [clients]);
    // Nothing goes back, and the server's others aren't made labels here.
    assert!(queued(&store, account).is_empty());
    assert_eq!(store.labels().unwrap().len(), 2);
    assert_eq!(
        store.take_label_news(account).unwrap(),
        LabelNews {
            changed: 1,
            put_on: vec![id]
        }
    );
    assert_eq!(
        store.take_label_news(account).unwrap(),
        LabelNews::default()
    );

    // The same again writes nothing.
    let before = store.conn.total_changes();
    assert!(!store.observe_labels(id, &there, false).unwrap());
    store.take_label_news(account).unwrap();
    assert_eq!(store.conn.total_changes(), before);

    // Taken off elsewhere is taken off by the user.
    assert!(
        store
            .observe_labels(id, &server(&["Admin"]), false)
            .unwrap()
    );
    assert_eq!(on(&store, id), [admin]);
    assert!(!store.add_label_automatically(id, clients).unwrap());
    // Put on elsewhere is put on by the user.
    store
        .observe_labels(id, &server(&["Admin", "Clients"]), false)
        .unwrap();
    assert_eq!(on(&store, id), [clients, admin]);
}

#[test]
fn a_change_the_server_hasnt_heard_of_stands() {
    let (mut store, account) = gmail();
    let id = add(&mut store, account, 1);
    let clients = make(&mut store, "Clients");
    let admin = make(&mut store, "Admin");
    store.set_label(&[id], clients, true).unwrap();
    // The server knows nothing of Clients yet; Admin went on there.
    store
        .observe_labels(id, &server(&["Admin"]), false)
        .unwrap();
    assert_eq!(on(&store, id), [clients, admin]);
    pushed(&store, account);
    store.set_label(&[id], clients, false).unwrap();
    store
        .observe_labels(id, &server(&["Admin", "Clients"]), false)
        .unwrap();
    assert_eq!(on(&store, id), [admin]);
    pushed(&store, account);
    store
        .observe_labels(id, &server(&["Admin"]), false)
        .unwrap();
    assert_eq!(on(&store, id), [admin]);
}

#[test]
fn mail_comes_with_its_labels() {
    let (mut store, account) = gmail();
    let label = make(&mut store, "Clients");
    let mut m = incoming(account, "INBOX", 1, "1");
    m.labels = Some(server(&["Clients"]));
    let id = id_of(store.add_incoming(&m, false).unwrap());
    assert_eq!(on(&store, id), [label]);
    // A fetch that didn't ask says nothing.
    m.labels = None;
    store.add_incoming(&m, false).unwrap();
    assert_eq!(on(&store, id), [label]);
    m.labels = Some(Vec::new());
    store.add_incoming(&m, false).unwrap();
    assert!(on(&store, id).is_empty());
    // Only what went on or off since is news for rules.
    let news = store.take_label_news(account).unwrap();
    assert_eq!((news.changed, news.put_on), (1, vec![]));
    // By where it is on the server, too.
    store
        .batch(|b| b.observe_labels_at(account, "INBOX", 1, &server(&["Clients"]), false))
        .unwrap();
    assert_eq!(on(&store, id), [label]);
    assert!(
        !store
            .batch(|b| b.observe_labels_at(account, "INBOX", 9, &server(&["Clients"]), false))
            .unwrap()
    );
    assert_eq!(store.take_label_news(account).unwrap().put_on, [id]);
    // Nor is what mail had when the label was first read.
    store.observe_labels(id, &[], false).unwrap();
    store
        .observe_labels(id, &server(&["Clients"]), true)
        .unwrap();
    assert_eq!(
        store.take_label_news(account).unwrap(),
        LabelNews {
            changed: 1,
            put_on: vec![]
        }
    );
}

#[test]
fn a_gmail_labels_mailbox_is_told_from_a_folder() {
    let (mut store, gmail) = gmail();
    let imap = account(&store, AccountKind::Imap);
    let ids = list(
        &mut store,
        gmail,
        &["clients", "Trips", "[Gmail]/All Mail", "Work/Clients"],
    );
    list(&mut store, imap, &["Clients"]);
    assert!(store.label_folders().unwrap().is_empty());
    let label = make(&mut store, "Clients");
    // Another IMAP server's folder of the name is only a folder.
    assert_eq!(
        store.label_folders().unwrap(),
        HashMap::from([(ids[0], label)])
    );
    let id = add(&mut store, gmail, 1);
    let other = add(&mut store, imap, 1);
    assert!(store.is_label_mailbox(id, "clients").unwrap());
    assert!(!store.is_label_mailbox(id, "Trips").unwrap());
    assert!(!store.is_label_mailbox(other, "Clients").unwrap());
}

#[test]
fn a_label_doesnt_move_mail() {
    let (mut store, account) = gmail();
    let label = make(&mut store, "Clients");
    let folders = list(
        &mut store,
        account,
        &["Clients", "Trips", "[Gmail]/All Mail"],
    );
    let id = add(&mut store, account, 1);
    store.set_label(&[id], label, true).unwrap();
    // Its folder syncs, and has it.
    store
        .add_folder_message(folders[0], &incoming(account, "Clients", 7, "1"))
        .unwrap();
    let m = store.message(id).unwrap().unwrap();
    assert_eq!(m.state, MessageState::Inbox);
    assert!(store.pending(account, i64::MAX, 0).unwrap().is_empty());

    // Mail out of the inbox is archived with the label on, not filed.
    let mut archived = incoming(account, "Clients", 8, "2");
    archived.labels = Some(server(&["Clients"]));
    let id = id_of(store.add_folder_message(folders[0], &archived).unwrap());
    let m = store.message(id).unwrap().unwrap();
    assert_eq!((m.state, m.labels), (MessageState::Done, vec![label]));

    // Filed in another folder as well, that's where it is, whichever syncs.
    store
        .add_folder_message(folders[1], &incoming(account, "Trips", 3, "2"))
        .unwrap();
    assert_eq!(
        store.message(id).unwrap().unwrap().state,
        MessageState::Filed
    );
    let before = store.conn.total_changes();
    store.add_folder_message(folders[0], &archived).unwrap();
    store
        .add_folder_message(folders[1], &incoming(account, "Trips", 3, "2"))
        .unwrap();
    assert_eq!(store.conn.total_changes(), before);
    assert_eq!(
        store.message(id).unwrap().unwrap().state,
        MessageState::Filed
    );
}

#[test]
fn a_label_made_here_takes_in_the_gmail_label_of_its_name() {
    let (mut store, account) = gmail();
    let folder = list(&mut store, account, &["Clients"])[0];
    let filed = id_of(
        store
            .add_folder_message(folder, &incoming(account, "Clients", 7, "1"))
            .unwrap(),
    );
    assert_eq!(
        store.message(filed).unwrap().unwrap().state,
        MessageState::Filed
    );
    let saved = store.save_label(None, &draft("clients"), NOW).unwrap();
    assert_eq!(saved.changed.messages, [filed]);
    assert!(saved.changed.accounts.is_empty());
    let m = store.message(filed).unwrap().unwrap();
    assert_eq!(
        (m.state, m.labels),
        (MessageState::Done, vec![saved.label.id])
    );
    // Nothing to push: it's where it was.
    assert!(store.pending(account, i64::MAX, 0).unwrap().is_empty());
    assert!(queued(&store, account).is_empty());
}

#[test]
fn mail_that_left_a_labels_mailbox_had_it_taken_off() {
    let (mut store, account) = gmail();
    let label = make(&mut store, "Clients");
    let folder = list(&mut store, account, &["Clients"])[0];
    let mut ids = Vec::new();
    for uid in 1..=3 {
        let mut m = incoming(account, "Clients", uid, &uid.to_string());
        m.labels = Some(server(&["Clients"]));
        ids.push(id_of(store.add_folder_message(folder, &m).unwrap()));
    }
    store.take_label_news(account).unwrap();
    // The second's label was taken off and put back on here since.
    store.set_label(&ids[1..2], label, false).unwrap();
    store.set_label(&ids[1..2], label, true).unwrap();
    // The third is in Trash, which no label's mailbox lists.
    store
        .conn
        .execute(
            "UPDATE messages SET remote_place = 'trash' WHERE id = ?1",
            [ids[2]],
        )
        .unwrap();
    assert_eq!(store.left_label_mailbox(folder, &ids).unwrap(), 1);
    assert!(on(&store, ids[0]).is_empty());
    assert_eq!(on(&store, ids[1]), [label]);
    assert_eq!(on(&store, ids[2]), [label]);
    assert_eq!(store.take_label_news(account).unwrap().changed, 1);
    // It's not at that UID any more.
    assert_eq!(store.pending_for(ids[0]).unwrap().unwrap().mailbox, None);
}

const MINUTE: i64 = 60_000;

/// A label AI puts on, made at `at`.
fn ai_label(store: &mut Store, name: &str, at: i64) -> i64 {
    let ai = LabelDraft {
        description: format!("Mail about {name}"),
        ai: true,
        ..draft(name)
    };
    store.save_label(None, &ai, at).unwrap().label.id
}

/// Gmail with nothing in it, added long ago.
fn gmail_from_before() -> (Store, i64) {
    let (store, account) = gmail();
    store
        .conn
        .execute("UPDATE rule_accounts SET since = 0", [])
        .unwrap();
    (store, account)
}

fn add_dated(store: &mut Store, account: i64, uid: u32, date: i64) -> i64 {
    let m = Incoming {
        date,
        ..incoming(account, "INBOX", uid, &uid.to_string())
    };
    id_of(store.add_incoming(&m, false).unwrap())
}

/// The mail to ask AI about, and for which of the two.
fn asked_about(store: &Store, settings: &AutomationSettings, now: i64) -> Vec<(i64, bool, bool)> {
    let found = store.automation_candidates(settings, now, 10).unwrap();
    found
        .into_iter()
        .map(|c| (c.id, c.automation, c.labels))
        .collect()
}

/// Asks about email `id` as the worker does, with an answer that names `fits`.
fn answered(store: &mut Store, id: i64, fits: &[i64], now: i64) -> bool {
    let asked = store.labels_to_ask(&[id]).unwrap();
    store.record_labels(id, &asked, fits, now).unwrap()
}

#[test]
fn ai_is_asked_once_about_mail_that_came_after_a_label_was_turned_on() {
    let (mut store, account) = gmail_from_before();
    let off = AutomationSettings::default();
    let old = add_dated(&mut store, account, 1, NOW - 60 * MINUTE);
    assert!(!store.has_ai_labels().unwrap());
    let po = ai_label(&mut store, "PO", NOW);
    assert!(store.has_ai_labels().unwrap());
    assert!(asked_about(&store, &off, NOW).is_empty());
    let new = add_dated(&mut store, account, 2, NOW + MINUTE);
    assert_eq!(asked_about(&store, &off, NOW), [(new, false, true)]);
    assert!(answered(&mut store, new, &[po], NOW));
    assert_eq!(on(&store, new), [po]);
    assert_eq!(queued(&store, account), [push(new, "PO", true)]);
    assert!(asked_about(&store, &off, NOW).is_empty());
    // The same answer again changes nothing.
    assert!(!answered(&mut store, new, &[po], NOW));

    // Another label has none of the mail from before it asked about again,
    // nor takes any of it.
    let family = ai_label(&mut store, "Family", NOW + 60 * MINUTE);
    assert!(asked_about(&store, &off, NOW).is_empty());
    let newer = add_dated(&mut store, account, 3, NOW + 61 * MINUTE);
    assert_eq!(asked_about(&store, &off, NOW), [(newer, false, true)]);
    assert!(!answered(&mut store, newer, &[], NOW));
    assert!(asked_about(&store, &off, NOW).is_empty());
    let names = |ids: &[i64]| -> Vec<i64> {
        let labels = store.labels_to_ask(ids).unwrap();
        labels.into_iter().map(|l| l.id).collect()
    };
    assert!(names(&[old]).is_empty());
    assert_eq!(names(&[new]), [po]);
    assert_eq!(names(&[newer, new]), [po, family]);
}

#[test]
fn mail_waiting_when_a_label_is_turned_on_isnt_for_that_one() {
    let (mut store, account) = gmail_from_before();
    let po = ai_label(&mut store, "PO", NOW);
    let waiting = add_dated(&mut store, account, 1, NOW + MINUTE);
    let family = ai_label(&mut store, "Family", NOW + 60 * MINUTE);
    let newer = add_dated(&mut store, account, 2, NOW + 61 * MINUTE);
    // Both go out together; each gets only what it came late enough for.
    let asked = store.labels_to_ask(&[waiting, newer]).unwrap();
    for id in [waiting, newer] {
        store.record_labels(id, &asked, &[po, family], NOW).unwrap();
    }
    assert_eq!(on(&store, waiting), [po]);
    assert_eq!(on(&store, newer), [po, family]);
}

#[test]
fn mail_dated_just_before_a_label_was_turned_on_counts_if_it_came_in_after() {
    let (mut store, account) = gmail_from_before();
    let off = AutomationSettings::default();
    add_dated(&mut store, account, 1, NOW - MINUTE);
    let po = ai_label(&mut store, "PO", NOW);
    let late = add_dated(&mut store, account, 2, NOW - MINUTE);
    add_dated(&mut store, account, 3, NOW - 60 * MINUTE);
    assert_eq!(asked_about(&store, &off, NOW), [(late, false, true)]);
    // Turned off and on again, it starts anew.
    let label = store.labels().unwrap().remove(0).draft;
    let turned = |ai| LabelDraft {
        ai,
        ..label.clone()
    };
    store.save_label(Some(po), &turned(false), NOW).unwrap();
    assert!(!store.has_ai_labels().unwrap());
    assert!(asked_about(&store, &off, NOW).is_empty());
    store.save_label(Some(po), &turned(true), NOW).unwrap();
    assert!(asked_about(&store, &off, NOW).is_empty());
}

#[test]
fn an_account_added_later_has_none_of_its_mail_asked_about() {
    let (mut store, account) = gmail_from_before();
    ai_label(&mut store, "PO", NOW);
    store
        .conn
        .execute("UPDATE rule_accounts SET since = ?1", [NOW + 60 * MINUTE])
        .unwrap();
    add_dated(&mut store, account, 1, NOW + MINUTE);
    let new = add_dated(&mut store, account, 2, NOW + 61 * MINUTE);
    let off = AutomationSettings::default();
    assert_eq!(asked_about(&store, &off, NOW), [(new, false, true)]);
}

#[test]
fn auto_labels_and_the_users_labels_are_asked_for_together_or_apart() {
    let (mut store, account) = gmail_from_before();
    let off = AutomationSettings::default();
    let auto = AutomationSettings {
        label_accounts: [(account, NOW)].into(),
        ..Default::default()
    };
    let before = add_dated(&mut store, account, 1, NOW - 60 * MINUTE);
    ai_label(&mut store, "PO", NOW);
    let new = add_dated(&mut store, account, 2, NOW + MINUTE);
    assert_eq!(
        asked_about(&store, &auto, NOW),
        [(new, true, true), (before, true, false)]
    );
    // Asked for the user's labels alone, it says nothing of an Auto-Label:
    // turned on later, that's asked for by itself.
    answered(&mut store, new, &[], NOW);
    assert_eq!(store.verdict(new).unwrap(), None);
    assert!(asked_about(&store, &off, NOW).is_empty());
    assert_eq!(
        asked_about(&store, &auto, NOW),
        [(new, true, false), (before, true, false)]
    );
    // And the other way around.
    let newer = add_dated(&mut store, account, 3, NOW + 2 * MINUTE);
    store
        .user_replied(newer, &auto, true, NOW + 3 * MINUTE)
        .unwrap();
    assert!(asked_about(&store, &auto, NOW).contains(&(newer, false, true)));
}

#[test]
fn asking_that_fails_is_tried_again_a_few_times_and_kept_over_a_restart() {
    let dir = std::env::temp_dir().join(format!("spark-store-asked-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("asked.sqlite");
    let _ = std::fs::remove_file(&path);
    let off = AutomationSettings::default();
    let mut store = Store::open(&path).unwrap();
    let account = account(&store, AccountKind::Imap);
    store
        .conn
        .execute("UPDATE rule_accounts SET since = 0", [])
        .unwrap();
    let po = ai_label(&mut store, "PO", NOW);
    let a = add_dated(&mut store, account, 1, NOW + MINUTE);
    let b = add_dated(&mut store, account, 2, NOW + 2 * MINUTE);
    assert!(answered(&mut store, a, &[po], NOW));
    store.record_labels_failed(b, NOW).unwrap();
    // One that was answered isn't undone by a failure told late.
    store.record_labels_failed(a, NOW).unwrap();
    drop(store);

    let mut store = Store::open(&path).unwrap();
    assert!(asked_about(&store, &off, NOW).is_empty());
    let later = NOW + 6 * MINUTE;
    assert_eq!(asked_about(&store, &off, later), [(b, false, true)]);
    store.record_labels_failed(b, later).unwrap();
    assert!(asked_about(&store, &off, later + 6 * MINUTE).is_empty());
    store.record_labels_failed(b, later + 11 * MINUTE).unwrap();
    // Given up on.
    assert!(asked_about(&store, &off, later + 10_000 * MINUTE).is_empty());
    assert!(!answered(&mut store, b, &[po], later));
    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_answer_about_a_label_that_changed_meanwhile_isnt_used() {
    let (mut store, account) = gmail_from_before();
    let off = AutomationSettings::default();
    let gone = ai_label(&mut store, "Gone", NOW);
    let stopped = ai_label(&mut store, "Stopped", NOW);
    let kept = ai_label(&mut store, "Kept", NOW);
    let id = add_dated(&mut store, account, 1, NOW + MINUTE);
    let asked = store.labels_to_ask(&[id]).unwrap();
    assert_eq!(asked.len(), 3);
    let all = [gone, stopped, kept];
    store.delete_label(gone).unwrap();
    let as_is = |store: &Store, id: i64| {
        let labels = store.labels().unwrap();
        labels.into_iter().find(|l| l.id == id).unwrap().draft
    };
    let mut change = as_is(&store, stopped);
    change.ai = false;
    store.save_label(Some(stopped), &change, NOW).unwrap();
    // Said to be for something else: asked about again, as it is now.
    let mut change = as_is(&store, kept);
    change.name = "Renamed".into();
    store.save_label(Some(kept), &change, NOW).unwrap();
    assert!(!store.record_labels(id, &asked, &all, NOW).unwrap());
    assert!(on(&store, id).is_empty());
    assert_eq!(asked_about(&store, &off, NOW), [(id, false, true)]);
    let asked = store.labels_to_ask(&[id]).unwrap();
    assert_eq!(asked.len(), 1);
    // A label it wasn't asked about can't go on, whatever the answer.
    assert!(store.record_labels(id, &asked, &all, NOW).unwrap());
    assert_eq!(on(&store, id), [kept]);
    assert!(asked_about(&store, &off, NOW).is_empty());
}

#[test]
fn ai_leaves_mail_out_of_the_inbox_and_labels_taken_off_alone() {
    let (mut store, account) = gmail_from_before();
    let off = AutomationSettings::default();
    let po = ai_label(&mut store, "PO", NOW);
    let mail: Vec<i64> = (1..=3)
        .map(|n| add_dated(&mut store, account, n, NOW + i64::from(n) * MINUTE))
        .collect();
    let asked = store.labels_to_ask(&mail).unwrap();
    // Moved by a rule, or the user, while AI was asked.
    store
        .conn
        .execute(
            "UPDATE messages SET state = 'done' WHERE id = ?1",
            [mail[0]],
        )
        .unwrap();
    store.set_label(&[mail[1]], po, true).unwrap();
    store.set_label(&[mail[1]], po, false).unwrap();
    store
        .conn
        .execute("DELETE FROM messages WHERE id = ?1", [mail[2]])
        .unwrap();
    for &id in &mail {
        assert!(!store.record_labels(id, &asked, &[po], NOW).unwrap());
    }
    assert!(on(&store, mail[0]).is_empty() && on(&store, mail[1]).is_empty());
    assert!(asked_about(&store, &off, NOW).is_empty());
}

#[test]
fn mail_held_in_the_gatekeeper_is_asked_about_once_its_sender_is_accepted() {
    let (mut store, account) = gmail_from_before();
    let auto = AutomationSettings {
        label_accounts: [(account, NOW)].into(),
        ..Default::default()
    };
    let po = ai_label(&mut store, "PO", NOW);
    let id = add_dated(&mut store, account, 1, NOW + MINUTE);
    let asked = store.labels_to_ask(&[id]).unwrap();
    let held = |store: &Store, held: bool| {
        store
            .conn
            .execute("UPDATE messages SET screening = ?1", [held])
            .unwrap();
    };
    held(&store, true);
    // Auto-Labels looks at it all the same, as it does without labels.
    assert_eq!(asked_about(&store, &auto, NOW), [(id, true, false)]);
    assert!(!store.record_labels(id, &asked, &[po], NOW).unwrap());
    assert!(on(&store, id).is_empty());
    held(&store, false);
    assert_eq!(asked_about(&store, &auto, NOW), [(id, true, true)]);
}

#[test]
fn mail_to_ask_about_is_found_without_reading_the_rest() {
    let (mut store, _) = gmail_from_before();
    ai_label(&mut store, "PO", NOW);
    let plan: Vec<String> = store
        .conn
        .prepare(&format!("EXPLAIN QUERY PLAN {}", to_ask_sql()))
        .unwrap()
        .query_map([NOW, NOW, 8], |r| r.get(3))
        .unwrap()
        .collect::<Result<_>>()
        .unwrap();
    let messages = plan.iter().find(|p| p.contains(" m ")).unwrap();
    assert!(messages.contains("messages_to_sort (date>?)"), "{plan:?}");
    let checked = plan.iter().find(|p| p.contains(" c ")).unwrap();
    assert!(checked.contains("PRIMARY KEY"), "{plan:?}");
}
