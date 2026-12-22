//! Headless UI tests for the lecture video tab, side-by-side note taking, typing auto-pause,
//! timestamp insertion, and Video settings page.

mod common;

use std::path::PathBuf;

use cb_types::settings::SettingsEdit;
use cb_types::{SessionState, TabState};
use cb_ui_kit::Screen;
use cb_ui_kit::workspace::WorkspaceEvent;
use cb_ui_richtext::RichTextView;
use cb_ui_screens::settings::Page;
use cb_ui_screens::{EssayScreen, SettingsScreen, VideoScreen};
use common::*;
use gpui_kit::{AppContext as _, Entity, px};

fn sample_video_path() -> PathBuf {
    PathBuf::from("Hegel Lecture 01.mp4")
}

fn find_video(h: &mut H) -> Entity<VideoScreen> {
    let ws = h.ws.clone();
    h.cx.update(|cx| {
        ws.read(cx)
            .tabs
            .iter()
            .find_map(|t| t.view.view.clone().downcast::<VideoScreen>().ok())
            .expect("a VideoScreen tab")
    })
}

#[test]
fn video_opens_beside_essay_and_inserts_timestamp() {
    let mut h = open(Screen::Essay { doc: None });
    let (essay, editor) = essay_with_text(&mut h);

    // Open a video beside the essay, as when taking lecture notes.
    let ws = h.ws.clone();
    let path = sample_video_path();
    h.with(&ws, |ws, window, cx| ws.open_to_read(Screen::Video { path }, window, cx));
    h.render();

    let video = find_video(&mut h);
    h.cx.update(|cx| {
        let w = ws.read(cx);
        assert!(w.in_sight(essay.entity_id()), "essay stays visible beside the video");
        assert!(w.in_sight(video.entity_id()), "video is visible beside the essay");
        assert_eq!(video.read(cx).title, "Hegel Lecture 01");
    });

    // Inserting a timestamp lands in the essay and marks the video timeline.
    h.with(&video, |v, window, cx| v.insert_timestamp(window, cx));
    h.render();
    h.cx.update(|cx| {
        let md = editor.read(cx).save_markdown();
        assert!(md.contains("[0:00]"), "essay should receive the timestamp tag, got: {md}");
        assert_eq!(video.read(cx).bookmarks.len(), 1);
    });
}

#[test]
fn typing_in_essay_auto_pauses_playing_video() {
    let mut h = open(Screen::Essay { doc: None });
    let (essay, _) = essay_with_text(&mut h);

    let ws = h.ws.clone();
    let path = sample_video_path();
    h.with(&ws, |ws, window, cx| ws.open_to_read(Screen::Video { path }, window, cx));
    h.render();

    let video = find_video(&mut h);
    // Start playback on the video tab.
    h.with(&video, |v, _, cx| v.toggle_play_pause(cx));
    h.cx.update(|cx| assert!(video.read(cx).is_playing()));

    // Return focus to the essay pane and type a character.
    h.with(&ws, |ws, window, cx| {
        let ix = ws.tabs.iter().position(|t| t.id() == essay.entity_id()).expect("essay tab");
        ws.activate(ix, window, cx);
    });
    h.render();

    h.press("a");
    h.cx.update(|cx| {
        assert!(
            video.read(cx).is_auto_paused(),
            "typing in the essay pane should auto-pause the visible playing video"
        );
    });
}

/// A video beside an essay, with the keyboard in the essay. The file does not exist, which the page learns as soon as
/// time passes: what is about playing has to come before that.
fn beside_an_essay() -> (H, Entity<EssayScreen>, Entity<RichTextView>, Entity<VideoScreen>) {
    let mut h = open(Screen::Essay { doc: None });
    let (essay, editor) = essay_with_text(&mut h);
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.open_to_read(Screen::Video { path: sample_video_path() }, window, cx));
    h.render();
    let video = find_video(&mut h);
    to_the_essay(&mut h, &essay);
    (h, essay, editor, video)
}

fn to_the_essay(h: &mut H, essay: &Entity<EssayScreen>) {
    let (ws, id) = (h.ws.clone(), essay.entity_id());
    h.with(&ws, |ws, window, cx| {
        let ix = ws.tabs.iter().position(|t| t.id() == id).expect("the essay's tab");
        ws.activate(ix, window, cx);
    });
    h.render();
}

