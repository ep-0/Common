//! What was open when the app was last used (`session.json`).

use std::sync::PoisonError;

use cb_api::CoreError;
use cb_types::{DialogueId, DialogueQuery, DocId, SessionState, TabState, TurnRole, TurnStatus, Unsent};

use crate::api::{Ce as _, Core};

/// The last session without the pages that are gone: an essay whose file was deleted outside the app, or that is in the
/// trash, and a dialogue that is. Nobody needs to hear of them.
pub(crate) async fn last(c: &Core) -> SessionState {
    let mut session = c.settings_store.load_session().unwrap_or_else(|e| {
        tracing::warn!(%e, "could not read what was open");
        SessionState::default()
    });
    let mut there = Vec::new();
    for tab in &session.tabs {
        there.push(is_there(c, tab).await);
    }
    let mut there = there.into_iter();
    session.keep_tabs(|_| there.next().unwrap_or_default());
    session.unsent = not_said(c, session.unsent).await;
    session
}

/// Without the messages that went out after the session was written for the last time: nobody has to send them again.
async fn not_said(c: &Core, mut unsent: Vec<Unsent>) -> Vec<Unsent> {
    for u in &mut unsent {
        let id = match u.dialogue {
            Some(id) => Some(id),
            None => newest(c).await,
        };
        let Some(id) = id else { continue };
        let Ok(Some(d)) = c.store.dialogues().load(id).await else { continue };
        let mut said = d.turns.iter().map(|(t, _)| t).filter(|t| t.role == TurnRole::User && t.status != TurnStatus::Superseded);
        // What began the newest dialogue, or what was said last in its own.
        let last = if u.dialogue.is_some() { said.next_back() } else { said.next() };
        if let Some(t) = last {
            u.leave_out(&t.content);
        }
    }
    unsent.retain(|u| !u.is_empty());
    unsent
}

async fn newest(c: &Core) -> Option<DialogueId> {
    let q = DialogueQuery { text: None, include_archived: false, offset: 0, limit: 1 };
    c.store.dialogues().list(q).await.ok()?.items.first().map(|d| d.id)
}

async fn is_there(c: &Core, tab: &TabState) -> bool {
    match tab.kind.as_str() {
        TabState::ESSAY => {
            let Ok(doc) = tab.target.parse::<DocId>() else { return false };
            // One that was moved outside the app meanwhile is still the same essay.
            let _files = c.doc_files.lock().await;
            crate::essays::found(c, doc).await.is_ok_and(|m| !c.library.in_trash(&m.path) && m.path.is_file())
        }
        TabState::DIALOGUE if tab.target.is_empty() => true,
        TabState::DIALOGUE => {
            let Ok(id) = tab.target.parse::<DialogueId>() else { return false };
            matches!(c.store.dialogues().load(id).await, Ok(Some(d)) if d.deleted_at.is_none())
        }
        _ => true,
    }
}

/// Writes what is open now. An essay that got its file a moment ago is still known by its draft.
pub(crate) fn save(c: &Core, mut session: SessionState) -> Result<(), CoreError> {
    {
        let made = c.new_essays.lock().unwrap_or_else(PoisonError::into_inner);
        for tab in session.tabs.iter_mut().filter(|t| t.kind == TabState::ESSAY) {
            if let Some(doc) = tab.target.parse().ok().and_then(|draft: DocId| made.get(&draft)) {
                tab.target = doc.to_string();
            }
        }
    }
    c.settings_store.save_session(&session).ce("Couldn't remember what is open")
}
