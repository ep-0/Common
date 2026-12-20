//! Lessons on the real core, in a temporary folder: without a model, and with a scripted one for what it is told.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use cb_api::conformance;
use cb_core::{CoreConfig, CoreHandle, KillSwitch, new_recovery_registry, start};
use cb_settings::AppDirs;
use cb_testkit::{FakeModel, FakeOllama, OllamaScript, ScriptedReply};
use cb_types::{
    Capture, CourseId, EntryId, EntryOrigin, LessonPlace, LessonRef, LessonSay, LessonsFrom, Secrets, TrashRef,
    TurnOptions, TurnRole, TurnStatus, WorkRef,
};
use futures::executor::block_on;

const FILE: &str = "---\ncommon-lessons: 1\nwork: Meno\nauthor: Plato\n---\n\
    ## The question {#question}\n\
    ### Idea: What it is comes first {#first}\nText: Socrates wants to know what it is.\n\
    Question: Does the definition come first?\nA good answer covers:\n- Examples may come before it.\n\
    - Knowing what it is like needs it.\nHint: Think of Meno himself.\n";

fn core(root: &Path, ollama: String) -> CoreHandle {
    let data = root.join("data");
    let dirs = AppDirs {
        config: root.join("config"),
        logs: data.join("logs"),
        recovery: data.join("recovery"),
        capture: data.join("capture"),
        backups: data.join("backups"),
        cache: data.join("cache"),
        default_library: root.join("library"),
        data,
    };
    let mut settings = cb_settings::recommended(&dirs);
    settings.models.allow_spawn = false;
    settings.models.ollama_url = Some(ollama);
    settings.models.embedding = None;
    settings.enrichment.auto_enrich = false;
    settings.network.offline = true;
    let recovery = new_recovery_registry(&dirs);
    start(CoreConfig {
        dirs,
        settings,
        secrets: Secrets::default(),
        worker_threads: 2,
        kill: KillSwitch::new(),
        recovery,
        env_ollama_host: None,
    })
    .expect("core starts")
}

fn stop(core: CoreHandle) {
    block_on(core.api().shutdown(Duration::from_secs(3))).expect("shutdown");
    core.release_runtime(Duration::from_secs(1));
}

const NO_AI: &str = "http://127.0.0.1:1";

fn first(course: CourseId) -> LessonRef {
    LessonRef { course, chapter: "question".into(), idea: Some("first".into()) }
}

fn capture(id: EntryId, origin: EntryOrigin, text: &str) -> Capture {
    Capture {
        id,
        text: text.into(),
        origin,
        kind_hint: None,
        author: None,
        work: None,
        locator: None,
        user_source: None,
        tags: Vec::new(),
        private: false,
        enrich: false,
        context: None,
    }
}

#[test]
fn the_shared_cases_hold_without_a_model() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let core = core(tmp.path(), NO_AI.into());
    let failed: Vec<_> = block_on(conformance::run_lessons(core.api())).into_iter().filter(|(_, r)| r.is_err()).collect();
    assert!(failed.is_empty(), "{failed:#?}");
    stop(core);
}

#[test]
fn files_are_read_and_written_whole_and_survive_a_restart() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let one = core(tmp.path(), NO_AI.into());
    let api = one.api();
    let check = |p: PathBuf| block_on(api.check_lessons(LessonsFrom::File(p)));
    let file = tmp.path().join("meno.md");
    std::fs::write(&file, FILE).expect("written");
    let read = check(file.clone()).expect("read");
    assert!(read.can_be_added() && read.text == FILE, "{:?}", read.problems);
    let id = block_on(api.add_lessons(read.text, None)).expect("added");

    // What is no lesson file is said, and nothing is added.
    std::fs::write(&file, b"PK\x03\x04\x00").expect("written");
    assert!(!check(file.clone()).expect("an answer").can_be_added());
    assert_eq!(check(tmp.path().join("nowhere.md")).expect_err("nothing there").title, "Couldn't open that file");

    block_on(api.leave_off(first(id))).expect("kept");
    let copy = tmp.path().join("copy.md");
    block_on(api.save_lessons_copy(id, copy.clone())).expect("saved");
    assert_eq!(std::fs::read_to_string(&copy).expect("read"), FILE, "the copy is the file as it was given");
    stop(one);

    let two = core(tmp.path(), NO_AI.into());
    let all = block_on(two.api().courses()).expect("read");
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].at, Some((first(id), "The question".to_owned())));
    stop(two);
}

