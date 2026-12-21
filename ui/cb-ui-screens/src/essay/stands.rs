//! What stands beside the essay while it is open: remarks, objections and the steps of its argument, each with the
//! passage it is about. The passage is followed through every change of the text; its words are stored again when the
//! essay is saved, so that it is found the next time.

use cb_richtext::edit::{Anchor, Editor};
use cb_richtext::{BlockId, Position, Selection};
use cb_types::{Beside, BesideId, BesideKind, CoreEvent, DocId, NoticeLevel, Quoted, Standing};
use cb_ui_kit::Workspace;
use cb_ui_richtext::RichTextView;
use gpui_kit::{App, Context, Entity, Subscription};

use super::EssayScreen;
use super::passages::Words;

/// How far from where its words were last a passage is looked for while the essay is open: far enough for Ctrl+Z to bring
/// it back, and not so far that another place with the same few words is taken for it.
const NEAR: usize = 200;

/// Where a passage is in the text that is open.
#[derive(Clone, Copy)]
pub(super) struct Place(Anchor, Anchor);

/// A passage by its words and its place.
pub(super) type About = (Quoted, Place);

impl Place {
    fn of(ed: &Editor, s: &Selection) -> Place {
        Place(ed.anchor_at(s.anchor), ed.anchor_at(s.head))
    }

    /// Nothing if all of it was deleted.
    pub(super) fn now(self, ed: &Editor) -> Option<Selection> {
        let (anchor, head) = (ed.resolve_anchor(self.0), ed.resolve_anchor(self.1));
        (anchor != head).then_some(Selection { anchor, head })
    }
}

pub struct Item {
    pub of: Beside,
    about: Option<Place>,
    answer: Option<Place>,
    /// Where the passage it is about was, if its words are gone.
    near: Option<BlockId>,
    /// Its passages were not looked for yet in the text that is open now.
    fresh: bool,
    /// The words of a passage are no longer those that are stored.
    changed: bool,
    /// Only their place is another one. That is stored when the essay is closed.
    moved: bool,
    /// It is on its way to the store, and was changed again since.
    sending: bool,
    again: bool,
    /// The store could not take it. It goes there again with the next save.
    failed: bool,
}

impl Item {
    fn new(of: Beside, about: Option<Place>, fresh: bool) -> Item {
        let (changed, moved, sending, again, failed) = (false, false, false, false, false);
        Item { of, about, answer: None, near: None, fresh, changed, moved, sending, again, failed }
    }
}

/// One of them as it is drawn.
pub struct Seen {
    pub of: Beside,
    /// Where the passage it is about is now, and the one that answers it.
    pub passage: Option<Selection>,
    pub answer: Option<Selection>,
    /// What it stands beside: the beginning of its passage, or of the paragraph its words were near to.
    pub beside: Option<Position>,
    /// It is the one that was deleted last.
    pub deleted: bool,
}

pub struct Stands {
    editor: Entity<RichTextView>,
    doc: Option<DocId>,
    pub items: Vec<Item>,
    /// The one deleted last, which keeps its place with "Undo" in it.
    pub deleted: Option<BesideId>,
    /// Kept before the essay had a file, or while it was being read.
    waiting: Vec<(BesideId, BesideKind, String, Option<About>)>,
    /// How often another text had taken the place of the whole one when the passages were looked for last.
    replaced: u64,
    /// So many changes are on their way to the store. What it says meanwhile is out of date.
    storing: usize,
    /// Something was changed in the store that was not read yet.
    behind: bool,
    _told: Subscription,
}

impl Stands {
    pub(super) fn new(editor: Entity<RichTextView>, cx: &mut Context<Self>) -> Self {
        let told = cb_ui_kit::events::subscribe(cx, |s: &mut Stands, ev, cx| {
            if let CoreEvent::BesideChanged(doc) = ev
                && s.doc == Some(*doc)
            {
                s.behind = true;
                s.catch_up(cx);
            }
        });
        Stands {
            editor,
            doc: None,
            items: Vec::new(),
            deleted: None,
            waiting: Vec::new(),
            replaced: 0,
            storing: 0,
            behind: false,
            _told: told,
        }
    }

    /// The essay has a file now.
    pub(super) fn belong_to(&mut self, doc: DocId, cx: &mut Context<Self>) {
        if self.doc.replace(doc) != Some(doc) {
            self.load(cx);
        }
        for (id, kind, text, about) in std::mem::take(&mut self.waiting) {
            self.add_as(id, kind, text, about, cx);
        }
    }

