//! Runnable Studio prototype on the in-memory FakeCore (no disk, no Ollama):
//!   cargo run -p cb-ui-screens --example prototype

use cb_ui_kit::{Screen, Workspace};
use cb_ui_screens::{BookScreen, DialogueScreen, EssayScreen, SettingsScreen};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, AppContext as _, Bounds, Window, WindowBounds, WindowOptions, px, size};
use std::time::Duration;

fn main() {
    let mut script = cb_api::fake::sample_script();
    // CB_BAR=waits: a new note on a laptop that isn't plugged in.
    script.on_battery = std::env::var("CB_BAR").as_deref() == Ok("waits");
    // CB_BAR=nomodel: Ollama without a model; noai: no Ollama.
    script.no_models = std::env::var("CB_BAR").as_deref() == Ok("nomodel");
    if std::env::var("CB_BAR").as_deref() == Ok("noai") {
        script.host = cb_types::HostState::NotInstalled;
    }
    let core = cb_api::fake::start(script);
    if std::env::var("CB_SCREEN").is_ok_and(|s| s.starts_with("trash")) {
        let notes = block_on(core.query_entries(cb_types::EntryQuery::default())).map(|p| p.items).unwrap_or_default();
        for n in notes.iter().take(3) {
            let _ = block_on(core.delete_entry(n.id, cb_types::DeleteMode::SoftDelete));
        }
        let one = cb_types::DialogueQuery { text: None, include_archived: false, offset: 0, limit: 1 };
        let talks = block_on(core.list_dialogues(one)).map(|p| p.items).unwrap_or_default();
        for d in &talks {
            let _ = block_on(core.delete_dialogue(d.id));
        }
    }
    // CB_BAR=changed|unsaved|aside|versions: an essay another program changed, one with text from before a crash, one with
    // passages put aside, the versions of one, (long) one of many pages, (premises) one with an argument and gaps, and (times)
    // one written beside a video.
    let bar = std::env::var("CB_BAR").unwrap_or_default();
    let begun_in = (bar == "move").then(|| begin_in_a_folder(&core));
    let with_words = matches!(bar.as_str(), "changed" | "unsaved" | "aside" | "versions" | "long" | "premises" | "beside" | "times").then(|| essay_with_words(&core, &bar));
    if bar == "folders" {
        with_folders(&core);
    }
    // CB_SCREEN=essay|book|dialogue|settings|capture|trash|lessons|reading|video|youtube picks the first screen (dev convenience).
    // "+" after it also shows the screen in use: a written essay with the side panel open, an open
    // note, a dialogue under way, the Local AI page.
    let wanted = std::env::var("CB_SCREEN").unwrap_or_default();
    let in_use = wanted.ends_with('+');
    let alone = wanted == "capture-window";
    let first = match wanted.trim_end_matches('+') {
        "essay" => Screen::Essay { doc: None },
        "book" => Screen::Book,
        "dialogue" => Screen::Dialogue { id: None },
        "settings" => Screen::Settings,
        "capture" => Screen::Capture,
        "trash" => Screen::Trash,
        "lessons" => lessons(&core, &bar),
        "reading" => a_book(&core),
        "video" => a_video(),
        "youtube" => on_youtube(),
        _ => Screen::Welcome,
    };
    let first = with_words.unwrap_or(first);
    // CB_LOOK=light and CB_TEXT=1.3 try the other look and a larger text size.
    let mut look = cb_types::settings::UiSettings::default();
    if std::env::var("CB_LOOK").as_deref() == Ok("light") {
        look.theme = cb_types::settings::ThemeChoice::Light;
    }
    if let Some(scale) = std::env::var("CB_TEXT").ok().and_then(|s| s.parse().ok()) {
        look.ui_scale = scale;
    }
    // The app takes the look from the settings again when any of them changes.
    for (name, value) in [("/ui/theme", serde_json::json!(look.theme)), ("/ui/ui_scale", serde_json::json!(look.ui_scale))] {
        block_on(core.update_settings(cb_types::SettingsEdit::set(name, value))).expect("the look is set");
    }
    // CB_DO="press ctrl-h; type attention; click 1365 62" then does that, step by step.
    let steps = std::env::var("CB_DO").unwrap_or_default();
    // CB_SHOT=<file.png> draws the screen into a picture and quits; no window is ever shown, unless CB_SEEN=1 asks for it.
    let shot = std::env::var("CB_SHOT").ok();
    // CB_APART=1 makes the window and leaves it to a script to show it, out of the person's sight
    // (tools/scripts/youtube_trial.py): a video needs a window that is really there.
    let apart = std::env::var("CB_APART").is_ok();
    let seen = !apart && (shot.is_none() || std::env::var("CB_SEEN").is_ok());
    gpui_kit::application().with_assets(cb_ui_screens::ScreenAssets).run(move |cx| {
        cb_ui_kit::init(cx, core);
        cb_ui_kit::theme::apply(&look, cx);
        cb_ui_screens::register(cx);
        cb_ui_kit::new_in::set(begun_in, cx);
        // CB_SIZE=960x700: a smaller window. CB_SIZE=388x800 shows a page as narrow as it gets beside another.
        let asked = std::env::var("CB_SIZE").ok();
        let asked = asked.as_deref().and_then(|s| s.split_once('x')).and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
        let (width, height) = asked.unwrap_or((1440., 900.));
        let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(f32::min(width, 960.)), px(f32::min(height, 600.)))),
            show: seen,
            focus: shot.is_none() && !apart,
            ..gpui_kit::component::TitleBar::window_options()
        };
        // CB_SCREEN=capture-window: the box over another program, as the app opens it.
        if alone {
            return capture_window(shot, cx);
        }
        let opened = gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Workspace::new(first, window, cx)));
        if shot.is_none() && !apart {
            cx.activate(true);
        }
        cx.spawn(async move |cx| {
            let Ok((win, _)) = opened.await else { return };
            if asked.is_some() {
                win.update(cx, |_, window, _| window.resize(size(px(width), px(height)))).ok();
            }
            // CB_OPEN="essay,lessons" opens these as well, each in a tab of its own; the last one is in front.
            let more = std::env::var("CB_OPEN").unwrap_or_default();
            for name in more.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                cx.background_executor().timer(Duration::from_millis(400)).await;
                win.update(cx, |_, window, cx| open_too(name, window, cx)).ok();
            }
            if in_use {
                cx.background_executor().timer(Duration::from_millis(900)).await;
                win.update(cx, |_, window, cx| {
                    // The page knows how wide it is once it was drawn.
                    window.render_frame(cx);
                    show_in_use(window, cx);
                })
                .ok();
            }
            for step in steps.split(';').map(str::trim).filter(|s| !s.is_empty()) {
                // wait 5000: so many milliseconds.
                let wait = step.strip_prefix("wait ").and_then(|ms| ms.parse().ok());
                cx.background_executor().timer(Duration::from_millis(wait.unwrap_or(400))).await;
                if wait.is_some() {
                    continue;
                }
                win.update(cx, |_, window, cx| act(step, window, cx)).ok();
            }
            let Some(path) = shot else { return };
            for _ in 0..12 {
                cx.background_executor().timer(Duration::from_millis(200)).await;
                win.update(cx, |_, window, cx| {
                    // A window nobody sees is not asked for its next picture.
                    if !seen {
                        window.simulate_next_frame(cx);
                        window.render_frame(cx);
                    }
                })
                .ok();
            }
            let image = win.update(cx, |_, window, _| window.render_to_image());
            match image {
                Ok(Ok(image)) => image.save(&path).expect("the picture is written"),
                other => eprintln!("no picture: {:?}", other.map(|r| r.map(|_| ()))),
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}

/// Writes a long thought into the window, a part at a time, says how high it gets, and takes a picture.
fn capture_window(shot: Option<String>, cx: &mut App) {
    use cb_ui_screens::anywhere::{CaptureWindow, WINDOW_SIZE};
    let scaled = cb_ui_kit::theme::px;
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            gpui_kit::point(px(400.), px(200.)),
            size(scaled(WINDOW_SIZE.0), scaled(WINDOW_SIZE.1)),
        ))),
        titlebar: None,
        kind: gpui_kit::WindowKind::PopUp,
        is_resizable: false,
        is_minimizable: false,
        focus: false,
        ..WindowOptions::default()
    };
    let opened = gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| CaptureWindow::new(std::rc::Rc::new(|window, _| window.remove_window()), window, cx))
    });
    cx.spawn(async move |cx| {
        let Ok((win, view)) = opened.await else { return };
        let end = LONG_MESSAGE.len();
        for part in [60, 700, end, 300, 60, end] {
            win.update(cx, |_, window, cx| {
                let overlay = view.read(cx).overlay.clone();
                overlay.update(cx, |o, cx| o.set_text(&LONG_MESSAGE[..part], window, cx));
            })
            .ok();
            cx.background_executor().timer(Duration::from_millis(500)).await;
            win.update(cx, |_, window, _| println!("{part}: {:?} {:?}", window.bounds(), window.viewport_size())).ok();
        }
        let Some(path) = shot else { return };
        if let Ok(Ok(image)) = win.update(cx, |_, window, _| window.render_to_image()) {
            image.save(&path).expect("the picture is written");
        }
        cx.update(|cx| cx.quit());
    })
    .detach();
}