/// A note that had only reached the journal when the app ended is stored at the next start, also if its lessons were
/// deleted for good.
#[test]
fn a_note_is_kept_after_its_lessons_are_gone() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let one = core(tmp.path(), NO_AI.into());
    let api = one.api();
    let id = block_on(api.add_lessons(FILE.into(), None)).expect("added");
    block_on(api.remove_lessons(id)).expect("removed");
    assert_eq!(block_on(api.delete_for_good(vec![TrashRef::Lessons(id)])).expect("deleted"), 1);
    let place = LessonPlace {
        at: first(id),
        course_title: "Meno".into(),
        chapter_title: "The question".into(),
        idea_title: Some("What it is comes first".into()),
    };
    let note = EntryId::new();
    stop(one);
    let mut journal = cb_store::CaptureJournal::open(&tmp.path().join("data").join("capture")).expect("journal");
    let waiting = capture(note, EntryOrigin::Lesson { place: place.clone() }, "I use words well without defining them.");
    journal.append(&waiting).expect("in the journal");
    drop(journal);

    let two = core(tmp.path(), NO_AI.into());
    let there = block_on(two.api().entry_detail(note)).expect("read").expect("stored");
    assert_eq!(there.originals[0].text, "I use words well without defining them.");
    assert_eq!(block_on(two.api().lesson_of(WorkRef::Note(note))).expect("read"), Some(place));
    stop(two);
}

/// A blank essay takes the collection the app made for it along; one with a note the person set aside leaves that.
#[test]
fn nothing_is_left_of_a_blank_essay_that_is_deleted() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let core = core(tmp.path(), NO_AI.into());
    let api = core.api();
    let id = block_on(api.add_lessons(FILE.into(), None)).expect("added");
    let chapter = LessonRef { idea: None, ..first(id) };
    let place = block_on(api.discuss_idea(first(id), false)).expect("begun").lesson.expect("a lesson").place;
    let note = |origin: EntryOrigin, text: &str| {
        let id = EntryId::new();
        block_on(api.capture(capture(id, origin, text))).expect("kept");
        id
    };
    let from_chapter = note(EntryOrigin::Lesson { place }, "Words come before definitions.");
    let other = note(EntryOrigin::QuickCapture, "Something else.");
    let collections = || block_on(api.collections()).expect("read").len();
    let before = collections();

    let end = |doc| {
        block_on(api.close_doc(doc, None, None)).expect("closed");
        let trash = block_on(api.trash()).expect("read");
        let files: Vec<_> = trash.into_iter().map(|t| t.what).filter(|w| matches!(w, TrashRef::File(_))).collect();
        block_on(api.delete_for_good(files)).expect("deleted")
    };
    let blank = block_on(api.begin_lesson_essay(chapter.clone(), "Can we speak first?".into())).expect("begun");
    assert_eq!(block_on(api.folio(blank)).expect("read").notes.len(), 1);
    assert_eq!(end(blank), 1, "it went to the trash, and from there");
    assert_eq!(collections(), before);
    assert!(block_on(api.entry_detail(from_chapter)).expect("read").is_some(), "the note stays");

    let chosen = block_on(api.begin_lesson_essay(chapter, "Can we speak first?".into())).expect("begun");
    let folio = block_on(api.folio(chosen)).expect("read").id.expect("a folio");
    block_on(api.add_to_collection(folio, other)).expect("set aside");
    assert_eq!(end(chosen), 0, "they gathered a note for it, so it stays");
    stop(core);
}

