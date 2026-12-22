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
use gpui_kit::{AppContext as _, Entity};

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
