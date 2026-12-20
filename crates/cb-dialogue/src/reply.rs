//! Writing one reply, whatever happens on the way: a call that breaks is made once more, thinking that is ended is
//! followed by an answer from the notes, and a reply that hits the length limit is continued.
//!
//! The model call is passed in, so everything here is tested without a model. What the model is told on the way (go on
//! where you stopped) is never stored: later turns see only the finished reply.

use std::collections::BTreeSet;
use std::time::Duration;

use cb_llm::{DoneReasonT, GenEvent, GenOutcome, LlmError};
use cb_prompts::dialogue::{CONTINUE_GUIDE, notes_guide};
use cb_types::{ChatMessage, ChatRole, GenMetrics, WorkStep};
use tokio_util::sync::CancellationToken;

use crate::progress::Steps;

/// A reply that hits the length limit is continued this many times, so that the reader gets one whole reply.
const MAX_MORE: u32 = 2;
/// A continuation that begins with at least this many characters of what is already there repeats itself.
const MIN_OVERLAP: usize = 12;

/// How long the model may be silent before the reply counts as stopped.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Patience {
    /// Before the first word: a model may have to be loaded, or another reply finished, and a PC without a graphics
    /// card takes minutes to read a long dialogue.
    pub first: Duration,
    /// Once it has begun.
    pub next: Duration,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            first: Duration::from_secs(10 * 60),
            next: Duration::from_secs(90),
        }
    }
}

/// What comes next from a running call.
#[derive(Debug, PartialEq)]
pub(crate) enum Next {
    Event(GenEvent),
    /// No more events: the call has a result.
    Over,
    /// The user pressed Stop.
    Stopped,
    /// It has thought long enough.
    Enough,
    /// Nothing came for as long as one should wait.
    Silent,
}

/// Waits for the next event of a call, for `Stop`, until it is `enough`, or until `patience` runs out.
pub(crate) async fn next(
    event: impl Future<Output = Option<GenEvent>>,
    stop: &CancellationToken,
    enough: impl Future<Output = ()>,
    patience: Duration,
) -> Next {
    tokio::select! {
        biased;
        () = stop.cancelled() => Next::Stopped,
        () = enough => Next::Enough,
        ev = tokio::time::timeout(patience, event) => match ev {
            Ok(Some(ev)) => Next::Event(ev),
            Ok(None) => Next::Over,
            Err(_) => Next::Silent,
        },
    }
}

/// Why a call gave no finished text.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Why {
    Stopped,
    /// It was to think no longer, because the time for it was over or somebody wants the answer now. What it had thought
    /// is handed back to it.
    Enough { notes: String },
    Silent,
    /// It ended normally, without a word.
    Empty,
    Failed(LlmError),
}

impl Why {
    /// Whether asking again may help. The user's own Stop, or a "no" they gave, is not asked again.
    fn worth_a_retry(&self) -> bool {
        match self {
            Self::Stopped | Self::Enough { .. } => false,
            Self::Silent | Self::Empty => true,
            Self::Failed(e) => !matches!(
                e,
                LlmError::Cancelled
                    | LlmError::ShuttingDown
                    | LlmError::ForeignModel { .. }
                    | LlmError::ContextOverflow { .. }
                    | LlmError::CallCapReached
            ),
        }
    }

    /// One plain sentence for the reader: what happened and what to do. The details are in the log.
    pub(crate) fn in_words(&self) -> &'static str {
        match self {
            Self::Stopped | Self::Enough { .. } => "The reply was stopped.",
            Self::Silent => "The AI stopped answering. Try again in a moment.",
            Self::Empty => "The AI sent back an empty reply. Try again.",
            Self::Failed(LlmError::Unavailable(_)) => {
                "The AI isn't running, so there is no reply. See Local AI in Settings."
            }
            Self::Failed(LlmError::ContextOverflow { .. }) => {
                "This dialogue has grown too long for the AI to take in. Start a new one to go on."
            }
            Self::Failed(LlmError::ForeignModel { .. }) => {
                "Another app is using the AI, so this wasn't sent. Try again when it is done."
            }
            Self::Failed(LlmError::ShuttingDown) => "The app was closing, so the reply was left unfinished.",
            Self::Failed(_) => "The AI ran into an error and stopped. Try again in a moment.",
        }
    }
}

