//! What AI writes beside the chats: the composer's drafts and rewrites, and
//! summaries. Each is one request, whose text streams to the app as
//! `AiEvent`s.

mod compose;
mod email;
mod stream;
mod summary;

pub use compose::{
    ComposeAction, EMAIL_IS_CONTENT, QuickReply, ROLE, Reference, Relation, Rewrite, WRITING_RULES,
    compose_request,
};
pub use email::{Email, utc_date};
pub use stream::AiEvent;
pub use summary::{SummaryStyle, summary_request};