fn is_playing(h: &mut H, video: &Entity<VideoScreen>) -> bool {
    h.cx.update(|cx| video.read(cx).is_playing())
}

fn text(h: &mut H, editor: &Entity<RichTextView>) -> String {
    h.cx.update(|cx| editor.read(cx).save_markdown())
}

/// Whether nothing in the app has used the key, so that Windows gets it.
fn is_left_to_windows(h: &mut H, key: &'static str) -> bool {
    let any = h.any();
    let keystroke = gpui_kit::Keystroke::parse(key).unwrap();
    let down = gpui_kit::KeyDownEvent { keystroke, is_held: false, prefer_character_input: false };
    let done = h.cx.update_window(any, |_, window, cx| window.dispatch_event(gpui_kit::PlatformInput::KeyDown(down), cx));
    h.render();
    done.unwrap().propagate
}

fn place_kept(core: &std::sync::Arc<dyn cb_api::CoreApi>) -> Option<f32> {
    futures_block(core.session()).tabs.iter().find(|t| t.kind == TabState::VIDEO).map(|t| t.scroll_y)
}

#[test]
fn skipping_and_jumping_are_remembered() {
    let (mut h, _, _, video) = beside_an_essay();
    let core = h.core.clone();
    // Nothing waits to be written, so each jump asks at once what is to be kept.
    h.settle("the open pages are kept", |_| place_kept(&core) == Some(0.));
    h.with(&video, |v, _, cx| v.seek_to(1200., cx));
    h.with(&video, |v, _, cx| v.skip(true, cx));
    let at = h.cx.update(|cx| video.read(cx).snapshot.position_secs);
    assert!(at > 1200., "{at}");
    h.settle("the place is kept", |_| place_kept(&core) == Some(at as f32));
    h.with(&video, |v, _, cx| v.skip(false, cx));
    h.settle("the new place is kept", |_| place_kept(&core) == Some(1200.));
}

#[test]
fn a_video_opens_again_where_it_was_left() {
    let h = open(Screen::Welcome);
    let tab = TabState { kind: TabState::VIDEO.into(), target: "Hegel Lecture 01.mp4".into(), scroll_y: 2400., ..TabState::default() };
    futures_block(h.core.save_session(SessionState { tabs: vec![tab], ..SessionState::default() }));
    let mut h = open_on(h.core.clone(), None);
    let ws = h.ws.clone();
    h.settle("the video", |cx| ws.read(cx).tabs.iter().any(|t| matches!(t.screen, Screen::Video { .. })));
    let video = find_video(&mut h);
    let at = |h: &mut H| h.cx.update(|cx| video.read(cx).snapshot.position_secs);
    assert_eq!(at(&mut h), 2400.);
    // The file is not there: the place is not lost over that.
    h.settle("that it is not there", |cx| video.read(cx).snapshot.error.is_some());
    assert_eq!(at(&mut h), 2400.);
    let core = h.core.clone();
    assert_eq!(place_kept(&core), Some(2400.));
    // And it is not kept for ever.
    h.with(&video, |v, _, cx| v.seek_to(3300., cx));
    h.settle("the new place", |_| place_kept(&core) == Some(3300.));
}

#[test]
fn closing_the_window_stops_the_video_and_keeps_the_exact_place() {
    let (mut h, _, _, video) = beside_an_essay();
    h.with(&video, |v, _, cx| v.toggle_play_pause(cx));
    h.with(&video, |v, _, _| v.snapshot.position_secs = 1234.5);
    h.cx.update(cb_ui_screens::video::pause_all);
    let ws = h.ws.clone();
    let written = h.with(&ws, |ws, _, cx| ws.remember_now(cx)).expect("something is open");
    futures_block(written);
    assert!(!is_playing(&mut h, &video));
    let core = h.core.clone();
    assert_eq!(place_kept(&core), Some(1234.5));
}

