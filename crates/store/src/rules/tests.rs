use super::*;
use crate::{
    AccountKind, Added, AutomationSettings, Body, Category, Change, Decision, Folder, FolderRole,
    Incoming, NewAccount, RemoteFolder, Screen, Verdict,
};

/// After any time the tests run at: mail of accounts added now is newer.
const NOW: i64 = 1_900_000_000_000;
const MINUTE: i64 = 60_000;
const DAY: i64 = 86_400_000;

fn account(store: &Store, kind: AccountKind, email: &str) -> i64 {
    store
        .add_account(&NewAccount {
            kind,
            email,
            name: "Me",
            label: "Work",
            config: "{}",
        })
        .unwrap()
        .id
}

fn remote_folder(name: &str, role: Option<FolderRole>) -> RemoteFolder {
    RemoteFolder {
        remote_id: name.into(),
        parent: None,
        name: name.into(),
        role,
        selectable: true,
    }
}

/// An account with folders of each kind.
fn store() -> (Store, i64) {
    let mut store = Store::open_in_memory().unwrap();
    let account = account(&store, AccountKind::Gmail, "me@example.com");
    store
        .replace_folders(
            account,
            &[
                remote_folder("Archive", Some(FolderRole::Archive)),
                remote_folder("PO Reports", None),
                remote_folder("Bills", None),
                RemoteFolder {
                    selectable: false,
                    ..remote_folder("Parent", None)
                },
            ],
        )
        .unwrap();
    (store, account)
}

fn folder(store: &Store, name: &str) -> Folder {
    let mut folders = store.folders().unwrap();
    folders.retain(|f| f.name == name);
    folders.pop().unwrap()
}

fn label(store: &Store, name: &str) -> i64 {
    store
        .conn
        .execute(
            "INSERT INTO labels (name, color, created_at) VALUES (?1, '#112233', 0)",
            [name],
        )
        .unwrap();
    store.conn.last_insert_rowid()
}

fn mail(account_id: i64, uid: u32, from: &str, date: i64) -> Incoming {
    Incoming {
        account_id,
        mailbox: Some("INBOX".into()),
        uid: Some(uid),
        message_id: Some(format!("{uid}@example.net")),
        from_name: "Ana Ruiz".into(),
        from_address: from.into(),
        subject: format!("Message {uid}"),
        date,
        unread: true,
        category: Category::People,
        ..Default::default()
    }
}

fn add(store: &mut Store, m: &Incoming) -> i64 {
    match store.add_incoming(m, false).unwrap() {
        Added::New(id) => id,
        other => panic!("expected a new message, got {other:?}"),
    }
}

fn when(field: RuleField, op: RuleOp, values: &[&str]) -> RuleCondition {
    RuleCondition {
        field,
        op,
        values: values.iter().map(|v| v.to_string()).collect(),
    }
}

fn from(value: &str) -> RuleCondition {
    when(RuleField::From, RuleOp::Contains, &[value])
}

fn draft(name: &str, conditions: Vec<RuleCondition>, actions: Vec<RuleAction>) -> RuleDraft {
    RuleDraft {
        name: name.into(),
        enabled: true,
        accounts: Vec::new(),
        matching: RuleMatch::All,
        conditions,
        actions,
        stop: false,
        notify: false,
    }
}

fn save(store: &mut Store, draft: &RuleDraft) -> Rule {
    store.save_rule(None, draft, NOW).unwrap()
}

fn run(store: &mut Store, ids: &[i64]) -> Sorted {
    store.run_rules(ids, NOW, false).unwrap()
}

fn did(store: &Store) -> Vec<(String, Vec<String>)> {
    let mut runs = store.rule_runs(None, 100).unwrap();
    runs.reverse();
    runs.into_iter().map(|r| (r.rule_name, r.did)).collect()
}

fn email_of(from_name: &str, from: &str, to: &[&str], subject: &str, text: &str) -> Email {
    Email {
        from: Person::new(from_name, from),
        to: to.iter().map(|p| Person::parse(p)).collect(),
        subject: folded(subject),
        text: Text::Whole(folded(text)),
        files: Vec::new(),
        category: "people",
        labels: HashSet::new(),
        taken_off: HashSet::new(),
    }
}

#[test]
fn conditions_compare_people_and_text_the_way_users_mean() {
    use RuleField::*;
    use RuleOp::*;
    let mut email = email_of(
        "Zoë Ünal",
        "Zoe@Vendor.example",
        &["\"Ruiz, Ana\" <ana@example.com>", "team@example.com"],
        "Your PURCHASE\r\n  order",
        "Total:\n  42 €",
    );
    email.files = vec!["po-17.pdf".into()];
    email.labels = ["auto:toRespond".into(), "label:12".into()].into();
    let test = |field, op, values: &[&str]| holds(&when(field, op, values), &email).unwrap();

    // Contains works on "Name <address>".
    assert!(test(From, Contains, &["@vendor.example"]));
    assert!(test(From, Contains, &[" ZOË "]));
    assert!(test(From, Contains, &["nobody", "ünal"]));
    // Is: the whole address or the whole name.
    assert!(test(From, Is, &["zoe@vendor.EXAMPLE"]));
    assert!(test(From, Is, &["ZOË ÜNAL"]));
    assert!(!test(From, Is, &["zoë"]) && !test(From, Is, &["vendor.example"]));
    // None of the values, for the negative ones.
    assert!(!test(From, NotContains, &["nobody", "ünal"]));
    assert!(test(From, IsNot, &["zoë", "ana"]));

    // Any recipient, and none for the negative ones.
    assert!(test(To, Is, &["Ruiz, Ana"]) && test(To, Is, &["TEAM@example.com"]));
    assert!(test(To, Contains, &["@example.com"]));
    assert!(!test(To, IsNot, &["team@example.com"]));
    assert!(test(To, NotContains, &["@other.example"]));

    // Line breaks and extra spaces don't count.
    assert!(test(Subject, Contains, &["purchase  order"]));
    assert!(test(Subject, Is, &["your purchase order"]));
    assert!(!test(Subject, Is, &["purchase order"]));
    assert!(test(Body, Contains, &["total: 42"]));

    assert!(test(Attachment, Is, &[]) && !test(Attachment, IsNot, &[]));
    assert!(test(FileName, Contains, &[".PDF"]) && !test(FileName, Is, &["po-17"]));
    assert!(test(Category, Is, &["newsletters", "people"]));
    assert!(test(Label, Is, &["auto:toRespond"]) && test(Label, Is, &["label:12"]));
    assert!(test(Label, IsNot, &["label:1"]) && !test(Label, Is, &["auto:torespond"]));
    // A blank value would be in everything.
    assert!(!test(Subject, Contains, &["  "]));
}

