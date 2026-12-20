//! What is done for a reply, by how long it may take: think before it, weigh three ways to answer, look for what can be
//! said against it, write it again. More time is more work on the same question, never a longer reply.
//!
//! Every pass is a call of its own. One that fails is left out, and the best whole text so far is the reply. What the
//! passes need (the model, a clock, the store) comes in as a [`Desk`], so all of this is tested without a model.

use std::time::Duration;

use cb_llm::{DoneReasonT, GenOutcome};
use cb_prompts::dialogue::{
    LINES_GUIDE, best_line, line_guide, lines_schema, objection, objection_messages, rewrite_guide,
};
use cb_types::settings::ModelFamily;
use cb_types::{ChatRole, Depth, Sampling, TaskKind, WorkStep};

use crate::check;
use crate::progress::Steps;
use crate::reply::{self, Ask, Broken, Call, End, Kind, ThinkLimit, Why, Written};

/// Room for the reply itself after the thinking, in tokens.
pub(crate) const TO_WRITE: u32 = 1096;
/// With less room than this it is not asked to think at all.
const LEAST_THOUGHT: u32 = 500;
/// For three sentences as JSON, and for an objection of 80 words.
const LINES_TOKENS: i32 = 300;
const OBJECTION_TOKENS: i32 = 220;

const fn limit(seconds: u64, tokens: u32) -> ThinkLimit {
    ThinkLimit { time: Duration::from_secs(seconds), tokens }
}

/// What will be done for one reply.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Plan {
    /// Three lines of approach are weighed first, and the reply follows the best.
    pub lines: bool,
    pub draft: Option<ThinkLimit>,
    pub test: Option<Test>,
}

/// The draft is tested and written again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Test {
    pub objection: Option<ThinkLimit>,
    pub rewrite: Option<ThinkLimit>,
    /// It is only begun if the whole reply will be there by then. On a slow PC the draft is the reply.
    pub within: Duration,
}

/// How fast the model is, in tokens a second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pace {
    pub write: f32,
    pub read: f32,
}

/// What calls usually come to, in tokens.
const THOUGHT: u32 = 1100;
const LONG_THOUGHT: u32 = 1500;
const REPLY: u32 = 200;
const LINES: u32 = 130;
const OBJECTION: u32 = 110;

impl Pace {
    /// Milliseconds for a call that reads so many tokens, thinks at most as long as `think`, and writes so many.
    fn call(self, reads: u32, think: Option<ThinkLimit>, writes: u32) -> f32 {
        let write = self.write.max(0.1);
        let thinks = think.map_or(0.0, |l| {
            let usual = if l.tokens > 3000 { LONG_THOUGHT } else { THOUGHT };
            (usual.min(l.tokens) as f32).min(l.time.as_secs_f32() * write)
        });
        (reads as f32 / self.read.max(1.0) + (thinks + writes as f32) / write) * 1000.0
    }
}

impl Test {
    fn guess(self, pace: Pace, prompt: u32) -> f32 {
        pace.call(prompt.min(600), self.objection, OBJECTION) + pace.call(prompt, self.rewrite, REPLY)
    }
}

impl Plan {
    pub(crate) fn of(depth: Depth) -> Self {
        let test = |objection, seconds| {
            Some(Test {
                objection,
                rewrite: Some(limit(60, 3000)),
                within: Duration::from_secs(seconds),
            })
        };
        let (lines, draft, test) = match depth {
            Depth::RightAway => (false, None, None),
            Depth::ThinkFirst => (false, Some(limit(90, 3000)), None),
            Depth::ThinkTwice => (false, Some(limit(90, 3000)), test(None, 240)),
            Depth::TakeYourTime => (true, Some(limit(150, 5000)), test(Some(limit(45, 2000)), 420)),
        };
        Self { lines, draft, test }
    }

    /// The most tokens a call of this plan may think.
    pub(crate) fn thinks(&self) -> u32 {
        self.draft.map_or(0, |l| l.tokens)
    }