#[test]
fn a_hidden_video_still_hears_the_shortcuts_and_the_typing() {
    let (mut h, essay, _, video) = beside_an_essay();
    // In focus mode only the essay is shown.
    h.press("f11");
    let ws = h.ws.clone();
    assert!(!h.cx.update(|cx| ws.read(cx).in_sight(video.entity_id())), "it is hidden");
    h.press("alt-space");
    assert!(is_playing(&mut h, &video));
    h.press("alt-right");
    assert!(h.cx.update(|cx| video.read(cx).snapshot.position_secs) > 0.);
    h.press("a");
    assert!(h.cx.update(|cx| video.read(cx).is_auto_paused()), "it stops for typing");
    h.press("alt-space");
    h.press("alt-space");
    assert!(!is_playing(&mut h, &video) && !h.cx.update(|cx| video.read(cx).is_auto_paused()));
    assert!(h.cx.update(|cx| ws.read(cx).in_use(essay.entity_id())), "the essay stays in use");
}

#[test]
fn only_what_is_typed_in_a_text_box_stops_it() {
    let (mut h, ..) = beside_an_essay();
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.open(Screen::Book, window, cx));
    h.render();
    // A page of notes takes letters as commands.
    let book = h.active::<cb_ui_screens::BookScreen>();
    h.with(&book, |b, window, cx| window.focus(&b.focus, cx));
    let heard = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = heard.clone();
    let _listening = h.cx.update(|cx| {
        cx.subscribe(&ws, move |_, ev: &WorkspaceEvent, _| {
            count.set(count.get() + u32::from(matches!(ev, WorkspaceEvent::TypingActivity { .. })));
        })
    });
    h.press("space");
    h.press("j");
    assert_eq!(heard.get(), 0, "these are commands");
    h.press("ctrl-j");
    h.press("j");
    assert_eq!(heard.get(), 1, "this is a word of a new note");
}

#[test]
fn a_timestamp_is_not_written_behind_a_dialog() {
    let (mut h, _, editor, _) = beside_an_essay();
    let before = text(&mut h, &editor);
    h.press("ctrl-j");
    assert!(h.has_overlay());
    h.press("ctrl-alt-t");
    assert_eq!(text(&mut h, &editor), before);
    h.close_overlay();
    h.render();
    h.press("ctrl-alt-t");
    assert!(text(&mut h, &editor).contains("[0:00]"));
}

#[test]
fn a_timestamp_is_copied_when_the_essay_can_only_be_read() {
    let (mut h, _, editor, video) = beside_an_essay();
    let before = text(&mut h, &editor);
    h.with(&editor, |v, _, _| v.read_only = true);
    h.with(&video, |v, window, cx| {
        v.snapshot.position_secs = 862.;
        v.insert_timestamp(window, cx);
    });
    assert_eq!(text(&mut h, &editor), before);
    let copied = h.cx.update(|cx| cx.read_from_clipboard()).and_then(|c| c.text());
    assert_eq!(copied.as_deref(), Some("[14:22]"));
}

#[test]
fn without_a_video_its_keys_are_left_to_windows() {
    let mut h = open(Screen::Essay { doc: None });
    essay_with_text(&mut h);
    assert!(is_left_to_windows(&mut h, "alt-space"), "it opens the window's menu");
    let (mut h, ..) = beside_an_essay();
    assert!(!is_left_to_windows(&mut h, "alt-space"));
}

#[test]
fn space_presses_the_button_that_tab_has_reached() {
    let (mut h, _, _, video) = beside_an_essay();
    h.with(&video, |v, window, cx| {
        v.toggle_play_pause(cx);
        window.focus(&v.focus, cx);
    });
    h.press("space");
    assert!(!is_playing(&mut h, &video), "on the page it pauses");
    h.press("space");
    assert!(is_playing(&mut h, &video));
    let pauses = |h: &mut H| h.cx.update(|cx| cb_ui_screens::video::settings_view::current(cx).pause_on_typing);
    let before = pauses(&mut h);
    // The first button of the page: pausing while typing, on or off.
    h.press("tab");
    h.press("space");
    assert!(is_playing(&mut h, &video), "the video goes on");
    assert_ne!(pauses(&mut h), before, "the button was pressed");
}