#[test]
fn text_that_isnt_downloaded_leaves_only_what_hinges_on_it_open() {
    let mut email = email_of("Ana", "ana@x.com", &[], "Invoice", "");
    email.text = Text::Start("dear customer".into());
    let body = |op, v| when(RuleField::Body, op, &[v]);
    let is = |matching, conditions| {
        let rule = RuleDraft {
            matching,
            ..draft("r", conditions, vec![])
        };
        matches(&rule, &email)
    };
    use RuleMatch::{All, Any};
    use RuleOp::{Contains, Is, NotContains};
    assert_eq!(is(All, vec![from("ana"), body(Contains, "total")]), None);
    assert_eq!(
        is(All, vec![from("bob"), body(Contains, "total")]),
        Some(false)
    );
    assert_eq!(
        is(Any, vec![body(Contains, "total"), from("ana")]),
        Some(true)
    );
    assert_eq!(is(Any, vec![body(Contains, "total"), from("bob")]), None);
    // Its start has it, so the whole does; but the whole isn't its start.
    assert_eq!(is(All, vec![body(Contains, "customer")]), Some(true));
    assert_eq!(is(All, vec![body(NotContains, "customer")]), Some(false));
    assert_eq!(is(All, vec![body(Is, "dear customer")]), None);
    // Without conditions, nothing rather than everything.
    assert_eq!(is(All, vec![]), Some(false));
    assert_eq!(is(Any, vec![]), Some(false));
}

#[test]
fn every_matching_rule_runs_in_order_and_the_first_move_wins() {
    let (mut store, account) = store();
    let reports = folder(&store, "PO Reports").id;
    let bills = folder(&store, "Bills").id;
    save(
        &mut store,
        &draft("Bills", vec![from("@bill.example")], vec![RuleAction::Pin]),
    );
    let first = save(
        &mut store,
        &draft(
            "Reports",
            vec![from("@vendor.example")],
            vec![RuleAction::Move { folder: reports }, RuleAction::Priority],
        ),
    );
    let second = save(
        &mut store,
        &draft(
            "Done",
            vec![when(RuleField::Subject, RuleOp::Contains, &["message"])],
            vec![
                RuleAction::Done,
                RuleAction::Move { folder: bills },
                RuleAction::Read,
                RuleAction::Mute,
            ],
        ),
    );
    let id = add(&mut store, &mail(account, 1, "po@vendor.example", NOW));
    assert_eq!(store.rule_candidates().unwrap(), [id]);
    let sorted = run(&mut store, &[id]);
    assert_eq!(sorted.changed, [id]);
    assert_eq!(sorted.accounts, [account].into());
    assert_eq!(sorted.runs.len(), 2);

    let m = store.message(id).unwrap().unwrap();
    assert_eq!((m.state, m.folder), (MessageState::Filed, Some(reports)));
    assert!(m.priority && !m.unread && m.muted && !m.pinned);
    assert_eq!(
        did(&store),
        [
            (
                "Reports".to_owned(),
                vec![
                    "Moved to PO Reports".to_owned(),
                    "Marked as Priority".into()
                ]
            ),
            (
                "Done".to_owned(),
                vec!["Marked as read".to_owned(), "Muted".into()]
            ),
        ]
    );
    // It goes to the server as the user's own changes do.
    let pending = store.pending(account, NOW, 0).unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].folder, Some((reports, "PO Reports".into())));
    assert!(!pending[0].unread);

    // Once each.
    assert_eq!(store.rule_candidates().unwrap(), [0i64; 0]);
    assert_eq!(run(&mut store, &[id]), Sorted::default());

    // The other way round, Done wins, for mail that comes after.
    store.reorder_rules(&[second.id, first.id]).unwrap();
    let names: Vec<String> = store
        .rules()
        .unwrap()
        .into_iter()
        .map(|r| r.draft.name)
        .collect();
    assert_eq!(names, ["Done", "Reports", "Bills"]);
    let id = add(&mut store, &mail(account, 2, "po@vendor.example", NOW + 1));
    run(&mut store, &[id]);
    let m = store.message(id).unwrap().unwrap();
    assert_eq!(m.state, MessageState::Done);
    assert!(m.priority);
}

