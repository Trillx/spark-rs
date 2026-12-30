//! "Catch me up" on phones: the AI reads the Inbox's unread mail and says
//! what needs the user. What it said is kept while the server runs, one for
//! each account and one for all of them, so any phone shows it, along with
//! what the user has seen to since.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{Stream, StreamExt, stream};
use serde::{Deserialize, Serialize};
use serde_json::json;
use spark_assistant::brief::{Brief, Reader, Said, Unread, brief_request};
use spark_assistant::clock::{self, Tz};
use spark_assistant::errors::{describe, redact};
use spark_assistant::writing::AiEvent;
use spark_store::{Message, Result, Store, now_ms};
use tokio::sync::watch;
use tokio::task::AbortHandle;

use crate::ai::{BEAT, Refused};
use crate::mail::{self, Card, CardView, Row};
use crate::sync::Server;

/// How many conversations one is about: from people, and others.
const PERSONAL: usize = 30;
const OTHERS: usize = 20;
/// How long to wait for the text of older mail, which is stored without it:
/// past that its preview has to do. And how many to get at once.
const TEXT_WAIT: Duration = Duration::from_secs(8);
const TEXTS: usize = 6;
/// How long one shows. Past that it's old news.
const SHOWS_MS: i64 = 12 * 60 * 60 * 1000;

/// For one account, or for all of them.
type Of = Option<i64>;

#[derive(Default)]
pub struct Briefs(Mutex<HashMap<Of, Place>>);

/// Where a brief is, over an Inbox.
#[derive(Clone)]
struct Place {
    /// The unread conversations there were when it was asked for or put
    /// away, by the emails that stood for them.
    known: Arc<HashSet<i64>>,
    /// Nothing once it's put away.
    kept: Option<Arc<Kept>>,
}

struct Kept {
    /// When it was asked for (Unix ms).
    at: i64,
    /// How many conversations it's about, and how many older ones it leaves out.
    about: usize,
    older: usize,
    /// As it's written. The channel closes when that ends.
    written: watch::Receiver<Written>,
    writing: AbortHandle,
}

/// Replaced or put away, nobody needs the rest of it.
impl Drop for Kept {
    fn drop(&mut self) {
        self.writing.abort();
    }
}

#[derive(Clone, Debug, Default)]
struct Written {
    brief: Brief,
    state: State,
    /// How many emails the AI left out.
    missed: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state", content = "problem")]
enum State {
    #[default]
    Writing,
    Done,
    Failed(String),
}

/// What the Inbox shows of it.
#[derive(Debug, Serialize)]
pub struct View {
    /// Unread conversations that came since, or all of them.
    fresh: usize,
    kept: Option<KeptView>,
}

#[derive(Debug, Serialize)]
struct KeptView {
    at: i64,
    #[serde(flatten)]
    state: State,
    about: usize,
    older: usize,
    missed: usize,
    gist: String,
    /// What's still there to see to.
    items: Vec<ItemView>,
    /// How many the user has seen to.
    handled: usize,
    rest: Option<RestView>,
}

#[derive(Debug, Serialize)]
struct ItemView {
    needs: bool,
    text: String,
    #[serde(flatten)]
    row: Row,
}

#[derive(Debug, Serialize)]
struct RestView {
    text: String,
    rows: Vec<Row>,
}

#[derive(Deserialize)]
pub struct Asked {
    account: Of,
    /// The phone's time zone, by its IANA name.
    #[serde(default)]
    zone: String,
}

impl Kept {
    fn is_writing(&self) -> bool {
        !self.written.is_closed()
    }

