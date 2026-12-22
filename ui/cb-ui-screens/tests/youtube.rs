//! Headless UI tests for YouTube videos in the video tab: the box for the link, and what the tab does with what YouTube's
//! player tells. There is no web view here; the messages of its page (video/youtube/player.html) are put in by hand.

mod common;

use cb_types::settings::SettingsEdit;
use cb_types::{SessionState, TabState};
use cb_ui_kit::Screen;
use cb_ui_kit::workspace::{AskForYouTube, youtube_link};
use cb_ui_richtext::RichTextView;
use cb_ui_screens::video::player::EngineState;
use cb_ui_screens::{EssayScreen, VideoScreen};
use common::*;
use gpui_kit::{AppContext as _, ClipboardItem, Entity, WindowVisibility, px, size};

const BUNNY: &str = "aqz-KE-bpKQ";
const OTHER: &str = "dQw4w9WgXcQ";

/// What the page tells of its player: 1 plays, 2 pauses, 0 is at the end.
fn tells(state: i32, at: f64, video: &str, title: &str) -> String {
    serde_json::json!({
        "state": state, "at": at, "length": 600, "rate": 1, "volume": 100, "muted": false, "video": video, "title": title,
    })
    .to_string()
}

fn hear(h: &mut H, video: &Entity<VideoScreen>, message: &str) {
    h.with(video, |v, _, cx| v.hear(message, cx));
}

/// Opens the video of this link as the box does.
fn open_link(h: &mut H, link: &str) -> Entity<VideoScreen> {
    let (ws, link) = (h.ws.clone(), youtube_link(link).expect("a link"));
    let id = link.video.clone();
    h.with(&ws, |ws, window, cx| ws.open_youtube(link, window, cx));
    h.render();
    find(h, &id).expect("the video")
}

fn find(h: &mut H, id: &str) -> Option<Entity<VideoScreen>> {
    let ws = h.ws.clone();
    h.cx.update(|cx| {
        let mut all = ws.read(cx).tabs.iter().filter_map(|t| t.view.view.clone().downcast::<VideoScreen>().ok());
        all.find(|v| v.read(cx).youtube_id() == Some(id))
    })
}

/// A YouTube video beside an essay with the keyboard in the essay. Its player is there and stands still.
fn beside_an_essay() -> (H, Entity<EssayScreen>, Entity<RichTextView>, Entity<VideoScreen>) {
    let mut h = open(Screen::Essay { doc: None });
    let (essay, editor) = essay_with_text(&mut h);
    let video = open_link(&mut h, "https://youtu.be/aqz-KE-bpKQ");
    h.settle("the stage", |cx| cb_ui_screens::online::is_known(cx));
    a_moment(&mut h);
    hear(&mut h, &video, r#"{"here":true}"#);
    hear(&mut h, &video, &tells(2, 0., BUNNY, ""));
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

/// From there Tab goes to the buttons of the page. In the essay it would indent.
fn to_the_video(h: &mut H, video: &Entity<VideoScreen>) {
    h.with(video, |v, window, cx| window.focus(&v.focus, cx));
    h.render();
}

fn plays(h: &mut H, video: &Entity<VideoScreen>) -> bool {
    h.cx.update(|cx| video.read(cx).is_playing())
}

fn waits_for_typing(h: &mut H, video: &Entity<VideoScreen>) -> bool {
    h.cx.update(|cx| video.read(cx).is_auto_paused())
}

/// What is said about something that was not done, also in focus mode.
fn told(h: &mut H) -> String {
    let ws = h.ws.clone();
    h.cx.update(|cx| ws.read(cx).told().map(|t| t.to_string()).unwrap_or_default())
}

/// Lets the page look around a few times.
fn a_moment(h: &mut H) {
    for _ in 0..4 {
        h.cx.executor().advance_clock(std::time::Duration::from_millis(100));
        h.render();
    }
}

fn goes_on_soon(h: &mut H) {
    futures_block(h.core.update_settings(SettingsEdit::set("/video/resume_delay_ms", serde_json::json!(500))));
    h.settle("the setting", |cx| cb_ui_screens::video::settings_view::current(cx).resume_delay_ms == 500);
}

fn tab_titles(h: &mut H) -> Vec<String> {
    let ws = h.ws.clone();
    h.cx.update(|cx| ws.read(cx).tabs.iter().filter(|t| t.screen.is_video()).map(|t| t.title.to_string()).collect())
}

fn the_box(h: &mut H) -> Entity<AskForYouTube> {
    let ws = h.ws.clone();
    h.cx.update(|cx| {
        let view = ws.read(cx).overlay_view().expect("a dialog").clone();
        view.downcast::<AskForYouTube>().ok().expect("the box for the link")
    })
}

fn in_the_box(h: &mut H) -> String {
    let asking = the_box(h);
    h.cx.update(|cx| asking.read(cx).input().read(cx).value().to_string())
}

fn copy(h: &mut H, text: &str) {
    h.cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned())));
}

