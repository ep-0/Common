//! One earlier note a day to come back to, for the page that is shown when nothing is open. It stays the same until
//! midnight, and one the person sent away does not come back that day.

use std::time::Duration;

use cb_api::CoreError;
use cb_types::{EarlierNote, EntryId, Timestamp};
use serde::{Deserialize, Serialize};

use crate::api::{Ce as _, Core};

/// Where the note of the day is remembered (`app_meta`).
const KEY: &str = "earlier_note";
/// A note is worth coming back to after two weeks.
const OLD: Duration = Duration::from_secs(14 * 86_400);
/// Usually it is the note not seen for the longest time; now and then another one of these.
const AMONG: u32 = 12;
const FAILED: &str = "Could not look for an earlier note";

#[derive(Serialize, Deserialize)]
struct Chosen {
    /// The date here, not in Greenwich.
    day: String,
    note: EntryId,
    hidden: bool,
}

fn day() -> String {
    Timestamp::now().to_zoned_datetime(jiff::tz::TimeZone::system()).date().to_string()
}

/// What was chosen for today.
async fn chosen(c: &Core) -> Result<Option<Chosen>, CoreError> {
    let kept = c.store.meta().get(KEY.into()).await.ce(FAILED)?;
    Ok(kept.and_then(|k| serde_json::from_str::<Chosen>(&k).ok()).filter(|k| k.day == day()))
}

async fn choose(c: &Core, note: EntryId, hidden: bool) -> Result<(), CoreError> {
    let chosen = serde_json::to_string(&Chosen { day: day(), note, hidden }).ce(FAILED)?;
    c.store.meta().set(KEY.into(), chosen).await.ce(FAILED)
}

/// Today's note, or `another` one, whatever there is today.
pub(crate) async fn note(c: &Core, another: bool) -> Result<Option<EarlierNote>, CoreError> {
    // Two pages that ask at once get the same note.
    let _one_by_one = c.earlier.lock().await;
    let today = chosen(c).await?;
    match &today {
        Some(t) if !another && t.hidden => return Ok(None),
        Some(t) if !another => {
            // Unless it was deleted meanwhile.
            if let Some(note) = c.store.entries().as_earlier(t.note).await.ce(FAILED)? {
                return Ok(Some(note));
            }
        }
        _ => {}
    }
    let before = Timestamp::now() - OLD;
    let notes = c.store.entries().unseen_longest(before, today.map(|t| t.note), AMONG).await.ce(FAILED)?;
    let note = pick(notes, uuid::Uuid::now_v7().as_u128() as u64);
    if let Some(note) = &note {
        if !another {
            choose(c, note.id, false).await?;
        }
        // So that the next one is another, also when nobody opens this one.
        c.store.entries().touch_seen(note.id).await.ce(FAILED)?;
    }
    Ok(note)
}

/// The first one two times out of three, or any of them.
fn pick(mut notes: Vec<EarlierNote>, chance: u64) -> Option<EarlierNote> {
    if notes.is_empty() {
        return None;
    }
    let ix = if chance % 3 == 0 { (chance / 3) as usize % notes.len() } else { 0 };
    Some(notes.swap_remove(ix))
}

/// No note of the day any more until tomorrow.
pub(crate) async fn hide(c: &Core) -> Result<(), CoreError> {
    let _one_by_one = c.earlier.lock().await;
    match chosen(c).await? {
        Some(t) => choose(c, t.note, true).await,
        None => Ok(()),
    }
}
