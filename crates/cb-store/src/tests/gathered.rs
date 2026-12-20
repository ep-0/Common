//! What bears on a question: verdicts are kept, and the person has the last word.

use cb_types::{DeleteMode, EntryId, EntryKind, TextAuthor};

use super::{add, capture, count, store};
use crate::Store;

async fn question(s: &Store, text: &str) -> EntryId {
    s.entries().create(capture(text), EntryKind::Question, "Promises".into()).await.expect("create").id
}

async fn gathered(s: &Store, q: EntryId) -> Vec<EntryId> {
    s.entries().gathered(q).await.expect("gathered").into_iter().map(|e| e.id).collect()
}

async fn not_judged(s: &Store, q: EntryId, near: &[EntryId]) -> Vec<EntryId> {
    let (version, _) = s.entries().wording(q).await.expect("wording").expect("there");
    let new = s.entries().not_judged(q, version, near.to_vec(), 10).await.expect("not judged");
    new.into_iter().map(|e| e.id).collect()
}

#[tokio::test]
async fn verdicts_are_kept_until_the_question_changes() {
    let (s, _dir) = store();
    let q = question(&s, "Must a promise be kept?").await;
    let other = question(&s, "Is a promise a debt?").await;
    let (a, b, n) = (add(&s, "Trust needs it.").await.id, add(&s, "He broke one.").await.id, add(&s, "Promising weather.").await.id);
    let near = [other, q, a, b, n, a];
    assert_eq!(not_judged(&s, q, &near).await, [a, b, n], "no question, and each once");
    s.entries().put_judged(q, 1, vec![(a, 1), (b, 2), (n, 0)]).await.expect("judged");
    assert_eq!(gathered(&s, q).await, [b, a], "the best first");
    assert!(not_judged(&s, q, &near).await.is_empty(), "not asked again, also where it was no");
    assert!(gathered(&s, other).await.is_empty());

    s.entries().add_original(q, "Must a promise to the dead be kept?".into(), TextAuthor::User).await.expect("changed");
    assert_eq!(s.entries().wording(q).await.expect("wording").expect("there").0, 2);
    assert_eq!(gathered(&s, q).await, [b, a], "what was found stays until it is judged anew");
    assert_eq!(not_judged(&s, q, &[n]).await, [b, a, n]);
    s.entries().put_judged(q, 2, vec![(b, 0), (a, 1), (n, 2)]).await.expect("judged");
    assert_eq!(gathered(&s, q).await, [n, a]);
}

#[tokio::test]
async fn what_the_person_says_stays() {
    let (s, _dir) = store();
    let q = question(&s, "Must a promise be kept?").await;
    let (a, b, n) = (add(&s, "Trust needs it.").await.id, add(&s, "He broke one.").await.id, add(&s, "By hand.").await.id);
    s.entries().put_judged(q, 1, vec![(a, 2), (b, 1)]).await.expect("judged");
    s.entries().leave_out(q, a, true).await.expect("left out");
    s.entries().put_to(q, n).await.expect("put there");
    assert_eq!(gathered(&s, q).await, [n, b], "the person's own first");

    s.entries().add_original(q, "Must every promise be kept?".into(), TextAuthor::User).await.expect("changed");
    assert_eq!(not_judged(&s, q, &[a, b, n]).await, [b], "nobody is asked about what the person decided");
    s.entries().put_judged(q, 2, vec![(a, 2), (b, 1), (n, 0)]).await.expect("judged");
    assert_eq!(gathered(&s, q).await, [n, b]);
    s.entries().leave_out(q, a, false).await.expect("undone");
    assert_eq!(gathered(&s, q).await, [n, a, b]);
    s.entries().leave_out(q, n, true).await.expect("left out");
    s.entries().put_to(q, n).await.expect("and in again");
    assert_eq!(gathered(&s, q).await, [n, a, b]);
    assert!(s.entries().put_to(q, q).await.is_err(), "not itself");
}

#[tokio::test]
async fn the_trash_and_the_archive_are_not_shown_and_deleting_for_good_forgets() {
    let (s, _dir) = store();
    let q = question(&s, "Must a promise be kept?").await;
    let (a, b, n) = (add(&s, "Trust needs it.").await.id, add(&s, "He broke one.").await.id, add(&s, "New.").await.id);
    s.entries().put_judged(q, 1, vec![(a, 2)]).await.expect("judged");
    s.entries().put_to(q, b).await.expect("put there");
    for (id, how) in [(a, DeleteMode::SoftDelete), (b, DeleteMode::Archive), (n, DeleteMode::SoftDelete)] {
        s.entries().delete(id, how).await.expect("away");
    }
    assert!(gathered(&s, q).await.is_empty());
    assert!(not_judged(&s, q, &[a, b, n]).await.is_empty());
    s.entries().delete(a, DeleteMode::Restore).await.expect("back");
    assert_eq!(gathered(&s, q).await, [a]);
    s.entries().delete(a, DeleteMode::SoftDelete).await.expect("away");
    s.entries().purge(vec![a]).await.expect("gone");
    s.entries().put_judged(q, 1, vec![(a, 2)]).await.expect("a verdict that comes too late is no error");
    assert_eq!(count(&s, "gathered").await, 1);
    s.entries().delete(q, DeleteMode::SoftDelete).await.expect("away");
    s.entries().purge(vec![q]).await.expect("gone");
    assert_eq!(count(&s, "gathered").await, 0);
}

#[tokio::test]
async fn a_merged_note_still_bears_on_the_question() {
    let (s, _dir) = store();
    let q = question(&s, "Must a promise be kept?").await;
    let (a, twin) = (add(&s, "Trust needs it.").await.id, add(&s, "Trust needs it!").await.id);
    s.entries().put_to(q, twin).await.expect("put there");
    s.entries().merge(a, twin).await.expect("merged");
    assert_eq!(gathered(&s, q).await, [a]);
}
