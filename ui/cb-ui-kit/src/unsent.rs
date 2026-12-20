//! What was typed in dialogues and neither sent nor kept. A page that closes leaves it here, its dialogue takes it when
//! it is opened again, and the session has all of it, with what stands in the open pages (`workspace/session.rs`).

use std::rc::Rc;

use cb_types::{DialogueId, TrashRef, Unsent};
use gpui_kit::{AnyView, App, Global};

#[derive(Default)]
struct Waiting {
    /// Of dialogues that are not open. What was left last is at the end.
    left: Vec<Unsent>,
    /// Messages that are being sent, until it is known whether they went out.
    on_the_way: Vec<(OnTheWay, Unsent)>,
    sent: usize,
}
impl Global for Waiting {}

/// A message that is being sent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OnTheWay(usize);

#[derive(Clone)]
struct Reader(Rc<dyn Fn(&AnyView, &App) -> Option<Unsent>>);
impl Global for Reader {}

/// Tells the workspace how to ask a page what would be lost with it; registered by cb-ui-screens.
pub fn set_reader(cx: &mut App, f: impl Fn(&AnyView, &App) -> Option<Unsent> + 'static) {
    cx.set_global(Reader(Rc::new(f)));
}

/// What would be lost with this page.
pub(crate) fn of_page(page: &AnyView, cx: &App) -> Option<Unsent> {
    (cx.try_global::<Reader>()?.0)(page, cx).filter(|u| !u.is_empty())
}

/// All that waits, and what stands in these pages. [`take`] gives a new dialogue what is last here, so the page that is
/// made first at the next start comes last.
pub(crate) fn all<'a>(pages: impl DoubleEndedIterator<Item = &'a AnyView>, cx: &App) -> Vec<Unsent> {
    let waiting = cx.try_global::<Waiting>();
    let left = waiting.iter().flat_map(|w| w.left.iter().chain(w.on_the_way.iter().map(|(_, u)| u))).cloned();
    left.filter(|u| !u.is_empty()).chain(pages.rev().filter_map(|p| of_page(p, cx))).collect()
}

/// What was left when the app was last used.
pub(crate) fn bring_back(last: Vec<Unsent>, cx: &mut App) {
    cx.default_global::<Waiting>().left.splice(0..0, last);
}

/// Leaves this for the next time the dialogue is open.
pub fn leave(unsent: Unsent, cx: &mut App) {
    if !unsent.is_empty() {
        cx.default_global::<Waiting>().left.push(unsent);
    }
}

/// What waits for this dialogue. One that has not begun gets what was left last by such a one.
pub fn take(dialogue: Option<DialogueId>, cx: &mut App) -> Unsent {
    let left = &mut cx.default_global::<Waiting>().left;
    let mut all = Unsent { dialogue, ..Unsent::default() };
    if dialogue.is_none() {
        return left.iter().rposition(|u| u.dialogue.is_none()).map_or(all, |ix| left.remove(ix));
    }
    for u in left.extract_if(.., |u| u.dialogue == dialogue) {
        if !all.text.is_empty() && !u.text.is_empty() {
            all.text.push_str("\n\n");
        }
        all.text.push_str(&u.text);
        all.points.extend(u.points);
    }
    all
}

/// `text` leaves its page and is being sent.
pub fn send(dialogue: Option<DialogueId>, text: &str, cx: &mut App) -> OnTheWay {
    let waiting = cx.default_global::<Waiting>();
    waiting.sent += 1;
    let sent = OnTheWay(waiting.sent);
    waiting.on_the_way.push((sent, Unsent { dialogue, text: text.to_owned(), points: Vec::new() }));
    sent
}

/// The message went out, or its page has it back. Where neither is so, `lost`, it waits with the rest.
pub fn arrived(sent: OnTheWay, lost: bool, cx: &mut App) {
    let waiting = cx.default_global::<Waiting>();
    let Some(ix) = waiting.on_the_way.iter().position(|(s, _)| *s == sent) else { return };
    let (_, unsent) = waiting.on_the_way.remove(ix);
    if lost {
        leave(unsent, cx);
    }
}

/// These points became notes after the page was closed.
pub fn kept(dialogue: DialogueId, texts: &[String], cx: &mut App) {
    let left = &mut cx.default_global::<Waiting>().left;
    for u in left.iter_mut().filter(|u| u.dialogue == Some(dialogue)) {
        u.points.retain(|p| !texts.contains(&p.text));
    }
    left.retain(|u| !u.is_empty());
}

/// These were deleted for good, and what was typed in them goes too.
pub fn forget(gone: Vec<TrashRef>, cx: &mut App) {
    // After pages that were let go of just now, which still leave something here.
    cx.defer(move |cx| {
        let is_gone = |u: &Unsent| u.dialogue.is_some_and(|id| gone.contains(&TrashRef::Dialogue(id)));
        cx.default_global::<Waiting>().left.retain(|u| !is_gone(u));
    });
}