#[test]
fn what_an_email_already_is_isnt_logged_as_changed() {
    let (mut store, account) = store();
    save(
        &mut store,
        &draft(
            "Pin",
            vec![from("ana")],
            vec![RuleAction::Pin, RuleAction::Read],
        ),
    );
    let mut seen = mail(account, 1, "a@x.com", NOW);
    seen.flagged = true;
    seen.unread = false;
    let id = add(&mut store, &seen);
    assert_eq!(run(&mut store, &[id]), Sorted::default());
    assert!(store.rule_runs(None, 10).unwrap().is_empty());
    // Run on all the same.
    assert!(store.rule_candidates().unwrap().is_empty());
}

#[test]
fn a_rule_that_stops_keeps_those_below_from_running_even_later() {
    let (mut store, account) = store();
    let to_respond = when(RuleField::Label, RuleOp::Is, &["auto:toRespond"]);
    save(
        &mut store,
        &draft("Above", vec![to_respond.clone()], vec![RuleAction::Pin]),
    );
    save(
        &mut store,
        &RuleDraft {
            stop: true,
            ..draft("Stop", vec![from("ana")], vec![RuleAction::Priority])
        },
    );
    save(
        &mut store,
        &draft("Below", vec![from("ana")], vec![RuleAction::Mute]),
    );
    save(
        &mut store,
        &draft("Below, labeled", vec![to_respond], vec![RuleAction::Done]),
    );
    let id = add(&mut store, &mail(account, 1, "a@x.com", NOW));
    run(&mut store, &[id]);
    store
        .set_auto_label(id, Some(AutoLabel::ToRespond), false)
        .unwrap();
    run(&mut store, &[id]);
    let names: Vec<String> = did(&store).into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["Stop", "Above"]);
    let m = store.message(id).unwrap().unwrap();
    assert_eq!(m.state, MessageState::Inbox);
    assert!(m.pinned && !m.muted);
}

#[test]
fn rules_that_ask_for_a_label_run_when_it_goes_on() {
    let (mut store, account) = store();
    let reports = folder(&store, "PO Reports").id;
    let to_respond = when(RuleField::Label, RuleOp::Is, &["auto:toRespond"]);
    save(
        &mut store,
        &draft("Plain", vec![from("ana")], vec![RuleAction::Pin]),
    );
    let labeled = save(
        &mut store,
        &RuleDraft {
            notify: true,
            ..draft(
                "Labeled",
                vec![to_respond],
                vec![RuleAction::Move { folder: reports }],
            )
        },
    );
    let id = add(&mut store, &mail(account, 1, "a@x.com", NOW));
    // Before the rules ran on it at all, a label going on runs them all.
    let first = run(&mut store, &[id]);
    assert_eq!((first.runs.len(), first.notify.len()), (1, 0));

    // The user unpinned it: only the rule that waited runs.
    store
        .update(
            id,
            &Patch {
                pinned: Some(false),
                ..Default::default()
            },
            NOW,
        )
        .unwrap();
    store
        .set_auto_label(id, Some(AutoLabel::ToRespond), false)
        .unwrap();
    let sorted = run(&mut store, &[id]);
    assert_eq!((sorted.changed, sorted.notify), (vec![id], vec![id]));
    let m = store.message(id).unwrap().unwrap();
    assert_eq!(m.folder, Some(reports));
    assert!(!m.pinned);
    // And not again for the next label, even once the user moved it back.
    let back = Patch {
        state: Some(MessageState::Inbox),
        ..Default::default()
    };
    store.update(id, &back, NOW).unwrap();
    assert_eq!(run(&mut store, &[id]), Sorted::default());
    assert_eq!(
        store.rule_runs(Some(labeled.id), 10).unwrap()[0].did,
        ["Moved to PO Reports"]
    );
}

#[test]
fn a_label_that_comes_late_doesnt_move_mail_a_rule_or_the_user_moved() {
    let (mut store, account) = store();
    let reports = folder(&store, "PO Reports").id;
    let po = label(&store, "PO");
    save(
        &mut store,
        &draft(
            "Reports",
            vec![from("@vendor.example")],
            vec![RuleAction::Move { folder: reports }],
        ),
    );
    save(
        &mut store,
        &draft(
            "Labeled",
            vec![when(
                RuleField::Label,
                RuleOp::Is,
                &[&format!("label:{po}")],
            )],
            vec![RuleAction::Done, RuleAction::Priority],
        ),
    );
    let ruled = add(&mut store, &mail(account, 1, "po@vendor.example", NOW));
    let dealt_with = add(&mut store, &mail(account, 2, "a@x.com", NOW));
    run(&mut store, &[ruled, dealt_with]);
    let done = Patch {
        state: Some(MessageState::Deleted),
        ..Default::default()
    };
    store.update(dealt_with, &done, NOW).unwrap();
    for id in [ruled, dealt_with] {
        assert!(labels::add_automatically(&store.conn, id, po).unwrap());
    }
    run(&mut store, &[ruled, dealt_with]);
    // Where the first rule put it, with what else the second does.
    let m = store.message(ruled).unwrap().unwrap();
    assert_eq!((m.folder, m.priority), (Some(reports), true));
    // The user threw this one away: it's left alone.
    let m = store.message(dealt_with).unwrap().unwrap();
    assert_eq!((m.state, m.priority), (MessageState::Deleted, false));
}