/// The model hears whose words are whose, gets the points only when the reader asks for them, and the lesson's own words
/// reach it as its own.
#[test]
fn the_model_gets_the_points_only_when_asked_what_is_missing() {
    let rt = tokio::runtime::Runtime::new().expect("rt");
    let model = |name: &str| FakeModel {
        name: name.into(),
        size: 1_000_000,
        capabilities: vec!["completion".into(), "thinking".into()],
        thinking_values: vec![],
    };
    let says = |t: &str| ScriptedReply::Content(t.into());
    let ollama = rt.block_on(FakeOllama::start(OllamaScript {
        models: vec![model("qwen3.5:9b"), model("qwen3.5:4b")],
        replies: vec![(String::new(), vec![says("You take up examples."), says("You have the examples. What else?")])],
        ..OllamaScript::default()
    }));
    let tmp = tempfile::tempdir().expect("tempdir");
    let core = core(tmp.path(), ollama.base_url());
    let api = core.api();
    let id = block_on(api.add_lessons(FILE.into(), None)).expect("added");
    let d = block_on(api.discuss_idea(first(id), false)).expect("begun").id;
    block_on(api.lesson_say(d, LessonSay::Hint)).expect("said");

    let done = || {
        let until = Instant::now() + Duration::from_secs(60);
        while Instant::now() < until {
            let v = block_on(api.dialogue(d)).expect("view");
            if v.writing.is_none() && v.turns.iter().all(|t| t.status != TurnStatus::Streaming) {
                return v;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("the reply never ended");
    };
    // What the last request said: the system message, and everything after it.
    let asked = || {
        let all = ollama.requests().into_iter().filter(|r| r.path == "/api/chat");
        let last = all.filter(|r| r.body["messages"].as_array().is_some_and(|m| m.len() > 1)).last().expect("asked");
        let text = |m: &serde_json::Value| m["content"].as_str().unwrap_or_default().to_owned();
        let messages = last.body["messages"].as_array().cloned().unwrap_or_default();
        (text(&messages[0]), messages[1..].iter().map(text).collect::<Vec<_>>())
    };

    block_on(api.send_turn(d, "Yes, or we talk past each other.".into(), TurnOptions::default())).expect("sent");
    let v = done();
    assert!(v.lesson.as_ref().is_some_and(|l| l.missing && !l.hint), "{:?}", v.lesson);
    let (system, rest) = asked();
    assert!(system.contains("Reading a book together") && system.contains("Socrates wants to know"), "{system}");
    assert!(rest.iter().any(|m| m == "Does the definition come first?"), "the question reaches it: {rest:#?}");
    assert!(!format!("{system}{rest:?}").contains("Examples may come before it"), "the points don't");

    let missing = TurnOptions { move_id: Some("lesson_gap".into()), ..TurnOptions::default() };
    block_on(api.send_turn(d, String::new(), missing)).expect("sent");
    let v = done();
    let (_, rest) = asked();
    assert!(rest.last().is_some_and(|m| m.contains("(2) Knowing what it is like needs it.")), "{rest:#?}");
    let shown = v.turns.iter().filter(|t| t.status != TurnStatus::Superseded).map(|t| t.content.as_str());
    assert!(shown.clone().all(|t| !t.contains("Examples may come before it")), "and nothing of it is shown");
    assert_eq!(v.turns.iter().filter(|t| t.role == TurnRole::User && !t.content.is_empty()).count(), 1);
    stop(core);
}

/// Where the lesson has the answer, it gives it in its own words, and needs no model for that.
#[test]
fn the_lesson_helps_out_in_its_own_words() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let core = core(tmp.path(), NO_AI.into());
    let api = core.api();
    let id = block_on(api.add_lessons(FILE.into(), None)).expect("added");
    let d = block_on(api.discuss_idea(first(id), false)).expect("begun").id;
    let said = || {
        let v = block_on(api.dialogue(d)).expect("view");
        let live = v.turns.iter().filter(|t| t.status != TurnStatus::Superseded && !t.content.is_empty());
        (live.map(|t| t.content.clone()).collect::<Vec<_>>(), v.lesson.expect("a lesson"))
    };
    let turn = block_on(api.send_turn(d, "idk".into(), TurnOptions::default())).expect("answered");
    let (texts, now) = said();
    assert_eq!(texts, ["Does the definition come first?", "idk", "Think of Meno himself."]);
    assert!(!now.hint, "it is there now");
    let v = block_on(api.dialogue(d)).expect("view");
    let last = v.turns.last().expect("turns");
    assert!(last.id == turn && last.status == TurnStatus::Complete && v.writing.is_none());

    let mine = v.turns.iter().find(|t| t.content == "idk").expect("mine").id;
    block_on(api.edit_and_resend(d, mine, "What is the right answer?".into(), TurnOptions::default())).expect("changed");
    let (texts, now) = said();
    assert!(texts.len() == 3 && texts[2].contains("- Examples may come before it.\n- Knowing"), "{texts:?}");
    assert!(!now.hint && !now.missing, "all of it was said: {now:?}");

    // Once is enough, and an answer that has the same words in it is none of its business. Both go to the model.
    for text in ["So what is the answer?", "Because you do not know it, you were only lucky."] {
        block_on(api.send_turn(d, text.into(), TurnOptions::default())).expect("sent");
        for _ in 0..400 {
            if block_on(api.dialogue(d)).expect("view").writing.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        let (texts, _) = said();
        assert_eq!(texts.iter().filter(|t| t.contains("- Examples may come before it.")).count(), 1, "{texts:?}");
        assert_eq!(texts.last().map(String::as_str), Some(text), "there is no model to answer it");
    }
    stop(core);
}
