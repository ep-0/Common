//! Backups as the screens show them: one copy of the notes, dialogues, settings and essays each.

use std::path::PathBuf;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

/// Why a backup was made, which also decides how long it is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackupKind {
    /// Made by the app once a day.
    Daily,
    /// "Back up now".
    ByHand,
    /// What was there when an older backup was restored.
    BeforeRestore,
    /// Notes only, made before a new version of the app changed how they are stored.
    BeforeUpdate,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupView {
    /// Its name in the backups folder.
    pub id: String,
    pub kind: BackupKind,
    pub taken_at: Timestamp,
    /// The essays are in it too.
    pub essays: bool,
}

/// What the last restore did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Restored {
    /// When the backup was made.
    pub from: Timestamp,
    /// When it was restored.
    pub at: Timestamp,
    /// Essays that were gone and are back.
    pub essays_back: u32,
    /// Essays that have changed since: the older version was put beside each.
    pub essays_beside: u32,
    /// Essays that could not be written back.
    pub essays_failed: u32,
}

/// Everything the Backups page shows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Backups {
    /// Newest first.
    pub list: Vec<BackupView>,
    pub folder: PathBuf,
    /// Why the last one could not be made, in a sentence.
    pub problem: Option<String>,
    /// The backup (its id) that is restored when the app starts next.
    pub pending: Option<String>,
    pub restored: Option<Restored>,
}

/// What was added from an older copy of the notes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BroughtIn {
    pub notes: u64,
    pub dialogues: u64,
}

/// A time as people say it, on this PC's clock: "today, 14:30", "yesterday, 09:05", "Tuesday, December 15, 14:30".
/// Starts with a capital letter only where English always has one.
#[must_use]
pub fn moment(at: Timestamp, now: Timestamp) -> String {
    moment_in(at, now, TimeZone::system())
}

fn moment_in(at: Timestamp, now: Timestamp, zone: TimeZone) -> String {
    let (at, now) = (at.to_zoned_datetime(zone.clone()), now.to_zoned_datetime(zone));
    let time = at.strftime("%H:%M");
    let days = at.date().until(now.date()).map_or(i32::MAX, |span| span.get_days());
    match days {
        0 => format!("today, {time}"),
        1 => format!("yesterday, {time}"),
        _ if at.year() == now.year() => format!("{} {}, {time}", at.strftime("%A, %B"), at.day()),
        _ => format!("{} {}, {}, {time}", at.strftime("%B"), at.day(), at.year()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_said_as_people_say_them() {
        let zone = TimeZone::fixed(jiff::tz::offset(1));
        let say = |at: &str| {
            moment_in(at.parse().expect("time"), "2026-12-18T12:00:00Z".parse().expect("now"), zone.clone())
        };
        assert_eq!(say("2026-12-18T08:05:00Z"), "today, 09:05");
        // The day changes at midnight here, not in Greenwich.
        assert_eq!(say("2026-12-17T23:30:00Z"), "today, 00:30");
        assert_eq!(say("2026-12-17T22:30:00Z"), "yesterday, 23:30");
        assert_eq!(say("2026-12-05T13:30:00Z"), "Saturday, December 5, 14:30");
        assert_eq!(say("2025-12-31T11:00:00Z"), "December 31, 2025, 12:00");
    }
}