#[test]
fn a_label_a_rule_puts_on_counts_for_those_below_and_goes_to_the_server() {
    let (mut store, account) = store();
    let imap = self::account(&store, AccountKind::Imap, "me@imap.example");
    let po = label(&store, "PO");
    let has_po = when(RuleField::Label, RuleOp::Is, &[&format!("label:{po}")]);
    save(
        &mut store,
        &draft("Too early", vec![has_po.clone()], vec![RuleAction::Pin]),
    );
    save(
        &mut store,
        &draft(
            "Label",
            vec![from("@vendor.example")],
            vec![RuleAction::Label { label: po }],
        ),
    );
    save(
        &mut store,
        &draft("Labeled", vec![has_po], vec![RuleAction::Priority]),
    );
    let id = add(&mut store, &mail(account, 1, "po@vendor.example", NOW));
    let elsewhere = add(&mut store, &mail(imap, 1, "po@vendor.example", NOW));
    run(&mut store, &[id, elsewhere]);
    let m = store.message(id).unwrap().unwrap();
    assert_eq!((m.labels, m.priority, m.pinned), (vec![po], true, false));
    assert_eq!(did(&store)[0].1, ["Labeled PO"]);
    let pushes = store.label_pushes(account).unwrap();
    assert_eq!(pushes.len(), 1);
    assert!(pushes[0].name == "PO" && pushes[0].adding);
    // An IMAP server keeps none.
    assert_eq!(store.message(elsewhere).unwrap().unwrap().labels, [po]);
    assert!(store.label_pushes(imap).unwrap().is_empty());

    // One the user took off isn't put back, nor does it count as on.
    let other = add(&mut store, &mail(account, 2, "po@vendor.example", NOW));
    store
        .conn
        .execute(
            "INSERT INTO message_labels (message_id, label_id, taken_off) VALUES (?1, ?2, 1)",
            [other, po],
        )
        .unwrap();
    run(&mut store, &[other]);
    let m = store.message(other).unwrap().unwrap();
    assert!(m.labels.is_empty() && !m.priority);
}

#[test]
fn a_rule_sorts_only_mail_that_comes_in_once_its_made() {
    let (mut store, account) = store();
    let here = add(&mut store, &mail(account, 1, "a@x.com", NOW - MINUTE));
    let rule = save(
        &mut store,
        &draft("Pin", vec![from("ana")], vec![RuleAction::Pin]),
    );
    // Dated a little before the rule by a server whose clock is behind.
    let skewed = add(&mut store, &mail(account, 2, "a@x.com", NOW - MINUTE));
    let old = add(&mut store, &mail(account, 3, "a@x.com", NOW - DAY));
    run(&mut store, &[here, skewed, old]);
    let pinned = |store: &Store, id| store.message(id).unwrap().unwrap().pinned;
    assert!(!pinned(&store, here) && pinned(&store, skewed) && !pinned(&store, old));

    // Turned off, then on: what came between isn't sorted.
    store.set_rule_enabled(rule.id, false, NOW).unwrap();
    assert!(store.rule_candidates().unwrap().is_empty());
    let between = add(&mut store, &mail(account, 4, "a@x.com", NOW + DAY));
    assert_eq!(run(&mut store, &[between]), Sorted::default());
    store
        .set_rule_enabled(rule.id, true, NOW + DAY + MINUTE)
        .unwrap();
    let after = add(&mut store, &mail(account, 5, "a@x.com", NOW + 2 * DAY));
    let candidates = store.rule_candidates().unwrap();
    run(&mut store, &candidates);
    assert!(!pinned(&store, between) && pinned(&store, after));

    // A new name changes nothing; what it does, from then on.
    let since = |store: &Store| load(&store.conn, false).unwrap()[0].since;
    let mut changed = rule.draft.clone();
    changed.name = "Pin Ana".into();
    let was = since(&store);
    store
        .save_rule(Some(rule.id), &changed, NOW + 3 * DAY)
        .unwrap();
    assert_eq!(since(&store), was);
    changed.actions.push(RuleAction::Read);
    store
        .save_rule(Some(rule.id), &changed, NOW + 3 * DAY)
        .unwrap();
    assert_eq!(since(&store), NOW + 3 * DAY);
}

#[test]
fn an_account_added_later_keeps_the_mail_it_comes_with() {
    let (mut store, _) = store();
    // Made long ago, for every account.
    let rule = draft("Pin", vec![from("ana")], vec![RuleAction::Pin]);
    store.save_rule(None, &rule, 1_000).unwrap();
    let new = account(&store, AccountKind::Gmail, "new@example.org");
    let its_own = add(&mut store, &mail(new, 1, "a@x.com", 1_000 * DAY));
    let arrived = add(&mut store, &mail(new, 2, "a@x.com", NOW));
    let candidates = store.rule_candidates().unwrap();
    run(&mut store, &candidates);
    assert!(!store.message(its_own).unwrap().unwrap().pinned);
    assert!(store.message(arrived).unwrap().unwrap().pinned);
}

#[test]
fn the_gatekeeper_goes_first() {
    let (mut store, account) = store();
    save(
        &mut store,
        &draft(
            "Pin",
            vec![when(RuleField::Subject, RuleOp::Contains, &["message"])],
            vec![RuleAction::Pin],
        ),
    );
    let mut arrive = |uid, from: &str| match store
        .add_incoming(&mail(account, uid, from, NOW), true)
        .unwrap()
    {
        Added::New(id) => id,
        other => panic!("{other:?}"),
    };
    let waiting = arrive(1, "new@stranger.example");
    let own = arrive(2, "Me@Example.com");
    assert!(store.rule_candidates().unwrap().is_empty());
    assert_eq!(run(&mut store, &[waiting, own]), Sorted::default());

    let accept = Change {
        screen: Screen::Sender("new@stranger.example".into()),
        decision: Some(Decision::Accepted),
    };
    store.decide(&[accept], NOW).unwrap();
    assert_eq!(store.rule_candidates().unwrap(), [waiting]);
    assert_eq!(run(&mut store, &[waiting]).changed, [waiting]);
}

