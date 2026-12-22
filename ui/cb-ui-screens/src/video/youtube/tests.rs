use super::*;

/// What the page tells of a player that has begun.
fn told(does: Does, at: f64) -> Report {
    Report {
        does,
        at: Some(at),
        length: 600.,
        rate: Some(1.),
        volume: 1.,
        muted: false,
        video: "aqz-KE-bpKQ".into(),
        title: "Big Buck Bunny".into(),
    }
}

/// A player that was ordered to play at 0 ms and does since 100 ms, at 10 s.
fn playing() -> Heard {
    let mut h = Heard::new("aqz-KE-bpKQ", 10., 1.);
    h.title = "Big Buck Bunny".into();
    h.order(true, 0);
    assert_eq!(h.hear(told(Does::Plays, 10.), 100), []);
    assert_eq!(h.state(), EngineState::Playing);
    h
}

#[test]
fn the_messages_of_the_page_are_read() {
    let now = r#"{"state":1,"at":12.5,"length":600.02,"rate":1.5,"volume":40,"muted":true,"video":"aqz-KE-bpKQ","title":" Big Buck Bunny "}"#;
    let mut report = told(Does::Plays, 12.5);
    (report.length, report.rate, report.volume, report.muted) = (600.02, Some(1.5), 0.4, true);
    assert_eq!(Said::read(now), Some(Said::Now(report)));
    let early = r#"{"state":-1,"at":null,"length":0,"rate":null,"volume":100,"muted":false,"video":"","title":""}"#;
    let Some(Said::Now(early)) = Said::read(early) else { panic!("a report") };
    assert_eq!((early.does, early.at, early.rate), (Does::Waits, None, None));
    assert_eq!(Said::read(r#"{"here":true}"#), Some(Said::Here));
    assert_eq!(Said::read(r#"{"blocked":true}"#), Some(Said::Blocked));
    for (error, trouble) in [
        ("2", Trouble::NotHere),
        ("100", Trouble::Gone),
        ("101", Trouble::NotHere),
        ("150", Trouble::NotHere),
        ("5", Trouble::Other(5)),
        ("153", Trouble::Other(153)),
        ("\"offline\"", Trouble::Offline),
    ] {
        assert_eq!(Said::read(&format!(r#"{{"error":{error}}}"#)), Some(Said::Trouble(trouble)), "{error}");
        assert!(trouble.text().ends_with('.'));
    }
    for nonsense in ["", "null", "[]", "{}", r#"{"state":"1"}"#, "not json"] {
        assert_eq!(Said::read(nonsense), None, "{nonsense}");
    }
}

#[test]
fn a_pause_made_in_the_player_counts_when_it_lasts() {
    let mut h = playing();
    assert_eq!(h.hear(told(Does::Pauses, 11.), 1_100), []);
    assert_eq!(h.settle(false, 1_400), None);
    assert_eq!(h.settle(false, 1_500), Some(News::PausedThere));
    // Once.
    assert_eq!(h.settle(false, 5_000), None);
    assert_eq!(h.hear(told(Does::Plays, 11.), 6_000), []);
    assert_eq!(h.settle(false, 6_400), Some(News::PlayedThere));
}

#[test]
fn dragging_the_timeline_is_no_pause() {
    let mut h = playing();
    h.hear(told(Does::Pauses, 11.), 1_100);
    h.hear(told(Does::Waits, 300.), 1_300);
    assert_eq!(h.settle(false, 1_600), None);
    assert_eq!(h.hear(told(Does::Plays, 300.), 1_900), []);
    assert_eq!(h.settle(false, 9_000), None);
}

#[test]
fn a_pause_in_the_player_counts_at_once_for_what_depends_on_it() {
    // They paused there and began to write: it must not go on by itself later.
    let mut h = playing();
    h.hear(told(Does::Pauses, 11.), 1_100);
    assert_eq!(h.settle(true, 1_150), Some(News::PausedThere));
}

#[test]
fn an_order_on_its_way_is_not_taken_for_the_person() {
    let mut h = playing();
    h.order(false, 1_000);
    // Told before the order was there.
    assert_eq!(h.hear(told(Does::Plays, 10.9), 1_010), []);
    assert_eq!(h.settle(true, 1_020), None);
    assert_eq!(h.settle(false, 2_900), None);
    assert_eq!(h.hear(told(Does::Pauses, 11.), 2_950), []);
    assert_eq!(h.settle(false, 9_000), None);
    assert!(!h.plays);
}

#[test]
fn an_order_that_was_overtaken_by_the_next_is_not_taken_for_the_person() {
    // It is to go on after typing, and they type again before the player has begun.
    let mut h = playing();
    h.order(false, 1_000);
    h.hear(told(Does::Pauses, 11.), 1_100);
    h.order(true, 3_500);
    h.order(false, 3_550);
    // Only now it does what it was told first.
    assert_eq!(h.hear(told(Does::Plays, 11.), 3_600), []);
    assert_eq!(h.settle(true, 3_650), None);
    assert_eq!(h.hear(told(Does::Pauses, 11.1), 3_700), []);
    assert_eq!((h.settle(true, 3_750), h.plays), (None, false));
    // Later what it does is theirs again.
    h.hear(told(Does::Plays, 11.1), 6_000);
    assert_eq!(h.settle(true, 6_010), Some(News::PlayedThere));
}

#[test]
fn the_page_knows_every_order_and_tells_what_is_read() {
    let page = include_str!("player.html");
    for order in ["play", "pause", "seek", "rate", "volume", "muted"] {
        assert!(page.contains(&format!("\n  {order}(")), "the page has no order {order:?}");
    }
    for told in ["state", "at", "length", "rate", "volume", "muted", "video", "title"] {
        assert!(page.contains(&format!("\n    {told}: ")), "the page does not tell {told:?}");
    }
    for told in ["here: true", "blocked: true", "error: "] {
        assert!(page.contains(&format!("tell({{ {told}")), "the page does not tell {told:?}");
    }
    for asked in ["asked.get('v')", "asked.get('from')"] {
        assert!(page.contains(asked), "the page does not read {asked:?}");
    }
}

#[test]
fn a_player_that_does_not_obey_is_shown_as_it_is() {
    let mut h = playing();
    h.order(false, 1_000);
    h.hear(told(Does::Plays, 11.), 1_050);
    assert_eq!(h.settle(false, 2_990), None);
    assert_eq!(h.settle(false, 3_060), Some(News::PlayedThere));
}

#[test]
fn waiting_says_nothing_about_what_anybody_wants() {
    let mut h = Heard::new("aqz-KE-bpKQ", 0., 1.);
    h.order(true, 0);
    for now in [200, 5_000, 30_000] {
        assert_eq!(h.hear(told(Does::Waits, 0.), now), [News::Named("Big Buck Bunny".into())][..usize::from(now == 200)]);
        assert_eq!(h.state(), EngineState::Playing, "it is about to");
    }
}

#[test]
fn the_end_is_no_pause_and_it_can_be_played_again() {
    let mut h = playing();
    assert_eq!(h.hear(told(Does::Ended, 11.), 1_100), []);
    assert_eq!(h.state(), EngineState::Ended);
    assert_eq!(h.settle(false, 5_000), None);
    h.order(true, 6_000);
    assert_eq!(h.settle(false, 6_100), None);
    h.hear(told(Does::Waits, 0.), 6_200);
    h.hear(told(Does::Plays, 0.), 6_300);
    assert_eq!((h.settle(false, 9_000), h.state()), (None, EngineState::Playing));
    // The person plays it again there.
    h.hear(told(Does::Ended, 0.5), 9_100);
    h.hear(told(Does::Plays, 0.), 12_000);
    assert_eq!(h.settle(false, 12_400), Some(News::PlayedThere));
}

#[test]
fn after_a_jump_the_old_place_is_not_believed() {
    let mut h = playing();
    h.go_to(300., 1_000);
    assert_eq!(h.hear(told(Does::Plays, 11.), 1_050), []);
    assert_eq!(h.at, 300.);
    assert_eq!(h.hear(told(Does::Plays, 300.2), 1_300), []);
    assert_eq!(h.at, 300.2);
    // A second one while the first is on its way.
    h.go_to(310., 1_400);
    h.go_to(320., 1_450);
    h.hear(told(Does::Plays, 310.), 1_600);
    assert_eq!(h.at, 320.);
    // The player went somewhere else after all.
    assert_eq!(h.hear(told(Does::Plays, 310.5), 3_500), []);
    assert_eq!(h.at, 310.5);
}

#[test]
fn a_jump_made_in_the_player_is_told() {
    let mut h = playing();
    assert_eq!(h.hear(told(Does::Plays, 10.3), 350), []);
    assert_eq!(h.hear(told(Does::Plays, 120.), 600), [News::WentTo(120.)]);
    assert_eq!(h.hear(told(Does::Plays, 60.), 850), [News::WentTo(60.)]);
    // Twice as fast is no jump, nor is a while without news.
    h.rate = Set::new(2.);
    assert_eq!(h.hear(Report { rate: Some(2.), ..told(Does::Plays, 70.) }, 5_850), []);
    // While it stands still time does not pass in it, however long that lasts.
    h.order(false, 6_000);
    h.hear(Report { rate: Some(2.), ..told(Does::Pauses, 70.2) }, 6_100);
    assert_eq!(h.hear(Report { rate: Some(2.), ..told(Does::Pauses, 90.) }, 66_100), [News::WentTo(90.)]);
}

#[test]
fn it_is_where_it_was_left_until_it_has_begun() {
    let mut h = Heard::new("aqz-KE-bpKQ", 1_200., 1.5);
    let early = Report { at: None, rate: None, ..told(Does::Waits, 0.) };
    h.hear(early.clone(), 1_000);
    h.hear(early, 60_000);
    assert_eq!((h.at, h.rate.now), (1_200., 1.5));
    h.order(true, 60_100);
    // It begins at the beginning for a moment, at its usual speed.
    assert_eq!(h.hear(told(Does::Plays, 0.), 60_300), []);
    assert_eq!((h.at, h.rate.now), (1_200., 1.5));
    assert_eq!(h.hear(Report { rate: Some(1.5), ..told(Does::Plays, 1_200.3) }, 60_600), []);
    assert_eq!((h.at, h.rate.now), (1_200.3, 1.5));
}

#[test]
fn speed_and_volume_can_be_set_here_and_there() {
    let mut h = playing();
    h.rate.order(1.5, 1_000);
    h.hear(told(Does::Plays, 11.), 1_050);
    assert_eq!(h.rate.now, 1.5, "the order is on its way");
    h.hear(Report { rate: Some(1.5), ..told(Does::Plays, 11.2) }, 1_200);
    h.hear(Report { rate: Some(0.5), ..told(Does::Plays, 11.4) }, 1_400);
    assert_eq!(h.rate.now, 0.5, "chosen in the player's own menu");
    h.muted.order(true, 2_000);
    h.hear(told(Does::Plays, 11.6), 2_050);
    assert!(h.muted.now);
    h.hear(told(Does::Plays, 13.), 3_600);
    assert!(!h.muted.now, "it does not do it");
    h.hear(Report { volume: 0.4, ..told(Does::Plays, 13.2) }, 3_800);
    assert_eq!(h.volume.now, 0.4);
}

#[test]
fn another_video_in_the_same_player_is_told_with_its_name() {
    let mut h = playing();
    let other = Report { video: "dQw4w9WgXcQ".into(), title: "Another".into(), ..told(Does::Plays, 0.4) };
    let news = News::OtherVideo { video: "dQw4w9WgXcQ".into(), title: "Another".into() };
    assert_eq!(h.hear(other.clone(), 1_000), [news]);
    assert_eq!((h.at, h.video.as_str()), (0.4, "dQw4w9WgXcQ"));
    assert_eq!(h.hear(other, 1_250), []);
    // The name may come later than the video.
    let mut h = playing();
    let nameless = Report { video: "dQw4w9WgXcQ".into(), title: String::new(), ..told(Does::Waits, 0.) };
    assert!(matches!(&h.hear(nameless, 1_000)[..], [News::OtherVideo { title, .. }] if title.is_empty()));
    let named = Report { video: "dQw4w9WgXcQ".into(), title: "Another".into(), ..told(Does::Plays, 0.) };
    assert_eq!(h.hear(named, 1_250), [News::Named("Another".into())]);
}

fn orders(player: &mut YouTubePlayer) -> Vec<Value> {
    player.page().orders.iter().map(|o| serde_json::from_str(o).unwrap()).collect()
}

#[test]
fn orders_wait_until_the_page_takes_them() {
    let mut p = YouTubePlayer::open("aqz-KE-bpKQ", 0., 1.5);
    p.seek(1_200.7);
    assert_eq!(p.page().address, "https://common.desktop/?v=aqz-KE-bpKQ&from=1200");
    p.play();
    assert_eq!(orders(&mut p), Vec::<Value>::new());
    p.hear(r#"{"here":true}"#);
    assert_eq!(orders(&mut p), [json!({ "do": "rate", "to": 1.5 }), json!({ "do": "play" })]);
    assert_eq!(orders(&mut p), Vec::<Value>::new(), "each goes once");
    p.seek(30.);
    p.pause();
    p.seek(40.);
    p.set_volume(0.25);
    p.set_muted(true);
    p.set_rate(9.);
    let all = [
        json!({ "do": "seek", "to": 30., "play": true }),
        json!({ "do": "pause" }),
        json!({ "do": "seek", "to": 40., "play": false }),
        json!({ "do": "volume", "to": 25. }),
        json!({ "do": "muted", "to": true }),
        json!({ "do": "rate", "to": 2. }),
    ];
    assert_eq!(orders(&mut p), all);
}

#[test]
fn trying_again_goes_on_where_it_was() {
    let mut p = YouTubePlayer::open("aqz-KE-bpKQ", 0., 1.);
    let first = p.page();
    p.hear(r#"{"here":true}"#);
    p.seek(90.);
    p.set_volume(0.5);
    p.play();
    p.hear(r#"{"error":"offline"}"#);
    let s = p.snapshot();
    assert_eq!((s.state, s.error), (EngineState::Failed, Some(Trouble::Offline.text())));
    assert_eq!(p.on_youtube(), "https://www.youtube.com/watch?v=aqz-KE-bpKQ&t=90s");
    p.try_again();
    let s = p.snapshot();
    assert_eq!((s.state, s.error, s.position_secs, s.volume), (EngineState::Opening, None, 90., 0.5));
    let again = p.page();
    assert_ne!(again.attempt, first.attempt, "it is another page");
    assert!(again.address.ends_with("&from=90"), "{}", again.address);
    p.hear(r#"{"here":true}"#);
    assert!(!orders(&mut p).iter().any(|o| o["do"] == "play"), "it stands still");
}

#[test]
fn only_web_addresses_are_opened_in_the_browser() {
    assert!(is_web_address("https://www.youtube.com/watch?v=aqz-KE-bpKQ"));
    assert!(is_web_address("HTTP://example.org"));
    for no in ["", "file:///C:/Windows/System32/calc.exe", "javascript:alert(1)", "ms-settings:", "C:\\a.exe", "about:blank"] {
        assert!(!is_web_address(no), "{no}");
    }
}