#[test]
fn a_copied_link_opens_beside_the_essay() {
    let mut h = open(Screen::Essay { doc: None });
    let (essay, _) = essay_with_text(&mut h);
    copy(&mut h, " https://www.youtube.com/watch?v=aqz-KE-bpKQ&t=1m30s\n");
    h.press("ctrl-alt-y");
    assert_eq!(in_the_box(&mut h), "https://www.youtube.com/watch?v=aqz-KE-bpKQ&t=1m30s");
    h.press("enter");
    h.render();
    assert!(!h.has_overlay());
    let video = find(&mut h, BUNNY).expect("the video");
    let ws = h.ws.clone();
    h.cx.update(|cx| {
        let ws = ws.read(cx);
        assert!(ws.in_sight(essay.entity_id()) && ws.in_sight(video.entity_id()));
        assert_eq!(video.read(cx).snapshot.position_secs, 90.);
    });
    assert_eq!(tab_titles(&mut h), ["YouTube video"]);
    assert!(!plays(&mut h, &video), "it waits for the person");
}

#[test]
fn the_box_says_what_is_wrong_with_a_link() {
    let mut h = open(Screen::Welcome);
    // Only a link is taken over from the clipboard, not what somebody copied to paste elsewhere.
    copy(&mut h, "My notes on https://youtu.be/aqz-KE-bpKQ are private.");
    h.press("ctrl-alt-y");
    assert_eq!(in_the_box(&mut h), "");
    type_text(&mut h, "https://vimeo.com/76979871");
    h.press("enter");
    let asking = the_box(&mut h);
    let problem = |h: &mut H| h.cx.update(|cx| asking.read(cx).problem());
    assert_eq!(problem(&mut h), Some("This is not a link to a YouTube video."));
    type_text(&mut h, "x");
    assert_eq!(problem(&mut h), None);
    h.press("escape");
    assert!(!h.has_overlay());
    assert!(tab_titles(&mut h).is_empty());
}

#[test]
fn what_is_pasted_takes_the_place_of_the_link_that_was_found() {
    let mut h = open(Screen::Welcome);
    copy(&mut h, "https://youtu.be/aqz-KE-bpKQ");
    h.press("ctrl-alt-y");
    type_text(&mut h, "https://youtu.be/dQw4w9WgXcQ");
    press_named(&mut h, "Open");
    h.render();
    assert!(find(&mut h, OTHER).is_some() && find(&mut h, BUNNY).is_none());
}

#[test]
fn typing_pauses_it_and_it_goes_on_a_little_earlier() {
    let (mut h, _, _, video) = beside_an_essay();
    goes_on_soon(&mut h);
    let ordered = |h: &mut H| h.cx.update(|cx| video.read(cx).is_told_to_play());
    assert!(!ordered(&mut h));
    h.press("alt-space");
    assert!(plays(&mut h, &video) && ordered(&mut h));
    hear(&mut h, &video, &tells(1, 0.2, BUNNY, ""));
    h.with(&video, |v, _, cx| v.seek_to(100., cx));
    hear(&mut h, &video, &tells(1, 100., BUNNY, ""));
    h.press("a");
    assert!(waits_for_typing(&mut h, &video) && !ordered(&mut h));
    hear(&mut h, &video, &tells(2, 100.1, BUNNY, ""));
    h.settle("it goes on", |cx| video.read(cx).is_playing());
    assert!(ordered(&mut h));
    assert_eq!(h.cx.update(|cx| video.read(cx).snapshot.position_secs), 98.);
}