#[test]
fn mail_waits_for_its_text_only_if_a_rule_needs_it() {
    let (mut store, account) = store();
    let total = when(RuleField::Body, RuleOp::Contains, &["total due"]);
    save(
        &mut store,
        &draft(
            "Totals",
            vec![from("@vendor.example"), total],
            vec![RuleAction::Pin],
        ),
    );
    save(
        &mut store,
        &draft("Ana", vec![from("ana")], vec![RuleAction::Priority]),
    );
    let bodyless = |uid, from: &str| Incoming {
        text: "Dear customer".into(),
        body: Body::Missing,
        ..mail(account, uid, from, NOW)
    };
    let needed = add(&mut store, &bodyless(1, "po@vendor.example"));
    let not_needed = add(&mut store, &bodyless(2, "a@x.com"));
    let given_up = add(&mut store, &bodyless(3, "b@vendor.example"));
    let sorted = run(&mut store, &[needed, not_needed, given_up]);
    assert_eq!(sorted.needs_body, [needed, given_up]);
    // Nothing is done to it by halves.
    assert_eq!(sorted.changed, [not_needed]);

    let whole = Incoming {
        text: "Dear customer,\nTotal\ndue: 5".into(),
        body: Body::Whole,
        ..mail(account, 1, "po@vendor.example", NOW)
    };
    store.fill_in_body(needed, &whole).unwrap();
    assert_eq!(run(&mut store, &[needed]).changed, [needed]);
    let m = store.message(needed).unwrap().unwrap();
    assert!(m.pinned && m.priority);

    // Given up on, its preview is all there is.
    let sorted = store.run_rules(&[given_up], NOW, true).unwrap();
    assert!(sorted.needs_body.is_empty());
    let m = store.message(given_up).unwrap().unwrap();
    assert!(!m.pinned && m.priority);
}

#[test]
fn undo_puts_back_what_the_run_changed() {
    let (mut store, account) = store();
    let reports = folder(&store, "PO Reports").id;
    let po = label(&store, "PO");
    let has_po = when(RuleField::Label, RuleOp::Is, &[&format!("label:{po}")]);
    save(
        &mut store,
        &draft(
            "Everything",
            vec![from("ana")],
            vec![
                RuleAction::Move { folder: reports },
                RuleAction::Label { label: po },
                RuleAction::Priority,
                RuleAction::Pin,
                RuleAction::Read,
                RuleAction::Mute,
            ],
        ),
    );
    let id = add(&mut store, &mail(account, 1, "a@x.com", NOW));
    let before = store.message(id).unwrap().unwrap();
    let runs = run(&mut store, &[id]).runs;
    assert_ne!(store.message(id).unwrap().unwrap(), before);
    let undone = store.undo_rule_runs(&runs, NOW).unwrap();
    assert_eq!(
        (undone.changed, undone.accounts),
        (vec![id], [account].into())
    );
    assert_eq!(store.message(id).unwrap().unwrap(), before);
    assert!(store.pending(account, NOW, 0).unwrap().is_empty());
    assert!(!store.label_pushes(account).unwrap()[0].adding);
    assert!(store.rule_runs(None, 1).unwrap()[0].undone);

    // Twice is harmless, whatever the user did since.
    let pin = Patch {
        pinned: Some(true),
        ..Default::default()
    };
    store.update(id, &pin, NOW).unwrap();
    assert_eq!(store.undo_rule_runs(&runs, NOW).unwrap(), Sorted::default());
    assert!(store.message(id).unwrap().unwrap().pinned);

    // It isn't sorted again, not for a label either.
    save(
        &mut store,
        &draft("Labeled", vec![has_po], vec![RuleAction::Done]),
    );
    labels::add_automatically(&store.conn, id, po).unwrap();
    assert!(store.rule_candidates().unwrap().is_empty());
    assert_eq!(run(&mut store, &[id]), Sorted::default());
}

#[test]
fn undo_leaves_what_the_user_did_since() {
    let (mut store, account) = store();
    let reports = folder(&store, "PO Reports").id;
    let bills = folder(&store, "Bills").id;
    let po = label(&store, "PO");
    save(
        &mut store,
        &draft(
            "Reports",
            vec![from("ana")],
            vec![
                RuleAction::Move { folder: reports },
                RuleAction::Label { label: po },
                RuleAction::Pin,
                RuleAction::Priority,
            ],
        ),
    );
    let id = add(&mut store, &mail(account, 1, "a@x.com", NOW));
    let runs = run(&mut store, &[id]).runs;
    let theirs = Patch {
        folder: Some(bills),
        pinned: Some(false),
        ..Default::default()
    };
    store.update(id, &theirs, NOW).unwrap();
    store
        .conn
        .execute("UPDATE message_labels SET taken_off = 1", [])
        .unwrap();
    store.undo_rule_runs(&runs, NOW).unwrap();
    let m = store.message(id).unwrap().unwrap();
    assert_eq!(
        (m.folder, m.pinned, m.priority),
        (Some(bills), false, false)
    );
    // Still taken off, so nothing puts it back.
    assert!(!labels::add_automatically(&store.conn, id, po).unwrap());
}

