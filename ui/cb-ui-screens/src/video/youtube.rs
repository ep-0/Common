//! A YouTube video in the video tab: YouTube's own player, in a small web page of ours (`youtube/player.html`) that the
//! web view of Windows shows on the stage (`youtube/web.rs`).
//!
//! [`YouTubePlayer`] takes the same orders as the player for files. The page tells what the player does, and since it has
//! buttons of its own, a person can play, pause and jump there too: [`Heard`] tells that apart from our own orders. It
//! knows nothing of windows or the web, so every case can be tested.

pub(super) mod web;

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Instant;

use serde_json::{Value, json};

use super::player::{EngineState, PlayerSnapshot};

/// YouTube wants to know who shows its player: the page says it comes from here. The address is ours alone and never
/// asked for on the internet, `web.rs` answers for it.
const PAGE: &str = "https://common.desktop/";

/// The speeds YouTube's player has.
const SLOWEST: f64 = 0.25;
const FASTEST: f64 = 2.0;

/// A person's own play or pause counts once the player has stayed with it this long: while they drag its timeline it
/// stops for a moment.
const MEANT_MS: u64 = 400;
/// For this long after an order that came before the one before it was carried out, what the player does may still be that
/// one, late.
const CROSSED_MS: u64 = 1_000;
/// The same as `MEANT_MS` while our last order may still be on its way. After that the player does not mean to follow it.
const OBEYS_MS: u64 = 2_000;
/// How long it may take until the player says it is where we sent it. Until then it tells the old place.
const JUMP_MS: u64 = 2_000;
/// Nearer than this is the same place.
const NEAR_SECS: f64 = 1.5;
/// How long the player may take to do as we said with the speed and the volume.
const SETTLES_MS: u64 = 1_500;
/// So long the page may take to say anything.
const ANSWERS_MS: u64 = 20_000;

static FOLDER: OnceLock<PathBuf> = OnceLock::new();

/// Where the web view keeps what YouTube stores: call once at the start. Without it that is thrown away with the other
/// temporary files.
pub fn keep_youtube_in(folder: PathBuf) {
    let _ = FOLDER.set(folder);
}

fn folder() -> PathBuf {
    FOLDER.get().cloned().unwrap_or_else(|| std::env::temp_dir().join("Common YouTube"))
}

/// Why a video does not play.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// Its owner does not allow it outside of YouTube, or there is none (YouTube says the same of both).
    NotHere,
    /// It was taken away, or it is private.
    Gone,
    Offline,
    /// Nothing was heard of the page for a long time.
    Slow,
    /// The web view of Windows is not on this PC.
    NoWebView,
    /// The web view ended by itself, or could not be started.
    Stopped,
    /// What else YouTube's player says, with its number.
    Other(i64),
}

impl Trouble {
    fn of(error: &Value) -> Trouble {
        match error.as_i64() {
            Some(100) => Trouble::Gone,
            Some(2 | 101 | 150) => Trouble::NotHere,
            Some(other) => Trouble::Other(other),
            None => Trouble::Offline,
        }
    }

    pub fn text(self) -> String {
        match self {
            Trouble::NotHere => "YouTube does not let this video play here. Its owner may not allow it outside of YouTube, \
                                 or the video is no longer there."
                .into(),
            Trouble::Gone => "This video was removed from YouTube, or it is private.".into(),
            Trouble::Offline => "YouTube could not be reached. Check the internet connection.".into(),
            Trouble::Slow => "YouTube does not answer. Check the internet connection.".into(),
            Trouble::NoWebView => "Playing YouTube videos needs Microsoft Edge WebView2, a part of Windows that is missing \
                                   on this PC. It can be downloaded from Microsoft."
                .into(),
            Trouble::Stopped => "The player stopped by itself.".into(),
            Trouble::Other(number) => format!("YouTube's player reports a fault (number {number})."),
        }
    }
}

/// What the page tells.
#[derive(Clone, Debug, PartialEq)]
enum Said {
    /// It is there and takes orders.
    Here,
    Now(Report),
    Trouble(Trouble),
    /// The player was not allowed to start.
    Blocked,
}