    fn view(&self, store: &Store) -> Result<KeptView> {
        let Written {
            brief,
            mut state,
            missed,
        } = self.written.borrow().clone();
        if state == State::Writing && !self.is_writing() {
            state = State::Failed("It stopped. Try again.".into());
        }
        let rest = brief.rest.unwrap_or_default();
        let ids: Vec<i64> = brief.items.iter().map(|item| item.email).collect();
        let mut here = mail::in_inbox(store, &[&ids[..], &rest.emails[..]].concat())?;
        let said = ids.len();
        let items: Vec<ItemView> = brief
            .items
            .into_iter()
            .filter_map(|item| {
                let (row, answered) = here.remove(&item.email)?;
                (!item.needs || !answered).then_some(ItemView {
                    needs: item.needs,
                    text: item.text,
                    row,
                })
            })
            .collect();
        let rows = rest.emails.iter().filter_map(|id| here.remove(id));
        let rows: Vec<Row> = rows.map(|(row, _)| row).collect();
        Ok(KeptView {
            at: self.at,
            state,
            about: self.about,
            older: self.older,
            missed,
            gist: brief.gist,
            handled: said - items.len(),
            items,
            rest: (!rows.is_empty()).then_some(RestView {
                text: rest.text,
                rows,
            }),
        })
    }
}

/// The unread conversations of the Inbox's cards. Whoever waits at the
/// Gatekeeper isn't let in here either.
fn unread(cards: &[CardView]) -> impl Iterator<Item = (Card, &Row)> {
    let cards = cards.iter().filter(|view| view.card != Card::NewSenders);
    let rows = cards.flat_map(|view| view.rows.iter().map(|row| (view.card, row)));
    rows.filter(|(_, row)| row.unread)
}

/// The Inbox's cards, with all their unread rows.
fn cards(store: &Store, of: Of) -> Result<Vec<CardView>> {
    mail::inbox(store, of, |card| match card {
        Card::Seen => 0,
        _ => usize::MAX,
    })
}

/// What the model is told a conversation is, and whether it's from someone
/// to the user.
fn kind(card: Card) -> (&'static str, bool) {
    match card {
        Card::Reminders => ("one the user asked to be reminded of", true),
        Card::Priority => ("one the user has as a priority", true),
        Card::Pinned => ("one the user pinned", true),
        Card::Invitations => ("an invitation", true),
        Card::Responses => ("an answer to the user's invitation", true),
        Card::Notifications => ("an automated notice", false),
        Card::Newsletters => ("a newsletter or an ad", false),
        Card::People | Card::NewSenders | Card::Seen => ("from a person", true),
    }
}

/// A conversation to put in a brief, by its unread emails.
struct Chosen {
    id: i64,
    kind: &'static str,
    personal: bool,
    subject: String,
    emails: Vec<Message>,
}

impl Server {
    /// What the Inbox of `of` shows of its brief, from its cards with all
    /// their unread rows; nothing if AI isn't set up.
    pub fn brief(&self, store: &Store, of: Of, cards: &[CardView]) -> Result<Option<View>> {
        if !self.ai.ready() {
            return Ok(None);
        }
        let place = self.brief_of(of).filter(|place| {
            let old = |kept: &Kept| !kept.is_writing() && kept.at < now_ms() - SHOWS_MS;
            !place.kept.as_deref().is_some_and(old)
        });
        let known = |id| {
            place
                .as_ref()
                .is_some_and(|place| place.known.contains(&id))
        };
        let fresh = unread(cards).filter(|(_, row)| !known(row.id)).count();
        let kept = place.and_then(|place| place.kept);
        let kept = kept.map(|kept| kept.view(store)).transpose()?;
        Ok(Some(View { fresh, kept }))
    }

    /// Not to be asked for with `Briefs` locked, but the mailbox may be.
    fn brief_of(&self, of: Of) -> Option<Place> {
        self.briefs.0.lock().unwrap().get(&of).cloned()
    }