    fn catch_up(&mut self, cx: &mut Context<Self>) {
        if self.storing == 0 && self.behind {
            self.load(cx);
        }
    }

    /// Another text took the place of the one that was open.
    pub(super) fn text_replaced(&mut self, cx: &mut Context<Self>) {
        for item in &mut self.items {
            item.fresh = true;
        }
        self.follow(cx);
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = self.doc else { return };
        self.behind = false;
        let list = cb_ui_kit::core(cx).beside(doc);
        cx.spawn(async move |this, cx| {
            let Ok(list) = list.await else { return };
            this.update(cx, |s, cx| {
                if s.storing == 0 {
                    s.take(list, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Takes what the store has. Where the passages are, and their words until the essay is saved, is known better here.
    fn take(&mut self, list: Vec<Beside>, cx: &mut Context<Self>) {
        let mut before = std::mem::take(&mut self.items);
        let gone = self.deleted.and_then(|id| before.iter().position(|i| i.of.id == id)).map(|ix| before.swap_remove(ix));
        for of in list {
            let known = before.iter().position(|i| i.of.id == of.id).map(|ix| before.swap_remove(ix));
            let item = match known {
                // What the store could not take is newer.
                Some(known) if known.failed => known,
                Some(known) => {
                    let Beside { about, answer, .. } = known.of;
                    Item { of: Beside { about, answer, ..of }, ..known }
                }
                None => Item::new(of, None, true),
            };
            self.items.push(item);
        }
        self.items.extend(before.into_iter().filter(|i| i.failed));
        match gone.filter(|g| self.items.iter().all(|i| i.of.id != g.of.id)) {
            Some(gone) => self.items.push(gone),
            None => self.deleted = None,
        }
        self.sort();
        self.follow(cx);
    }

    fn sort(&mut self) {
        self.items.sort_by_key(|i| (i.of.place, i.of.created_at));
    }

    /// The text was changed or opened: looks where every passage is now.
    pub(super) fn follow(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if self.items.is_empty() {
            return;
        }
        let editor = self.editor.clone();
        let ed = &editor.read(cx).editor;
        let words = Words::of_all(&ed.doc);
        // An earlier version, or Ctrl+Z after one: the same place may be in another paragraph now.
        let replaced = std::mem::replace(&mut self.replaced, ed.times_replaced()) != ed.times_replaced();
        for item in &mut self.items {
            item.fresh |= replaced;
            let within = if std::mem::take(&mut item.fresh) { usize::MAX } else { NEAR };
            for (stored, place) in [(&mut item.of.about, &mut item.about), (&mut item.of.answer, &mut item.answer)] {
                let Some(stored) = stored else {
                    *place = None;
                    continue;
                };
                // Deleted words that Ctrl+Z brought back, or that were cut and put elsewhere, are found by what they were.
                let by_words = || words.find_quoted(stored, within).or_else(|| words.find_alone(stored));
                let now = place.filter(|_| within == NEAR).and_then(|p| p.now(ed)).or_else(by_words);
                *place = now.map(|s| Place::of(ed, &s));
                let Some(now) = now.and_then(|s| words.quoted(&s)) else { continue };
                // What is written right before a passage is no part of it.
                let (now, shorter) = words.without_new_beginning(now, stored);
                if let Some(shorter) = shorter {
                    *place = Some(Place::of(ed, &shorter));
                }
                item.changed |= now.words != stored.words;
                item.moved |= now.at != stored.at;
                *stored = now;
            }
            let gone = item.of.about.as_ref().filter(|_| item.about.is_none());
            item.near = gone.and_then(|q| words.block_at(q.at).or(ed.doc.blocks.last().map(|b| b.id)));
        }
    }

    /// The text is in its file: the passages are found by the words it has there.
    pub(super) fn store_words(&mut self, cx: &mut Context<Self>) {
        let changed: Vec<BesideId> = self.items.iter().filter(|i| i.changed || i.failed).map(|i| i.of.id).collect();
        for id in changed {
            self.store(id, cx);
        }
    }

    /// What the store does not have as it is now.
    fn not_stored(&self) -> Vec<Beside> {
        let not = |i: &&Item| i.changed || i.moved || i.again || i.failed;
        self.items.iter().filter(|i| Some(i.of.id) != self.deleted).filter(not).map(|i| i.of.clone()).collect()
    }

    /// Sends one to the store. What is changed while it is on its way follows it, so that the last version is there last.
    fn store(&mut self, id: BesideId, cx: &mut Context<Self>) {
        let Some(item) = self.items.iter_mut().find(|i| i.of.id == id) else { return };
        (item.changed, item.moved) = (false, false);
        if item.sending {
            item.again = true;
            return;
        }
        item.sending = true;
        let stored = cb_ui_kit::core(cx).keep_beside(item.of.clone());
        self.wait(Some(id), stored, cx);
    }

    /// Waits for a change of the one with this id, or for one that is shown only when the store has it.
    fn wait(&mut self, id: Option<BesideId>, stored: cb_api::Pending<()>, cx: &mut Context<Self>) {
        self.storing += 1;
        cx.spawn(async move |this, cx| {
            let stored = stored.await;
            this.update(cx, |s, cx| {
                s.storing -= 1;
                let item = id.and_then(|id| s.items.iter_mut().find(|i| i.of.id == id));
                // Told once, and not with every save that tries again.
                let mut known = false;
                let mut again = false;
                if let Some(item) = item {
                    item.sending = false;
                    again = std::mem::take(&mut item.again) && stored.is_ok();
                    known = std::mem::replace(&mut item.failed, stored.is_err());
                }
                if let Err(e) = stored {
                    s.behind |= id.is_none();
                    let said = format!("{}. {}", e.title, e.detail);
                    if let Some(ws) = Workspace::global(cx).filter(|_| !known) {
                        ws.update(cx, |ws, cx| ws.tell(said, NoticeLevel::Error, cx));
                    }
                }
                if let Some(id) = id.filter(|_| again) {
                    s.store(id, cx);
                }
                s.catch_up(cx);
            })
            .ok();
        })
        .detach();
    }

    /// Whether a change is on its way to the store.
    pub fn is_storing(&self) -> bool {
        self.storing > 0
    }

    pub fn get(&self, id: BesideId) -> Option<&Item> {
        self.items.iter().find(|i| i.of.id == id)
    }

    /// Those of one kind, in their order, with the one that was deleted last.
    pub fn of(&self, kind: BesideKind) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(move |i| i.of.kind == kind)
    }

    /// Keeps something new after the others of its kind.
    pub(super) fn add(
        &mut self,
        kind: BesideKind,
        text: String,
        about: Option<About>,
        cx: &mut Context<Self>,
    ) -> BesideId {
        let id = BesideId::new();
        self.add_as(id, kind, text, about, cx);
        id
    }

    /// The same with an id it was given before. If the essay has no file yet, it is kept as soon as it has one.
    pub(super) fn add_as(
        &mut self,
        id: BesideId,
        kind: BesideKind,
        text: String,
        about: Option<About>,
        cx: &mut Context<Self>,
    ) {
        // Stored already, when the window was about to close and then did not.
        if self.get(id).is_some() {
            return self.change(id, |b| b.text = text, cx);
        }
        let Some(doc) = self.doc else {
            self.waiting.push((id, kind, text, about));
            return;
        };
        let (quoted, about) = about.unzip();
        let of = Beside { id, ..Beside::new(doc, kind, text, quoted, self.next_place(kind)) };
        self.items.push(Item::new(of, about, false));
        self.sort();
        self.store(id, cx);
        // Where the passage is by now.
        self.follow(cx);
    }

    /// After the others of its kind.
    fn next_place(&self, kind: BesideKind) -> i64 {
        self.of(kind).map(|i| i.of.place + 1).max().unwrap_or(0)
    }

    /// Changes one in the list and in the store.
    pub fn change(&mut self, id: BesideId, change: impl FnOnce(&mut Beside), cx: &mut Context<Self>) {
        let Some(item) = self.items.iter_mut().find(|i| i.of.id == id) else { return };
        change(&mut item.of);
        self.store(id, cx);
        cx.notify();
    }

    /// Links it to a passage.
    pub fn join(&mut self, id: BesideId, to: Selection, cx: &mut Context<Self>) {
        let (quoted, place) = self.quote(&to, cx).unzip();
        if let Some(item) = self.items.iter_mut().find(|i| i.of.id == id) {
            item.about = place;
        }
        self.change(id, |b| b.about = quoted, cx);
    }

    /// Says what became of an objection, and where the essay answers it.
    pub fn settle(&mut self, id: BesideId, standing: Standing, at: Option<Selection>, cx: &mut Context<Self>) {
        let (quoted, place) = at.and_then(|s| self.quote(&s, cx)).unzip();
        if let Some(item) = self.items.iter_mut().find(|i| i.of.id == id) {
            item.answer = place;
        }
        self.change(id, |b| (b.standing, b.answer) = (standing, quoted), cx);
    }

    /// A passage by its words and its place. Not one in a footnote, which is no part of what is read.
    pub(super) fn quote(&self, s: &Selection, cx: &App) -> Option<About> {
        let ed = &self.editor.read(cx).editor;
        Some((Words::of_all(&ed.doc).quoted(s)?, Place::of(ed, s)))
    }

    /// Changes places with the one of its kind before or after it.
    pub fn shift(&mut self, id: BesideId, down: bool, cx: &mut Context<Self>) {
        let Some(kind) = self.get(id).map(|i| i.of.kind) else { return };
        let deleted = self.deleted;
        let all: Vec<(BesideId, i64)> =
            self.of(kind).filter(|i| Some(i.of.id) != deleted).map(|i| (i.of.id, i.of.place)).collect();
        let Some(ix) = all.iter().position(|(other, _)| *other == id) else { return };
        let Some(with) = (if down { all.get(ix + 1) } else { ix.checked_sub(1).and_then(|ix| all.get(ix)) }) else { return };
        let (from, to) = (all[ix].1, with.1);
        self.change(id, |b| b.place = to, cx);
        self.change(with.0, |b| b.place = from, cx);
        self.sort();
    }

    pub fn delete(&mut self, id: BesideId, cx: &mut Context<Self>) {
        let gone = cb_ui_kit::core(cx).delete_beside(id);
        // Another one deleted before it is gone for good now.
        if let Some(before) = self.deleted.replace(id).filter(|b| *b != id) {
            self.items.retain(|i| i.of.id != before);
        }
        self.wait(None, gone, cx);
        cx.notify();
    }

    pub fn undo_delete(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.deleted.take() else { return };
        let back = cb_ui_kit::core(cx).restore_beside(id);
        self.wait(None, back, cx);
        self.follow(cx);
    }

    /// The passage it is about, where it is now.
    pub fn passage(&self, id: BesideId, cx: &App) -> Option<Selection> {
        self.get(id)?.about?.now(&self.editor.read(cx).editor)
    }

    /// The passage that answers it.
    pub fn answer(&self, id: BesideId, cx: &App) -> Option<Selection> {
        self.get(id)?.answer?.now(&self.editor.read(cx).editor)
    }

    /// Those of one kind, to be drawn.
    pub fn seen(&self, kind: BesideKind, cx: &App) -> Vec<Seen> {
        let ed = &self.editor.read(cx).editor;
        let seen = self.of(kind).map(|i| {
            let passage = i.about.and_then(|p| p.now(ed));
            let near = i.near.filter(|b| ed.doc.block(*b).is_some()).map(|block| Position { block, offset: 0 });
            Seen {
                of: i.of.clone(),
                passage,
                answer: i.answer.and_then(|p| p.now(ed)),
                beside: passage.map(|s| s.anchor).or(near),
                deleted: self.deleted == Some(i.of.id),
            }
        });
        seen.collect()
    }
}

/// Something typed in a box that is still open: the id it has or will have, whether it is new, and what it is about.
pub(super) struct Typed {
    pub id: BesideId,
    pub kind: BesideKind,
    pub text: String,
    pub about: Option<Quoted>,
}

impl EssayScreen {
    /// Stores what is not in the store yet, also what is typed in a box and was not kept with Enter: the essay is being
    /// closed.
    pub(crate) fn store_beside_at_the_end(&self, cx: &App) -> Vec<cb_api::Pending<()>> {
        let stands = self.stands.read(cx);
        let mut last = stands.not_stored();
        for Typed { id, kind, text, about } in self.margin.read(cx).typed(cx).into_iter().chain(self.argument.read(cx).typed(cx)) {
            if let Some(of) = last.iter_mut().find(|of| of.id == id) {
                of.text = text;
            } else if let Some(there) = stands.get(id) {
                last.push(Beside { text, ..there.of.clone() });
            } else if let Some(doc) = stands.doc {
                last.push(Beside { id, ..Beside::new(doc, kind, text, about, stands.next_place(kind)) });
            }
        }
        let note = self.note_at_the_end(cx);
        last.into_iter().map(|of| cb_ui_kit::core(cx).keep_beside(of)).chain(note).collect()
    }
}