/// What the player does.
#[derive(Clone, Debug, Default, PartialEq)]
struct Report {
    does: Does,
    /// Where it is, once it has played.
    at: Option<f64>,
    length: f64,
    rate: Option<f64>,
    volume: f64,
    muted: bool,
    video: String,
    title: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Does {
    Plays,
    Pauses,
    Ended,
    /// It loads, or has not begun: that says nothing about what anybody wants.
    #[default]
    Waits,
}

impl Said {
    fn read(message: &str) -> Option<Said> {
        let told: Value = serde_json::from_str(message).ok()?;
        if let Some(error) = told.get("error") {
            return Some(Said::Trouble(Trouble::of(error)));
        }
        if told.get("here").is_some() {
            return Some(Said::Here);
        }
        if told.get("blocked").is_some() {
            return Some(Said::Blocked);
        }
        let number = |name: &str| told.get(name).and_then(Value::as_f64).filter(|n| n.is_finite());
        let text = |name: &str| told.get(name).and_then(Value::as_str).unwrap_or_default().trim().to_owned();
        let does = match told.get("state")?.as_i64()? {
            0 => Does::Ended,
            1 => Does::Plays,
            2 => Does::Pauses,
            _ => Does::Waits,
        };
        Some(Said::Now(Report {
            does,
            at: number("at").map(|at| at.max(0.)),
            length: number("length").unwrap_or_default().max(0.),
            rate: number("rate").filter(|r| *r > 0.),
            volume: number("volume").unwrap_or(100.).clamp(0., 100.) / 100.,
            muted: told.get("muted").and_then(Value::as_bool).unwrap_or_default(),
            video: text("video"),
            title: text("title"),
        }))
    }
}

/// What a person did in YouTube's player, or what it now knows.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    PlayedThere,
    PausedThere,
    /// They went to another place.
    WentTo(f64),
    /// What it is called.
    Named(String),
    /// It plays another video: one of those it offers at the end or while it pauses.
    OtherVideo { video: String, title: String },
}

/// Something of the player that can be set here and there: what was ordered counts until the player says the same, or
/// has had the time for it.
#[derive(Clone, Copy, Debug)]
struct Set<T> {
    now: T,
    until: Option<u64>,
}

impl<T: Copy> Set<T> {
    fn new(now: T) -> Self {
        Set { now, until: None }
    }

    fn order(&mut self, to: T, now_ms: u64) {
        *self = Set { now: to, until: Some(now_ms + SETTLES_MS) };
    }

    fn hear(&mut self, told: T, same: impl Fn(T, T) -> bool, now_ms: u64) {
        let done = same(told, self.now);
        if done || self.until.is_none_or(|until| now_ms >= until) {
            *self = Set { now: told, until: None };
        }
    }
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.02
}

/// What is known of the player, from our orders and from what it tells.
#[derive(Clone, Debug)]
struct Heard {
    video: String,
    title: String,
    /// It has told what it does.
    ready: bool,
    trouble: Option<Trouble>,
    does: Does,
    /// It is to play. An order says so, or the person in the player.
    plays: bool,
    /// The last order was carried out. What the player does since, the person did.
    obeyed: bool,
    ordered_at: u64,
    /// When an order was given before the one before it was carried out.
    crossed: Option<u64>,
    /// Since when it does the opposite of what it is to do.
    differs_since: Option<u64>,
    at: f64,
    /// When it told where it is.
    at_since: u64,
    /// It was sent to `at`, at this time, and has not said yet that it is there.
    jump: Option<u64>,
    length: f64,
    rate: Set<f64>,
    volume: Set<f64>,
    muted: Set<bool>,
}

impl Heard {
    fn new(video: &str, at: f64, rate: f64) -> Self {
        Heard {
            video: video.to_owned(),
            title: String::new(),
            ready: false,
            trouble: None,
            does: Does::Waits,
            plays: false,
            obeyed: true,
            ordered_at: 0,
            crossed: None,
            differs_since: None,
            at,
            at_since: 0,
            jump: None,
            length: 0.,
            rate: Set::new(rate),
            volume: Set::new(1.),
            muted: Set::new(false),
        }
    }

    fn order(&mut self, plays: bool, now_ms: u64) {
        if !self.obeyed {
            self.crossed = Some(now_ms);
        }
        self.plays = plays;
        self.obeyed = self.does_as_told();
        self.ordered_at = now_ms;
        self.differs_since = None;
    }

    fn go_to(&mut self, at: f64, now_ms: u64) {
        (self.at, self.at_since, self.jump) = (at, now_ms, Some(now_ms));
    }

    fn does_as_told(&self) -> bool {
        match self.does {
            Does::Plays => self.plays,
            Does::Pauses | Does::Ended => !self.plays,
            Does::Waits => false,
        }
    }

