//! What is open, kept for the next start: the tabs, the one in front, the place in each text, the sidebar, and what was
//! typed in dialogues and not sent.

use cb_types::links::own_address;
use cb_types::youtube::is_youtube_id;
use cb_types::{SessionState, TabState};

use super::*;

/// How long a change waits for others before what is open is written.
const SETTLED: Duration = Duration::from_secs(1);

/// Where someone is in a page, as the page tells it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    /// What an essay without a file of its own is called until it has one.
    pub draft: Option<DocId>,
    pub caret: usize,
    pub scrolled: f32,
}

#[derive(Clone)]
struct PlaceReader(Rc<dyn Fn(&AnyView, &App) -> Place>);
impl Global for PlaceReader {}

/// Tells the workspace how to ask a page where someone is in it; registered by cb-ui-screens.
pub fn set_place_reader(cx: &mut App, f: impl Fn(&AnyView, &App) -> Place + 'static) {
    cx.set_global(PlaceReader(Rc::new(f)));
}

fn screen_of(tab: &TabState) -> Option<Screen> {
    match tab.kind.as_str() {
        TabState::ESSAY => tab.target.parse().ok().map(|d| Screen::Essay { doc: Some(d) }),
        TabState::DIALOGUE if tab.target.is_empty() => Some(Screen::Dialogue { id: None }),
        TabState::DIALOGUE => tab.target.parse().ok().map(|d| Screen::Dialogue { id: Some(d) }),
        TabState::BOOK => Some(Screen::Book),
        TabState::SETTINGS => Some(Screen::Settings),
        TabState::LESSONS if tab.target.is_empty() => Some(Screen::Lessons { id: None }),
        TabState::LESSONS => tab.target.parse().ok().map(|id| Screen::Lessons { id: Some(id) }),
        TabState::READING => tab.target.parse().ok().map(|id| Screen::Reading { id }),
        TabState::VIDEO if !tab.target.is_empty() => Some(Screen::Video { path: PathBuf::from(&tab.target) }),
        TabState::YOUTUBE => {
            let (video, title) = tab.target.split_once(' ').unwrap_or((&tab.target, ""));
            let title = title.to_owned().into();
            is_youtube_id(video).then(|| Screen::YouTube { video: video.to_owned(), title })
        }
        TabState::WEB => {
            let (address, title) = tab.target.split_once(' ').unwrap_or((&tab.target, ""));
            let title = title.to_owned().into();
            let address = own_address(address).map(|a| a.url).filter(|url| url.starts_with("https://"))?;
            Some(Screen::Web { address, title })
        }
        _ => None,
    }
}

impl Workspace {
    /// A workspace with what was open when the app was last used, or the welcome page if that was nothing.
    pub fn reopening(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut ws = Self::with_nothing_open(window, cx);
        ws.reopening = true;
        ws.refresh_lists(cx);
        let last = crate::core(cx).session();
        cx.spawn_in(window, async move |this, cx| {
            let last = last.await.unwrap_or_default();
            this.update_in(cx, |ws, window, cx| ws.reopen(last, window, cx)).ok();
        })
        .detach();
        ws
    }

    fn reopen(&mut self, mut last: SessionState, window: &mut Window, cx: &mut Context<Self>) {
        self.reopening = false;
        self.sidebar_open = last.library_visible;
        self.essays_open = last.essays_open;
        self.dialogues_open = last.dialogues_open;
        // One that was set in the meantime counts more.
        last.doc_targets.append(&mut self.doc_targets);
        self.doc_targets = std::mem::take(&mut last.doc_targets);
        self.tree.open_again(std::mem::take(&mut last.folders_open));
        // Before the pages are made, which take it.
        crate::unsent::bring_back(std::mem::take(&mut last.unsent), cx);
        // What was asked for in the meantime, as the file given on the command line, stays in front.
        let front = self.page_in_use();
        let mut since = std::mem::take(&mut self.tabs);
        let mut known: Vec<Screen> = since.iter().map(|t| t.screen.clone()).collect();
        last.keep_tabs(|tab| {
            let Some(screen) = screen_of(tab) else { return false };
            let is_new = !known.iter().any(|s| s.same_tab(&screen));
            known.push(screen);
            is_new
        });
        self.sides.share = last.left_share;
        // The ones in front are made last, the one in use after the other: the newest essay is the one that notes are
        // inserted in.
        let mut order: Vec<usize> = (0..last.tabs.len()).collect();
        order.sort_by_key(|ix| (*ix == last.active, last.beside == Some(*ix)));
        let mut made: Vec<(usize, Tab)> = Vec::new();
        for ix in order {
            let state = &last.tabs[ix];
            let Some(screen) = screen_of(state) else { continue };
            let view = build(&screen, window, cx);
            let tab = Tab { right: state.right, ..Tab::new(screen, view, cx) };
            self.places.insert(tab.id(), (state.caret, state.scroll_y));
            self.listen_to(&tab, window, cx);
            made.push((ix, tab));
        }
        made.sort_by_key(|(ix, _)| *ix);
        let page = |ix: usize| made.get(ix).map(|(_, t)| (t.id(), t.right));
        let (in_use, beside) = (page(last.active), last.beside.and_then(page));
        since.iter_mut().for_each(|t| t.right = in_use.is_some_and(|(_, right)| right));
        self.beside = beside.map(|(view, _)| view);
        self.mru.extend(in_use.into_iter().chain(beside).map(|(view, _)| view));
        let front = front.or(in_use.map(|(view, _)| view));
        self.still_loading(made.iter().map(|(_, t)| t.id()).filter(|view| Some(*view) != front).collect(), cx);
        self.tabs = made.into_iter().map(|(_, tab)| tab).chain(since).collect();
        self.keep_sides(front);
        match self.active {
            Some(ix) => self.activate(ix, window, cx),
            None => self.open(Screen::Welcome, window, cx),
        }
        cx.notify();
    }