/// What is said of a reply that was being written when the app closed.
pub(crate) const CUT_OFF: &str = "The reply was cut off before it was finished.";
/// What is said of a reply that was still at the length limit after the last continuation.
pub(crate) const TOO_LONG: &str = "The reply grew very long and was cut off.";

/// How long the model may think before it has to write. A net for the rare case: it mostly stops long before that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ThinkLimit {
    pub time: Duration,
    pub tokens: u32,
}

/// What a call is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// The reply itself. Only this may be kept while it is written.
    Reply,
    /// Three ways to answer, as JSON.
    Lines,
    /// What can be said against the draft.
    Objection,
    /// The draft, written again.
    Rewrite,
}

/// One call to the model.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Call {
    pub kind: Kind,
    pub messages: Vec<ChatMessage>,
    pub think: Option<ThinkLimit>,
    /// The text this call goes on from, for keeping it safe while the rest is written.
    pub so_far: String,
    /// What the reader is told meanwhile.
    pub steps: Steps,
}

/// A call that gave no finished text, with whatever came before it broke.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Broken {
    pub why: Why,
    pub text: String,
}

impl Broken {
    pub(crate) fn new(why: Why, text: String) -> Self {
        Self { why, text }
    }
}

/// What to write.
#[derive(Clone, Debug)]
pub(crate) struct Ask {
    /// The conversation, ending with what is to be answered.
    pub messages: Vec<ChatMessage>,
    /// Text that is already there (a reply that was cut off is being continued).
    pub so_far: String,
    pub think: Option<ThinkLimit>,
    /// What the reader is told meanwhile.
    pub steps: Steps,
    /// The most prompt tokens a call may carry.
    pub room: u32,
}

/// How writing ended.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum End {
    Whole,
    /// Still at the length limit after the last continuation.
    CutOff,
    Broken(Why),
}

/// What was written.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Written {
    pub text: String,
    pub thinking: Option<String>,
    pub metrics: Option<GenMetrics>,
    /// The models that wrote it: more than one when the deeper one was closed on the way.
    pub models: BTreeSet<String>,
    pub end: End,
}

/// Writes one whole reply: tries once more when a call breaks, lets the model answer from its notes when it has thought
/// long enough, and goes on when the length limit cut it off. If it breaks again, the most that was written is kept.
pub(crate) async fn write<F>(
    ask: &Ask,
    est: &(dyn Fn(&str) -> u32 + Sync),
    call: impl Fn(Call) -> F,
) -> Written
where
    F: Future<Output = Result<GenOutcome, Broken>>,
{
    let mut text = whole_words(&ask.so_far);
    let mut think = ask.think;
    let mut steps = ask.steps;
    let mut notes = String::new();
    let mut most = ask.so_far.clone();
    let mut thinking = None;
    let mut metrics = None;
    let mut models = BTreeSet::new();
    let (mut retried, mut more) = (false, 0);
    let end = loop {
        let messages = if text.trim().is_empty() {
            with_notes(ask.messages.clone(), &notes)
        } else {
            after(ask, &text, CONTINUE_GUIDE, est)
        };
        let result = call(Call {
            kind: Kind::Reply,
            messages,
            think,
            so_far: text.clone(),
            steps,
        })
        .await;
        let result = match result {
            Ok(out) if out.text.trim().is_empty() && out.done_reason != DoneReasonT::Length => {
                Err(Broken::new(Why::Empty, String::new()))
            }
            r => r,
        };
        match result {
            Ok(out) => {
                metrics = Some(sum(metrics, &out.metrics));
                models.insert(out.model);
                text = join(&text, &out.text);
                if out.done_reason != DoneReasonT::Length {
                    thinking = thinking.or(out.thinking);
                    break End::Whole;
                }
                // The thinking is done (or used up all the room): what is left is to write.
                think = None;
                if text.trim().is_empty() {
                    notes = out.thinking.unwrap_or_default();
                } else {
                    thinking = thinking.or(out.thinking);
                }
                if more == MAX_MORE {
                    break if text.trim().is_empty() {
                        End::Broken(Why::Empty)
                    } else {
                        End::CutOff
                    };
                }
                more += 1;
                most.clone_from(&text);
                text = whole_words(&text);
            }
            Err(Broken { why: Why::Enough { notes: thought }, .. }) if think.is_some() => {
                think = None;
                notes = thought;
                steps.asked = WorkStep::Writing;
            }
            Err(Broken { why, text: part }) => {
                let reached = join(&text, &part);
                if reached.trim().len() > most.trim().len() {
                    most = reached;
                }
                if retried || !why.worth_a_retry() {
                    text = most;
                    break End::Broken(why);
                }
                // A model that cannot think refuses the whole request, so the second try does without it.
                retried = true;
                think = None;
                steps.asked = WorkStep::Again;
            }
        }
    };
    Written {
        text,
        thinking,
        metrics,
        models,
        end,
    }
}

