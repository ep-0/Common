//! Earlier versions of an essay: why each was kept, which of them may go, and how their times are said. And the passages
//! put aside with an essay.

use std::collections::HashSet;

use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

use crate::ids::{CuttingId, DocId, Timestamp};

/// A passage taken out of an essay and kept with it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cutting {
    pub id: CuttingId,
    pub doc: DocId,
    /// Markdown.
    pub text: String,
    pub created_at: Timestamp,
}

/// Why a version was kept (`SnapshotMeta::reason`).
pub mod kept {
    /// The person saved it with Ctrl+S.
    pub const SAVED: &str = "save";
    pub const MANUAL: &str = "manual";
    /// As it was when the essay was opened, before it was changed.
    pub const OPENED: &str = "open";
    /// Now and then while writing.
    pub const WRITING: &str = "auto";
    pub const CLOSED: &str = "close";
    pub const BEFORE_RESTORE: &str = "restore";
    /// What another program wrote in the file.
    pub const ELSEWHERE: &str = "elsewhere";
    /// What was in the editor when another program had written the file.
    pub const OURS: &str = "ours";
    /// Text from before a crash that had not been saved.
    pub const UNSAVED: &str = "unsaved";

    /// Whether nobody asked for it and nothing happened that makes it worth more than the others: these are thinned out.
    #[must_use]
    pub fn is_automatic(reason: &str) -> bool {
        matches!(reason, OPENED | WRITING | CLOSED | "autosave")
    }

    /// What to say of a version beside its time, where that helps to find the one that is looked for.
    #[must_use]
    pub fn note(reason: &str) -> Option<&'static str> {
        match reason {
            BEFORE_RESTORE => Some("Before you restored an older version"),
            ELSEWHERE => Some("Changed in another program"),
            OURS => Some(concat!("Your text in ", crate::app_name!())),
            UNSAVED => Some("Had not been saved"),
            _ => None,
        }
    }
}

/// How long every version is kept, and then one a day. After that it is one a week.
const ALL_DAYS: i64 = 2;
const DAILY_DAYS: i64 = 92;

/// Which of these automatic versions may go: all of the last two days stay, then the last one of each day for three
/// months, and the last one of each week after that.
#[must_use]
pub fn thin_out(automatic: &[(i64, Timestamp)], now: Timestamp, zone: &TimeZone) -> Vec<i64> {
    let mut newest_first = automatic.to_vec();
    newest_first.sort_by_key(|(id, at)| std::cmp::Reverse((*at, *id)));
    let mut seen = HashSet::new();
    let goes = |(_, at): &(i64, Timestamp)| {
        let days = (now.as_second() - at.as_second()) / 86_400;
        if days < ALL_DAYS {
            return false;
        }
        let day = at.to_zoned_datetime(zone.clone()).date();
        let week = day.iso_week_date();
        let slot = if days < DAILY_DAYS {
            (i32::from(day.year()), i32::from(day.day_of_year()), false)
        } else {
            (i32::from(week.year()), i32::from(week.week()), true)
        };
        !seen.insert(slot)
    };
    newest_first.into_iter().filter(goes).map(|(id, _)| id).collect()
}

/// A time in a list of versions, on this PC's clock: "Today, 14:05", "Yesterday, 9:30", "12 December, 18:00".
#[must_use]
pub fn version_time(at: Timestamp, now: Timestamp) -> String {
    version_time_in(at, now, &TimeZone::system())
}

fn version_time_in(at: Timestamp, now: Timestamp, zone: &TimeZone) -> String {
    let (at, now) = (at.to_zoned_datetime(zone.clone()), now.to_zoned_datetime(zone.clone()));
    let time = format!("{}:{:02}", at.hour(), at.minute());
    match at.date().until(now.date()).map_or(i32::MAX, |span| span.get_days()) {
        0 => format!("Today, {time}"),
        1 => format!("Yesterday, {time}"),
        _ if at.year() == now.year() => format!("{} {}, {time}", at.day(), at.strftime("%B")),
        _ => format!("{} {} {}, {time}", at.day(), at.strftime("%B"), at.year()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Timestamp {
        s.parse().expect("a time")
    }

    #[test]
    fn older_versions_thin_out_and_the_last_of_each_day_and_week_stays() {
        let now = t("2026-12-19T12:00:00Z");
        let all = [
            (1, t("2026-07-06T09:00:00Z")), // a Monday
            (2, t("2026-07-08T09:00:00Z")),
            (3, t("2026-07-13T09:00:00Z")),
            (4, t("2026-12-10T09:00:00Z")),
            (5, t("2026-12-10T17:00:00Z")),
            (6, t("2026-12-11T09:00:00Z")),
            (7, t("2026-12-18T09:00:00Z")),
            (8, t("2026-12-18T09:20:00Z")),
            (9, t("2026-12-19T11:00:00Z")),
        ];
        assert_eq!(thin_out(&all, now, &TimeZone::UTC), [4, 1]);
        let left: Vec<_> = all.into_iter().filter(|(id, _)| ![4, 1].contains(id)).collect();
        assert!(thin_out(&left, now, &TimeZone::UTC).is_empty());
    }

    #[test]
    fn times_are_short_and_on_this_clock() {
        let zone = TimeZone::fixed(jiff::tz::offset(1));
        let say = |at: &str| version_time_in(t(at), t("2026-12-18T12:00:00Z"), &zone);
        assert_eq!(say("2026-12-18T13:05:00Z"), "Today, 14:05");
        assert_eq!(say("2026-12-17T23:30:00Z"), "Today, 0:30");
        assert_eq!(say("2026-12-17T08:30:00Z"), "Yesterday, 9:30");
        assert_eq!(say("2026-12-12T17:00:00Z"), "12 December, 18:00");
        assert_eq!(say("2025-12-12T17:00:00Z"), "12 December 2025, 18:00");
    }
}