    /// Whether what was open last time is still being read. Until then no essay's word target is known.
    pub fn is_reopening(&self) -> bool {
        self.reopening
    }

    /// Where the page `view` was left, once: it asks when its text is there.
    pub fn take_place(&mut self, view: EntityId) -> Option<(usize, f32)> {
        self.places.remove(&view)
    }

    /// Quiet word target for an essay, if set.
    pub fn doc_target(&self, doc: DocId) -> Option<u32> {
        self.doc_targets.get(&doc).copied().filter(|n| *n > 0)
    }

    /// Sets or clears an essay's quiet word target and remembers it in the session.
    pub fn set_doc_target(&mut self, doc: DocId, target: Option<u32>, cx: &mut Context<Self>) {
        match target.filter(|n| *n > 0) {
            Some(n) => {
                self.doc_targets.insert(doc, n);
            }
            None => {
                self.doc_targets.remove(&doc);
            }
        }
        self.remember(cx);
        cx.notify();
    }

    fn session(&self, cx: &App) -> SessionState {
        let mut now = SessionState {
            library_visible: self.sidebar_open,
            essays_open: self.essays_open,
            dialogues_open: self.dialogues_open,
            folders_open: self.tree.to_remember(),
            doc_targets: self.doc_targets.clone(),
            ..SessionState::default()
        };
        let reader = cx.try_global::<PlaceReader>().cloned();
        // What is not opened again gets no kind.
        let nothing = || ("", String::new());
        for tab in &self.tabs {
            let mut place = reader.as_ref().map(|r| (r.0)(&tab.view.view, cx)).unwrap_or_default();
            // Its text is not there yet.
            if let Some((caret, scrolled)) = self.places.get(&tab.view.view.entity_id()) {
                (place.caret, place.scrolled) = (*caret, *scrolled);
            }
            let (kind, target) = match &tab.screen {
                Screen::Essay { doc } => match doc.or(place.draft) {
                    Some(doc) => (TabState::ESSAY, doc.to_string()),
                    None => nothing(),
                },
                Screen::Dialogue { id: Some(id) } => (TabState::DIALOGUE, id.to_string()),
                // Like an essay that was never begun, an empty one is not missed.
                Screen::Dialogue { id: None } if crate::unsent::of_page(&tab.view.view, cx).is_some() => {
                    (TabState::DIALOGUE, String::new())
                }
                Screen::Book => (TabState::BOOK, String::new()),
                Screen::Settings => (TabState::SETTINGS, String::new()),
                Screen::Lessons { id } => (TabState::LESSONS, id.map(|id| id.to_string()).unwrap_or_default()),
                Screen::Reading { id } => (TabState::READING, id.to_string()),
                Screen::Video { path } => (TabState::VIDEO, path.to_string_lossy().into_owned()),
                Screen::YouTube { video, title } => (TabState::YOUTUBE, format!("{video} {title}").trim_end().to_owned()),
                Screen::Web { address, title } => (TabState::WEB, format!("{address} {title}").trim_end().to_owned()),
                _ => nothing(),
            };
            let (caret, scroll_y) = (place.caret, place.scrolled);
            now.tabs.push(TabState { kind: kind.into(), target, caret, scroll_y, right: tab.right });
        }
        now.active = self.active.unwrap_or_default();
        now.beside = self.beside.and_then(|view| self.index_of(view));
        now.left_share = self.sides.share;
        now.keep_tabs(|tab| !tab.kind.is_empty());
        // In the order in which `reopen` makes them: the one in use last.
        let mut open: Vec<&Tab> = self.tabs.iter().collect();
        open.sort_by_key(|t| (self.in_use(t.id()), self.beside == Some(t.id())));
        let deleted = self.deleted.iter().filter_map(Trashed::page);
        let pages: Vec<&AnyView> = deleted.chain(open.into_iter().map(|t| &t.view.view)).collect();
        now.unsent = crate::unsent::all(pages.into_iter(), cx);
        now
    }

    /// Something that is remembered may have changed. It is written a moment later, together with what changes until
    /// then.
    pub fn remember(&mut self, cx: &mut Context<Self>) {
        if self.reopening || self.remembering.is_some() || self.remembered.as_ref() == Some(&self.session(cx)) {
            return;
        }
        self.remembering = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLED).await;
            this.update(cx, |ws, cx| {
                if let Some(written) = ws.remember_now(cx) {
                    cx.spawn(async move |_, _| written.await.ok()).detach();
                }
            })
            .ok();
        }));
    }

    /// Writes what is open now: the window is closing.
    pub fn remember_now(&mut self, cx: &mut Context<Self>) -> Option<cb_api::Pending<()>> {
        self.remembering = None;
        if self.reopening {
            return None;
        }
        let now = self.session(cx);
        self.remembered = Some(now.clone());
        Some(crate::core(cx).save_session(now))
    }
}