/// `messages` with `guide` at the end of the last one, so that everything before it stays as it was sent.
pub(crate) fn with_guide(mut messages: Vec<ChatMessage>, guide: &str) -> Vec<ChatMessage> {
    if let Some(last) = messages.last_mut() {
        last.content.push_str("\n\n");
        last.content.push_str(guide);
    }
    messages
}

/// The same question to a model that has thought about it as far as these notes go.
pub(crate) fn with_notes(messages: Vec<ChatMessage>, notes: &str) -> Vec<ChatMessage> {
    if notes.trim().is_empty() { messages } else { with_guide(messages, &notes_guide(notes)) }
}

/// The conversation followed by the reply as it stands and an instruction about it. The oldest exchanges are left out
/// when that no longer fits.
pub(crate) fn after(ask: &Ask, reply: &str, guide: &str, est: &(dyn Fn(&str) -> u32 + Sync)) -> Vec<ChatMessage> {
    let mut m = ask.messages.clone();
    m.push(ChatMessage::assistant(reply));
    m.push(ChatMessage::user(guide));
    let first = usize::from(m.first().is_some_and(|x| x.role == ChatRole::System));
    // What is being answered, the reply and the guide always stay.
    while m.len() > first + 3 && m.iter().map(|x| est(&x.content)).sum::<u32>() > ask.room {
        m.remove(first);
    }
    m
}

/// `text` without the word the length limit may have cut in two. A text that ends a sentence or a line is whole.
fn whole_words(text: &str) -> String {
    let cut = text.chars().next_back().is_some_and(char::is_alphanumeric);
    match text.rfind(char::is_whitespace) {
        Some(at) if cut => text[..=at].trim_end_matches(' ').to_owned(),
        _ => text.to_owned(),
    }
}

/// `more` written on at the end of `text`, without what it repeats of it.
pub(crate) fn join(text: &str, more: &str) -> String {
    if text.trim().is_empty() {
        return more.to_owned();
    }
    if more.trim().is_empty() {
        return text.to_owned();
    }
    let more = more.trim_start_matches('…').trim_start_matches("...");
    let fresh = more.trim_start();
    let end = text.trim_end();
    let repeated = fresh
        .char_indices()
        .map(|(i, c)| i + c.len_utf8())
        .filter(|&i| i >= MIN_OVERLAP && end.ends_with(&fresh[..i]))
        .last()
        .unwrap_or(0);
    let fresh = &fresh[repeated..];
    if fresh.trim().is_empty() {
        return text.to_owned();
    }
    let gap = &more[..more.len() - more.trim_start().len()];
    let tail = &text[end.len()..];
    let between = if repeated > 0 {
        ""
    } else if tail.contains('\n') || gap.contains('\n') {
        "\n\n"
    } else if fresh.starts_with([',', '.', ';', ':', '!', '?', ')', '’']) {
        ""
    } else {
        " "
    };
    format!("{end}{between}{fresh}")
}