/// Some readings of the sample notes on the list, the last one read.
fn to_read(book: &gpui_kit::Entity<BookScreen>, cx: &mut App) {
    use cb_types::{ReadingFrom, ReadingItem, Timestamp, same_reading};
    let core = cb_ui_kit::core(cx);
    let notes = block_on(core.query_entries(cb_types::EntryQuery::default())).map(|p| p.items).unwrap_or_default();
    let mut items: Vec<ReadingItem> = Vec::new();
    for note in notes.iter().filter(|n| n.resources > 0) {
        let Ok(Some(d)) = block_on(core.entry_detail(note.id)) else { continue };
        let Some(r) = d.resources.into_iter().next().map(|r| r.resource) else { continue };
        if items.len() < 5 && !items.iter().any(|i| same_reading(&i.resource, &r)) {
            items.push(ReadingItem::to_read(r, Some(ReadingFrom { note: note.id, title: note.title.clone() })));
        }
    }
    if let Some(last) = items.last_mut() {
        last.read_at = Some(Timestamp::now());
    }
    for item in items {
        let _ = block_on(core.put_on_reading_list(item));
    }
    cb_ui_screens::reading::ReadingList::shared(cx).update(cx, |l, _| l.read_open = true);
    book.update(cx, |b, cx| b.set_view(cb_ui_screens::book::BookView::ToRead, cx));
}

/// What a person selected in a browser or a PDF, as it comes into the box: CB_DO="select".
fn select(window: &mut Window, cx: &mut App) {
    let selected = cb_text::passage::Selected {
        text: "What does it take for a person to persist from one time to another \u{2014} to continue existing rather than \
               cease to exist?"
            .into(),
        title: Some("Personal Identity (Stanford Encyclopedia of Philosophy)".into()),
        window: String::new(),
        address: Some("https://plato.stanford.edu/entries/identity-personal/".into()),
    };
    let box_ = Workspace::global(cx).and_then(|ws| ws.read(cx).overlay_view().cloned());
    if let Some(box_) = box_.and_then(|v| v.downcast::<cb_ui_screens::CaptureOverlay>().ok()) {
        box_.update(cx, |o, cx| o.bring_in(&selected, window, cx));
    }
}

/// Sets the clock of the reply that is being written to 42 seconds, the last of them without a sign from the model.
fn in_the_middle(quiet_ms: u32, cx: &mut gpui_kit::Context<DialogueScreen>) {
    use cb_types::{CoreEvent, DialogueEvent, WorkStep, Working};
    cx.spawn(async move |this, cx| {
        cx.background_executor().timer(Duration::from_millis(600)).await;
        let of = this.update(cx, |d, _| {
            let v = d.view.as_ref()?;
            Some((v.id, v.turns.last()?.id))
        });
        let Ok(Some((dialogue, turn))) = of else { return };
        let now = Working {
            step: WorkStep::Thinking,
            elapsed_ms: 42_000,
            work_ms: 42_000,
            expected_ms: Some(60_000),
            signs: 80,
            quiet_ms,
            can_hurry: true,
        };
        let told = CoreEvent::Dialogue(DialogueEvent::Working { dialogue, turn, now });
        cx.update(|cx| cb_ui_kit::events::hub(cx).update(cx, |_, cx| cx.emit(told)));
    })
    .detach();
}