#[test]
fn video_settings_page_opens_and_persists_changes() {
    let mut h = open(Screen::Welcome);
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.show_video_settings(window, cx));
    h.render();

    let st = h.active::<SettingsScreen>();
    h.cx.update(|cx| assert_eq!(st.read(cx).page, Page::Video));
    h.render();

    let updated = futures_block(
        h.core
            .update_settings(SettingsEdit::set("/video/resume_delay_ms", serde_json::json!(4000))),
    );
    assert_eq!(updated.video.resume_delay_ms, 4000);
    h.settle("video settings synced", |cx| {
        cb_ui_screens::video::settings_view::current(cx).resume_delay_ms == 4000
    });
}

/// The paragraphs of a text with the times they have.
fn times(h: &mut H, editor: &Entity<RichTextView>) -> Vec<(String, Vec<String>)> {
    h.cx.update(|cx| {
        let blocks = &editor.read(cx).editor.doc.blocks;
        blocks.iter().map(|b| (b.text().to_owned(), b.times.iter().map(|t| t.label()).collect())).collect()
    })
}

fn labels(h: &mut H, editor: &Entity<RichTextView>) -> Vec<String> {
    times(h, editor).into_iter().flat_map(|(_, times)| times).collect()
}

/// An empty essay with a video beside it that stands at this place. The keyboard is in the essay.
fn watching(at: f64) -> (H, Entity<EssayScreen>, Entity<RichTextView>, Entity<VideoScreen>) {
    let (mut h, essay, editor, video) = beside_an_essay();
    h.with(&editor, |v, window, cx| v.load_markdown("", window, cx));
    h.with(&video, |v, _, _| v.snapshot.position_secs = at);
    h.render();
    (h, essay, editor, video)
}

fn links(h: &mut H) -> bool {
    h.cx.update(|cx| cb_ui_screens::video::settings_view::current(cx).time_links)
}

/// Where on the page a time is.
fn place_of(h: &mut H, time: &'static str) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    h.render();
    let any = h.any();
    gpui_kit::VisualTestContext::from_window(any, &h.cx).debug_bounds(time).unwrap_or_else(|| panic!("no {time}"))
}

/// Clicks it, as with the mouse.
fn click_time(h: &mut H, time: &'static str) {
    let at = place_of(h, time).center();
    click(h, at.x.into(), at.y.into());
}

#[test]
fn what_is_begun_during_a_video_gets_its_time() {
    let (mut h, _, editor, video) = watching(862.4);
    type_text(&mut h, "Why does he say so?");
    assert_eq!(times(&mut h, &editor), [("Why does he say so?".to_owned(), vec!["14:22".to_owned()])]);
    // The time is that of the first letter, and going on with the paragraph changes nothing.
    h.with(&video, |v, _, _| v.snapshot.position_secs = 900.);
    type_text(&mut h, " And why now?");
    assert_eq!(labels(&mut h, &editor), ["14:22"]);
    h.press("enter");
    assert_eq!(labels(&mut h, &editor), ["14:22"], "an empty line has none yet");
    type_text(&mut h, "Another thing.");
    assert_eq!(labels(&mut h, &editor), ["14:22", "15:00"]);
    // The file has them as links, before the words.
    let text = text(&mut h, &editor);
    assert!(text.contains("[14:22]("), "{text}");
    assert!(text.contains("Why does he say so? And why now?"), "{text}");
}

#[test]
fn what_is_written_already_gets_no_time() {
    let (mut h, _, editor, video) = beside_an_essay();
    h.with(&video, |v, _, _| v.snapshot.position_secs = 862.);
    type_text(&mut h, "More. ");
    assert!(labels(&mut h, &editor).is_empty());
}

#[test]
fn a_video_that_was_not_begun_gives_no_time() {
    let (mut h, _, editor, _) = watching(0.);
    type_text(&mut h, "Before it.");
    assert!(labels(&mut h, &editor).is_empty());
    let (mut h, _, editor, video) = watching(0.);
    h.with(&video, |v, _, cx| v.toggle_play_pause(cx));
    type_text(&mut h, "At once.");
    assert_eq!(labels(&mut h, &editor), ["0:00"]);
}