    /// The same with at most so many tokens of thinking in one call: there is not always room for more.
    pub(crate) fn with_room(mut self, tokens: u32) -> Self {
        let fit = |l: ThinkLimit| (tokens >= LEAST_THOUGHT).then(|| ThinkLimit { tokens: l.tokens.min(tokens), ..l });
        self.draft = self.draft.and_then(fit);
        if let Some(t) = &mut self.test {
            t.objection = t.objection.and_then(fit);
            t.rewrite = t.rewrite.and_then(fit);
        }
        self
    }

    /// How long this takes at this pace, in milliseconds, for a conversation of so many tokens.
    pub(crate) fn guess(&self, pace: Pace, prompt: u32) -> u32 {
        let mut ms = if self.lines { pace.call(prompt, None, LINES) } else { 0.0 };
        ms += pace.call(prompt, self.draft, REPLY);
        if let Some(t) = self.test(Duration::from_secs_f32(ms / 1000.0), pace, prompt) {
            ms += t.guess(pace, prompt);
        }
        ms as u32
    }

    /// The test there is still time for after `work`: the whole of it, else without thinking again, else none.
    fn test(&self, work: Duration, pace: Pace, prompt: u32) -> Option<Test> {
        let whole = self.test?;
        let short = Test { objection: None, rewrite: None, ..whole };
        [whole, short].into_iter().find(|t| {
            work + Duration::from_secs_f32(t.guess(pace, prompt) / 1000.0) <= t.within
        })
    }
}

impl Call {
    pub(crate) fn sampling(&self, family: ModelFamily) -> Sampling {
        let mut s = cb_prompts::sampling(TaskKind::DialogueTurn, family, self.think.is_some());
        let writes = match self.kind {
            Kind::Reply | Kind::Rewrite if self.think.is_none() => return s,
            Kind::Reply | Kind::Rewrite => TO_WRITE as i32,
            Kind::Objection => OBJECTION_TOKENS,
            Kind::Lines => {
                s.temperature = 0.0;
                s.top_k = 1;
                s.presence_penalty = 0.0;
                LINES_TOKENS
            }
        };
        s.num_predict = writes + self.think.map_or(0, |l| l.tokens as i32);
        s
    }

    pub(crate) fn format(&self) -> Option<serde_json::Value> {
        (self.kind == Kind::Lines).then(lines_schema)
    }
}

/// What a reply is about, for whoever argues against it.
#[derive(Clone, Debug, Default)]
pub(crate) struct About {
    /// What the dialogue began with, if it was a text.
    pub passage: String,
    /// What the author has just said.
    pub said: String,
    /// It is an idea from the lessons for a book.
    pub lesson: Option<InLesson>,
}

/// What the lesson itself put into the dialogue, or may have.
#[derive(Clone, Debug, Default)]
pub(crate) struct InLesson {
    /// Its questions and hints.
    pub asked: Vec<String>,
    /// The points of the answers.
    pub points: Vec<String>,
}

/// What the passes work with.
pub(crate) trait Desk {
    async fn call(&self, c: Call) -> Result<GenOutcome, Broken>;
    fn tokens(&self, text: &str) -> u32;
    /// How long the work has taken so far.
    fn work(&self) -> Duration;
    /// Somebody wants the answer now.
    fn hurried(&self) -> bool;
    /// What `lint_reply` says of a reply.
    fn lint(&self, reply: &str) -> Vec<String>;
    /// Keeps a whole reply at once: from now on there is one, whatever happens next.
    async fn keep(&self, whole: &Written);
}

/// The reply, and whether everything that was planned for it was done. Only then does the time it took say anything.
#[derive(Debug)]
pub(crate) struct Outcome {
    pub written: Written,
    pub in_full: bool,
}