#[test]
fn a_rule_is_tried_on_the_inbox_and_then_applied_to_it() {
    let (mut store, account) = store();
    let total = when(RuleField::Body, RuleOp::Contains, &["total"]);
    let mut rule = draft("Totals", vec![total], vec![RuleAction::Done]);
    let with_text = |uid, text: &str| Incoming {
        text: text.into(),
        ..mail(account, uid, "a@x.com", NOW - uid as i64 * DAY)
    };
    let newest = add(&mut store, &with_text(1, "The total"));
    let no = add(&mut store, &with_text(2, "Hello"));
    let oldest = add(&mut store, &with_text(3, "TOTAL: 5"));
    let unknown = Incoming {
        body: Body::Missing,
        ..with_text(4, "Dear")
    };
    let unknown = add(&mut store, &unknown);
    let waiting = Incoming {
        from_address: "new@stranger.example".into(),
        ..with_text(5, "total")
    };
    store.add_incoming(&waiting, true).unwrap();

    let inbox = store.rule_inbox().unwrap();
    assert_eq!(inbox, [newest, no, oldest, unknown]);
    assert_eq!(
        store.preview_rule(&rule, &inbox).unwrap(),
        RulePreview {
            messages: vec![newest, oldest],
            unknown: 1
        }
    );
    // One still being written matches nothing, not everything.
    let unfinished = draft(
        "",
        vec![when(RuleField::Body, RuleOp::NotContains, &[""])],
        vec![],
    );
    assert_eq!(
        store.preview_rule(&unfinished, &inbox).unwrap(),
        RulePreview::default()
    );

    // Applied, even while it's off, to those it matches.
    rule.enabled = false;
    let rule = save(&mut store, &rule);
    let sorted = store
        .apply_rule(rule.id, &[newest, no, oldest, unknown], NOW)
        .unwrap();
    assert_eq!(sorted.changed, [newest, oldest]);
    assert_eq!(sorted.runs.len(), 2);
    let checked: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM rules_checked", [], |r| r.get(0))
        .unwrap();
    assert_eq!(checked, 0);
    store.undo_rule_runs(&sorted.runs, NOW).unwrap();
    assert_eq!(store.rule_inbox().unwrap(), inbox);
}

#[test]
fn a_rule_can_only_stop_or_notify() {
    let (mut store, account) = store();
    let ana = add(&mut store, &mail(account, 1, "ana@example.com", NOW));
    let bob = add(&mut store, &mail(account, 2, "bob@example.com", NOW));
    save(
        &mut store,
        &RuleDraft {
            stop: true,
            ..draft("Leave Ana's", vec![from("ana@")], vec![])
        },
    );
    save(
        &mut store,
        &RuleDraft {
            notify: true,
            ..draft("Bob", vec![from("bob@")], vec![])
        },
    );
    save(
        &mut store,
        &draft("Rest", vec![from("example.com")], vec![RuleAction::Done]),
    );
    let sorted = run(&mut store, &[ana, bob]);
    assert_eq!(sorted.changed, [bob]);
    assert_eq!(sorted.notify, [bob]);
    assert_eq!(
        sorted.runs.len(),
        1,
        "only what changed something is logged"
    );
}

#[test]
fn a_rule_that_cant_work_isnt_saved() {
    let (mut store, _) = store();
    let archive = folder(&store, "Archive").id;
    let parent = folder(&store, "Parent").id;
    let good = draft(" Pin ", vec![from(" ana ")], vec![RuleAction::Pin]);
    let refusal = |draft: RuleDraft, store: &mut Store| match store.save_rule(None, &draft, NOW) {
        Err(Error::SqliteFailure(_, Some(why))) => why,
        other => panic!("{other:?}"),
    };
    let with = |c: RuleCondition| draft("r", vec![c], vec![RuleAction::Pin]);
    let doing = |a: RuleAction| draft("r", vec![from("ana")], vec![a]);
    use RuleField::*;
    use RuleOp::*;
    for (bad, why) in [
        (
            draft(" ", good.conditions.clone(), good.actions.clone()),
            "name",
        ),
        (draft("r", vec![], good.actions.clone()), "condition"),
        (draft("r", good.conditions.clone(), vec![]), "to do"),
        (with(when(Subject, Contains, &["", " "])), "Fill in"),
        (with(when(Category, Contains, &["people"])), "is not"),
        (with(when(Attachment, NotContains, &[])), "is not"),
        (with(when(Category, Is, &["pets"])), "category"),
        (with(when(Label, Is, &["auto:nope"])), "label"),
        (with(when(Label, Is, &["label:99"])), "label"),
        (doing(RuleAction::Label { label: 99 }), "label"),
        (doing(RuleAction::Move { folder: 99 }), "gone"),
        (doing(RuleAction::Move { folder: archive }), "your own"),
        (doing(RuleAction::Move { folder: parent }), "other folders"),
        (
            RuleDraft {
                accounts: vec![99],
                ..good.clone()
            },
            "account",
        ),
    ] {
        let said = refusal(bad, &mut store);
        assert!(said.contains(why), "{said}");
    }
    assert!(store.save_rule(Some(99), &good, NOW).is_err());
    assert!(store.rules().unwrap().is_empty());
    let saved = save(&mut store, &good);
    assert_eq!(saved.draft.name, "Pin");
    assert_eq!(saved.draft.conditions, [from("ana")]);
    assert_eq!(saved.problem, None);
    assert_eq!(store.rules().unwrap(), [saved]);
}