    /// Has the AI write a new one, which `brief_live` has as it's written.
    pub fn catch_up(self: &Arc<Self>, asked: Asked) -> std::result::Result<(), Refused> {
        let (client, key) = self.ai.quick_client()?;
        let failed = |e: spark_store::Error| Refused::Failed(e.to_string());
        let before = self.brief_of(asked.account).and_then(|place| place.kept);
        if before.as_ref().is_some_and(|kept| kept.is_writing()) {
            return Ok(());
        }
        let store = self.engine.store();
        let cards = cards(&store, asked.account).map_err(failed)?;
        let known = unread(&cards).map(|(_, row)| row.id).collect();
        let still = match before {
            Some(kept) => kept.view(&store).map_err(failed)?.items,
            None => Vec::new(),
        };
        let (chosen, older) = choose(&store, &cards, still).map_err(failed)?;
        let accounts = store.accounts().map_err(failed)?;
        drop(store);
        if chosen.is_empty() {
            return Err(Refused::Failed("There's nothing unread.".into()));
        }
        let accounts = accounts
            .into_iter()
            .filter(|a| asked.account.is_none_or(|id| a.id == id));
        let (user, own): (Vec<_>, Vec<_>) = accounts
            .map(|a| (format!("{} <{}>", a.name, a.email), a.email.to_lowercase()))
            .unzip();

        let (tell, written) = watch::channel(Written::default());
        let about = chosen.len();
        // One this server doesn't know leaves it with its own.
        let zone = asked.zone.parse::<Tz>().ok();
        let server = self.clone();
        let writing = tokio::spawn(clock::within(zone, async move {
            let unread = server.read(chosen, own).await;
            let request = brief_request(&unread, &user);
            let mut reader = Reader::new(&unread);
            let model = client.config().model.clone();
            let result = client
                .complete(&request, |text| {
                    if reader.push(text) {
                        tell.send_modify(|now| now.brief = reader.brief.clone());
                    }
                })
                .await
                .map_err(|e| redact(describe(&e), key.as_deref()));
            let ended = AiEvent::finished(result, &model);
            reader.end();
            tell.send_modify(|now| *now = finished(ended, reader));
        }));
        let kept = Kept {
            at: now_ms(),
            about,
            older,
            written,
            writing: writing.abort_handle(),
        };
        let place = Place {
            known: Arc::new(known),
            kept: Some(Arc::new(kept)),
        };
        self.briefs.0.lock().unwrap().insert(asked.account, place);
        Ok(())
    }

    /// The texts of what a brief is to be of, got from the mail servers
    /// where they aren't here yet. `own` are the user's addresses.
    async fn read(&self, chosen: Vec<Chosen>, own: Vec<String>) -> Vec<Unread> {
        let emails = chosen.iter().flat_map(|c| &c.emails);
        let ids: Vec<i64> = emails.map(|m| m.id).collect();
        let texts = stream::iter(ids).for_each_concurrent(TEXTS, |id| async move {
            // Its preview is here in any case.
            let _ = self.engine.fetch_body(id).await;
        });
        let _ = tokio::time::timeout(TEXT_WAIT, texts).await;
        let store = self.engine.store();
        let has_user = |field: &[String]| {
            let field = field.join(",").to_lowercase();
            own.iter().any(|address| field.contains(address))
        };
        let read = chosen.into_iter().map(|chosen| {
            let mut kind = chosen.kind.to_owned();
            let emails = chosen.emails.into_iter().map(|m| {
                let content = store.content(m.id).ok().flatten();
                let cc = content
                    .as_ref()
                    .is_some_and(|c| has_user(&c.cc) && !has_user(&c.to));
                if cc && !kind.ends_with("Cc") {
                    kind.push_str(", with the user only in Cc");
                }
                Said {
                    from: format!("{} <{}>", m.from_name, m.from_address),
                    at: m.date,
                    text: content.map(|c| c.text).unwrap_or_default(),
                }
            });
            let emails = emails.collect();
            Unread {
                id: chosen.id,
                kind,
                personal: chosen.personal,
                subject: chosen.subject,
                emails,
            }
        });
        read.collect()
    }