/// Writes one reply.
pub(crate) async fn run<D: Desk + Sync>(plan: &Plan, ask: &Ask, about: &About, pace: Pace, desk: &D) -> Outcome {
    let est = |t: &str| desk.tokens(t);
    let mut in_full = true;
    let mut first = Ask { think: plan.draft, ..ask.clone() };
    let mut lines = None;
    if plan.lines && !desk.hurried() {
        let weighed = desk
            .call(Call {
                kind: Kind::Lines,
                messages: reply::with_guide(ask.messages.clone(), LINES_GUIDE),
                think: None,
                so_far: String::new(),
                steps: Steps::all(WorkStep::OtherLine),
            })
            .await;
        match weighed {
            Ok(out) => {
                match best_line(&out.text) {
                    Some(line) => first.messages = reply::with_guide(first.messages, &line_guide(&line)),
                    None => in_full = false,
                }
                first.steps.asked = WorkStep::OtherLine;
                lines = Some(out);
            }
            Err(b) if b.why == Why::Stopped => {
                return Outcome { written: nothing(b.why), in_full: false };
            }
            Err(b) => {
                tracing::info!(why = ?b.why, "no lines of approach; the reply is written without them");
                in_full = false;
            }
        }
    }
    if desk.hurried() {
        first.think = None;
    }
    let mut written = reply::write(&first, &est, |c| desk.call(c)).await;
    if let Some(out) = &lines {
        add(&mut written, out);
    }
    if written.end == End::Whole && plan.test.is_some() {
        desk.keep(&written).await;
        let prompt = ask.messages.iter().map(|m| est(&m.content)).sum();
        match plan.test(desk.work(), pace, prompt) {
            Some(test) if !desk.hurried() => in_full &= again(test, ask, about, desk, &mut written).await,
            _ => {}
        }
    }
    if written.end == End::Whole {
        in_full &= vouched_for(ask, about, desk, &mut written).await;
        let said = ask.messages.iter().filter(|m| m.role == ChatRole::User).map(|m| without_guide(&m.content));
        let said = said.chain([about.said.as_str()]).collect::<Vec<_>>().join("\n");
        written.text = check::without_tags(&written.text, about.lesson.is_some(), &said);
    }
    let in_full = in_full && !desk.hurried() && written.end == End::Whole;
    Outcome { written, in_full }
}

/// Looks for what can be said against the draft and writes it again. `draft` stays as it is when nothing can, when the
/// new text is worse, and when anything goes wrong; then this says `false`.
async fn again<D: Desk + Sync>(test: Test, ask: &Ask, about: &About, desk: &D, draft: &mut Written) -> bool {
    let est = |t: &str| desk.tokens(t);
    let against = once(desk, Call {
        kind: Kind::Objection,
        messages: objection_messages(&about.passage, &about.said, &draft.text),
        think: test.objection,
        so_far: String::new(),
        steps: Steps::all(WorkStep::Testing),
    })
    .await;
    let mut in_full = true;
    let against = match against {
        Ok(out) => {
            add(draft, &out);
            objection(&out.text).map(str::to_owned)
        }
        Err(Why::Stopped | Why::Enough { .. }) => return false,
        Err(why) => {
            tracing::info!(?why, "nothing was looked for that speaks against the draft");
            in_full = false;
            None
        }
    };
    let given = given(ask);
    let wrong_with = |text: &str| check::findings(&given, text, desk.lint(text));
    let wrong = wrong_with(&draft.text);
    if against.is_none() && wrong.is_empty() {
        return in_full;
    }
    let new = once(desk, Call {
        kind: Kind::Rewrite,
        messages: reply::after(ask, &draft.text, &rewrite_guide(against.as_deref(), &wrong), &est),
        think: test.rewrite,
        so_far: String::new(),
        steps: Steps::all(WorkStep::Rewriting),
    })
    .await;
    match new {
        Ok(out) => {
            add(draft, &out);
            let text = reply::without_label(&out.text);
            if out.done_reason != DoneReasonT::Length && !text.is_empty() && wrong_with(text).len() <= wrong.len() {
                draft.text = text.to_owned();
            }
            in_full
        }
        Err(why) => {
            tracing::info!(?why, "the draft stands: it could not be written again");
            false
        }
    }
}

/// All that a reply may quote from.
fn given(ask: &Ask) -> Vec<String> {
    ask.messages.iter().map(|m| m.content.clone()).collect()
}

