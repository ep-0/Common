//! The line that shows the AI at work: what it is doing, how long it has been at it and how long that usually takes.
//! Three small dots stand before it. The lit one moves on when something has come from the model and at no other time, so
//! a model that stands still looks like it; after a while the line says so, too.
//!
//! The core tells of a step when it begins and of signs of life as they come. In between the line counts on by itself.

use std::time::{Duration, Instant};

use cb_types::{WorkStep, Working, roughly};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    App, Context, EventEmitter, FontFeatures, InteractiveElement as _, IntoElement, ParentElement as _, Render, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Task, Window, div,
};

use crate::shell;
use crate::theme::{c, colors, px};

/// What is over sooner than this needs no clock.
const QUICK_MS: u32 = 5_000;
/// The model has been asked and has not begun: it is said after this long. Reading a long dialogue takes a few seconds.
const NOT_BEGUN_MS: u32 = 30_000;
/// Nothing new has come: it is said after this long.
const SILENT_MS: u32 = 15_000;
/// With Windows' animations turned off the dots are lit as long as the last piece is not older than this.
const FRESH_MS: u32 = 5_000;
/// The dots move at most about twice a second.
const STEP: Duration = Duration::from_millis(400);

const NOT_BEGUN: &str = "The AI hasn't begun yet. You can wait, or stop it.";

/// "Answer now" was pressed.
pub struct AnswerNow;
impl EventEmitter<AnswerNow> for WorkingLine {}

/// Make one when the work begins and drop it when it is over.
pub struct WorkingLine {
    /// What the core said last, and when that was.
    told: Working,
    at: Instant,
    /// What the work is called here, in place of the steps that are work.
    name: Option<SharedString>,
    /// Which of the dots is lit, and when that changed.
    lit: usize,
    moved: Option<Instant>,
    hurried: bool,
    _clock: Task<()>,
}

impl WorkingLine {
    pub fn new(now: Working, cx: &mut Context<Self>) -> Self {
        let clock = cx.spawn(async move |this, cx| {
            loop {
                // Until the next full second.
                let wait = this.update(cx, |line, cx| {
                    cx.notify();
                    1000 - line.now(cx).elapsed_ms % 1000
                });
                let Ok(wait) = wait else { return };
                cx.background_executor().timer(Duration::from_millis(wait.into())).await;
            }
        });
        let at = cx.background_executor().now();
        WorkingLine { told: now, at, name: None, lit: 0, moved: None, hurried: false, _clock: clock }
    }

    /// A line for work that has a name of its own, "Reading the dialogue…".
    pub fn named(name: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        WorkingLine { name: Some(name.into()), ..Self::new(Working::default(), cx) }
    }

    /// The next piece of work begins, with a clock of its own.
    pub fn begin(&mut self, name: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.name = Some(name.into());
        self.told = Working::default();
        self.at = cx.background_executor().now();
        cx.notify();
    }

    /// Takes over what the core says.
    pub fn tell(&mut self, now: Working, cx: &mut Context<Self>) {
        // What was read from the dialogue and what was sent can overtake each other.
        if now.elapsed_ms < self.told.elapsed_ms {
            return;
        }
        let at = cx.background_executor().now();
        if now.signs > self.told.signs && self.moved.is_none_or(|t| at.saturating_duration_since(t) >= STEP) {
            self.lit = (self.lit + 1) % 3;
            self.moved = Some(at);
        }
        (self.told, self.at) = (now, at);
        cx.notify();
    }

    /// Where the work is by now.
    fn now(&self, cx: &App) -> Working {
        let passed = cx.background_executor().now().saturating_duration_since(self.at);
        let passed = u32::try_from(passed.as_millis()).unwrap_or(u32::MAX);
        let w = self.told;
        Working {
            elapsed_ms: w.elapsed_ms.saturating_add(passed),
            work_ms: w.work_ms.saturating_add(if w.step.is_waiting() { 0 } else { passed }),
            quiet_ms: w.quiet_ms.saturating_add(passed),
            ..w
        }
    }

    /// What stands in the line.
    pub fn text(&self, cx: &App) -> String {
        text(&self.now(cx), self.name.as_deref())
    }