#[test]
fn the_times_stand_in_the_right_margin() {
    let (mut h, _, editor, _) = watching(862.);
    type_text(&mut h, &"Boredom and attention shape the imagination of a writer. ".repeat(8));
    let place = |h: &mut H, page| {
        let (time, page) = (place_of(h, "time 14:22"), place_of(h, page));
        let text = h.cx.update(|cx| {
            let shared = editor.read(cx).shared.borrow();
            shared.visible[0].origin.x + shared.column_width.unwrap()
        });
        (time, text, page)
    };
    let at_the_edge = |h: &mut H, name| {
        let (time, text, page) = place(h, name);
        assert!(time.left() >= text, "beside the text: {time:?}, {text:?}");
        let from_edge = f32::from(page.right() - time.right());
        assert!((14. ..20.).contains(&from_edge), "at the page's edge: {time:?}, {page:?}");
    };
    at_the_edge(&mut h, "left-page");
    // Alone on the page it keeps to the margin too.
    h.press("f11");
    assert!(!sees(&mut h, "At 14:22 in"), "focus mode shows the text alone");
    h.press("f11");
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.show_one_page(window, cx));
    at_the_edge(&mut h, "only-page");
    // On a very wide one it is not so far away that one could not find its paragraph.
    let any = h.any();
    h.cx.simulate_window_resize(any, gpui_kit::size(px(2400.), px(900.)));
    let (time, text, page) = place(&mut h, "only-page");
    assert!(page.right() - text > px(500.), "{page:?}");
    let from_text = f32::from(time.left() - text);
    assert!((200. ..300.).contains(&from_text), "{time:?}, {text:?}");
}

#[test]
fn a_time_takes_no_room_from_the_lines_where_there_is_enough() {
    let (mut h, _, editor, video) = watching(0.);
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.show_one_page(window, cx));
    type_text(&mut h, "Before.");
    let width = |h: &mut H| {
        h.render();
        h.cx.update(|cx| editor.read(cx).shared.borrow().column_width.unwrap())
    };
    let before = width(&mut h);
    h.with(&video, |v, _, _| v.snapshot.position_secs = 3700.);
    h.with(&video, |v, _, cx| v.toggle_play_pause(cx));
    h.press("enter");
    type_text(&mut h, "During.");
    assert_eq!(labels(&mut h, &editor), ["1:01:40"]);
    assert_eq!(width(&mut h), before);
}

#[test]
fn the_find_bar_is_in_front_of_the_times() {
    let (mut h, _, editor, video) = watching(862.);
    type_text(&mut h, "Why?");
    h.with(&video, |v, _, _| v.snapshot.position_secs = 20.);
    h.press("ctrl-f");
    assert!(h.cx.update(|cx| editor.read(cx).open_bar_kind()).is_some());
    use gpui_kit::test::TestWindowExt as _;
    let any = h.any();
    h.cx.update_window(any, |_, window, cx| window.click("bar-close", cx)).unwrap();
    h.render();
    assert!(h.cx.update(|cx| editor.read(cx).open_bar_kind()).is_none(), "the click is for the bar");
    assert_eq!(h.cx.update(|cx| video.read(cx).snapshot.position_secs), 20.);
    place_of(&mut h, "time 14:22");
}

/// The first video plays; another was opened in front of it and stands still at five minutes.
fn two_videos() -> (H, Entity<VideoScreen>, Entity<VideoScreen>) {
    let (mut h, essay, _, first) = watching(862.);
    h.with(&first, |v, _, cx| v.toggle_play_pause(cx));
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.open_to_read(Screen::Video { path: "Kant Lecture 02.mp4".into() }, window, cx));
    let second = h.cx.update(|cx| {
        let mut all = ws.read(cx).tabs.iter().filter_map(|t| t.view.view.clone().downcast::<VideoScreen>().ok());
        all.find(|v| *v != first).expect("the other video")
    });
    h.with(&second, |v, _, _| v.snapshot.position_secs = 300.);
    to_the_essay(&mut h, &essay);
    h.cx.update(|cx| {
        let ws = ws.read(cx);
        assert!(ws.in_sight(second.entity_id()) && !ws.in_sight(first.entity_id()));
    });
    (h, first, second)
}

