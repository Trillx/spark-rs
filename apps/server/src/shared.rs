//! The desktop app's connection: what only spark-rs knows, kept the same in
//! its mailbox and this one (`spark_store::shared`).

use std::time::Duration;

use anyhow::Result;
use serde::Deserialize;
use spark_store::{Answer, Ask, now_ms};
use tokio::time::Instant;

use crate::sync::Server;

/// How long an app that has nothing to say waits here for news. It gives up
/// on an answer some time later (`spark_link`).
const HOLD: Duration = Duration::from_secs(45);
/// How soon it hears of a change here.
const LOOK_EVERY: Duration = Duration::from_millis(500);

#[derive(Deserialize)]
pub struct Asked {
    #[serde(flatten)]
    ask: Ask,
    /// Answer when there's something new, or after `HOLD`.
    #[serde(default)]
    wait: bool,
}

impl Server {
    /// Takes what the user changed in the desktop app that's device `id`, and
    /// says what it doesn't know yet. `None` if it was removed while it waited.
    pub async fn share(&self, id: u32, asked: &Asked) -> Result<Option<Answer>> {
        let until = Instant::now() + HOLD;
        let ask = &asked.ask;
        let (mut answer, mut stamp) = self.answer(ask)?;
        if !ask.is_empty() {
            // Blocking a sender moves their mail, which the mail servers
            // hear of.
            self.push_all_soon();
            return Ok(Some(answer));
        }
        while asked.wait && answer.is_empty() && Instant::now() < until {
            tokio::time::sleep(LOOK_EVERY).await;
            if !self.devices.list()?.iter().any(|d| d.id == id) {
                return Ok(None);
            }
            if self.engine.store().stamp()? != stamp {
                (answer, stamp) = self.answer(ask)?;
            }
        }
        Ok(Some(answer))
    }

    /// The answer to `ask`, and the mailbox's stamp with it.
    fn answer(&self, ask: &Ask) -> Result<(Answer, (i64, u64))> {
        let mut store = self.engine.store();
        let answer = store.answer_shared(ask, now_ms())?;
        Ok((answer, store.stamp()?))
    }