/// What somebody said, without the note to the model that follows it.
fn without_guide(message: &str) -> &str {
    message.find("<guide>").map_or(message, |at| &message[..at])
}

/// However little is done for a reply, it gives nothing as somebody's words that is not: where it does it is written again
/// without that, once, and if it still does, the quotation marks go. Says whether there was nothing to do.
async fn vouched_for<D: Desk + Sync>(ask: &Ask, about: &About, desk: &D, reply: &mut Written) -> bool {
    // A lesson tells in its own words what the book says, and so does the AI. Only what they quote is the book's.
    let (given, lesson) = match &about.lesson {
        None => (given(ask), None),
        Some(l) => {
            let mut given = check::quoted_in(&about.passage);
            given.extend(l.asked.iter().cloned());
            for m in ask.messages.iter().filter(|m| m.role != ChatRole::System) {
                match m.role {
                    ChatRole::User => given.push(without_guide(&m.content).to_owned()),
                    _ => given.extend(check::quoted_in(&m.content)),
                }
            }
            (given, Some(format!("{}\n{}", about.passage, l.points.join("\n"))))
        }
    };
    let lesson = lesson.as_deref();
    let wrong = check::made_up(&given, lesson, &reply.text);
    if wrong.is_empty() {
        return true;
    }
    tracing::info!(quotations = wrong.len(), "a reply quotes what nobody wrote");
    if !desk.hurried() {
        desk.keep(reply).await;
        let est = |t: &str| desk.tokens(t);
        let new = once(desk, Call {
            kind: Kind::Rewrite,
            messages: reply::after(ask, &reply.text, &rewrite_guide(None, &wrong), &est),
            think: None,
            so_far: String::new(),
            steps: Steps::all(WorkStep::Rewriting),
        })
        .await;
        if let Ok(out) = new {
            add(reply, &out);
            let text = reply::without_label(&out.text);
            if out.done_reason != DoneReasonT::Length
                && !text.is_empty()
                && check::made_up(&given, lesson, text).len() < wrong.len()
            {
                reply.text = text.to_owned();
            }
        }
    }
    reply.text = check::without_marks(&given, lesson, &reply.text);
    false
}

/// One call. Where its thinking took too long, it writes from its notes.
async fn once<D: Desk + Sync>(desk: &D, mut c: Call) -> Result<GenOutcome, Why> {
    let notes = match desk.call(c.clone()).await {
        Ok(out) if c.think.is_some() && out.text.trim().is_empty() && out.done_reason == DoneReasonT::Length => {
            out.thinking.unwrap_or_default()
        }
        Err(Broken { why: Why::Enough { notes }, .. }) if c.think.is_some() && !desk.hurried() => notes,
        r => return r.map_err(|b| b.why),
    };
    c.think = None;
    c.messages = reply::with_notes(c.messages, &notes);
    desk.call(c).await.map_err(|b| b.why)
}

/// Counts a call that went into the reply.
fn add(w: &mut Written, out: &GenOutcome) {
    w.metrics = Some(reply::sum(w.metrics.take(), &out.metrics));
    w.models.insert(out.model.clone());
}