#[test]
fn of_two_videos_the_one_that_is_heard_counts() {
    let (mut h, first, second) = two_videos();
    let now = |h: &mut H| h.cx.update(|cx| cb_ui_screens::video::watched_now(cx).map(|t| t.says()));
    assert_eq!(now(&mut h).as_deref(), Some("At 14:22 in Hegel Lecture 01"));
    h.with(&first, |v, _, cx| v.toggle_play_pause(cx));
    assert_eq!(now(&mut h).as_deref(), Some("At 5:00 in Kant Lecture 02"), "the one that is seen");
    h.with(&second, |v, _, _| v.snapshot.position_secs = 0.);
    assert_eq!(now(&mut h), None);
}

#[test]
fn a_video_that_waits_out_of_sight_counts_until_another_is_played() {
    let (mut h, first, second) = two_videos();
    futures_block(h.core.update_settings(SettingsEdit::set("/video/auto_resume", false.into())));
    h.settle("the setting", |cx| !cb_ui_screens::video::settings_view::current(cx).auto_resume);
    // The key that begins the paragraph has stopped it already.
    h.press("x");
    assert!(h.cx.update(|cx| first.read(cx).is_auto_paused()));
    let now = |h: &mut H| h.cx.update(|cx| cb_ui_screens::video::watched_now(cx).map(|t| t.says()));
    assert_eq!(now(&mut h).as_deref(), Some("At 14:22 in Hegel Lecture 01"));
    // The other one is watched for a while.
    h.with(&second, |v, _, cx| v.toggle_play_pause(cx));
    h.with(&second, |v, _, cx| v.toggle_play_pause(cx));
    assert!(!h.cx.update(|cx| first.read(cx).is_auto_paused()));
    assert_eq!(now(&mut h).as_deref(), Some("At 5:00 in Kant Lecture 02"));
}

#[test]
fn a_note_begun_from_a_video_is_about_that_one() {
    for (at, label) in [(300., Some("5:00")), (0., None)] {
        let (mut h, first, second) = two_videos();
        h.with(&second, |v, window, cx| {
            v.snapshot.position_secs = at;
            window.focus(&v.focus, cx);
        });
        assert!(is_playing(&mut h, &first));
        use gpui_kit::test::TestQueryExt as _;
        let any = h.any();
        let note = h.cx.update_window(any, |_, window, _| window.find_by_label("Note").bounds().center()).unwrap();
        click(&mut h, note.x.into(), note.y.into());
        let cap = capture_box(&mut h);
        let (video, source) = h.cx.update(|cx| {
            let cap = cap.read(cx);
            (cap.video.as_ref().map(|t| t.label()), cap.source.clone().expect("the video").work)
        });
        assert_eq!(video.as_deref(), label);
        assert!(source.starts_with("Kant Lecture 02"), "{source}");
    }
}

#[test]
fn going_back_to_one_video_stops_the_other() {
    let (mut h, first, second) = two_videos();
    h.with(&first, |v, _, cx| v.toggle_play_pause(cx));
    h.with(&second, |v, _, cx| v.toggle_play_pause(cx));
    let path = sample_video_path().to_str().unwrap().to_owned();
    let time = cb_richtext::VideoTime::new(60, cb_richtext::Video::File(path), "Hegel Lecture 01");
    let any = h.any();
    h.cx.update_window(any, |_, window, cx| cb_ui_screens::video::watch(&time, window, cx)).unwrap();
    h.render();
    assert!(is_playing(&mut h, &first) && !is_playing(&mut h, &second));
    assert_eq!(h.cx.update(|cx| first.read(cx).snapshot.position_secs), 60.);
}

#[test]
fn a_discussion_is_not_told_where_the_video_is() {
    let (mut h, essay, ..) = watching(862.);
    type_text(&mut h, "Why does he say that all of it is one?");
    h.press("enter");
    h.with(&essay, |e, _, cx| e.set_pane(cb_ui_screens::essay::Pane::Discuss, cx));
    h.render();
    let question = h.cx.update(|cx| essay.read(cx).discuss.clone());
    h.with(&question, |q, window, cx| q.focus(window, cx));
    type_text(&mut h, "What is one?");
    h.press("enter");
    let ws = h.ws.clone();
    let dialogue = |cx: &gpui_kit::App| {
        ws.read(cx).tabs.iter().find_map(|t| t.view.view.clone().downcast::<cb_ui_screens::DialogueScreen>().ok())
    };
    h.settle("the dialogue", |cx| dialogue(cx).is_some_and(|d| d.read(cx).view.is_some()));
    let given = h.cx.update(|cx| dialogue(cx).unwrap().read(cx).view.as_ref().unwrap().seed_text.clone());
    assert!(given.contains("Why does he say that all of it is one?"), "{given}");
    assert!(!given.contains("file:") && !given.contains("14:22") && !given.contains("Hegel"), "{given}");
}