    /// Which of the three dots is lit.
    pub fn lit(&self) -> usize {
        self.lit
    }

    /// Whether "Answer now" is offered.
    pub fn can_hurry(&self, cx: &App) -> bool {
        let now = self.now(cx);
        now.can_hurry && !self.hurried && now.elapsed_ms >= QUICK_MS
    }

    fn hurry(&mut self, cx: &mut Context<Self>) {
        self.hurried = true;
        cx.emit(AnswerNow);
        cx.notify();
    }
}

/// How long the model has given no sign, if it is worth saying.
enum Silence {
    /// Since it was asked.
    NotBegun,
    /// "20 seconds", since the last piece.
    For(String),
}

fn silence(w: &Working) -> Option<Silence> {
    match w.step {
        // That is not the model's silence.
        step if step.is_waiting() => None,
        WorkStep::Starting | WorkStep::Reading => (w.quiet_ms >= NOT_BEGUN_MS).then_some(Silence::NotBegun),
        _ => (w.quiet_ms >= SILENT_MS).then(|| {
            Silence::For(match w.quiet_ms / 1000 {
                s @ 0..95 => format!("{} seconds", (s + 5) / 10 * 10),
                s => format!("{} minutes", (s + 30) / 60),
            })
        }),
    }
}

/// "Thinking…", or what the caller calls it as long as that is true.
fn words<'a>(w: &Working, name: Option<&'a str>) -> &'a str {
    let is_work = !w.step.is_waiting() && w.step != WorkStep::Again;
    name.filter(|_| is_work).unwrap_or(w.step.words())
}

/// "0:42 of about a minute".
fn time(w: &Working) -> Option<String> {
    if w.elapsed_ms < QUICK_MS {
        return None;
    }
    let secs = w.elapsed_ms / 1000;
    let clock = format!("{}:{:02}", secs / 60, secs % 60);
    Some(match w.expected_ms.filter(|_| !w.step.is_waiting()) {
        Some(usual) if takes_long(w.work_ms, usual) => format!("{clock}, longer than usual"),
        // "Of a few seconds" says nothing once those are over.
        Some(usual) if usual > QUICK_MS + 2_000 => format!("{clock} of {}", roughly(usual)),
        _ => clock,
    })
}

fn takes_long(work_ms: u32, usual_ms: u32) -> bool {
    let over = work_ms.saturating_sub(usual_ms);
    over >= 10_000 && u64::from(over) * 10 > u64::from(usual_ms) * 3
}

fn text(w: &Working, name: Option<&str>) -> String {
    let words = words(w, name);
    match (silence(w), time(w)) {
        (Some(Silence::NotBegun), _) => NOT_BEGUN.into(),
        (Some(Silence::For(long)), _) => format!("{words} Nothing new for {long}. You can wait, or stop it."),
        (None, Some(time)) => format!("{words} {time}"),
        (None, None) => words.into(),
    }
}

/// What a screen reader says. The clock is not in it, so that it changes only with what is going on.
fn spoken(w: &Working, name: Option<&str>) -> String {
    let words = words(w, name).trim_end_matches('…');
    match (silence(w), w.expected_ms.filter(|_| !w.step.is_waiting())) {
        (Some(Silence::NotBegun), _) => NOT_BEGUN.into(),
        (Some(Silence::For(_)), _) => format!("{words}. Nothing new for a while. You can wait, or stop it."),
        (None, Some(usual)) => format!("{words}. Usually {}.", roughly(usual)),
        (None, None) => format!("{words}."),
    }
}