fn nothing(why: Why) -> Written {
    Written {
        text: String::new(),
        thinking: None,
        metrics: None,
        models: std::collections::BTreeSet::new(),
        end: End::Broken(why),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use cb_llm::LlmError;
    use cb_types::{ChatMessage, GenMetrics, Lane};

    use super::*;

    const PACE: Pace = Pace { write: 36.0, read: 2000.0 };

    /// A model that answers what it is told to, and everything that was asked and kept.
    struct Scripted {
        answers: Mutex<Vec<Result<GenOutcome, Broken>>>,
        calls: Mutex<Vec<Call>>,
        kept: Mutex<Vec<String>>,
        /// "Answer now" is pressed during the call with this number.
        hurry_in: usize,
        work: Duration,
    }

    impl Desk for Scripted {
        async fn call(&self, c: Call) -> Result<GenOutcome, Broken> {
            self.calls.lock().unwrap().push(c);
            self.answers.lock().unwrap().remove(0)
        }
        fn tokens(&self, text: &str) -> u32 {
            text.len() as u32 / 4
        }
        fn work(&self) -> Duration {
            self.work
        }
        fn hurried(&self) -> bool {
            self.calls.lock().unwrap().len() >= self.hurry_in
        }
        fn lint(&self, reply: &str) -> Vec<String> {
            (reply.matches('?').count() > 1).then(|| "Ask only one question".to_owned()).into_iter().collect()
        }
        async fn keep(&self, whole: &Written) {
            self.kept.lock().unwrap().push(whole.text.clone());
        }
    }

    fn says(text: &str) -> Result<GenOutcome, Broken> {
        Ok(GenOutcome {
            model: "m".into(),
            lane: Lane::Gpu,
            text: text.into(),
            thinking: None,
            done_reason: DoneReasonT::Stop,
            metrics: GenMetrics { output_tokens: 10, tokens_per_s: 36.0, ..GenMetrics::default() },
        })
    }

    fn breaks() -> Result<GenOutcome, Broken> {
        Err(Broken::new(Why::Failed(LlmError::Ollama("HTTP 500".into())), "{\"rep".into()))
    }

    fn ask() -> Ask {
        Ask {
            messages: vec![ChatMessage::system("rules"), ChatMessage::user("Is a heap a thing?")],
            so_far: String::new(),
            think: None,
            steps: Steps::PLAIN,
            room: 10_000,
        }
    }

    const LINES: &str = r#"{"replies": ["One.", "A heap has no edge.", "Three."], "best": 2}"#;

    struct Done {
        text: String,
        in_full: bool,
        calls: Vec<Call>,
        kept: Vec<String>,
        end: End,
    }

    fn write(depth: Depth, answers: Vec<Result<GenOutcome, Broken>>, hurry_in: usize, work: u64) -> Done {
        let desk = Scripted {
            answers: Mutex::new(answers),
            calls: Mutex::default(),
            kept: Mutex::default(),
            hurry_in,
            work: Duration::from_secs(work),
        };
        let about = About { passage: String::new(), said: "Is a heap a thing?".into(), lesson: None };
        let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let o = rt.block_on(run(&Plan::of(depth), &ask(), &about, PACE, &desk));
        assert!(desk.answers.into_inner().unwrap().is_empty(), "every call was made");
        Done {
            text: o.written.text,
            in_full: o.in_full,
            calls: desk.calls.into_inner().unwrap(),
            kept: desk.kept.into_inner().unwrap(),
            end: o.written.end,
        }
    }

    fn kinds(d: &Done) -> Vec<Kind> {
        d.calls.iter().map(|c| c.kind).collect()
    }

    const NEVER: usize = usize::MAX;

    #[test]
    fn each_depth_does_more() {
        let d = write(Depth::RightAway, vec![says("Yes.")], NEVER, 0);
        assert_eq!((d.text.as_str(), kinds(&d), d.in_full), ("Yes.", vec![Kind::Reply], true));
        assert!(d.calls[0].think.is_none() && d.kept.is_empty());

        let d = write(Depth::ThinkFirst, vec![says("Yes.")], NEVER, 0);
        assert!(d.calls.len() == 1 && d.calls[0].think.is_some());

        let d = write(Depth::ThinkTwice, vec![says("Yes."), says("It need not be."), says("No.")], NEVER, 0);
        assert_eq!(kinds(&d), [Kind::Reply, Kind::Objection, Kind::Rewrite]);
        assert_eq!((d.text.as_str(), d.kept, d.in_full), ("No.", vec!["Yes.".to_owned()], true));
        assert!(d.calls[1].think.is_none() && d.calls[2].think.is_some());
        let objection = &d.calls[1].messages;
        assert!(objection.len() == 2 && objection[1].content.contains("<said>Is a heap a thing?</said>"));
        let rewrite = &d.calls[2].messages;
        assert_eq!(rewrite[..3], [ask().messages, vec![ChatMessage::assistant("Yes.")]].concat()[..]);
        assert!(rewrite[3].content.contains("<objection>It need not be.</objection>"));

        let d = write(
            Depth::TakeYourTime,
            vec![says(LINES), says("Yes."), says("It need not be."), says("No.")],
            NEVER,
            0,
        );
        assert_eq!(kinds(&d), [Kind::Lines, Kind::Reply, Kind::Objection, Kind::Rewrite]);
        assert!(d.calls[1].messages[1].content.contains("A heap has no edge."));
        assert!(!d.calls[3].messages.iter().any(|m| m.content.contains("no edge")), "the rewrite is free of the line");
        assert!(d.calls[1].think.unwrap().tokens > 3000 && d.calls[2].think.is_some());
    }

    #[test]
    fn a_draft_that_holds_is_the_reply_and_a_worse_one_does_not_replace_it() {
        let d = write(Depth::ThinkTwice, vec![says("Yes."), says("It holds.")], NEVER, 0);
        assert_eq!((d.text.as_str(), d.in_full), ("Yes.", true));
        // Nothing against it, but something is wrong with it.
        let d = write(Depth::ThinkTwice, vec![says("Is it? Or not?"), says("It holds."), says("Is it?")], NEVER, 0);
        assert_eq!(d.text, "Is it?");
        assert!(d.calls[2].messages[3].content.contains("Ask only one question"));
        for worse in ["Why? Really?", "You say \"a heap is no thing at all\".", "  "] {
            let d = write(Depth::ThinkTwice, vec![says("Yes."), says("No."), says(worse)], NEVER, 0);
            assert_eq!(d.text, "Yes.", "{worse}");
        }
        let mut long = says("No, because a");
        long.as_mut().unwrap().done_reason = DoneReasonT::Length;
        assert_eq!(write(Depth::ThinkTwice, vec![says("Yes."), says("No."), long], NEVER, 0).text, "Yes.");
    }

    #[test]
    fn a_made_up_quotation_is_taken_out_at_every_depth() {
        let bad = "He writes that \"a heap is only a habit of the eye\".";
        for depth in [Depth::RightAway, Depth::ThinkFirst] {
            let d = write(depth, vec![says(bad), says("He takes it for a habit of the eye.")], NEVER, 0);
            assert_eq!((d.text.as_str(), d.in_full, kinds(&d)), (
                "He takes it for a habit of the eye.",
                false,
                vec![Kind::Reply, Kind::Rewrite],
            ));
            assert!(d.calls[1].think.is_none() && d.calls[1].messages[3].content.contains("a habit of the eye"));
            assert_eq!(d.kept, [bad], "there is a reply, whatever comes of it");
        }
        // It insists, or it can't be asked: then it is no quotation any more.
        let plain = "He writes that a heap is only a habit of the eye.";
        assert_eq!(write(Depth::RightAway, vec![says(bad), says(bad)], NEVER, 0).text, plain);
        assert_eq!(write(Depth::RightAway, vec![says(bad), breaks()], NEVER, 0).text, plain);
        assert_eq!(write(Depth::RightAway, vec![says(bad)], 1, 0).text, plain, "somebody wants it now");
    }

    #[test]
    fn a_pass_that_fails_is_left_out() {
        let d = write(Depth::ThinkTwice, vec![says("Yes."), breaks()], NEVER, 0);
        assert_eq!((d.text.as_str(), d.in_full, d.end), ("Yes.", false, End::Whole));
        let d = write(Depth::ThinkTwice, vec![says("Yes."), says("No."), breaks()], NEVER, 0);
        assert_eq!((d.text.as_str(), d.in_full), ("Yes.", false));
        for lines in [breaks(), says("{\"replies\": ["), says("")] {
            let d = write(Depth::TakeYourTime, vec![lines, says("Yes."), says("It holds.")], NEVER, 0);
            assert_eq!((d.text.as_str(), d.in_full), ("Yes.", false));
            assert_eq!(d.calls[1].messages, ask().messages, "as if nothing had been weighed");
        }
        // Without a draft there is nothing to test.
        let d = write(Depth::ThinkTwice, vec![breaks(), breaks()], NEVER, 0);
        assert!(matches!(d.end, End::Broken(_)) && d.kept.is_empty());
    }

    #[test]
    fn stop_keeps_the_draft_if_there_is_one() {
        let stopped = || Err(Broken::new(Why::Stopped, "No, bec".into()));
        for answers in [vec![says("Yes."), stopped()], vec![says("Yes."), says("No."), stopped()]] {
            let d = write(Depth::ThinkTwice, answers, NEVER, 0);
            assert_eq!((d.text.as_str(), d.end, d.in_full), ("Yes.", End::Whole, false));
        }
        let d = write(Depth::TakeYourTime, vec![stopped()], NEVER, 0);
        assert_eq!((d.text.as_str(), d.end), ("", End::Broken(Why::Stopped)), "three lines are no reply");
    }

    #[test]
    fn answer_now_goes_straight_to_the_reply() {
        let enough = |notes: &str| Err(Broken::new(Why::Enough { notes: notes.into() }, String::new()));
        let d = write(Depth::TakeYourTime, vec![enough(""), says("Yes.")], 1, 0);
        assert_eq!((d.text.as_str(), d.calls[1].think, d.in_full), ("Yes.", None, false));
        let d = write(Depth::ThinkTwice, vec![enough("It is vague."), says("Yes.")], 1, 0);
        assert!(d.calls[1].messages[1].content.contains("<notes>It is vague.</notes>"));
        assert_eq!(d.text, "Yes.", "and is not tested");
        let d = write(Depth::ThinkTwice, vec![says("Yes."), says("No."), enough("Hm.")], 3, 0);
        assert_eq!(d.text, "Yes.");
        // The time for thinking ran out by itself: it goes on from its notes.
        let d = write(Depth::ThinkTwice, vec![says("Yes."), says("No."), enough("Hm."), says("Perhaps.")], NEVER, 0);
        assert_eq!((d.text.as_str(), d.in_full), ("Perhaps.", true));
        assert!(d.calls[3].think.is_none() && d.calls[3].messages[3].content.contains("<notes>Hm.</notes>"));
    }

    #[test]
    fn what_no_longer_fits_is_left_out() {
        let d = write(Depth::ThinkTwice, vec![says("Yes."), says("No."), says("Perhaps.")], NEVER, 220);
        assert!(d.calls[2].think.is_none() && d.in_full, "written again without thinking");
        let d = write(Depth::ThinkTwice, vec![says("Yes.")], NEVER, 239);
        assert_eq!((d.text.as_str(), d.in_full), ("Yes.", true));
        let slow = Pace { write: 3.0, read: 30.0 };
        for depth in Depth::ALL {
            let s = Plan::of(depth).guess(slow, 1500) / 1000;
            assert!(s < 420, "{depth:?} {s} s");
        }
    }

    #[test]
    fn the_guesses_are_near_what_was_measured() {
        let pace = Pace { write: 36.0, read: 2200.0 };
        let s: Vec<u32> = Depth::ALL.iter().map(|d| Plan::of(*d).guess(pace, 1500) / 1000).collect();
        assert!(s[0] < 8 && (25..50).contains(&s[1]) && (60..90).contains(&s[2]) && (90..150).contains(&s[3]), "{s:?}");
        let small = Plan::of(Depth::TakeYourTime).with_room(0);
        assert!(small.draft.is_none() && small.thinks() == 0 && small.test.unwrap().rewrite.is_none());
        assert_eq!(Plan::of(Depth::TakeYourTime).with_room(3000).thinks(), 3000);
    }

    #[test]
    fn every_kind_of_call_has_its_own_room() {
        let predict = |kind, think| {
            let c = Call { kind, messages: Vec::new(), think, so_far: String::new(), steps: Steps::PLAIN };
            c.sampling(ModelFamily::Qwen35).num_predict
        };
        assert_eq!((predict(Kind::Reply, None), predict(Kind::Reply, Some(limit(90, 3000)))), (1200, 4096));
        assert_eq!((predict(Kind::Rewrite, Some(limit(150, 5000))), predict(Kind::Objection, None)), (6096, 220));
        assert_eq!(predict(Kind::Lines, None), 300);
    }
}