/// A reply that was written again, without a heading the model may have put over it.
pub(crate) fn without_label(text: &str) -> &str {
    let text = text.trim();
    let Some((first, rest)) = text.split_once('\n') else {
        return text;
    };
    let label = first.trim().trim_matches(['*', '#', ' ', ':']).to_lowercase();
    let is_label = (first.trim_start().starts_with(['*', '#']) || first.trim_end().ends_with([':', '*']))
        && ["reply", "answer", "response", "version"].iter().any(|w| label.ends_with(w))
        && label.split_whitespace().count() <= 4;
    if is_label { rest.trim() } else { text }
}

/// The numbers of several calls that made one reply.
pub(crate) fn sum(a: Option<GenMetrics>, b: &GenMetrics) -> GenMetrics {
    let Some(a) = a else { return b.clone() };
    let output_tokens = a.output_tokens + b.output_tokens;
    GenMetrics {
        prompt_tokens: a.prompt_tokens + b.prompt_tokens,
        cached_tokens: a.cached_tokens + b.cached_tokens,
        output_tokens,
        load_ms: a.load_ms + b.load_ms,
        total_ms: a.total_ms + b.total_ms,
        tokens_per_s: (a.tokens_per_s * a.output_tokens as f32 + b.tokens_per_s * b.output_tokens as f32)
            / (output_tokens.max(1)) as f32,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use cb_types::Lane;

    use super::*;

    fn out(text: &str, done: DoneReasonT) -> GenOutcome {
        GenOutcome {
            model: "m".into(),
            lane: Lane::Gpu,
            text: text.into(),
            thinking: None,
            done_reason: done,
            metrics: GenMetrics {
                output_tokens: 10,
                total_ms: 100,
                tokens_per_s: 20.0,
                ..GenMetrics::default()
            },
        }
    }

    fn whole(text: &str) -> Result<GenOutcome, Broken> {
        Ok(out(text, DoneReasonT::Stop))
    }

    fn long(text: &str) -> Result<GenOutcome, Broken> {
        Ok(out(text, DoneReasonT::Length))
    }

    fn broke(why: Why, text: &str) -> Result<GenOutcome, Broken> {
        Err(Broken::new(why, text.into()))
    }

    const LIMIT: ThinkLimit = ThinkLimit { time: Duration::from_secs(90), tokens: 3000 };

    fn ask() -> Ask {
        Ask {
            messages: vec![ChatMessage::system("rules"), ChatMessage::user("Is a heap a thing?")],
            so_far: String::new(),
            think: Some(LIMIT),
            steps: Steps::PLAIN,
            room: 10_000,
        }
    }

    /// Writes with scripted calls; returns what came and what was asked.
    fn run(ask: &Ask, script: Vec<Result<GenOutcome, Broken>>) -> (Written, Vec<Call>) {
        let script = RefCell::new(script.into_iter());
        let calls = RefCell::new(Vec::new());
        let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let w = rt.block_on(write(ask, &|t| t.len() as u32, |c| {
            calls.borrow_mut().push(c);
            std::future::ready(script.borrow_mut().next().expect("no more calls than scripted"))
        }));
        assert_eq!(script.into_inner().count(), 0, "every scripted call was made");
        (w, calls.into_inner())
    }

    fn down() -> Why {
        Why::Failed(LlmError::Ollama("HTTP 500: runner crashed at 0x7f".into()))
    }

    #[test]
    fn a_broken_reply_is_tried_once_more_and_only_the_second_try_shows() {
        let (w, calls) = run(&ask(), vec![broke(down(), "Half a"), whole("A heap is.")]);
        assert_eq!((w.text.as_str(), &w.end), ("A heap is.", &End::Whole));
        assert_eq!(calls[0].messages, calls[1].messages, "the same question again");
        assert!(calls[0].think.is_some() && calls[1].think.is_none(), "without the part a model may not know");
        assert_eq!((calls[0].steps, calls[1].steps.asked), (Steps::PLAIN, WorkStep::Again));
        for why in [Why::Silent, Why::Empty, Why::Failed(LlmError::Unavailable("gone".into()))] {
            let (w, _) = run(&ask(), vec![broke(why, ""), whole("Yes.")]);
            assert_eq!(w.end, End::Whole);
        }
        let (w, _) = run(&ask(), vec![whole("  "), whole("Yes.")]);
        assert_eq!(w.text, "Yes.", "an empty reply is no reply");
    }

    #[test]
    fn after_the_second_failure_the_most_that_came_is_kept() {
        let (w, _) = run(&ask(), vec![broke(down(), "Half a reply"), broke(Why::Silent, "Half")]);
        assert_eq!(w.text, "Half a reply");
        assert_eq!(w.end, End::Broken(Why::Silent));
        let (w, _) = run(&ask(), vec![broke(down(), ""), broke(down(), "")]);
        assert_eq!(w.text, "", "the error is never the reply");
    }

    #[test]
    fn what_the_user_decided_is_not_tried_again() {
        let no = Why::Failed(LlmError::ForeignModel { model: "x".into() });
        for why in [Why::Stopped, no] {
            let (w, calls) = run(&ask(), vec![broke(why.clone(), "So far")]);
            assert_eq!((w.text.as_str(), w.end, calls.len()), ("So far", End::Broken(why), 1));
        }
    }

    #[test]
    fn a_reply_at_the_length_limit_becomes_one_whole_reply() {
        let (w, calls) = run(&ask(), vec![long("A heap is a plura"), whole("plurality of grains.")]);
        assert_eq!(w.text, "A heap is a plurality of grains.");
        assert_eq!(w.end, End::Whole);
        let asked = &calls[1].messages;
        assert_eq!(asked[2], ChatMessage::assistant("A heap is a"), "a cut word is written again");
        assert_eq!(asked[3], ChatMessage::user(CONTINUE_GUIDE));
        assert_eq!(w.metrics.unwrap().output_tokens, 20);
    }

    #[test]
    fn it_is_continued_twice_and_then_says_so() {
        let (w, calls) = run(&ask(), vec![long("One."), long("Two."), long("Three.")]);
        assert_eq!((w.text.as_str(), w.end, calls.len()), ("One. Two. Three.", End::CutOff, 3));
    }

    #[test]
    fn a_failure_while_continuing_keeps_what_was_there() {
        let (w, _) = run(&ask(), vec![long("One whole page."), broke(down(), "And"), broke(down(), "")]);
        assert_eq!(w.text, "One whole page. And");
        assert!(matches!(w.end, End::Broken(_)));
    }

    #[test]
    fn thinking_that_used_up_the_room_is_followed_by_an_answer() {
        let (w, calls) = run(&ask(), vec![long(""), whole("Yes.")]);
        assert_eq!((w.text.as_str(), w.end), ("Yes.", End::Whole));
        assert!(calls[1].think.is_none());
        assert_eq!(calls[1].messages, calls[0].messages, "nothing to continue from yet");
        let mut thought = out("", DoneReasonT::Length);
        thought.thinking = Some("A heap has no edge.".into());
        let (_, calls) = run(&ask(), vec![Ok(thought), whole("Yes.")]);
        assert!(calls[1].messages[1].content.contains("<notes>A heap has no edge.</notes>"));
    }

    #[test]
    fn when_it_has_thought_enough_it_answers_from_its_notes() {
        let enough = |notes: &str| broke(Why::Enough { notes: notes.into() }, "");
        let (w, calls) = run(&ask(), vec![enough("The word is vague."), whole("It is vague.")]);
        assert_eq!((w.text.as_str(), &w.end, w.thinking), ("It is vague.", &End::Whole, None));
        assert!(calls[1].think.is_none() && calls[1].steps.asked == WorkStep::Writing);
        let asked = &calls[1].messages;
        assert_eq!((asked.len(), &asked[0]), (2, &calls[0].messages[0]));
        assert!(asked[1].content.starts_with("Is a heap a thing?\n\n<notes>The word is vague.</notes>"));
        // Somebody wanted the answer before there was a thought: the question as it was.
        let (_, calls) = run(&ask(), vec![enough(""), whole("Yes.")]);
        assert_eq!(calls[1].messages, calls[0].messages);
        // A call that breaks after that is still made once more, and Stop still stops.
        let (w, calls) = run(&ask(), vec![enough("Vague."), broke(down(), ""), whole("Yes.")]);
        assert_eq!((w.end, calls[2].messages == calls[1].messages), (End::Whole, true));
        let (w, _) = run(&ask(), vec![enough("Vague."), broke(Why::Stopped, "")]);
        assert_eq!((w.text.as_str(), w.end), ("", End::Broken(Why::Stopped)));
    }

    #[test]
    fn a_stored_reply_is_continued_in_place() {
        let ask = Ask { so_far: "It is a collec".into(), think: None, ..ask() };
        let (w, calls) = run(&ask, vec![whole("collection.")]);
        assert_eq!(w.text, "It is a collection.");
        assert_eq!(calls[0].messages[2], ChatMessage::assistant("It is a"));
        let (w, _) = run(&ask, vec![broke(down(), ""), broke(down(), "")]);
        assert_eq!(w.text, "It is a collec", "nothing of it is lost");
    }

    #[test]
    fn repeated_words_and_gaps_between_the_parts() {
        assert_eq!(join("Grains lie close together", "lie close together in a pile."), "Grains lie close together in a pile.");
        assert_eq!(join("First.\n\n", "Second."), "First.\n\nSecond.");
        assert_eq!(join("First", ", then second."), "First, then second.");
        assert_eq!(join("First.", "…Second."), "First. Second.");
        assert_eq!(join("The end.", "The end."), "The end. The end.", "too short to be sure");
        assert_eq!(whole_words("a reply that sto"), "a reply that");
        assert_eq!(whole_words("a whole reply."), "a whole reply.");
        assert_eq!(whole_words("word"), "word");
    }

    #[test]
    fn a_heading_over_the_reply_is_left_out() {
        assert_eq!(without_label("**Improved reply:**
A sharper answer."), "A sharper answer.");
        assert_eq!(without_label("This answer
is not a heading's."), "This answer
is not a heading's.");
    }

    #[test]
    fn the_oldest_exchanges_make_room_for_the_rest() {
        let mut ask = ask();
        ask.messages = vec![
            ChatMessage::system("rules"),
            ChatMessage::user("o".repeat(400)),
            ChatMessage::assistant("p".repeat(400)),
            ChatMessage::user("now"),
        ];
        ask.room = 600;
        let m = after(&ask, "reply", "guide", &|t| t.len() as u32);
        let roles: Vec<_> = m.iter().map(|x| x.content.chars().take(5).collect::<String>()).collect();
        assert_eq!(roles, ["rules", "ppppp", "now", "reply", "guide"]);
        ask.room = 1;
        assert_eq!(after(&ask, "reply", "guide", &|t| t.len() as u32).len(), 4, "the question itself stays");
    }

    #[test]
    fn failures_are_told_in_plain_words() {
        let all = [
            Why::Silent,
            Why::Empty,
            down(),
            Why::Failed(LlmError::Unavailable("model not found: qwen3.5:9b".into())),
            Why::Failed(LlmError::ForeignModel { model: "qwen3.5:9b".into() }),
            Why::Failed(LlmError::ContextOverflow { estimated: 9, limit: 1 }),
        ];
        for why in all {
            let s = why.in_words();
            assert!(!s.contains("qwen") && !s.contains("HTTP") && !s.contains("Ollama"), "{s}");
            assert!(s.ends_with('.'), "{s}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn silence_is_noticed_and_stop_comes_first() {
        let stop = CancellationToken::new();
        let p = Patience::default();
        assert!(p.first > p.next, "a model that is being loaded gets more time");
        let began = tokio::time::Instant::now();
        let never = std::future::pending::<()>;
        assert_eq!(next(std::future::pending(), &stop, never(), p.next).await, Next::Silent);
        assert_eq!(began.elapsed(), p.next);
        let word = || std::future::ready(Some(GenEvent::Content("a".into())));
        assert_eq!(next(word(), &stop, never(), p.next).await, Next::Event(GenEvent::Content("a".into())));
        assert_eq!(next(std::future::ready(None), &stop, never(), p.next).await, Next::Over);
        assert_eq!(next(word(), &stop, std::future::ready(()), p.next).await, Next::Enough);
        stop.cancel();
        assert_eq!(next(word(), &stop, std::future::ready(()), p.next).await, Next::Stopped);
    }
}