/// CB_BAR=move: folders in folders, one of them deleted with an essay and a picture of it in it. An essay is begun in the
/// one that comes back, and asks where it is to go.
fn begin_in_a_folder(core: &std::sync::Arc<dyn cb_api::CoreApi>) -> std::path::PathBuf {
    let root = block_on(core.essays_folder()).expect("the folder for essays").now;
    let folder = |above: &std::path::Path, name: &str| block_on(core.create_folder(above.into(), name.into())).expect("a folder");
    let (book, metaphysics, old) = (folder(&root, "Book"), folder(&root, "Metaphysics"), folder(&root, "Old beginnings"));
    folder(&folder(&book, "Part 1"), "Kant");
    let time = folder(&metaphysics, "Time");
    let doc = block_on(core.new_doc(Some(old.clone()), "On waiting".into())).expect("an essay").meta.id;
    let print = old.join("On waiting.pdf");
    block_on(core.export_doc(doc, "Words.".into(), cb_types::ExportFormat::Pdf, print)).expect("a file");
    block_on(core.trash_path(old)).expect("deleted");
    time
}

/// Opens a page named in CB_OPEN.
fn open_too(name: &str, window: &mut Window, cx: &mut App) {
    let Some(ws) = Workspace::global(cx) else { return };
    let core = cb_ui_kit::core(cx);
    let screen = match name {
        "essay" => essay_with_words(&core, ""),
        "new-essay" => Screen::Essay { doc: None },
        "lessons" => lessons(&core, ""),
        "history" => essay_with_words(&core, "versions"),
        "book" => Screen::Book,
        "settings" => Screen::Settings,
        "trash" => Screen::Trash,
        "reading" => a_book(&core),
        "video" => a_video(),
        "youtube" => on_youtube(),
        "dialogue" => Screen::Dialogue { id: ws.read(cx).recent_dialogues.first().map(|d| d.0) },
        other => return eprintln!("CB_OPEN: what is {other:?}?"),
    };
    ws.update(cx, |ws, cx| match screen {
        Screen::Reading { .. } | Screen::Video { .. } | Screen::YouTube { .. } | Screen::Web { .. } => {
            ws.open_to_read(screen, window, cx)
        }
        _ => ws.open(screen, window, cx),
    });
}

/// A PDF or EPUB file: the one CB_PDF names (CB_PDF=epub: a small EPUB made for the trial). CB_SCREEN=reading shows it
/// alone, CB_BAR=long CB_OPEN=reading beside an essay.
fn a_book(core: &std::sync::Arc<dyn cb_api::CoreApi>) -> Screen {
    // Without one, a small book made for the trial.
    let path = std::env::var("CB_PDF").unwrap_or_else(|_| {
        let made = std::env::temp_dir().join("Common trial Metaphysics.pdf");
        std::fs::write(&made, cb_pdf::made::metaphysics()).expect("the trial book");
        made.to_string_lossy().into_owned()
    });
    let path = match path.as_str() {
        "epub" => {
            let made = std::env::temp_dir().join("Common trial Republic.epub");
            std::fs::write(&made, cb_epub::made::republic()).expect("the trial book");
            made.to_string_lossy().into_owned()
        }
        _ => path,
    };
    Screen::Reading { id: block_on(core.open_book(path.into())).expect("a book").id }
}

/// The video that CB_VIDEO names; CB_DO="press alt-space" plays it, CB_BAR=long CB_OPEN=video shows it beside an essay.
fn a_video() -> Screen {
    Screen::Video { path: std::env::var("CB_VIDEO").expect("CB_VIDEO names a video").into() }
}

/// The same with a video on YouTube, which really plays: CB_YOUTUBE is its id, CB_SCREEN or CB_OPEN is "youtube".
fn on_youtube() -> Screen {
    let video = std::env::var("CB_YOUTUBE").unwrap_or_else(|_| "aqz-KE-bpKQ".into());
    Screen::YouTube { video, title: Default::default() }
}

/// One step of CB_DO.
fn act(step: &str, window: &mut Window, cx: &mut App) {
    window.render_frame(cx);
    let (what, with) = step.split_once(' ').unwrap_or((step, ""));
    match what {
        "press" => window.press(with, cx),
        "type" => window.input(with, cx),
        // unfold first/dream/objections: a part of the chapter in front.
        "unfold" => {
            let Some(ws) = Workspace::global(cx) else { return };
            let front = ws.read(cx).active.map(|ix| ws.read(cx).tabs[ix].view.view.clone());
            let lessons = front.and_then(|v| v.downcast::<cb_ui_screens::LessonsScreen>().ok());
            if let Some(book) = lessons.and_then(|l| l.read(cx).book().cloned()) {
                book.update(cx, |b, cx| b.fold(with, cx));
            }
        }
        // drag x y x y: to there, and let go. carry x y x y keeps hold of it, for a picture of where it would go.
        "drag" | "carry" => {
            let at: Vec<f32> = with.split(' ').map(|n| n.parse().expect("drag x y x y")).collect();
            let (from, to) = (gpui_kit::point(px(at[0]), px(at[1])), gpui_kit::point(px(at[2]), px(at[3])));
            if what == "drag" {
                return window.drag(from, to, cx);
            }
            let left = gpui_kit::MouseButton::Left;
            let press = gpui_kit::MouseDownEvent { button: left, position: from, click_count: 1, ..Default::default() };
            window.dispatch_event(gpui_kit::PlatformInput::MouseDown(press), cx);
            for step in 1..=8 {
                let position = from + (to - from) * (step as f32 / 8.);
                let by = gpui_kit::MouseMoveEvent { position, pressed_button: Some(left), ..Default::default() };
                window.dispatch_event(gpui_kit::PlatformInput::MouseMove(by), cx);
                window.render_frame(cx);
            }
        }
        // pan x y x y ms: the middle button is pressed there, the pointer goes to there and stays for so long.
        "pan" => {
            let at: Vec<f32> = with.split(' ').map(|n| n.parse().expect("pan x y x y ms")).collect();
            let (from, to) = (gpui_kit::point(px(at[0]), px(at[1])), gpui_kit::point(px(at[2]), px(at[3])));
            let middle = gpui_kit::MouseButton::Middle;
            let press = gpui_kit::MouseDownEvent { button: middle, position: from, click_count: 1, ..Default::default() };
            window.render_frame(cx);
            window.dispatch_event(gpui_kit::PlatformInput::MouseDown(press), cx);
            window.render_frame(cx);
            let by = gpui_kit::MouseMoveEvent { position: to, pressed_button: Some(middle), ..Default::default() };
            window.dispatch_event(gpui_kit::PlatformInput::MouseMove(by), cx);
            for _ in 0..(at[4] / 10.) as usize {
                std::thread::sleep(Duration::from_millis(10));
                window.simulate_next_frame(cx);
                window.render_frame(cx);
            }
        }
        "select" => select(window, cx),
        // say paused: what the video does, with these words before it. quit: the end.
        "say" => {
            let tabs = Workspace::global(cx).map(|ws| ws.read(cx).tabs.iter().map(|t| t.view.view.clone()).collect::<Vec<_>>());
            for page in tabs.into_iter().flatten().filter_map(|v| v.downcast::<cb_ui_screens::WebScreen>().ok()) {
                let page = page.read(cx);
                println!("{with}: {}{}", page.at, if page.has_one_before() { ", can go back" } else { "" });
            }
            let Some(video) = cb_ui_screens::video::active_video(cx) else { return println!("{with}: no video") };
            let v = video.read(cx);
            let (s, waits) = (&v.snapshot, if v.is_auto_paused() { ", waits for the typing" } else { "" });
            println!(
                "{with}: {:?}{waits}, at {:.2} of {:.0}, {}x, volume {:.2}, {:?} {:?}",
                s.state, s.position_secs, s.duration_secs, s.rate, s.volume, v.title, s.error
            );
        }
        // on lesson-read: a click on the button with this id.
        "on" => window.click(gpui_kit::SharedString::from(with.to_owned()), cx),
        "quit" => cx.quit(),
        // point x y only moves the pointer there.
        "point" => {
            let (x, y) = with.split_once(' ').expect("point x y");
            let position = gpui_kit::point(px(x.parse().expect("x")), px(y.parse().expect("y")));
            let to = gpui_kit::MouseMoveEvent { position, ..Default::default() };
            window.dispatch_event(gpui_kit::PlatformInput::MouseMove(to), cx);
        }
        "click" | "right-click" => {
            let (x, y) = with.split_once(' ').expect("click x y");
            let position = gpui_kit::point(px(x.parse().expect("x")), px(y.parse().expect("y")));
            let right = what == "right-click";
            let button = if right { gpui_kit::MouseButton::Right } else { gpui_kit::MouseButton::Left };
            let to = gpui_kit::MouseMoveEvent { position, ..Default::default() };
            window.dispatch_event(gpui_kit::PlatformInput::MouseMove(to), cx);
            let press = gpui_kit::MouseDownEvent { button, position, click_count: 1, ..Default::default() };
            window.dispatch_event(gpui_kit::PlatformInput::MouseDown(press), cx);
            if !right {
                let up = gpui_kit::MouseUpEvent { button, position, click_count: 1, ..Default::default() };
                window.dispatch_event(gpui_kit::PlatformInput::MouseUp(up), cx);
            }
        }
        other => eprintln!("CB_DO: what is {other:?}?"),
    }
}

