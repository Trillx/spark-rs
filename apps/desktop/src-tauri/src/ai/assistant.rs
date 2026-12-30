//! The AI Assistant in the desktop app: what `spark_assistant` needs from it,
//! and the commands of the panel beside the mail.

use std::path::PathBuf;
use std::sync::Arc;

use spark_assistant::{
    Answer, App, AppAnswer, AppCall, Assistant, AssistantEvent, Attach, ConnectedApp, NewEvent,
    Question, Screen, SessionInfo, SessionView,
};
use spark_mail::calendar::OwnZone;
use spark_mail::engine::Engine;
use spark_store::AccountKind;
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, Manager, State};

use super::{AiState, Unready};
use crate::connections::{self, Connections};
use crate::mailbox::Mailbox;
use crate::prefs::PrefsState;

pub struct AssistantState(Arc<Assistant>);

impl AssistantState {
    pub fn new(dir: PathBuf) -> Self {
        Self(Arc::new(Assistant::new(dir)))
    }
}

struct Desktop(AppHandle);

impl App for Desktop {
    fn engine(&self) -> &Engine {
        &self.0.state::<Mailbox>().inner().live.engine
    }

    async fn load_body(&self, email: i64) -> Result<(), String> {
        self.0.state::<Mailbox>().body(&self.0, email).await
    }

    /// Settings → Calendar's length and alerts.
    fn new_event(&self) -> NewEvent {
        let prefs = self.0.state::<PrefsState>().get();
        NewEvent {
            minutes: i64::from(prefs.event_minutes),
            alert: prefs.event_alert.map(i64::from),
            all_day_alert: prefs.all_day_alert.map(i64::from),
        }
    }

    fn zone(&self, kind: AccountKind) -> OwnZone {
        crate::calendar::zone(kind)
    }

    fn mail_changed(&self) {
        let _ = self.0.emit("mailbox-changed", ());
    }

    fn calendar_changed(&self) {
        let _ = self.0.emit("calendar-changed", ());
    }

    /// Settings → Connections.
    fn apps(&self) -> Vec<ConnectedApp> {
        self.0.state::<Connections>().apps()
    }

    async fn ask_app(&self, call: &AppCall) -> Result<AppAnswer, String> {
        connections::run(&self.0, call).await
    }
}

/// Asks the assistant, in chat `session` or a new one, about `text`,
/// `files` or both, and returns the chat's id at once; the answer arrives
/// on `on_event`.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn assistant_send(
    app: AppHandle,
    ai: State<'_, AiState>,
    state: State<'_, AssistantState>,
    mailbox: State<'_, Mailbox>,
    session: Option<String>,
    text: String,
    files: Vec<Attach>,
    screen: Option<Screen>,
    on_event: Channel<AssistantEvent>,
) -> Result<Option<String>, String> {
    if text.trim().is_empty() && files.is_empty() {
        return Err("Type a question first.".into());
    }
    if !mailbox.live() {
        let _ = on_event.send(AssistantEvent::NotConfigured {
            message:
                "The assistant works with your own email. Add an account in Settings → Accounts."
                    .into(),
        });
        return Ok(None);
    }
    let (client, key) = match ai.client(true) {
        Ok(ready) => ready,
        Err(Unready::NotConfigured(message) | Unready::Failed(message)) => {
            let _ = on_event.send(AssistantEvent::NotConfigured { message });
            return Ok(None);
        }
    };
    connections::refresh(&app).await;
    let question = Question {
        session,
        text,
        files,
        screen: screen.unwrap_or_default(),
        zone: None,
    };
    let emit = move |event| {
        let _ = on_event.send(event);
    };
    let asked = state.0.ask(Desktop(app), client, key, question, emit);
    asked.await.map(Some)
}

/// Stops the answer being written; returns it as it stands, once an
/// approved change being made is done.
#[tauri::command]
pub async fn assistant_stop(
    state: State<'_, AssistantState>,
    session: String,
) -> Result<Option<Answer>, String> {
    Ok(state.0.stop(&session).await)
}

/// Approves or skips a card waiting in chat `session`.
#[tauri::command]
pub fn assistant_decide(
    state: State<'_, AssistantState>,
    session: String,
    card: String,
    approve: bool,
) -> Result<(), String> {
    state.0.decide(&session, &card, approve)
}

/// Saved chats, newest first.
#[tauri::command]
pub fn assistant_sessions(state: State<'_, AssistantState>) -> Vec<SessionInfo> {
    state.0.sessions()
}

/// A saved chat, to show again. One that was cut off shows as stopped.
#[tauri::command]
pub fn assistant_session(
    state: State<'_, AssistantState>,
    id: String,
) -> Result<SessionView, String> {
    state.0.session(&id)
}

#[tauri::command]
pub async fn assistant_delete_session(
    state: State<'_, AssistantState>,
    id: String,
) -> Result<(), String> {
    state.0.delete(&id).await
}