#[test]
fn a_pause_made_in_youtubes_player_is_not_undone() {
    let (mut h, _, _, video) = beside_an_essay();
    h.press("alt-space");
    hear(&mut h, &video, &tells(1, 5., BUNNY, ""));
    // They click into the picture and begin to write at once.
    hear(&mut h, &video, &tells(2, 5.2, BUNNY, ""));
    h.press("a");
    assert!(!plays(&mut h, &video));
    assert!(!waits_for_typing(&mut h, &video), "it does not go on by itself");
    // And they let it go on there.
    hear(&mut h, &video, &tells(1, 5.2, BUNNY, ""));
    h.settle("it plays", |cx| video.read(cx).is_playing());
    h.press("a");
    assert!(waits_for_typing(&mut h, &video));
}

#[test]
fn the_name_and_the_place_are_there_the_next_time() {
    let (mut h, _, _, video) = beside_an_essay();
    hear(&mut h, &video, &tells(2, 0., BUNNY, "Big Buck Bunny 60fps"));
    h.render();
    assert_eq!(tab_titles(&mut h), ["Big Buck Bunny 60fps"]);
    h.with(&video, |v, _, cx| v.seek_to(240., cx));
    let core = h.core.clone();
    let kept = |core: &std::sync::Arc<dyn cb_api::CoreApi>| {
        let tabs = futures_block(core.session()).tabs;
        tabs.into_iter().find(|t| t.kind == TabState::YOUTUBE).map(|t| (t.target, t.scroll_y))
    };
    let expected = Some(("aqz-KE-bpKQ Big Buck Bunny 60fps".to_owned(), 240.));
    h.settle("it is kept", |_| kept(&core) == expected);

    let mut h = open_on(core, None);
    let ws = h.ws.clone();
    h.settle("the video", |cx| ws.read(cx).tabs.iter().any(|t| t.screen.is_video()));
    assert_eq!(tab_titles(&mut h), ["Big Buck Bunny 60fps"]);
    let video = find(&mut h, BUNNY).expect("the video");
    let (at, title) = h.cx.update(|cx| (video.read(cx).snapshot.position_secs, video.read(cx).title.clone()));
    assert_eq!((at, title.as_ref()), (240., "Big Buck Bunny 60fps"));
}

#[test]
fn a_damaged_session_opens_no_video() {
    let h = open(Screen::Welcome);
    let tab = |target: &str| TabState { kind: TabState::YOUTUBE.into(), target: target.into(), ..TabState::default() };
    let tabs = vec![tab(""), tab("../../x Name"), tab("aqz-KE-bpKQ")];
    futures_block(h.core.save_session(SessionState { tabs, ..SessionState::default() }));
    let mut h = open_on(h.core.clone(), None);
    let ws = h.ws.clone();
    h.settle("the video", |cx| ws.read(cx).tabs.iter().any(|t| t.screen.is_video()));
    assert_eq!(tab_titles(&mut h), ["YouTube video"]);
}

#[test]
fn it_plays_only_while_its_page_is_shown() {
    let (mut h, _, _, video) = beside_an_essay();
    h.press("alt-space");
    hear(&mut h, &video, &tells(1, 5., BUNNY, ""));
    // In focus mode only the essay is shown.
    h.press("f11");
    h.settle("it stops", |cx| !video.read(cx).is_playing());
    h.press("alt-space");
    assert!(!plays(&mut h, &video));
    assert_eq!(told(&mut h), "A YouTube video plays only while its page is shown");
    h.press("f11");
    h.press("alt-space");
    assert!(plays(&mut h, &video));
}

#[test]
fn it_stops_when_the_window_is_minimised_and_does_not_go_on_in_it() {
    let (mut h, _, _, video) = beside_an_essay();
    goes_on_soon(&mut h);
    let look = |h: &mut H, now: WindowVisibility| {
        h.cx.simulate_window_visibility_change(h.any(), now);
        a_moment(h);
    };
    h.press("alt-space");
    hear(&mut h, &video, &tells(1, 5., BUNNY, ""));
    look(&mut h, WindowVisibility::Hidden);
    assert!(!plays(&mut h, &video));
    look(&mut h, WindowVisibility::Visible);
    h.press("alt-space");
    assert!(plays(&mut h, &video));
    // They write something and minimise it before the video goes on.
    h.press("a");
    assert!(waits_for_typing(&mut h, &video));
    look(&mut h, WindowVisibility::Hidden);
    std::thread::sleep(std::time::Duration::from_millis(600));
    a_moment(&mut h);
    assert!(!plays(&mut h, &video) && !h.cx.update(|cx| video.read(cx).is_told_to_play()));
}