impl Render for WorkingLine {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = self.now(cx);
        let name = self.name.as_deref();
        let fresh = now.signs > 0 && now.quiet_ms < FRESH_MS;
        let dots = [0, 1, 2].map(|ix| {
            let on = if cx.reduce_motion() { fresh } else { ix == self.lit };
            let color = if on { colors::TEXT_STATUS } else { colors::BORDER_STRONG };
            div().flex_none().size(px(4.)).rounded_full().bg(c(color))
        });
        // Figures of one width: what stands after the clock keeps its place.
        let figures = FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)]));
        let hurry = self.can_hurry(cx).then(|| {
            Button::new("answer-now")
                .label("Answer now")
                .tooltip("Stop thinking and answer with what there is")
                .small()
                .ghost()
                .text_color(c(colors::TEXT_NAV))
                .on_click(cx.listener(|line, _, _, cx| line.hurry(cx)))
        });
        div()
            .min_h(px(26.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .id("working")
                    .role(Role::Status)
                    .aria_label(spoken(&now, name))
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .child(div().flex_none().flex().flex_row().gap(px(5.)).children(dots))
                    .child(shell::muted(text(&now, name)).min_w_0().font_features(figures)),
            )
            .children(hurry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(step: WorkStep, secs: u32) -> Working {
        Working { step, elapsed_ms: secs * 1000, work_ms: secs * 1000, ..Working::default() }
    }

    #[test]
    fn the_clock_and_the_usual_time() {
        let thinking = |secs, usual: u32| {
            text(&Working { expected_ms: Some(usual * 1000), ..at(WorkStep::Thinking, secs) }, None)
        };
        assert_eq!(thinking(3, 60), "Thinking…");
        assert_eq!(thinking(42, 60), "Thinking… 0:42 of about a minute");
        assert_eq!(thinking(6, 4), "Thinking… 0:06");
        assert_eq!(thinking(75, 60), "Thinking… 1:15 of about a minute");
        assert_eq!(thinking(160, 60), "Thinking… 2:40, longer than usual");
        assert_eq!(thinking(13, 4), "Thinking… 0:13", "a few seconds more are not worth a word");
        assert_eq!(thinking(14, 4), "Thinking… 0:14, longer than usual");
        assert_eq!(text(&at(WorkStep::Writing, 12), None), "Writing… 0:12");
        // Half a minute went by while the model was loaded: the answer itself is not late.
        let late = Working { work_ms: 50_000, expected_ms: Some(60_000), ..at(WorkStep::Writing, 80) };
        assert_eq!(text(&late, None), "Writing… 1:20 of about a minute");
    }

    #[test]
    fn silence_is_said_and_waiting_is_not_silence() {
        let quiet = |step, secs: u32| Working { quiet_ms: secs * 1000, expected_ms: Some(60_000), ..at(step, 100) };
        assert_eq!(text(&quiet(WorkStep::Thinking, 14), None), "Thinking… 1:40, longer than usual");
        let says = |secs| text(&quiet(WorkStep::Thinking, secs), None);
        assert_eq!(says(15), "Thinking… Nothing new for 20 seconds. You can wait, or stop it.");
        assert_eq!(says(34), "Thinking… Nothing new for 30 seconds. You can wait, or stop it.");
        assert_eq!(says(130), "Thinking… Nothing new for 2 minutes. You can wait, or stop it.");
        assert_eq!(text(&quiet(WorkStep::Reading, 29), None), "Reading… 1:40, longer than usual");
        assert_eq!(text(&quiet(WorkStep::Reading, 30), None), NOT_BEGUN);
        assert_eq!(text(&quiet(WorkStep::Loading, 60), None), "Getting the AI ready… 1:40");
        assert_eq!(text(&quiet(WorkStep::WaitingForOther, 60), None), "Waiting for another answer to be finished… 1:40");
    }

    #[test]
    fn work_that_has_a_name_keeps_it() {
        let name = Some("Reading the dialogue…");
        assert_eq!(text(&at(WorkStep::Writing, 12), name), "Reading the dialogue… 0:12");
        assert_eq!(text(&at(WorkStep::Loading, 12), name), "Getting the AI ready… 0:12");
        assert_eq!(text(&at(WorkStep::Again, 12), name), "Starting again… 0:12");
    }

    #[test]
    fn a_screen_reader_hears_no_clock() {
        let w = Working { expected_ms: Some(60_000), ..at(WorkStep::Thinking, 42) };
        assert_eq!(spoken(&w, None), "Thinking. Usually about a minute.");
        assert_eq!(spoken(&Working { quiet_ms: 22_000, ..w }, None), spoken(&Working { quiet_ms: 44_000, ..w }, None));
        assert_eq!(spoken(&Working { step: WorkStep::Loading, ..w }, None), "Getting the AI ready.");
    }
}