#[test]
fn what_a_rule_names_can_go_and_its_id_come_to_mean_something_else() {
    let (mut store, first) = store();
    let second = account(&store, AccountKind::Gmail, "two@example.org");
    store
        .replace_folders(second, &[remote_folder("Two's", None)])
        .unwrap();
    let twos = folder(&store, "Two's").id;
    let po = label(&store, "PO");
    let rule = save(
        &mut store,
        &RuleDraft {
            accounts: vec![second],
            ..draft(
                "Twos",
                vec![from("ana")],
                vec![
                    RuleAction::Move { folder: twos },
                    RuleAction::Label { label: po },
                    RuleAction::Pin,
                ],
            )
        },
    );
    // The folder and label go: the rest of the rule still works.
    store.replace_folders(second, &[]).unwrap();
    store.conn.execute("DELETE FROM labels", []).unwrap();
    store
        .replace_folders(second, &[remote_folder("Other", None)])
        .unwrap();
    assert_eq!(folder(&store, "Other").id, twos, "the id is given again");
    let now = store.rules().unwrap().remove(0);
    assert_eq!(
        now.problem.as_deref(),
        Some("The folder Two's is gone, so no mail is moved there. The label PO was deleted.")
    );
    assert_eq!(now.draft.actions[0], RuleAction::Move { folder: -twos });
    let id = add(&mut store, &mail(second, 1, "a@x.com", NOW));
    run(&mut store, &[id]);
    assert_eq!(
        did(&store),
        [("Twos".to_owned(), vec!["Pinned".to_owned()])]
    );

    // It comes back: the rule finds it, by whatever id.
    store
        .replace_folders(
            second,
            &[remote_folder("Other", None), remote_folder("Two's", None)],
        )
        .unwrap();
    let back = folder(&store, "Two's").id;
    assert_ne!(back, twos);
    let now = store.rules().unwrap().remove(0);
    assert_eq!(now.draft.actions[0], RuleAction::Move { folder: back });
    // Renamed here, too.
    store.rename_folder(back, "Renamed", "Renamed").unwrap();
    let now = store.rules().unwrap().remove(0);
    assert_eq!(now.draft.actions[0], RuleAction::Move { folder: back });

    // An account added next gets the removed one's id, not its rule; and the
    // rule doesn't become one for every account.
    store.remove_account(second).unwrap();
    let third = account(&store, AccountKind::Gmail, "three@example.org");
    assert_eq!(third, second);
    let now = store.rules().unwrap().remove(0);
    assert!(now.problem.unwrap().contains("two@example.org was removed"));
    let ids = [
        add(&mut store, &mail(third, 1, "a@x.com", NOW)),
        add(&mut store, &mail(first, 1, "a@x.com", NOW)),
    ];
    assert_eq!(run(&mut store, &ids), Sorted::default());

    // Deleted, its log stays.
    let kept = add(&mut store, &mail(first, 2, "a@x.com", NOW));
    let applied = save(
        &mut store,
        &draft("Pin", vec![from("ana")], vec![RuleAction::Pin]),
    );
    store.apply_rule(applied.id, &[kept], NOW).unwrap();
    store.delete_rule(applied.id).unwrap();
    store.delete_rule(rule.id).unwrap();
    assert!(store.rules().unwrap().is_empty());
    let run = store.rule_runs(None, 1).unwrap().remove(0);
    assert_eq!((run.rule_id, run.rule_name.as_str()), (None, "Pin"));
    assert_eq!((run.from.as_str(), run.message_id), ("Ana Ruiz", kept));
}

#[test]
fn rules_reach_the_ui_as_it_expects_them() {
    let (mut store, account) = store();
    let rule = save(
        &mut store,
        &RuleDraft {
            accounts: vec![account],
            ..draft("Pin", vec![from("ana")], vec![RuleAction::Pin])
        },
    );
    assert_eq!(
        serde_json::to_value(&rule).unwrap(),
        serde_json::json!({
            "id": rule.id, "createdAt": NOW, "name": "Pin", "enabled": true,
            "accounts": [account], "match": "all",
            "conditions": [{ "field": "from", "op": "contains", "values": ["ana"] }],
            "actions": [{ "kind": "pin" }], "stop": false, "notify": false,
        })
    );
    let id = add(&mut store, &mail(account, 1, "a@x.com", NOW));
    let runs = run(&mut store, &[id]).runs;
    assert_eq!(
        serde_json::to_value(store.rule_runs(Some(rule.id), 5).unwrap()).unwrap(),
        serde_json::json!([{
            "id": runs[0], "ruleId": rule.id, "ruleName": "Pin", "messageId": id,
            "from": "Ana Ruiz", "subject": "Message 1", "at": NOW, "did": ["Pinned"],
            "undone": false,
        }])
    );
}

#[test]
fn mail_a_rule_says_to_notify_about_is_told_apart_if_unread() {
    let (mut store, account) = store();
    save(
        &mut store,
        &RuleDraft {
            notify: true,
            ..draft(
                "Notify",
                vec![from("ana")],
                vec![RuleAction::Done, RuleAction::Read],
            )
        },
    );
    let unread = add(&mut store, &mail(account, 1, "a@x.com", NOW));
    let read = add(
        &mut store,
        &Incoming {
            unread: false,
            ..mail(account, 2, "a@x.com", NOW)
        },
    );
    assert_eq!(run(&mut store, &[unread, read]).notify, [unread]);
}