    /// Notes what was changed here, by a phone or by itself, while no
    /// desktop app asks: when that was decides which of two changes holds.
    pub fn note_shared(&self, looked: &mut Option<(i64, u64)>) -> Result<()> {
        let followed = {
            let mut store = self.engine.store();
            if *looked == Some(store.stamp()?) || !store.is_shared()? {
                return Ok(());
            }
            let followed = store.note_shared(now_ms())?;
            *looked = Some(store.stamp()?);
            followed
        };
        if followed {
            self.push_all_soon();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::sync::{Arc, Mutex};

    use spark_link::{Link, News, Problem};
    use spark_store::{Incoming, MessageState, NewAccount, NewTemplate, Patch, Store};
    use tokio::sync::Notify;
    use tokio::task::JoinHandle;

    use super::*;
    use crate::files::{Secrets, TestDir};
    use crate::web;

    async fn serve(server: &Arc<Server>, at: &str) -> (SocketAddr, JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind(at).await.unwrap();
        let at = listener.local_addr().unwrap();
        let app = web::app(server.clone());
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (at, task)
    }

    /// Emails 1 and 2, in either order.
    fn fill(store: &mut Store, emails: [u32; 2]) {
        let new = NewAccount {
            kind: spark_store::AccountKind::Imap,
            email: "me@example.com",
            name: "Me",
            label: "Work",
            config: "{}",
        };
        let account = store.add_account(&new).unwrap();
        for n in emails {
            let incoming = Incoming {
                account_id: account.id,
                remote_id: Some(n.to_string()),
                message_id: Some(format!("<{n}@example.com>")),
                mailbox: Some("INBOX".into()),
                uid: Some(n),
                from_name: "Ana".into(),
                from_address: "ana@parts.com".into(),
                subject: format!("Email {n}"),
                date: i64::from(n),
                ..Default::default()
            };
            store.add_incoming(&incoming, false).unwrap();
        }
    }

    fn message(store: &Store, n: u32) -> spark_store::Message {
        let id = store.find_message_id(1, &format!("<{n}@example.com>"));
        store.message(id.unwrap().unwrap()).unwrap().unwrap()
    }

    fn put(store: &mut Store, n: u32, state: MessageState) {
        let id = message(store, n).id;
        let patch = Patch {
            state: Some(state),
            snoozed_until: Some(now_ms() + 3_600_000),
            ..Default::default()
        };
        store.update(id, &patch, now_ms()).unwrap();
    }

    async fn soon(what: &str, so: impl Fn() -> bool) {
        for _ in 0..200 {
            if so() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("never: {what}");
    }

    #[tokio::test]
    async fn a_pc_and_the_server_keep_in_step() {
        let dir = TestDir::new("shared");
        let secrets = Arc::new(Secrets::open(&dir.0, &dir.0).unwrap());
        let server = Arc::new(Server::open(&dir.0, secrets).unwrap());
        fill(&mut server.engine.store(), [1, 2]);
        let (at, serving) = serve(&server, "127.0.0.1:0").await;
        let address = spark_link::address(&format!("http://{at}")).unwrap();

        let wrong = spark_link::pair(&address, "WRONG", "PC").await.unwrap_err();
        assert!(matches!(&wrong, Problem::Said(why) if why.contains("wrong")));
        let code = server.devices.new_code(now_ms()).unwrap();
        let credential = spark_link::pair(&address, &code, "PC").await.unwrap();

        let pc = Arc::new(Mutex::new(Store::open(&dir.0.join("pc.sqlite")).unwrap()));
        fill(&mut pc.lock().unwrap(), [2, 1]);
        // From before they met.
        put(&mut pc.lock().unwrap(), 1, MessageState::Snoozed);
        let template = NewTemplate {
            name: "Thanks",
            subject: "",
            html: "<p>Thanks!</p>",
            text: "Thanks!",
        };
        server.engine.store().add_template(template).unwrap();

        let news = Arc::new(Mutex::new(Vec::new()));
        let retry = Arc::new(Notify::new());
        let link = Arc::new(Link::new(address, credential));
        let sharing = {
            let (link, pc) = (link.clone(), pc.clone());
            let (retry, news) = (retry.clone(), news.clone());
            tokio::spawn(async move {
                let tell = |new| news.lock().unwrap().push(new);
                link.keep_shared(&pc, &retry, tell).await;
            })
        };
        let there = |n| message(&server.engine.store(), n).state;
        let here = |n| message(&pc.lock().unwrap(), n).state;
        soon("the PC's snooze is on the server", || {
            there(1) == MessageState::Snoozed
        })
        .await;
        soon("the server's template is on the PC", || {
            pc.lock().unwrap().templates().unwrap().len() == 1
        })
        .await;

        // The PC waits for news by now, or soon does; either way it hears.
        put(&mut server.engine.store(), 2, MessageState::Aside);
        soon("the phone's Set Aside is on the PC", || {
            here(2) == MessageState::Aside
        })
        .await;
        assert!(news.lock().unwrap().contains(&News::Changed));
        assert!(server.devices.list().unwrap()[0].computer);

        // Without the server both go on, and the later change holds.
        serving.abort();
        let _ = serving.await;
        news.lock().unwrap().clear();
        put(&mut pc.lock().unwrap(), 1, MessageState::Aside);
        put(&mut server.engine.store(), 2, MessageState::Inbox);
        let mut noted = None;
        server.note_shared(&mut noted).unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        put(&mut pc.lock().unwrap(), 2, MessageState::Snoozed);
        let unreachable = News::Problem(Problem::Unreachable);
        soon("the PC notices", || {
            news.lock().unwrap().contains(&unreachable)
        })
        .await;
        let (_, serving) = serve(&server, &at.to_string()).await;
        retry.notify_one();
        soon("both have both", || {
            [1, 2].map(there) == [MessageState::Aside, MessageState::Snoozed]
                && [1, 2].map(here) == [1, 2].map(there)
        })
        .await;

        // Removed on the phone, it stops, though it's only waiting for news.
        tokio::time::sleep(Duration::from_millis(500)).await;
        server.devices.remove(1).unwrap();
        let ended = tokio::time::timeout(Duration::from_secs(10), sharing).await;
        ended.unwrap().unwrap();
        let last = news.lock().unwrap().last().cloned();
        assert_eq!(last, Some(News::Problem(Problem::Removed)));
        assert_eq!(there(1), MessageState::Aside);
        assert_eq!(link.leave().await, Ok(()), "it's out already");
        serving.abort();
    }
}