fn sees(h: &mut H, name: &str) -> bool {
    control_names(h).iter().any(|n| n.contains(name))
}

#[test]
fn a_click_on_a_time_goes_back_and_plays() {
    let (mut h, essay, editor, video) = watching(862.);
    type_text(&mut h, "Why?");
    h.with(&video, |v, _, cx| v.seek_to(2000., cx));
    assert!(sees(&mut h, "At 14:22 in Hegel Lecture 01"), "a screen reader says it in full");
    click_time(&mut h, "time 14:22");
    assert_eq!(h.cx.update(|cx| video.read(cx).snapshot.position_secs), 862.);
    assert!(is_playing(&mut h, &video));
    let ws = h.ws.clone();
    assert!(h.cx.update(|cx| ws.read(cx).in_use(essay.entity_id())), "the essay stays in use");
    // One goes on writing where one was, and that stops the video.
    type_text(&mut h, " Because.");
    assert_eq!(times(&mut h, &editor), [("Why? Because.".to_owned(), vec!["14:22".to_owned()])]);
    // One that plays goes on playing.
    h.with(&video, |v, _, cx| {
        if !v.is_playing() {
            v.toggle_play_pause(cx);
        }
        v.seek_to(3000., cx);
    });
    click_time(&mut h, "time 14:22");
    assert!(is_playing(&mut h, &video));
    assert_eq!(h.cx.update(|cx| video.read(cx).snapshot.position_secs), 862.);
}