    fn hear(&mut self, told: Report, now_ms: u64) -> Vec<News> {
        let mut news = Vec::new();
        self.ready = true;
        let other = !told.video.is_empty() && told.video != self.video;
        if other {
            // Where the old one was says nothing about this one.
            (self.video, self.title) = (told.video.clone(), told.title.clone());
            (self.at, self.jump) = (told.at.unwrap_or_default(), None);
            news.push(News::OtherVideo { video: told.video, title: told.title });
        } else if !told.title.is_empty() && told.title != self.title {
            self.title.clone_from(&told.title);
            news.push(News::Named(told.title));
        }
        self.length = told.length;
        match told.at {
            Some(at) => {
                if let Some(jumped) = self.hear_place(at, now_ms).filter(|_| !other) {
                    news.push(News::WentTo(jumped));
                }
            }
            // It has not begun. When it does it will need a moment to get to its place.
            None => (self.at_since, self.jump) = (now_ms, Some(now_ms)),
        }
        match told.rate {
            Some(rate) => self.rate.hear(rate, near, now_ms),
            None => self.rate.until = Some(now_ms + SETTLES_MS),
        }
        self.volume.hear(told.volume, near, now_ms);
        self.muted.hear(told.muted, |a, b| a == b, now_ms);
        if told.does != self.does {
            self.does = told.does;
            self.differs_since = None;
        }
        if self.does_as_told() {
            self.obeyed = true;
        }
        // The end is not a pause somebody made. The page sees it in the state.
        if self.does == Does::Ended && self.obeyed {
            self.plays = false;
        }
        news.extend(self.settle(false, now_ms));
        news
    }

    /// Takes over where it is. Tells of a place the person went to.
    fn hear_place(&mut self, at: f64, now_ms: u64) -> Option<f64> {
        let stood = matches!(self.does, Does::Pauses | Does::Ended);
        let passed = if stood { 0. } else { now_ms.saturating_sub(self.at_since) as f64 / 1_000. };
        let could_be = self.at - 1.0..self.at + NEAR_SECS + passed * self.rate.now;
        if let Some(since) = self.jump {
            if !could_be.contains(&at) && now_ms.saturating_sub(since) < JUMP_MS {
                return None;
            }
            self.jump = None;
            (self.at, self.at_since) = (at, now_ms);
            return None;
        }
        let went = !could_be.contains(&at);
        (self.at, self.at_since) = (at, now_ms);
        went.then_some(at)
    }

    /// Whether the person has played or paused in the player. `at_once` asks for something that depends on it, as when
    /// they paused there and began to write: what the player does then counts without a wait.
    fn settle(&mut self, at_once: bool, now_ms: u64) -> Option<News> {
        if self.does == Does::Waits || self.does_as_told() {
            self.differs_since = None;
            return None;
        }
        let since = *self.differs_since.get_or_insert(now_ms);
        let certain = self.jump.is_none() && self.crossed.is_none_or(|at| now_ms.saturating_sub(at) >= CROSSED_MS);
        let wait = match (self.obeyed, at_once && certain) {
            (true, true) => 0,
            (true, false) => MEANT_MS,
            (false, _) => OBEYS_MS.saturating_sub(since.saturating_sub(self.ordered_at)).max(MEANT_MS),
        };
        if now_ms.saturating_sub(since) < wait {
            return None;
        }
        self.plays = self.does == Does::Plays;
        (self.obeyed, self.differs_since) = (true, None);
        Some(if self.plays { News::PlayedThere } else { News::PausedThere })
    }

    fn state(&self) -> EngineState {
        match self.does {
            _ if self.trouble.is_some() => EngineState::Failed,
            _ if !self.ready => EngineState::Opening,
            Does::Plays => EngineState::Playing,
            Does::Ended => EngineState::Ended,
            Does::Waits if self.plays => EngineState::Playing,
            Does::Waits | Does::Pauses => EngineState::Paused,
        }
    }
}

/// YouTube's player as the video page has it. Orders wait in it until the web view takes them.
pub struct YouTubePlayer {
    heard: Heard,
    /// The page is there and takes orders.
    page_there: bool,
    orders: Vec<String>,
    /// Where the page began, which it is told in its address.
    began_at: f64,
    /// Which page this is: trying again makes another.
    attempt: u32,
    opened: Instant,
    /// When the web view was first asked to show it.
    asked_ms: Option<u64>,
}

impl YouTubePlayer {
    pub fn open(video: &str, start_secs: f64, rate: f64) -> Self {
        let mut player = YouTubePlayer {
            heard: Heard::new(video, start_secs.max(0.), rate.clamp(SLOWEST, FASTEST)),
            page_there: false,
            orders: Vec::new(),
            began_at: start_secs.max(0.),
            attempt: 0,
            opened: Instant::now(),
            asked_ms: None,
        };
        player.begin_page();
        player
    }

    /// Makes the page anew, at the place where it was. It stands still there.
    pub fn try_again(&mut self) {
        let old = &self.heard;
        let (volume, muted, title) = (old.volume, old.muted, old.title.clone());
        self.heard = Heard { volume, muted, title, ..Heard::new(&old.video, old.at, old.rate.now) };
        self.attempt += 1;
        self.begin_page();
        self.order("volume", volume.now * 100.);
        self.tell(json!({ "do": "muted", "to": muted.now }));
    }

    fn begin_page(&mut self) {
        self.began_at = self.heard.at;
        (self.page_there, self.asked_ms) = (false, None);
        self.orders.clear();
        self.order("rate", self.heard.rate.now);
    }

