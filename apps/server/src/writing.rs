//! AI writing in the phone's composer: drafts, quick replies and rewrites,
//! as the desktop app's +AI has them.

use futures_util::{Stream, stream};
use serde::Deserialize;
use serde_json::json;
use spark_assistant::errors::{describe, redact};
use spark_assistant::writing::{AiEvent, ComposeAction, Email, Reference, compose_request};
use tokio::sync::mpsc;
use tokio::task::JoinSet;

use crate::ai::{BEAT, Refused};
use crate::sync::Server;

#[derive(Deserialize)]
pub struct Asked {
    action: ComposeAction,
    /// The account the message is from.
    account: i64,
    /// The email it answers or forwards.
    about: Option<Reference>,
    /// It has a signature below, so what's written doesn't sign off.
    #[serde(default)]
    signed: bool,
}

impl Server {
    /// Writes what's asked for: lines of JSON, each an `AiEvent`. It stops
    /// once nobody listens.
    pub async fn write_with_ai(
        &self,
        asked: Asked,
    ) -> Result<impl Stream<Item = String> + use<>, Refused> {
        let (client, key) = self.ai.client(true)?;
        let about = match asked.about {
            Some(about) => Some((self.quotable(about.id).await?, about.relation)),
            None => None,
        };
        let account = self.engine.store().account(asked.account);
        let account = account.map_err(|e| e.to_string())?;
        let name = account.map(|a| a.name.trim().to_owned());
        let request = compose_request(
            &asked.action,
            about.as_ref().map(|(email, relation)| (email, *relation)),
            name.as_deref().filter(|name| !name.is_empty()),
            asked.signed,
        )?;
        let (tell, told) = mpsc::unbounded_channel();
        // It's dropped with the stream, which ends the writing.
        let mut writing = JoinSet::new();
        writing.spawn(async move {
            let model = client.config().model.clone();
            let result = client
                .complete(&request, |text| {
                    let _ = tell.send(AiEvent::Delta { text: text.into() });
                })
                .await
                .map_err(|e| redact(describe(&e), key.as_deref()));
            let _ = tell.send(AiEvent::finished(result, &model));
        });
        Ok(stream::unfold(
            (told, writing),
            async |(mut told, writing)| {
                let line = match tokio::time::timeout(BEAT, told.recv()).await {
                    Err(_) => "\n".into(),
                    Ok(event) => format!("{}\n", json!(event?)),
                };
                Some((line, (told, writing)))
            },
        ))
    }

    /// Email `id` as a prompt quotes it.
    async fn quotable(&self, id: i64) -> Result<Email, String> {
        // Older mail is stored without its body.
        let fetched = self.engine.fetch_body(id).await;
        fetched.map_err(|e| e.to_string())?;
        let store = self.engine.store();
        let found = store.message(id).and_then(|m| Ok((m, store.content(id)?)));
        let (Some(m), Some(content)) = found.map_err(|e| e.to_string())? else {
            return Err("That email isn't here anymore.".into());
        };
        Ok(Email {
            from: m.from_name,
            address: m.from_address,
            at: m.date,
            subject: m.subject,
            body: vec![content.text],
        })
    }
}