#[test]
fn a_verdict_and_a_rules_move_get_along_in_either_order() {
    let (mut store, account) = store();
    save(
        &mut store,
        &draft("Done", vec![from("ana")], vec![RuleAction::Done]),
    );
    let settings = AutomationSettings {
        label_accounts: [(account, NOW)].into(),
        draft_accounts: [(account, NOW)].into(),
        ..Default::default()
    };
    let id = add(&mut store, &mail(account, 1, "a@x.com", NOW));
    // AI was given the email, and a rule finished it before AI answered.
    assert_eq!(
        store.automation_candidates(&settings, NOW, 9).unwrap()[0].id,
        id
    );
    run(&mut store, &[id]);
    let verdict = Verdict {
        label: Some(AutoLabel::Fyi),
        needs_reply: false,
    };
    store
        .record_verdict(id, verdict, &settings, false, NOW)
        .unwrap();
    run(&mut store, &[id]);
    let m = store.message(id).unwrap().unwrap();
    assert_eq!(
        (m.state, m.auto_label),
        (MessageState::Done, Some(AutoLabel::Fyi))
    );
    // A rule that got there first leaves AI nothing to do.
    let id = add(&mut store, &mail(account, 2, "a@x.com", NOW));
    run(&mut store, &[id]);
    assert!(
        store
            .automation_candidates(&settings, NOW, 9)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn the_log_is_trimmed_but_not_of_what_was_just_done() {
    let (mut store, account) = store();
    let id = add(&mut store, &mail(account, 1, "a@x.com", NOW));
    let fill = |from: i64, count: i64, at: i64, store: &Store| {
        store
            .conn
            .execute(
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?2)
                 INSERT INTO rule_runs (id, rule_name, message_id, at, did, undo)
                 SELECT ?1 + i, 'r', ?3, ?4, '[]', '{}' FROM n",
                params![from, count, id, at],
            )
            .unwrap();
    };
    let count = |store: &Store| -> i64 {
        store
            .conn
            .query_row("SELECT COUNT(*) FROM rule_runs", [], |r| r.get(0))
            .unwrap()
    };
    fill(0, 10, NOW - LOG_MS - 1, &store);
    fill(100, 30, NOW - 2 * DAY, &store);
    trim_log(&store.conn, NOW).unwrap();
    assert_eq!(count(&store), 30);
    fill(1_000, LOG_ROWS + 500, NOW, &store);
    trim_log(&store.conn, NOW).unwrap();
    assert_eq!(count(&store), LOG_ROWS + 500);
    trim_log(&store.conn, NOW + 2 * DAY).unwrap();
    assert_eq!(count(&store), LOG_ROWS);
}

#[test]
fn looking_for_mail_to_sort_reads_no_message_when_theres_none() {
    let (mut store, account) = store();
    save(
        &mut store,
        &draft("Pin", vec![from("ana")], vec![RuleAction::Pin]),
    );
    // A big mailbox: half in the Inbox, all of it from since the rule, and
    // sorted; and far more from before it.
    store
        .conn
        .execute(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 50000)
             INSERT INTO messages (account_id, remote_id, from_name, from_address, to_list,
                 cc_list, subject, snippet, date, text_body, attachments, category, state,
                 unread, pinned, remote_place, remote_unread, remote_pinned)
             SELECT ?1, 'r' || i, 'Sender', 'sender@example.test', '[]', '[]', 'Message', '',
                 CASE WHEN i <= 40000 THEN i ELSE ?2 + i END, '', '[]', 'people',
                 CASE WHEN i % 2 THEN 'inbox' ELSE 'done' END, 0, 0, 'inbox', 0, 0 FROM n",
            params![account, NOW],
        )
        .unwrap();
    store
        .conn
        .execute(
            "INSERT INTO rules_checked (message_id, checked_at)
             SELECT id, 0 FROM messages WHERE state = 'inbox' AND date >= ?1",
            [NOW],
        )
        .unwrap();
    let check = |store: &Store| {
        let plan = store
            .conn
            .prepare(&format!("EXPLAIN QUERY PLAN {CANDIDATES}"))
            .unwrap()
            .query_map([NOW], |r| r.get::<_, String>(3))
            .unwrap()
            .collect::<Result<Vec<_>>>()
            .unwrap()
            .join("; ");
        assert!(
            plan.contains("COVERING INDEX messages_to_sort (date>?)")
                && plan.contains("SEARCH c USING INTEGER PRIMARY KEY")
                && !plan.contains("TEMP B-TREE"),
            "{plan}"
        );
        let mut stmt = store.conn.prepare(CANDIDATES).unwrap();
        let mut rows = stmt.query([NOW - GRACE_MS]).unwrap();
        while rows.next().unwrap().is_some() {}
        drop(rows);
        // A handful of steps for each of the 5,000 sorted, none for the rest.
        let steps = stmt.get_status(rusqlite::StatementStatus::VmStep);
        assert!(steps < 5_000 * 15, "{steps} VM steps: {plan}");
    };
    check(&store);
    store.conn.execute_batch("ANALYZE").unwrap();
    check(&store);
    assert!(store.rule_candidates().unwrap().is_empty());
    let new = add(&mut store, &mail(account, 1, "a@x.com", NOW));
    assert_eq!(store.rule_candidates().unwrap(), [new]);

    // What was done to an email comes from an index too.
    let plan = store
        .conn
        .prepare(
            "EXPLAIN QUERY PLAN SELECT undo FROM rule_runs WHERE message_id = 1 AND undone = 0",
        )
        .unwrap()
        .query_map([], |r| r.get::<_, String>(3))
        .unwrap()
        .collect::<Result<Vec<_>>>()
        .unwrap()
        .join("; ");
    assert!(plan.contains("rule_runs_message"), "{plan}");
}