#[test]
fn a_video_that_was_closed_opens_again_at_the_time() {
    let folder = std::env::temp_dir().join(format!("common-times-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("Plato [draft].mp4");
    std::fs::write(&file, b"no real video").unwrap();
    let mut h = open(Screen::Essay { doc: None });
    let (essay, editor) = essay_with_text(&mut h);
    h.with(&editor, |v, window, cx| v.load_markdown("", window, cx));
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.open_to_read(Screen::Video { path: file.clone() }, window, cx));
    h.render();
    let video = find_video(&mut h);
    to_the_essay(&mut h, &essay);
    h.with(&video, |v, _, _| v.snapshot.position_secs = 3700.);
    type_text(&mut h, "Why?");
    let id = video.entity_id();
    drop(video);
    let close = |h: &mut H, id| {
        h.with(&ws, |ws, window, cx| {
            let ix = ws.tabs.iter().position(|t| t.id() == id).expect("the video's tab");
            ws.close_tab(ix, window, cx);
        });
        h.render();
    };
    close(&mut h, id);
    let videos = |h: &mut H| h.cx.update(|cx| ws.read(cx).tabs.iter().filter(|t| t.screen.is_video()).count());
    assert_eq!(videos(&mut h), 0);
    click_time(&mut h, "time 1:01:40");
    assert_eq!(videos(&mut h), 1);
    let video = find_video(&mut h);
    assert_eq!(h.cx.update(|cx| video.read(cx).snapshot.position_secs), 3700.);
    assert!(h.cx.update(|cx| ws.read(cx).in_sight(essay.entity_id())), "beside the essay");
    // One that is no longer there is not opened, and that is said.
    let id = video.entity_id();
    drop(video);
    close(&mut h, id);
    std::fs::remove_dir_all(&folder).unwrap();
    to_the_essay(&mut h, &essay);
    click_time(&mut h, "time 1:01:40");
    assert_eq!(videos(&mut h), 0);
    let told = h.cx.update(|cx| ws.read(cx).told().map(|t| t.to_string()).unwrap_or_default());
    assert!(told.contains("Could not find video file"), "{told}");
}

#[test]
fn time_links_can_be_turned_off() {
    let (mut h, essay, editor, video) = watching(862.);
    type_text(&mut h, "One.");
    assert!(links(&mut h), "on at first");
    assert!(sees(&mut h, "Time links: On"));
    use gpui_kit::test::TestQueryExt as _;
    let any = h.any();
    let at = h.cx.update_window(any, |_, window, _| window.find_by_label("Time links: On").bounds().center()).unwrap();
    click(&mut h, at.x.into(), at.y.into());
    assert!(!links(&mut h));
    assert!(sees(&mut h, "Time links: Off"));
    to_the_essay(&mut h, &essay);
    h.press("enter");
    type_text(&mut h, "Two.");
    assert_eq!(labels(&mut h, &editor), ["14:22"], "what is there stays, and nothing is added");
    let core = h.core.clone();
    h.settle("it is kept", |_| !futures_block(core.settings()).video.time_links);
    // And on again from the palette.
    h.with(&video, |v, window, cx| window.focus(&v.focus, cx));
    h.press("ctrl-p");
    type_text(&mut h, "Toggle time links");
    h.press("enter");
    assert!(links(&mut h));
}

#[test]
fn a_time_can_be_taken_away_and_brought_back() {
    let (mut h, _, editor, _) = watching(862.);
    type_text(&mut h, "Why?");
    let (block, time) = h.cx.update(|cx| {
        let block = &editor.read(cx).editor.doc.blocks[0];
        (block.id, block.times[0].clone())
    });
    assert!(h.with(&editor, |v, window, cx| v.remove_time(block, &time, window, cx)));
    h.render();
    assert_eq!(text(&mut h, &editor).trim(), "Why?");
    assert!(!sees(&mut h, "At 14:22"));
    h.press("ctrl-z");
    assert_eq!(labels(&mut h, &editor), ["14:22"]);
    h.with(&editor, |v, _, _| v.read_only = true);
    assert!(!h.with(&editor, |v, window, cx| v.remove_time(block, &time, window, cx)), "not where one only reads");
}

#[test]
fn a_captured_note_keeps_the_place_in_the_video() {
    let (mut h, ..) = watching(862.);
    h.press("ctrl-j");
    h.render();
    let cap = capture_box(&mut h);
    let at = |h: &mut H| h.cx.update(|cx| cap.read(cx).video.as_ref().map(|t| t.label()));
    assert_eq!(at(&mut h).as_deref(), Some("14:22"));
    assert!(sees(&mut h, "At 14:22 in Hegel Lecture 01. Take this off the note"));
    type_text(&mut h, "Being is nothing.");
    h.press("ctrl-enter");
    let core = h.core.clone();
    let mut origin = None;
    h.settle("the note", |_| {
        let newest = futures_block(core.query_entries(cb_types::EntryQuery { limit: 1, ..Default::default() })).items.remove(0);
        let note = futures_block(core.entry_detail(newest.id)).expect("the note");
        origin = note.summary.display_text.contains("Being is nothing").then_some(note.origin);
        origin.is_some()
    });
    let Some(cb_types::EntryOrigin::Video { at }) = origin else { panic!("{origin:?}") };
    assert_eq!(at.name, "Hegel Lecture 01");
    assert_eq!(cb_richtext::VideoTime::read(&at.name, &at.address).map(|t| t.secs), Some(862));
}

#[test]
fn tab_indents_a_paragraph() {
    let (mut h, _, editor, _) = beside_an_essay();
    let any = h.any();
    let focused = |h: &mut H| h.cx.update_window(any, |_, window, cx| window.focused(cx)).unwrap();
    let was = focused(&mut h);
    h.press("ctrl-home");
    h.press("tab");
    let begins = |h: &mut H| h.cx.update(|cx| editor.read(cx).editor.doc.blocks[0].text().chars().take(5).collect::<String>());
    assert_eq!(begins(&mut h), "\u{2003}\u{2003}\u{2003}Bo");
    assert_eq!(focused(&mut h), was);
    h.press("shift-tab");
    assert_eq!(begins(&mut h), "Bored");
    h.press("tab");
    h.press("backspace");
    assert_eq!(begins(&mut h), "Bored", "it goes as one");
}