#[test]
fn the_strip_that_says_why_it_waits_does_not_take_its_room() {
    let (mut h, _, _, video) = beside_an_essay();
    goes_on_soon(&mut h);
    let too_little = |h: &mut H, height: f32| {
        h.cx.simulate_window_resize(h.any(), size(px(1440.), px(height)));
        a_moment(h);
        h.cx.update(|cx| video.read(cx).is_too_small())
    };
    // The least height at which it can be shown.
    let mut height = 900.;
    while !too_little(&mut h, height - 10.) {
        height -= 10.;
    }
    assert!((200. ..700.).contains(&height), "{height}");
    assert!(!too_little(&mut h, height));
    h.press("alt-space");
    hear(&mut h, &video, &tells(1, 5., BUNNY, ""));
    h.press("a");
    a_moment(&mut h);
    assert!(waits_for_typing(&mut h, &video), "it is to go on");
    hear(&mut h, &video, &tells(2, 5.1, BUNNY, ""));
    h.settle("it goes on", |cx| video.read(cx).is_playing());
    a_moment(&mut h);
    assert!(plays(&mut h, &video));
    // Where there is really too little room it stops and says so.
    assert!(too_little(&mut h, height - 10.));
    assert!(!plays(&mut h, &video));
    h.press("alt-space");
    assert_eq!(told(&mut h), "There is too little room for the video");
}

#[test]
fn only_one_plays_at_a_time() {
    let (mut h, _, _, first) = beside_an_essay();
    h.press("alt-space");
    hear(&mut h, &first, &tells(1, 5., BUNNY, ""));
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| {
        let other = Screen::YouTube { video: OTHER.into(), title: "".into() };
        ws.open(other, window, cx);
    });
    h.render();
    let second = find(&mut h, OTHER).expect("the other video");
    hear(&mut h, &second, r#"{"here":true}"#);
    // Started in its own player.
    hear(&mut h, &second, &tells(1, 0., OTHER, ""));
    h.settle("it plays", |cx| second.read(cx).is_playing());
    h.render();
    assert!(!plays(&mut h, &first));
}

#[test]
fn a_link_to_another_place_in_an_open_video_goes_there() {
    let (mut h, _, _, video) = beside_an_essay();
    let again = open_link(&mut h, "https://youtu.be/aqz-KE-bpKQ?t=75");
    assert_eq!(again.entity_id(), video.entity_id());
    assert_eq!(h.cx.update(|cx| video.read(cx).snapshot.position_secs), 75.);
    // Without a place it is only shown.
    open_link(&mut h, "https://youtu.be/aqz-KE-bpKQ");
    assert_eq!(h.cx.update(|cx| video.read(cx).snapshot.position_secs), 75.);
}

#[test]
fn the_tab_follows_when_the_player_goes_on_with_another_video() {
    let (mut h, _, _, video) = beside_an_essay();
    hear(&mut h, &video, &tells(2, 20., BUNNY, "Big Buck Bunny"));
    h.with(&video, |v, window, cx| v.insert_timestamp(window, cx));
    let marks = |h: &mut H| h.cx.update(|cx| video.read(cx).bookmarks.len());
    assert_eq!(marks(&mut h), 1);
    hear(&mut h, &video, &tells(1, 0., OTHER, "Another"));
    h.render();
    assert_eq!((tab_titles(&mut h), marks(&mut h)), (vec!["Another".to_owned()], 0));
    let ws = h.ws.clone();
    let shown = h.cx.update(|cx| ws.read(cx).tabs.iter().find(|t| t.screen.is_video()).map(|t| t.screen.clone()));
    assert_eq!(shown, Some(Screen::YouTube { video: OTHER.into(), title: "Another".into() }));
    // The marks of the first are there again with it.
    hear(&mut h, &video, &tells(1, 0., BUNNY, "Big Buck Bunny"));
    assert_eq!(marks(&mut h), 1);
}