    /// Puts a brief away until there's more to catch up on, or keeps one
    /// from being offered.
    pub fn put_brief_away(&self, of: Of) -> Result<()> {
        let cards = cards(&self.engine.store(), of)?;
        let known = unread(&cards).map(|(_, row)| row.id).collect();
        let place = Place {
            known: Arc::new(known),
            kept: None,
        };
        self.briefs.0.lock().unwrap().insert(of, place);
        Ok(())
    }

    /// The brief of `of` as it's written, until it's done: a line of JSON
    /// with the whole of it each time there's more.
    pub fn brief_live(self: &Arc<Self>, of: Of) -> impl Stream<Item = String> + use<> {
        let kept = self.brief_of(of).and_then(|place| place.kept);
        let kept = kept.map(|kept| {
            let changes = kept.written.clone();
            (self.clone(), kept, changes, true)
        });
        stream::unfold(kept, async |now| {
            let (server, kept, mut changes, first) = now?;
            if !first {
                match tokio::time::timeout(BEAT, changes.changed()).await {
                    Err(_) => return Some(("\n".into(), Some((server, kept, changes, false)))),
                    Ok(Ok(())) => {}
                    Ok(Err(_)) => return None,
                }
            }
            changes.mark_unchanged();
            let view = kept.view(&server.engine.store()).ok()?;
            Some((
                format!("{}\n", json!(view)),
                Some((server, kept, changes, false)),
            ))
        })
    }
}

/// What to put in a brief: the newest of the unread mail, and what the last
/// one said needs the user and `still` does. Returns how many that leaves out.
fn choose(store: &Store, cards: &[CardView], still: Vec<ItemView>) -> Result<(Vec<Chosen>, usize)> {
    let mut all: Vec<(Card, &Row)> = unread(cards).collect();
    let many = all.len();
    all.sort_by_key(|(_, row)| std::cmp::Reverse(row.at));
    let (mut personal, mut others): (Vec<_>, Vec<_>) =
        all.into_iter().partition(|(card, _)| kind(*card).1);
    personal.truncate(PERSONAL);
    others.truncate(OTHERS);
    let mut chosen = Vec::new();
    let mut has = HashSet::new();
    for (card, row) in personal.into_iter().chain(others) {
        let (kind, personal) = kind(card);
        has.insert(row.id);
        chosen.push(Chosen {
            id: row.id,
            kind,
            personal,
            subject: row.subject.clone(),
            emails: mail::unread_with(store, row.id)?,
        });
    }
    let older = many - chosen.len();
    for ItemView { row, .. } in still.into_iter().filter(|item| item.needs) {
        // Unread, or with more to it, it's there already.
        let newer = mail::unread_with(store, row.id)?;
        if has.contains(&row.id) || newer.iter().any(|m| has.contains(&m.id)) {
            continue;
        }
        chosen.push(Chosen {
            id: row.id,
            kind: "one the user has read, but not seen to",
            personal: true,
            subject: row.subject,
            emails: store.message(row.id)?.into_iter().collect(),
        });
    }
    Ok((chosen, older))
}

/// The whole of a brief, as its writing `ended`.
fn finished(ended: AiEvent, reader: Reader) -> Written {
    let missed = reader.missed();
    let brief = reader.brief;
    let failed = |brief, why: String| Written {
        brief,
        state: State::Failed(why),
        missed: 0,
    };
    match ended {
        AiEvent::Refused { .. } => failed(
            Brief::default(),
            "The AI provider wouldn't read this mail.".into(),
        ),
        AiEvent::Error { message } | AiEvent::NotConfigured { message } => failed(brief, message),
        AiEvent::Delta { .. } | AiEvent::Done { .. } => {
            if brief.items.is_empty() && brief.rest.is_none() {
                return failed(brief, "The AI's answer made no sense. Try again.".into());
            }
            Written {
                brief,
                state: State::Done,
                missed,
            }
        }
    }
}
