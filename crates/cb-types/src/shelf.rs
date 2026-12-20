//! The essays and their folders. A folder here is a folder on disk inside the essays folder, so Explorer and the app show
//! the same thing.

use std::cmp::Ordering;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::title::{is_device_name, is_forbidden_in_names};
use crate::{DocId, Timestamp};

/// Folders come parents first, in natural order among their siblings. What is in the trash is not here.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shelf {
    pub root: PathBuf,
    pub folders: Vec<ShelfFolder>,
    pub essays: Vec<ShelfEssay>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShelfFolder {
    pub path: PathBuf,
    pub name: String,
    /// Its place in `Shelf::folders`; `None` at the top level.
    pub parent: Option<u32>,
    /// It holds files, but no essay at any depth.
    pub only_other_files: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShelfEssay {
    pub id: DocId,
    pub title: String,
    pub path: PathBuf,
    /// Its place in `Shelf::folders`; `None` for one that is in no folder, or outside the essays folder.
    pub folder: Option<u32>,
    /// Its file is there, or it is in a folder that could not be read.
    pub exists: bool,
}

/// What a folder holds at any depth, hidden files included.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FolderContents {
    pub folders: u32,
    pub essays: u32,
    pub others: u32,
}

/// Longest name of a folder, in characters.
const MAX_FOLDER_NAME: usize = 100;

/// The name a folder gets when a person types `name`: without spaces around it and dots at its end, which Windows drops.
/// Otherwise the sentence that tells them why it can't have that name.
pub fn folder_name(name: &str) -> Result<String, String> {
    let name: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let name = name.trim().trim_end_matches(['.', ' ']);
    if name.is_empty() {
        Err("A folder needs a name.".to_owned())
    } else if name.starts_with('.') {
        Err("A folder name can't start with a dot.".to_owned())
    } else if name.chars().any(is_forbidden_in_names) {
        Err("A folder name can't contain \\ / : * ? \" < > |".to_owned())
    } else if is_device_name(name) {
        Err(format!("Windows does not allow the name \u{201c}{name}\u{201d}. Choose another."))
    } else if name.chars().count() > MAX_FOLDER_NAME {
        Err(format!("A folder name can have at most {MAX_FOLDER_NAME} characters."))
    } else {
        Ok(name.to_owned())
    }
}

/// "Chapter 2" before "Chapter 10"; without case.
#[must_use]
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    fn parts(s: &str) -> Vec<(u128, String)> {
        let mut out: Vec<(u128, String)> = Vec::new();
        let mut rest = s;
        while let Some(first) = rest.chars().next() {
            let digits = first.is_ascii_digit();
            let end = rest.find(|c: char| c.is_ascii_digit() != digits).unwrap_or(rest.len());
            let (part, after) = rest.split_at(end);
            // Letters stand after every number, as they do in Explorer.
            out.push(match part.parse::<u128>() {
                Ok(n) if digits && n < u128::MAX => (n, String::new()),
                _ => (u128::MAX, part.to_lowercase()),
            });
            rest = after;
        }
        out
    }
    parts(a).cmp(&parts(b)).then_with(|| a.cmp(b))
}

impl DocId {
    /// An id as old as the file it is for, so that essays found on disk don't stand above the newest ones.
    #[must_use]
    pub fn made_at(at: Timestamp) -> Self {
        let (s, ns) = (u64::try_from(at.as_second()).unwrap_or(0), u32::try_from(at.subsec_nanosecond()).unwrap_or(0));
        Self(uuid::Uuid::new_v7(uuid::Timestamp::from_unix(uuid::NoContext, s, ns)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_count_as_numbers() {
        let mut names = ["Chapter 10", "chapter 2", "Appendix", "Chapter 2b", "12 ideas", "2 ideas", "Über uns"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(names, ["2 ideas", "12 ideas", "Appendix", "chapter 2", "Chapter 2b", "Chapter 10", "Über uns"]);
        assert_eq!(natural_cmp("a", "a"), Ordering::Equal);
        assert_ne!(natural_cmp("A", "a"), Ordering::Equal, "two names are never the same place");
    }

    #[test]
    fn a_folder_has_a_name_that_windows_and_the_list_can_show() {
        assert_eq!(folder_name("  Book: one. ").expect_err("a colon"), folder_name("a/b").expect_err("a slash"));
        assert_eq!(folder_name(" On time. . ").as_deref(), Ok("On time"));
        assert_eq!(folder_name("v1.2").as_deref(), Ok("v1.2"));
        for bad in ["", " ", "..", ". .", ".trash", ".Git", "con", "LPT9.txt", "what?", &"x".repeat(101)] {
            assert!(folder_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn an_old_file_gets_an_old_id() {
        let (old, new) = (DocId::made_at("2020-01-01T00:00:00Z".parse().expect("time")), DocId::new());
        assert!(old < new);
        assert_ne!(DocId::made_at(Timestamp::UNIX_EPOCH), DocId::made_at(Timestamp::UNIX_EPOCH));
    }
}