    fn now_ms(&self) -> u64 {
        self.opened.elapsed().as_millis() as u64
    }

    fn tell(&mut self, order: Value) {
        self.orders.push(order.to_string());
    }

    fn order(&mut self, what: &str, to: f64) {
        self.tell(json!({ "do": what, "to": to }));
    }

    pub fn play(&mut self) {
        self.heard.order(true, self.now_ms());
        self.tell(json!({ "do": "play" }));
    }

    pub fn pause(&mut self) {
        self.heard.order(false, self.now_ms());
        self.tell(json!({ "do": "pause" }));
    }

    pub fn seek(&mut self, secs: f64) {
        let secs = secs.max(0.);
        self.heard.go_to(secs, self.now_ms());
        if self.asked_ms.is_none() {
            // The page is still to be made, and begins there.
            self.began_at = secs;
            return;
        }
        self.tell(json!({ "do": "seek", "to": secs, "play": self.heard.plays }));
    }

    pub fn set_rate(&mut self, rate: f64) {
        let rate = rate.clamp(SLOWEST, FASTEST);
        self.heard.rate.order(rate, self.now_ms());
        self.order("rate", rate);
    }

    pub fn set_volume(&mut self, volume: f64) {
        let volume = volume.clamp(0., 1.);
        self.heard.volume.order(volume, self.now_ms());
        self.order("volume", volume * 100.);
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.heard.muted.order(muted, self.now_ms());
        self.tell(json!({ "do": "muted", "to": muted }));
    }

    pub fn snapshot(&self) -> PlayerSnapshot {
        let h = &self.heard;
        PlayerSnapshot {
            state: h.state(),
            position_secs: h.at,
            duration_secs: h.length,
            rate: h.rate.now,
            volume: h.volume.now,
            muted: h.muted.now,
            error: h.trouble.map(Trouble::text),
            ..PlayerSnapshot::default()
        }
    }

    pub fn is_told_to_play(&self) -> bool {
        self.heard.plays
    }

    /// Whether the web view was asked to show this page.
    pub fn is_asked_for(&self) -> bool {
        self.asked_ms.is_some()
    }

    /// Whether it was asked to show this one or one before.
    pub fn was_asked_for(&self) -> bool {
        self.attempt > 0 || self.is_asked_for()
    }

    pub fn video(&self) -> &str {
        &self.heard.video
    }

    pub fn trouble(&self) -> Option<Trouble> {
        self.heard.trouble
    }

    pub fn fail(&mut self, trouble: Trouble) {
        self.heard.trouble = Some(trouble);
    }

    /// Takes in a message of the page.
    pub fn hear(&mut self, message: &str) -> Vec<News> {
        let now = self.now_ms();
        match Said::read(message) {
            Some(Said::Here) => {
                self.page_there = true;
                Vec::new()
            }
            Some(Said::Now(report)) => self.heard.hear(report, now),
            Some(Said::Trouble(trouble)) => {
                self.fail(trouble);
                Vec::new()
            }
            Some(Said::Blocked) => {
                let played = std::mem::replace(&mut self.heard.plays, false);
                played.then_some(News::PausedThere).into_iter().collect()
            }
            None => Vec::new(),
        }
    }

    /// What the person did in the player and has not been told yet; see `Heard::settle`.
    pub fn news(&mut self, at_once: bool) -> Option<News> {
        let now = self.now_ms();
        self.heard.settle(at_once, now)
    }

    /// What the web view is to show, now that the page can be seen. The orders go with it once the page takes them.
    pub fn page(&mut self) -> Page {
        let now = self.now_ms();
        let asked = *self.asked_ms.get_or_insert(now);
        if !self.heard.ready && self.heard.trouble.is_none() && now.saturating_sub(asked) > ANSWERS_MS {
            self.heard.trouble = Some(Trouble::Slow);
        }
        let orders = if self.page_there { std::mem::take(&mut self.orders) } else { Vec::new() };
        Page { attempt: self.attempt, address: self.address(), orders }
    }

    fn address(&self) -> String {
        format!("{PAGE}?v={}&from={}", self.heard.video, self.began_at.floor() as u64)
    }

    /// The same video on YouTube's own site.
    pub fn on_youtube(&self) -> String {
        match self.heard.at.floor() as u64 {
            0 => format!("https://www.youtube.com/watch?v={}", self.heard.video),
            at => format!("https://www.youtube.com/watch?v={}&t={at}s", self.heard.video),
        }
    }
}

/// The page a web view is to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    attempt: u32,
    address: String,
    orders: Vec<String>,
}

/// An address that may be opened in the browser when the player asks for it.
fn is_web_address(address: &str) -> bool {
    let address = address.trim_start().to_ascii_lowercase();
    address.starts_with("https://") || address.starts_with("http://")
}

#[cfg(test)]
mod tests;
