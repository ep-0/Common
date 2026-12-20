//! A reply that took its time and ended while its page was not in sight: the status bar says so, once. One waits for a
//! quick reply where it is written, and nothing needs to be said about it.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use cb_types::{DialogueEvent, DialogueId, NoticeLevel, TurnId, TurnStatus};
use gpui_kit::{Context, SharedString};

use super::{Screen, Tab, Workspace};

/// A reply that took so long is not one that was waited for.
const LONG: Duration = Duration::from_secs(20);
/// The title is shown up to this many characters.
const SHOWN: usize = 40;

/// The replies that are being written, and since when.
#[derive(Default)]
pub(super) struct Replies(HashMap<TurnId, Instant>);

impl Workspace {
    pub(super) fn follow_replies(&mut self, ev: &DialogueEvent, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        match ev {
            DialogueEvent::Working { turn, now: w, .. } => {
                let since = now.checked_sub(Duration::from_millis(w.elapsed_ms.into())).unwrap_or(now);
                self.replies.0.entry(*turn).or_insert(since);
            }
            DialogueEvent::TurnFinished { dialogue, turn, status, .. } => {
                let Some(since) = self.replies.0.remove(turn) else { return };
                if now.saturating_duration_since(since) >= LONG {
                    self.reply_ended(*dialogue, *status, cx);
                }
            }
            _ => {}
        }
    }

    fn reply_ended(&mut self, dialogue: DialogueId, status: TurnStatus, cx: &mut Context<Self>) {
        let is_it = |t: &Tab| t.screen == Screen::Dialogue { id: Some(dialogue) };
        if self.tabs.iter().any(|t| is_it(t) && self.in_sight(t.id())) {
            return;
        }
        let Some(title) = self.title_of(dialogue) else { return };
        let title = match title.char_indices().nth(SHOWN) {
            Some((end, _)) => format!("{}…", title[..end].trim_end()),
            None => title.to_string(),
        };
        match status {
            // Good news does not take the place of what went wrong, and does not disturb who wants to see only the page.
            TurnStatus::Complete if self.has_trouble() || self.in_focus_mode() => {}
            TurnStatus::Complete => {
                self.tell(format!("The answer in \u{201c}{title}\u{201d} is there."), NoticeLevel::Info, cx);
            }
            TurnStatus::Failed | TurnStatus::Partial => {
                self.tell(format!("The answer in \u{201c}{title}\u{201d} could not be finished."), NoticeLevel::Warning, cx);
            }
            // Somebody stopped it.
            _ => {}
        }
    }

    fn has_trouble(&self) -> bool {
        self.notice.as_ref().is_some_and(|(_, level)| matches!(level, NoticeLevel::Warning | NoticeLevel::Error))
    }

    fn title_of(&self, dialogue: DialogueId) -> Option<SharedString> {
        let open = self.tabs.iter().find(|t| matches!(t.screen, Screen::Dialogue { id: Some(id) } if id == dialogue));
        let listed = || self.recent_dialogues.iter().find(|(id, _)| *id == dialogue).map(|(_, title)| title.clone());
        open.map(|t| t.title.clone()).or_else(listed)
    }
}