#[test]
fn a_video_that_may_not_play_here_can_be_opened_on_youtube() {
    let (mut h, _, _, video) = beside_an_essay();
    h.press("alt-space");
    hear(&mut h, &video, r#"{"error":150}"#);
    h.settle("it says so", |cx| video.read(cx).snapshot.error.is_some());
    assert!(!plays(&mut h, &video));
    let names = control_names(&mut h);
    assert!(names.iter().any(|n| n == "Open on YouTube") && names.iter().any(|n| n == "Try again"), "{names:?}");
    assert!(!names.iter().any(|n| n == "Open another video…"));
    to_the_video(&mut h, &video);
    press_named(&mut h, "Try again");
    let state = h.cx.update(|cx| (video.read(cx).snapshot.state, video.read(cx).snapshot.error.clone()));
    assert_eq!(state, (EngineState::Opening, None));
}

#[test]
fn offline_mode_asks_before_youtube_is_reached() {
    let (mut h, _, _, video) = beside_an_essay();
    let connected = |h: &mut H| h.cx.update(|cx| video.read(cx).is_connected());
    assert!(connected(&mut h));
    h.press("alt-space");
    let offline = |h: &mut H, on: bool| {
        futures_block(h.core.update_settings(SettingsEdit::set("/network/offline", on.into())));
        h.settle("the setting", |cx| cb_ui_screens::online::is_offline(cx) == on);
        a_moment(h);
    };
    offline(&mut h, true);
    assert!(!plays(&mut h, &video) && !connected(&mut h));
    assert!(control_names(&mut h).iter().any(|n| n == "Watch it anyway"));
    h.press("alt-space");
    assert!(!plays(&mut h, &video));
    assert_eq!(told(&mut h), "Offline mode is on");
    to_the_video(&mut h, &video);
    press_named(&mut h, "Watch it anyway");
    h.press("alt-space");
    a_moment(&mut h);
    assert!(plays(&mut h, &video) && connected(&mut h));
    // That was said of this time.
    offline(&mut h, false);
    assert!(plays(&mut h, &video));
    offline(&mut h, true);
    assert!(!plays(&mut h, &video) && !connected(&mut h));
    assert!(control_names(&mut h).iter().any(|n| n == "Watch it anyway"));
    // It is turned off while the page is hidden, and a time in the margin is clicked.
    to_the_video(&mut h, &video);
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.open(Screen::Settings, window, cx));
    offline(&mut h, false);
    let time = cb_richtext::VideoTime::new(100, cb_richtext::Video::YouTube(BUNNY.into()), "Big Buck Bunny");
    let any = h.any();
    h.cx.update_window(any, |_, window, cx| cb_ui_screens::video::watch(&time, window, cx)).unwrap();
    a_moment(&mut h);
    assert!(plays(&mut h, &video) && connected(&mut h));
}

#[test]
fn a_video_that_is_opened_again_reaches_youtube_only_when_online() {
    for offline in [true, false] {
        let h = open(Screen::Welcome);
        futures_block(h.core.update_settings(SettingsEdit::set("/network/offline", offline.into())));
        let tab = TabState { kind: TabState::YOUTUBE.into(), target: BUNNY.into(), ..TabState::default() };
        futures_block(h.core.save_session(SessionState { tabs: vec![tab], ..SessionState::default() }));
        let mut h = open_on(h.core.clone(), None);
        let ws = h.ws.clone();
        h.settle("the video", |cx| {
            ws.read(cx).tabs.iter().any(|t| t.screen.is_video()) && cb_ui_screens::online::is_known(cx)
        });
        a_moment(&mut h);
        let video = find(&mut h, BUNNY).expect("the video");
        assert_eq!(h.cx.update(|cx| video.read(cx).was_connected()), !offline);
    }
}

#[test]
fn a_timestamp_and_the_keys_work_as_for_a_file() {
    let (mut h, _, editor, video) = beside_an_essay();
    hear(&mut h, &video, &tells(2, 142., BUNNY, ""));
    h.settle("the place", |cx| video.read(cx).snapshot.position_secs == 142.);
    h.press("ctrl-alt-t");
    assert!(h.cx.update(|cx| editor.read(cx).save_markdown()).contains("[2:22]"));
    let step = h.cx.update(|cx| f64::from(cb_ui_screens::video::settings_view::current(cx).skip_secs));
    h.press("alt-right");
    assert_eq!(h.cx.update(|cx| video.read(cx).snapshot.position_secs), 142. + step);
}