/// Waits for the sample core, before there is a window.
fn block_on<T>(mut answer: impl Future<Output = T> + Unpin) -> T {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(r) = std::pin::Pin::new(&mut answer).poll(&mut cx) {
            return r;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

const PASSAGE: &str = "# On boredom\n\nBoredom is not the absence of things to do; it is the absence of any reason to \
prefer one of them. It arrives when attention has nothing to hold on to, and it stays for as long as we keep \
offering it more.\n\n## What attention wants\n\nWe speak of *paying* attention, as if it were a coin. But the \
things that keep it do not buy it: they **answer** it.\n\n> Attention is the rarest and purest form of \
generosity.\n\n- A child watching rain\n- A reader who has stopped turning pages\n";

/// CB_BAR=typing|long|passage: more than a few lines.
const LONG_MESSAGE: &str = "I have been trying to say what is wrong with the idea that a heap is nothing over and \
above its grains. If it were only the grains, then the same grains scattered over the beach would still be the heap, and \
they are not. So the arrangement has to matter. But an arrangement is not another thing that sits next to the grains; \
nobody ever tripped over one.\n\nMaybe the mistake is in the question. We ask what must be added to the grains to get a \
heap, as if a heap were a sum with a missing term. Suppose instead that \"heap\" is a way of counting: where a child \
counts one, a physicist counts ten thousand, and neither has left anything out.\n\nThen the old puzzle about taking \
grains away one at a time would be a puzzle about when we stop counting in that way, and there need be no last grain \
that decides it. That seems right to me, but it also seems too easy. If a heap is only a way of counting, what about a \
tree, or a person? I do not think that I am a way in which somebody counts cells.\n\nSee \
https://plato.stanford.edu/entries/sorites-paradox/averyveryverylongaddresswithoutanyplacetobreakitthatgoesonandon/index.html";

/// CB_BAR=premises: an argument in numbered steps, with gaps where something is still to be written.
const WITH_PREMISES: &str = "# The same ship\n\n## The puzzle\n\nA ship is repaired plank by plank until none of the old ones \
is left. Is it the same substance that set out? Three things seem true, and they cannot all be.\n\n(@survives) The ship \
survives the loss of any one plank.\n\n(@passes) What survives each of a series of changes survives them all, however many \
there are and however long it takes.\n\n(@parts) A thing is nothing over and above its parts.\n\nFrom (@survives) and \
(@passes) it follows that the ship in the harbour is the one that left. But (@parts) says that a thing with none of the same \
parts is another thing. [?say why nobody gives up the first]\n\n## What gives way\n\nI want to keep (@passes) and deny \
(@parts). Parts come and go in an orderly way, and the order is not one more part.\n\n### Substances and heaps\n\nA heap \
of sand is not a substance, because nothing holds its grains together except that they lie where they lie.[^1] Substances \
hold themselves together.\n\n## An objection\n\nSomeone may say that the order is only in the eye of the sailor. [?] \
That would make every ship a story told about planks.\n\n[^1]: Leibniz says as much of a flock of sheep.\n";

/// CB_BAR=times: notes on a lecture, with the times in the video.
fn with_times() -> String {
    let at = |secs, words: &str| {
        let video = cb_richtext::Video::YouTube("aqz-KE-bpKQ".into());
        let time = cb_richtext::VideoTime::new(secs, video, "Lecture 4: The Ship of Theseus");
        format!("[{}]({} \"{}\") {words}", time.label(), time.address(), time.says())
    };
    [
        "# The same ship".into(),
        at(75, "He begins with the harbour in Athens. A ship is repaired plank by plank until none of the old ones is left. Is it the same ship that set out?"),
        at(862, "Why does he say that a thing is *nothing over and above* its parts? A heap, perhaps. But a ship?"),
        format!("- {}\n- {}\n- The planks are kept in a shed.", at(1204, "Hobbes adds a second ship, built from the old planks."), at(1251, "So there are two with the same claim.")),
        "\u{2003}\u{2003}\u{2003}This paragraph was written afterwards, and its first line is indented. It has no time beside it.".into(),
        format!("## An objection\n\n{}", at(3723, "Someone may say that the order is only in the eye of the sailor. That would make every ship a story told about planks.")),
    ]
    .join("\n\n")
        + "\n"
}

/// CB_BAR=notes: an essay with footnotes and a bibliography.
const WITH_NOTES: &str = "# On boredom\n\nBoredom is not the absence of things to do; it is the absence of any reason to \
prefer one of them.[^1] It arrives when attention has nothing to hold on to, and it stays for as long as we keep \
offering it more.[^seneca-letters-13]\n\n> We suffer more often in imagination than in reality.[^seneca-letters-13.2]\n\n\
## Bibliography\n\nHeidegger, Martin. *The Fundamental Concepts of Metaphysics*. 1995.\n\nSeneca. *Moral Letters to \
Lucilius*.\n\n[^1]: Martin Heidegger, *The Fundamental Concepts of Metaphysics* (1995), 82. He calls this the second form \
of boredom, in which it is not a thing that bores us but the evening as a whole.\n\n[^seneca-letters-13]: Seneca, *Moral \
Letters to Lucilius*, Letter 13.\n\n[^seneca-letters-13.2]: Seneca, *Moral Letters to Lucilius*, Letter 13.\n";

/// The essay for CB_BAR=changed, unsaved and aside, or its versions.
fn essay_with_words(core: &std::sync::Arc<dyn cb_api::CoreApi>, bar: &str) -> Screen {
    use cb_types::SaveReason;
    let made = block_on(core.new_doc(None, "On boredom".into())).expect("an essay").meta;
    let save = |text: &str, why| block_on(core.save_doc(made.id, text.into(), why)).map(|_| ());
    save(PASSAGE, SaveReason::Autosave).expect("saved");
    block_on(core.open_essay(made.id)).expect("open");
    match bar {
        "long" => save(&PASSAGE.repeat(8), SaveReason::Autosave).expect("saved"),
        "premises" => save(WITH_PREMISES, SaveReason::Autosave).expect("saved"),
        "times" => {
            save(&with_times(), SaveReason::Autosave).expect("saved");
            let quoted = cb_types::Quoted { words: "nothing over and above".into(), at: 0 };
            let says = "Locke would say it depends on what we are counting.".into();
            block_on(core.keep_beside(cb_types::Beside::new(made.id, cb_types::BesideKind::Remark, says, Some(quoted), 0))).expect("kept");
        }
        // beside: the same with remarks, objections and the steps of its argument.
        "beside" => {
            save(WITH_PREMISES, SaveReason::Autosave).expect("saved");
            use cb_types::{Beside, BesideKind as K, Quoted, Standing};
            let about = |words: &str| Some(Quoted { words: words.into(), at: 0 });
            let keep = |kind, text: &str, quoted, place, change: &dyn Fn(&mut Beside)| {
                let mut it = Beside::new(made.id, kind, text.into(), quoted, place);
                change(&mut it);
                block_on(core.keep_beside(it)).expect("kept");
            };
            let same = |_: &mut Beside| {};
            keep(K::Remark, "Hobbes adds a second ship, built from the old planks. Do I need it?", about("Is it the same substance that set out?"), 0, &same);
            keep(K::Remark, "Too quick. Locke would say it depends on what we are counting.", about("A thing is nothing over and above its parts."), 1, &same);
            keep(K::Remark, "Say who holds this.", about("Parts come and go in an orderly way"), 2, &same);
            keep(K::Step, "The ship survives the loss of any one plank.", about("The ship survives the loss of any one plank."), 0, &same);
            keep(K::Step, "What survives each change survives them all.", about("What survives each of a series of changes survives them all"), 1, &same);
            keep(K::Step, "So the ship in the harbour is the one that left.", about("the ship in the harbour is the one that left"), 2, &|b| b.follows = true);
            keep(K::Step, "An order is nothing over and above the things ordered.", None, 3, &same);
            keep(K::Objection, "If the old planks are put together again, there are two ships with the same claim.", about("the ship in the harbour is the one that left"), 0, &same);
            keep(K::Objection, "The order is only in the eye of the sailor.", about("the order is only in the eye of the sailor"), 1, &|b| {
                b.standing = Standing::Answered;
                b.answer = Some(Quoted { words: "That would make every ship a story told about planks.".into(), at: 0 });
            });
            keep(K::Objection, "Why should a ship be a substance at all?", None, 2, &|b| b.standing = Standing::SetAside);
        }
        "unsaved" => {
            let text = format!("{PASSAGE}\n\nAnd a last thought, before the lights went out.\n");
            core.recovery().update(made.id, made.path.clone(), text.into(), 1);
            core.recovery().flush_all_sync();
            core.recovery().saved(made.id, 1);
        }
        "aside" => {
            for text in [
                "Perhaps the *clock* is the real invention here: before it, nobody could be bored **by the hour**.",
                "Heidegger waits four hours for a train at a country station. He reads the timetable, counts the trees, \
                 walks up and down the road, draws in the sand, and looks at the clock again. Five minutes have passed.",
            ] {
                block_on(core.put_aside(made.id, text.into())).expect("put aside");
            }
        }
        "versions" => {
            save("# On boredom\n\nA second draft, shorter than the first.\n", SaveReason::Explicit).expect("saved");
            save("# On boredom\n\nA third draft.\n", SaveReason::Autosave).expect("saved");
            save(PASSAGE, SaveReason::Restored).expect("restored");
            let theirs = "# On boredom\n\nFrom the laptop.\n".to_owned();
            block_on(core.export_doc(made.id, theirs, cb_types::ExportFormat::Markdown, made.path.clone())).expect("written");
            save("# On boredom\n\nFrom the desk.\n", SaveReason::Autosave).expect_err("changed elsewhere");
            return Screen::History { doc: made.id, title: made.title };
        }
        _ => {}
    }
    Screen::Essay { doc: Some(made.id) }
}
/// CB_SCREEN=lessons: a chapter of the example, with a note, a dialogue and an essay made from it. CB_BAR=none: no
/// lessons yet; list: the list of books; front: the page about the book.
fn lessons(core: &std::sync::Arc<dyn cb_api::CoreApi>, bar: &str) -> Screen {
    use cb_types::{EntryOrigin, LessonRef, LessonsFrom, TurnOptions};
    if bar == "none" {
        return Screen::Lessons { id: None };
    }
    if let Ok(course) = std::env::var("CB_COURSE") {
        return a_course(core, &course);
    }
    let check = block_on(core.check_lessons(LessonsFrom::Text(cb_text::lessons::INCLUDED[0].text.into()))).expect("the example");
    let id = block_on(core.add_lessons(check.text, None)).expect("added");
    if bar == "front" {
        return Screen::Lessons { id: Some(id) };
    }
    let course = block_on(core.course(id)).expect("the lessons").course;
    let chapter = &course.chapters[1];
    let at = LessonRef { course: id, chapter: chapter.id.clone(), idea: None };
    block_on(core.leave_off(at.clone())).expect("where they were");
    let idea = LessonRef { idea: Some(chapter.ideas[0].id.clone()), ..at.clone() };
    let talk = block_on(core.discuss_idea(idea, false)).expect("a dialogue");
    let place = talk.lesson.expect("from a lesson").place;
    block_on(core.send_turn(talk.id, "Because a single bad foundation is enough.".into(), TurnOptions::default())).expect("said");
    let note = cb_types::Capture {
        id: cb_types::EntryId::new(),
        text: "A building can stand on a bad foundation for centuries. Can knowledge?".into(),
        origin: EntryOrigin::Lesson { place },
        kind_hint: None,
        author: None,
        work: None,
        locator: None,
        user_source: None,
        tags: vec![],
        private: false,
        enrich: false,
        context: None,
    };
    block_on(core.capture(note)).expect("a note");
    if let Some(question) = chapter.essay_questions.first() {
        block_on(core.begin_lesson_essay(at, question.clone())).expect("an essay");
    }
    Screen::Lessons { id: (bar != "list").then_some(id) }
}

/// CB_COURSE=mechanics-mit-801sc/l4: a course that comes with the app, at this lesson. All before it is done, and with
/// "/l4+" the first step of it too.
fn a_course(core: &std::sync::Arc<dyn cb_api::CoreApi>, wanted: &str) -> Screen {
    let (key, lesson) = wanted.split_once('/').unwrap_or((wanted, ""));
    let (lesson, begun) = lesson.strip_suffix('+').map_or((lesson, false), |l| (l, true));
    let text = cb_text::lessons::INCLUDED.iter().find(|i| i.text.contains(&format!("\nid: {key}\n"))).expect("a course").text;
    let id = block_on(core.add_lessons(text.into(), None)).expect("added");
    let course = block_on(core.course(id)).expect("the lessons").course;
    let here = course.chapters.iter().position(|c| c.id == lesson).unwrap_or_default();
    for (ix, chapter) in course.chapters[..=here].iter().enumerate() {
        for step in chapter.steps().into_iter().take(if ix < here { 3 } else { usize::from(begun) }) {
            let what = cb_types::LessonDone { chapter: chapter.id.clone(), step };
            block_on(core.mark_lesson_step(id, what, true)).expect("marked");
        }
    }
    if !lesson.is_empty() {
        let at = cb_types::LessonRef { course: id, chapter: course.chapters[here].id.clone(), idea: None };
        block_on(core.leave_off(at)).expect("where they were");
    }
    Screen::Lessons { id: Some(id) }
}

/// CB_BAR=folders: essays in folders, one of which holds a Word document too. With "essay+" some are unfolded.
fn with_folders(core: &std::sync::Arc<dyn cb_api::CoreApi>) {
    let root = block_on(core.shelf()).expect("the shelf").root;
    let folder = |parent: &std::path::Path, name: &str, essays: &[&str]| {
        let made = block_on(core.create_folder(parent.to_path_buf(), name.into())).expect("a folder");
        for title in essays {
            block_on(core.new_doc(Some(made.clone()), (*title).into())).expect("an essay");
        }
        made
    };
    let metaphysics = folder(&root, "Metaphysics", &["On substance", "Thisness"]);
    let time = folder(&metaphysics, "Time", &["What the clock does not measure, and why that matters", "On time"]);
    let of_time = block_on(core.shelf()).expect("the shelf").essays[0].id;
    let word = block_on(core.export_doc(of_time, "On time".into(), cb_types::ExportFormat::Docx, time.join("On time.docx")));
    word.expect("a Word document");
    folder(&root, "Chapters of the book on personal identity", &[]);
    for title in ["On boredom", "What is a cause?"] {
        block_on(core.new_doc(None, title.into())).expect("an essay");
    }
}
/// CB_BAR=outline: an essay in sections.
const WITH_HEADINGS: &str = "# On heaps\n\nA heap is a strange thing to be puzzled by.\n\n## The old puzzle\n\nTake one \
grain away and it is still a heap.\n\n### Why one grain cannot matter\n\nNobody can see the difference.\n\n### Why some \
grain must\n\nIn the end there is nothing left.\n\n## Counting, and what we count when we count a heap of sand\n\nA child \
counts one.\n\n## What follows for persons\n\nI do not think that I am a way in which somebody counts cells.\n";

/// CB_BAR=idea|idea-note, with "dialogue+": the dialogue about an idea from the lessons, or the box for a note about it.
fn talk_about_an_idea(window: &mut Window, cx: &mut App) {
    let core = cb_ui_kit::core(cx);
    let text = block_on(core.check_lessons(cb_types::LessonsFrom::Text(cb_text::lessons::INCLUDED[0].text.into()))).expect("lessons").text;
    let id = block_on(core.add_lessons(text, None)).expect("added");
    let course = block_on(core.course(id)).expect("there").course;
    let chapter = &course.chapters[1];
    let idea = Some(chapter.ideas[0].id.clone());
    let at = cb_types::LessonRef { course: id, chapter: chapter.id.clone(), idea };
    if std::env::var("CB_BAR").as_deref() == Ok("idea-note") {
        let place = cb_types::LessonPlace {
            at,
            course_title: course.title.clone(),
            chapter_title: chapter.title.clone(),
            idea_title: Some(chapter.ideas[0].title.clone()),
        };
        let source = cb_types::NoteSource { author: Some(course.author), work: course.work, year: Some(1641) };
        let question = chapter.ideas[0].questions[0].text.clone();
        return cb_ui_screens::from_lesson::write_note(place, source, Some(question), window, cx);
    }
    let talk = block_on(core.discuss_idea(at.clone(), false)).expect("a dialogue");
    let said = "Whoever wants something firm can't use what might be false, even if it happens to be true.";
    let options = cb_types::TurnOptions::default();
    block_on(core.send_turn(talk.id, said.into(), options)).expect("sent");
    while block_on(core.dialogue(talk.id)).expect("read").writing.is_some() {
        std::thread::sleep(Duration::from_millis(20));
    }
    cb_ui_screens::from_lesson::discuss(at, false, window, cx);
}

fn show_in_use(window: &mut Window, cx: &mut App) {
    let Some(ws) = Workspace::global(cx) else { return };
    let Some(view) = ws.read(cx).active.map(|ix| ws.read(cx).tabs[ix].view.view.clone()) else { return };
    if std::env::var("CB_BAR").as_deref() == Ok("folders") {
        return ws.update(cx, |ws, cx| {
            for f in ws.folders().to_vec().iter().filter(|f| matches!(f.name.as_str(), "Metaphysics" | "Time")) {
                ws.unfold(&f.path, true, cx);
            }
            let essay = ws.essays.iter().find(|e| e.title == "On time").map(|e| e.id);
            ws.open(Screen::Essay { doc: essay }, window, cx);
        });
    }
    // CB_BAR=row and row-rename unfold the dialogues in the sidebar and delete or rename the first.
    if let Ok(bar @ ("row" | "row-rename")) = std::env::var("CB_BAR").as_deref() {
        ws.update(cx, |ws, cx| {
            ws.dialogues_open = true;
            let Some((id, title)) = ws.recent_dialogues.first().cloned() else { return };
            match bar {
                "row" => ws.delete_dialogue(id, title, window, cx),
                _ => ws.rename_dialogue_in_sidebar(id, window, cx),
            }
        });
    } else if std::env::var("CB_BAR").as_deref() == Ok("rename-row") {
        ws.update(cx, |ws, cx| {
            if let Some(id) = ws.essays.first().map(|e| e.id) {
                ws.dialogues_open = true;
                ws.rename_in_sidebar(id, window, cx);
            }
        });
    } else if let Some((bar, essay)) = std::env::var("CB_BAR")
        .ok()
        .filter(|bar| matches!(bar.as_str(), "changed" | "unsaved" | "aside" | "beside"))
        .zip(view.clone().downcast::<EssayScreen>().ok())
    {
        essay.update(cx, |e, cx| {
            if let (Some(doc), "changed") = (e.doc.clone(), bar.as_str()) {
                let theirs = format!("{PASSAGE}\n\nWritten on the laptop.\n");
                let core = cb_ui_kit::core(cx);
                block_on(core.export_doc(doc.id, theirs, cb_types::ExportFormat::Markdown, doc.path)).expect("written");
                e.editor.update(cx, |v, cx| v.insert_at_caret("Still writing. ", window, cx));
                e.save(cb_types::SaveReason::Autosave, window, cx);
            }
            if bar == "aside" {
                e.set_pane(cb_ui_screens::essay::Pane::Outline, cx);
            }
            if bar == "beside" && std::env::var("CB_PANE").is_ok() {
                e.set_pane(cb_ui_screens::essay::Pane::Argument, cx);
            }
        });
    } else if std::env::var("CB_BAR").is_ok_and(|bar| bar.starts_with("idea")) {
        talk_about_an_idea(window, cx);
    } else if let Ok(essay) = view.clone().downcast::<EssayScreen>() {
        essay.update(cx, |e, cx| {
            let notes = std::env::var("CB_BAR").as_deref() == Ok("notes");
            e.editor.update(cx, |v, cx| v.load_markdown(if notes { WITH_NOTES } else { PASSAGE }, window, cx));
            // CB_BAR=find|link opens that bar over the text; rename|delete does that to the essay; text leaves the side
            // panel closed.
            let bar = std::env::var("CB_BAR");
            match bar.as_deref() {
                Ok("find") => e.editor.update(cx, |v, cx| v.open_bar(cb_ui_richtext::BarKind::Find, window, cx)),
                Ok("rename") => e.rename(window, cx),
                Ok("move") => e.move_to(window, cx),
                // ask: a question of some lines in the side panel.
                Ok("ask") => {
                    e.set_pane(cb_ui_screens::essay::Pane::Discuss, cx);
                    let said = LONG_MESSAGE.split("\n\n").next().unwrap_or_default();
                    e.discuss.update(cx, |q, cx| q.set_value(said, window, cx));
                }
                // outline: the headings of the essay beside it.
                Ok("outline") => {
                    e.editor.update(cx, |v, cx| v.load_markdown(WITH_HEADINGS, window, cx));
                    e.set_pane(cb_ui_screens::essay::Pane::Outline, cx);
                }
                // critic: the questions of a critical reader.
                Ok("critic") => {
                    e.set_pane(cb_ui_screens::essay::Pane::Discuss, cx);
                    e.critic.update(cx, |critic, cx| critic.read(true, cx));
                }
                Ok("delete") => e.delete(window, cx),
                // aside: notes set aside for the essay, one of them in it already.
                Ok("aside") => {
                    let query = cb_types::EntryQuery { limit: 100, ..Default::default() };
                    let notes = block_on(cb_ui_kit::core(cx).query_entries(query)).expect("notes").items;
                    let quote = notes.iter().find(|n| n.kind == cb_types::EntryKind::Quote).expect("a quotation");
                    let others = notes.iter().filter(|n| n.kind != cb_types::EntryKind::Quote).take(2);
                    e.set_aside(others.chain([quote]).map(|n| n.id).collect(), window, cx);
                    e.insert_note(quote.id, quote.kind, window, cx);
                    e.set_pane(cb_ui_screens::essay::Pane::Related, cx);
                }
                Ok("link") => e.editor.update(cx, |v, cx| v.open_bar(cb_ui_richtext::BarKind::Link, window, cx)),
                _ => {}
            }
            if !e.side_open && !matches!(bar.as_deref(), Ok("find" | "link" | "rename" | "text")) {
                e.toggle_side(cx);
            }
        });
    } else if let Ok(book) = view.clone().downcast::<BookScreen>() {
        // CB_BAR=quote: a quotation with its source; page: a passage from a web page.
        let text = match std::env::var("CB_BAR").as_deref() {
            Ok("waits") => "I think walking helps me think. The thought keeps the pace of the feet.",
            Ok("page") => {
                "\u{201C}What does it take for a person to persist from one time to another?\u{201D}\n\u{2014} Personal Identity \
                 (Stanford Encyclopedia of Philosophy), https://plato.stanford.edu/entries/identity-personal/\n\nPerhaps nothing."
            }
            Ok("quote") => "\u{201C}We suffer more often in imagination than in reality.\u{201D} \u{2014} Seneca, Letters, 13",
            _ => "",
        };
        if !text.is_empty() {
            let id = cb_types::EntryId::new();
            drop(cb_ui_kit::core(cx).capture(cb_types::Capture {
                id,
                text: text.into(),
                origin: cb_types::EntryOrigin::QuickCapture,
                kind_hint: None,
                author: None,
                work: None,
                locator: None,
                user_source: None,
                tags: vec![],
                private: false,
                enrich: true,
                context: None,
            }));
            return book.update(cx, |b, cx| b.select(id, cx));
        }
        // CB_BAR=picked: three notes picked; menu: the menu of a note. For both an essay was open before.
        if let Ok(bar @ ("picked" | "menu")) = std::env::var("CB_BAR").as_deref() {
            let essay = ws.read(cx).essays.first().map(|e| e.id);
            ws.update(cx, |ws, cx| {
                ws.open(Screen::Essay { doc: essay }, window, cx);
                ws.open(Screen::Book, window, cx);
            });
            return book.update(cx, |b, cx| {
                let is_quote = |e: &&cb_types::EntrySummary| e.kind == cb_types::EntryKind::Quote;
                let quotes = b.entries.iter().filter(is_quote).take(2);
                let notes: Vec<_> = quotes.chain(b.entries.iter().find(|e| !is_quote(e))).map(|e| e.id).collect();
                b.select(notes[0], cx);
                if bar == "menu" {
                    b.menu_open = true;
                } else {
                    notes[1..].iter().for_each(|id| b.pick(*id, cx));
                }
            });
        }
        // CB_BAR=review shows the new notes one at a time; offline an open note without reading; used one that is in
        // an essay.
        let bar = std::env::var("CB_BAR").unwrap_or_default();
        if bar == "review" {
            return book.update(cx, |b, cx| b.start_review(window, cx));
        }
        // CB_BAR=toread: the readings kept for later, some of them read.
        if bar == "toread" {
            return to_read(&book, cx);
        }
        if bar == "offline" {
            drop(cb_ui_kit::core(cx).update_settings(cb_types::SettingsEdit::set("/network/offline", true.into())));
        }
        book.update(cx, |b, cx| {
            let wanted = match bar.as_str() {
                "offline" => b.entries.iter().find(|e| e.resources == 0),
                "used" => b.entries.iter().find(|e| e.placed_in_docs > 0),
                _ => None,
            };
            if let Some(id) = wanted.map(|e| e.id) {
                return b.select(id, cx);
            }
            // A note with reading to show, if there is one.
            let with_reading = b.entries.iter().find(|e| e.resources > 1).or(b.entries.first());
            if let Some(id) = with_reading.map(|e| e.id) {
                b.select(id, cx);
            }
            // With CB_DO="press e" it is being changed.
            b.focus.focus(window, cx);
        });
    } else if std::env::var("CB_BAR").as_deref() == Ok("passage") {
        // A dialogue about a long passage.
        let talk = block_on(cb_ui_kit::core(cx).start_dialogue(cb_types::StartDialogue {
            mode: cb_types::DialogueMode::Open,
            seed: cb_types::Seed::Text(LONG_MESSAGE.into()),
            title: None,
            first_message: Some("Is a tree a way of counting, then?".into()),
            challenge: cb_types::Challenge::Gentle,
            use_book: false,
            depth: None,
        }));
        let talk = talk.expect("a dialogue");
        ws.update(cx, |ws, cx| ws.open(Screen::Dialogue { id: Some(talk.id) }, window, cx));
    } else if let Ok(dialogue) = view.clone().downcast::<DialogueScreen>() {
        // CB_BAR=mode chooses a way to discuss with an empty box; fails shows a reply that broke off; better turns
        // "Think twice" on; working and silent: in the middle of a long reply.
        dialogue.update(cx, |d, cx| match std::env::var("CB_BAR").as_deref() {
            Ok("mode") => d.choose_mode(cb_types::DialogueMode::Socratic, window, cx),
            Ok(bar @ ("working" | "silent")) => {
                d.choose_depth(cb_types::Depth::ThinkFirst, window, cx);
                d.set_draft("Is boredom a precondition for original thought? [stalls]", window, cx);
                d.send(None, window, cx);
                in_the_middle(if bar == "silent" { 22_000 } else { 0 }, cx);
            }
            // typing leaves a long message in the box, long sends it.
            Ok("typing") => d.set_draft(LONG_MESSAGE, window, cx),
            Ok("long") => {
                d.set_draft(LONG_MESSAGE, window, cx);
                d.send(None, window, cx);
            }
            Ok(bar) => {
                d.choose_depth(if bar == "better" { cb_types::Depth::ThinkTwice } else { cb_types::Depth::RightAway }, window, cx);
                let fails = if bar == "fails" { " [fails]" } else { "" };
                d.set_draft(&format!("Is boredom a precondition for original thought?{fails}"), window, cx);
                d.send(None, window, cx);
            }
            Err(_) => {
                d.set_draft("Is boredom a precondition for original thought?", window, cx);
                d.send(None, window, cx);
            }
        });
    } else if let Ok(settings) = view.downcast::<SettingsScreen>() {
        settings.update(cx, |s, cx| {
            use cb_ui_screens::settings::Page;
            // CB_BAR=writing shows that page, backups|restore shows that page, or its question about going back to a backup.
            let bar = std::env::var("CB_BAR").unwrap_or_default();
            if bar == "meaning" {
                // CB_BAR=meaning: the extra model that matches notes by meaning is not there.
                let name = "qwen3-embedding:0.6b".to_string();
                s.meaning.update(cx, |m, _| m.state = cb_ui_screens::meaning::State::Missing { name, why: None });
            }
            s.page = if matches!(bar.as_str(), "backups" | "restore") { Page::Backups } else { Page::LocalAi };
            // CB_BAR=writing shows the Writing page.
            s.page = match bar.as_str() {
                "backups" | "restore" => Page::Backups,
                "writing" => Page::Writing,
                _ => Page::LocalAi,
            };
            if bar == "restore" {
                cb_ui_screens::backups::set_restart(cx, |_, _| {});
                s.backups.update(cx, |p, _| p.asking = Some("24 hours ago".into()));
            }
            cx.notify();
        });
    }
}
