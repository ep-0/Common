//! Lesson files as people and small AIs write them, and the sentences that tell them what to change.

use cb_text::lessons::{self, read};
use cb_types::{Course, CourseId, LessonRef, LessonSeed, LessonStep, Timestamp, Turn, TurnId, TurnRole, TurnStatus};

const PLAIN: &str = r#"---
common-lessons: 1
id: plato-meno
work: Meno
author: Plato
year: c. 385 BC
---

# Reading the Meno
A short dialogue about whether goodness can be taught.

## The question {#question}
Place: 70a to 80d
Read: Read it in one go. Notice who asks and who answers.

### Argument
1. Meno asks whether virtue can be taught.
2. Socrates says he does not even know what it is.

### Idea: What it is comes first {#what-first}
Text: Socrates holds that one can't know what something is *like* without knowing what it is.
Passage: "I know literally nothing about virtue" (71b)
Question: Do you agree that the definition has to come first?
A good answer covers:
- Knowing what something is like seems to need knowing what is meant.
- One can often name examples before any definition.
Hint: Could you say whether Meno is handsome without knowing who he is?
Question: What would Meno have to show?
Misreading: That Socrates thinks virtue can't be taught. He leaves it open.
Objection: We use most words well without a definition.
Reply: Using a word well is not yet knowing what one is talking about.

### Idea: A swarm {#swarm}
Text: Meno names one virtue for each kind of person. Socrates asks what they share.
Question: Is there one thing they all share?

### Terms
- **eidos**: the one form that many things have

### Connects with
- #slave: the same question from the other side

### Essay questions
- Must we define goodness before we can become good?

## The slave {#slave}
### Idea: Remembering
Question: Did the boy learn anything?
"#;

fn course(text: &str) -> Course {
    let read = read(text);
    assert_eq!(read.problems, [], "nothing to change");
    read.course.expect("lessons")
}

fn problems(text: &str) -> Vec<String> {
    read(text).problems.into_iter().map(|p| p.text).collect()
}

fn stops(text: &str, sentence: &str) {
    let read = read(text);
    assert!(read.problems.iter().any(|p| p.stops && p.text == sentence), "{sentence}\nis not in {:#?}", read.problems);
    assert!(read.course.is_none(), "it can't be added");
}

fn at(chapter: &str, idea: Option<&str>) -> LessonRef {
    LessonRef { course: CourseId::new(), chapter: chapter.into(), idea: idea.map(Into::into) }
}

#[test]
fn everything_in_a_file_is_where_it_belongs() {
    let c = course(PLAIN);
    assert_eq!((c.key.as_str(), c.title.as_str(), c.author.as_str()), ("plato-meno", "Reading the Meno", "Plato"));
    let ch = &c.chapters[0];
    assert_eq!(ch.place.as_deref(), Some("70a to 80d"));
    assert_eq!((ch.argument.len(), ch.terms.len(), ch.essay_questions.len()), (2, 1, 1));
    assert_eq!(ch.connections[0].to.as_deref(), Some("slave"));
    let idea = &ch.ideas[0];
    assert!(idea.text.contains("*like*"), "emphasis stays: {}", idea.text);
    assert_eq!(idea.passages[0].quote, "I know literally nothing about virtue");
    assert_eq!(idea.passages[0].place.as_deref(), Some("71b"));
    assert_eq!((idea.questions.len(), idea.questions[0].covers.len()), (2, 2));
    assert!(idea.questions[0].hint.is_some() && idea.questions[1].hint.is_none());
    assert!(idea.objections[0].reply.is_some());
    assert_eq!(c.chapters[1].ideas[0].id, "remembering", "an id is made from the title");
}

/// Wrapped in a code block, with bold labels and chatter around it, and saved by an old editor.
#[test]
fn what_a_small_ai_makes_of_it_reads_the_same() {
    let mut weak = String::from("Sure! Here are your lessons:\n\n```markdown\n");
    for line in PLAIN.lines() {
        let label = line.split_once(": ").filter(|(l, _)| {
            ["Place", "Read", "Text", "Passage", "Question", "Hint", "Misreading", "Objection", "Reply"].contains(l)
        });
        match label {
            Some((label, rest)) => weak.push_str(&format!("**{label}:** {rest}")),
            None if line == "A good answer covers:" => weak.push_str("**A good answer covers:**"),
            None => weak.push_str(line),
        }
        weak.push('\n');
    }
    weak.push_str("```\n\nLet me know if you want more chapters!\n");
    let read = read(&weak.replace('\n', "\r\n"));
    assert!(read.problems.iter().all(|p| !p.stops), "{:#?}", read.problems);
    assert_eq!(read.problems.len(), 2, "what stands around it is mentioned: {:#?}", read.problems);
    assert_eq!(read.course, Some(course(PLAIN)));
}

#[test]
fn the_page_about_writing_lessons_and_the_included_ones_follow_their_own_rules() {
    let lines = lessons::HOW_TO.lines().skip_while(|l| *l != "    ---").take_while(|l| l.is_empty() || l.starts_with("    "));
    let shown: String = lines.map(|l| format!("{}\n", l.strip_prefix("    ").unwrap_or(l))).collect();
    let read = read(&shown);
    assert!(read.problems.iter().all(|p| !p.stops), "{:#?}", read.problems);
    let c = read.course.expect("the form that is shown can be added");
    assert_eq!((c.chapters.len(), c.chapters[0].ideas[0].questions[0].covers.len()), (1, 2));

    let of_a_course = lessons::HOW_TO.lines().skip_while(|l| *l != "    ## Title of the lesson {#short-id}");
    let of_a_course = of_a_course.take_while(|l| l.is_empty() || l.starts_with("    "));
    let shown: String = of_a_course.map(|l| format!("{}\n", l.strip_prefix("    ").unwrap_or(l))).collect();
    let c = course(&format!("---\ncommon-lessons: 1\nwork: A course\nauthor: Somebody\n---\n{shown}"));
    let lesson = &c.chapters[0];
    assert_eq!(lesson.steps(), [LessonStep::Watch, LessonStep::Read, LessonStep::Check]);
    assert!(lesson.part.is_some() && lesson.goal.is_some() && lesson.checks[0].hint.is_some());
    assert_eq!((lesson.videos.len(), lesson.documents.len(), lesson.topics.len()), (1, 1, 2));

    for included in lessons::INCLUDED {
        let c = course(included.text);
        assert_eq!(c.title, included.title);
        assert!(c.chapters.iter().all(|c| !c.ideas.is_empty() || !c.steps().is_empty()), "{}", c.title);
    }
}

/// Each lesson of the courses that come with the app has what its page promises, and notes to begin with.
#[test]
fn the_included_courses_are_complete() {
    let courses: Vec<Course> = lessons::INCLUDED.iter().map(|i| course(i.text)).filter(Course::is_in_steps).collect();
    assert_eq!(courses.iter().map(|c| c.chapters.len()).collect::<Vec<_>>(), [12, 51]);
    let mut seen = std::collections::HashSet::new();
    for c in &courses {
        let mut parts: Vec<&str> = c.chapters.iter().filter_map(|c| c.part.as_deref()).collect();
        assert_eq!(parts.len(), c.chapters.len());
        parts.dedup();
        assert_eq!(parts.iter().collect::<std::collections::HashSet<_>>().len(), parts.len(), "each part is in one piece");
        for lesson in &c.chapters {
            let what = format!("{}: {}", c.title, lesson.title);
            assert!(lesson.goal.is_some() && !lesson.topics.is_empty() && !lesson.checks.is_empty(), "{what}");
            assert!(!lesson.documents.is_empty() && !lesson.read.is_empty(), "{what}");
            assert!(lesson.videos.is_empty() == lesson.watch.is_empty(), "{what}");
            assert!(!lesson.videos.is_empty() || lesson.title.starts_with("Practice"), "{what}");
            for v in &lesson.videos {
                assert!(v.minutes.is_some() && seen.insert(v.youtube.clone()), "{what}: {}", v.title);
            }
            for d in &lesson.documents {
                assert!(seen.insert(format!("{} {}", d.address, d.title)), "{what}: {}", d.title);
            }
            let sheet = lessons::sheet(c, lesson);
            assert!(sheet.starts_with(&format!("# {}", lesson.title)), "{sheet}");
            assert_eq!(sheet.matches("\n## ").count(), lesson.topics.len(), "{sheet}");
        }
    }
}

const LESSON: &str = "---\ncommon-lessons: 1\nwork: Motion\nauthor: Somebody\nlink: https://example.org/course\n---\n\
    ## The third law {#third}\nPart: Week 2: Forces\nGoal: You find the\npartner of a force.\n\
    Watch: Look at the arrows.\n- [First](https://youtu.be/aaaaaaaaaaa) (4 min)\n\
    2. [Second *one*](https://www.youtube.com/watch?v=bbbbbbbbbbb&t=1m5s)\n\
    Read: Two pages.\n- [The book](https://example.org/book.pdf#page=12)\n- [A page](https://example.org/a)\n\
    Topics:\n- Pairs of forces\n- What a [pair] is\n\n\
    ### Check yourself\nQuestion: What pushes back?\nHint: Think of the wall.\nAnswer: The wall.\n\nWith the same force.\n\
    Question: Why?\nAnswer: Because of the third law.\n";

#[test]
fn a_lesson_of_a_course_is_read_as_steps() {
    let c = course(LESSON);
    let l = &c.chapters[0];
    assert_eq!((l.part.as_deref(), l.goal.as_deref()), (Some("Week 2: Forces"), Some("You find the partner of a force.")));
    let videos: Vec<_> = l.videos.iter().map(|v| (v.title.as_str(), v.youtube.as_str(), v.from_secs, v.minutes)).collect();
    assert_eq!(videos, [("First", "aaaaaaaaaaa", 0, Some(4)), ("Second one", "bbbbbbbbbbb", 65, None)]);
    let texts: Vec<_> = l.documents.iter().map(|d| (d.title.as_str(), d.address.as_str(), d.is_pdf())).collect();
    assert_eq!(
        texts,
        [("The book", "https://example.org/book.pdf#page=12", true), ("A page", "https://example.org/a", false)]
    );
    assert_eq!((l.watch.as_str(), l.read.as_str()), ("Look at the arrows.", "Two pages."));
    assert_eq!((l.checks.len(), l.checks[0].hint.as_deref()), (2, Some("Think of the wall.")));
    assert_eq!(l.checks[0].answer, "The wall.\n\nWith the same force.");
    assert_eq!(l.steps(), [LessonStep::Watch, LessonStep::Read, LessonStep::Check]);
    assert!(c.is_in_steps() && !course(PLAIN).is_in_steps());

    let sheet = lessons::sheet(&c, l);
    let lines: Vec<&str> = sheet.lines().filter(|l| !l.is_empty()).collect();
    assert_eq!(lines[0], "# The third law");
    assert_eq!(lines[1], "From [Motion](https://example.org/course), Week 2: Forces");
    assert_eq!(
        lines[2],
        "Reading: [The book](https://example.org/book.pdf#page=12); [A page](https://example.org/a)"
    );
    assert_eq!((lines.len(), lines[3]), (5, "## Pairs of forces"));
    assert!(lines[4].contains("pair"), "{sheet}");

    let c = course(&LESSON.replace("[The book]", "[The book \\[PDF\\]]"));
    let sheet = lessons::sheet(&c, &c.chapters[0]);
    assert!(sheet.contains(r"[The book \[PDF\]](https://example.org/book.pdf#page=12)"), "{sheet}");

    // Without topics of its own, the videos are what the notes are about.
    let c = course(&LESSON.replace("Topics:\n- Pairs of forces\n- What a [pair] is\n", ""));
    assert_eq!(c.chapters[0].note_topics(), ["First", "Second one"]);
}

#[test]
fn what_is_wrong_with_a_step_is_told() {
    let with = |old: &str, new: &str| {
        assert!(LESSON.contains(old), "{old}");
        LESSON.replace(old, new)
    };
    stops(
        &with("https://youtu.be/aaaaaaaaaaa", "https://vimeo.com/1"),
        "Line 12: this isn't the link of a video on YouTube. Only those can be watched here.",
    );
    stops(
        &with("Answer: Because of the third law.\n", ""),
        "Line 27: this question has no answer. Add a line that begins with \"Answer:\" below it.",
    );
    let not_alone = with("(4 min)", "and watch the arrows");
    let told = read(&not_alone);
    assert_eq!(told.course.as_ref().map(|c| c.chapters[0].videos.len()), Some(1), "the other one is there");
    assert!(told.problems.iter().any(|p| p.text.starts_with("Line 12: only the words of this link are shown.")), "{:?}", told.problems);
    let not_safe = read(&with("https://example.org/a", "http://example.org/a"));
    let of_the_file = not_safe.course.as_ref().map(|c| (c.chapters[0].documents.len(), c.chapters[0].read.as_str()));
    assert_eq!(of_the_file, Some((1, "Two pages.\n\n- A page")), "{:?}", not_safe.problems);
    assert!(not_safe.problems.iter().any(|p| p.text.starts_with("Line 16: only the words of this link are shown.")), "{:?}", not_safe.problems);
    // Links in what is said about a text are as good as other words.
    let said = with("Read: Two pages.", "Read: Two pages of [this](https://example.org/this).");
    assert_eq!(problems(&said), Vec::<String>::new());
}

/// What came with the steps meant nothing in older files, or something else: none of its words may go.
#[test]
fn words_of_older_lessons_stay() {
    let with = |chapter: &str| {
        let read = read(&format!("---\ncommon-lessons: 1\nwork: W\nauthor: A\n---\n## One\n{chapter}"));
        let told: Vec<_> = read.problems.into_iter().map(|p| p.text).collect();
        (read.course.expect("lessons").chapters.remove(0), told)
    };
    let idea = "### Idea: I\nText: It is so.\n";
    let (c, told) = with(&format!("Read: Part one.\nWatch: How he argues.\nTopics: doubt, *dreams*\n{idea}Question: Q?\n"));
    assert_eq!(c.read, "Part one.\n\nWatch: How he argues.\n\nTopics: doubt, dreams");
    assert!(c.topics.is_empty() && c.watch.is_empty() && told.is_empty(), "{told:?}");
    let (c, _) = with(&format!("Watch: How he argues.\nRead: Part one.\n{idea}Question: Q?\n"));
    assert_eq!(c.read, "Watch: How he argues.\n\nPart one.");
    for list in ["- how he argues\n- what he leaves out", "1. one\n2. two"] {
        let (c, _) = with(&format!("Read: Part one.\nWatch:\n{list}\n{idea}Question: Q?\n"));
        assert_eq!(c.read, format!("Part one.\n\nWatch:\n\n{list}"));
    }

    let (c, told) = with(&format!("{idea}Watch: the next step is the one that matters.\nQuestion: Q?\n"));
    assert!(c.ideas[0].text.contains("It is so.") && c.ideas[0].text.contains("the next step"), "{}", c.ideas[0].text);
    assert_eq!(told, ["Line 9: \"Watch:\" belongs under the title of the chapter, so it was read as part of the idea it stands in."]);

    let (c, _) = with("### Check yourself\nQuestion: Q?\nHint: First.\nHint: Second.\nAnswer: A.\n");
    assert_eq!(c.checks[0].hint.as_deref(), Some("First.\n\nSecond."));
}

#[test]
fn each_mistake_is_told_with_its_line_and_what_to_do() {
    stops("", "Line 1: this doesn't begin like a lesson file. The first lines are \"---\", then \"common-lessons: 1\".");
    stops("Dear diary", "Line 1: this doesn't begin like a lesson file. The first lines are \"---\", then \"common-lessons: 1\".");
    stops("---\ncommon-lessons: 2\n---\n", "Line 2: these lessons need a newer version of Common.");
    let no_names = PLAIN.replace("work: Meno\nauthor: Plato\n", "");
    stops(&no_names, "The name of the book is missing. Add a line that begins with \"work:\".");
    stops(&no_names, "The name of the author is missing. Add a line that begins with \"author:\".");
    stops(
        &PLAIN.replace("year: c. 385 BC\n---\n", "year: c. 385 BC\n"),
        "Line 8: the part at the top isn't closed. Add a line \"---\" after it.",
    );
    let top = PLAIN.split("## The question").next().unwrap();
    stops(top, "There are no chapters. A chapter begins with \"## \" and its title.");

    let with = |chapters: &str| format!("---\ncommon-lessons: 1\nwork: W\nauthor: A\n---\n{chapters}");
    stops(&with("## One\n"), "Line 6: this chapter has no idea. Add \"### Idea: \" and a title.");
    stops(
        &with("## One\n### Idea: I\nText: It is so.\n"),
        "Line 7: this idea has no question. Add a line that begins with \"Question:\".",
    );
    stops(&with("## One\n### Idea: I\nQuestion:\n"), "Line 8: there is no question after \"Question:\". Write one, or take the line out.");
    stops(
        &with("## One\n### Idea: I\nHint: Think.\nQuestion: Q?\n"),
        "Line 8: \"Hint:\" has no question before it. Put it below one.",
    );
    stops(
        &with("## One\nQuestion: Q?\n### Idea: I\nQuestion: Q?\n"),
        "Line 7: \"Question:\" stands outside an idea. Add \"### Idea: \" and a title above it.",
    );
    stops(
        &with("## One\n### Summary\nAll of it.\n### Idea: I\nQuestion: Q?\n"),
        "Line 7: \"### Summary\" isn't a part Common knows. The parts are Argument, Idea, Check yourself, Terms, Connects with and Essay questions.",
    );
    let idea = "### Idea: I\nQuestion: Q?\n";
    stops(&with(&format!("## One {{#x}}\n{idea}## Two {{#x}}\n{idea}")), "Line 9: two chapters have the id #x. Give one of them another id.");
    stops(
        &with(&format!("## One\n{idea}{idea}")),
        "Line 9: two ideas are called \"I\". Give one of them an id of its own, as in \"I {#i-2}\".",
    );
    stops(&with(&format!("## One {{#My id}}\n{idea}")), "Line 6: an id can have only small letters, digits and hyphens.");
    stops(
        &with("## One\n### Idea: I\nPassage: He says that all is one.\nQuestion: Q?\n"),
        "Line 8: this passage doesn't begin with a quotation mark. Put the book's own words in quotation marks, or describe \
         the passage under \"Text:\".",
    );
    let questions = "Question: Q?\n".repeat(13);
    stops(&with(&format!("## One\n### Idea: I\n{questions}")), "Line 20: more than 12 questions for one idea. Leave some out.");
    stops(
        &with(&format!("## One\n### Idea: I\nQuestion: {}?\n", "why ".repeat(120))),
        "Line 8: this question is longer than 400 characters. Make it shorter.",
    );
    // Nothing is left out without a word.
    let odd = with("## One\n### Idea: I\nQuestion: Q?\nAnswer: Yes.\n![A map](map.png)\n### Connects with\n- #nowhere: see there\n");
    assert_eq!(
        problems(&odd),
        [
            "Line 9: \"Answer:\" isn't a label Common knows, so it was read as part of what stands before it.",
            "Line 10: pictures can't be shown. This one is left out.",
            "Line 12: \"Connects with\" names #nowhere, and there is no such chapter.",
        ]
    );
}

#[test]
fn a_file_that_is_no_text_says_so() {
    let refused = |bytes: &[u8]| lessons::decode(bytes).expect_err("refused").text;
    assert_eq!(refused(b"PK\x03\x04\x00\x00"), "This file isn't plain text. Save it as a text file (UTF-8) and try again.");
    assert_eq!(refused(&vec![b'a'; lessons::MOST_BYTES + 1]), "This file is too large. Lessons can have up to 2 MB.");
    let wide: Vec<u8> = [0xFF, 0xFE].into_iter().chain(PLAIN.encode_utf16().flat_map(u16::to_le_bytes)).collect();
    assert_eq!(lessons::decode(&wide).as_deref(), Ok(PLAIN), "Notepad's other way of saving");
}

/// Lines lost, doubled and mixed up: whatever comes of it, nothing breaks, and what was stored can always be shown.
#[test]
fn a_file_in_pieces_never_breaks_anything() {
    let lines: Vec<&str> = PLAIN.lines().chain(["```", "\"", "{#", "**", "> - 1.", "é—…", "\t\t", "Passage:", "<br", "#"]).collect();
    let mut seed = 7u64;
    let mut random = |n: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(seed >> 33).unwrap_or(0) % n
    };
    for _ in 0..400 {
        let mut text = String::from("---\ncommon-lessons: 1\nwork: W\nauthor: A\n---\n");
        for _ in 0..random(60) {
            let line = lines[random(lines.len())];
            let cut = (0..=line.len()).rev().filter(|i| line.is_char_boundary(*i)).nth(random(4)).unwrap_or(0);
            text.push_str(&line[..if random(5) == 0 { cut } else { line.len() }]);
            text.push('\n');
        }
        let read = read(&text);
        assert!(read.course.is_some() || read.problems.iter().any(|p| p.stops), "{text}");
        let shown = lessons::stored(&text);
        for c in &shown.chapters {
            for i in &c.ideas {
                let _ = lessons::seed(&shown, &at(&c.id, Some(&i.id)));
            }
        }
    }
}

#[test]
fn newer_lessons_are_matched_by_id_and_then_by_title() {
    let old = course(PLAIN);
    // One chapter got another title, the other another id; one idea another id, and one is gone.
    let new = PLAIN
        .replace("## The question {#question}", "## What Meno asks {#question}")
        .replace("## The slave {#slave}", "## The Slave! {#boy}")
        .replace("- #slave:", "- #boy:")
        .replace("{#what-first}", "{#definition}");
    let swarm = new.find("### Idea: A swarm").unwrap()..new.find("### Terms").unwrap();
    let new = course(&format!("{}{}", &new[..swarm.start], &new[swarm.end..]));
    let place = |a: &LessonRef| lessons::place_of(&old, a).expect("it is in the old ones");

    let first = place(&at("question", Some("what-first")));
    let now = lessons::now_at(&new, &first);
    assert_eq!((now.at.idea.as_deref(), now.chapter_title.as_str()), (Some("definition"), "What Meno asks"));
    assert_eq!(lessons::follow(&new, &place(&at("slave", None))).unwrap().chapter, "boy");
    let gone = place(&at("question", Some("swarm")));
    assert_eq!(lessons::follow(&new, &gone), None, "nothing is guessed");
    let now = lessons::now_at(&new, &gone);
    assert_eq!((now.chapter_title.as_str(), now.idea_title.as_deref()), ("What Meno asks", Some("A swarm")));
    assert_eq!(lessons::compare(&old, &new), (2, 0, 0));
    assert_eq!(lessons::compare(&old, &course(lessons::INCLUDED[0].text)).2, 2);
}

#[test]
fn a_dialogue_gets_the_idea_without_the_answers() {
    let long = PLAIN.replace("Text: Socrates", &format!("Text: {} Socrates", "It goes on and on. ".repeat(100)));
    let a = at("question", Some("what-first"));
    let seed = lessons::seed(&course(&long), &a).expect("a seed");
    assert!(seed.text.chars().count() <= 2_800);
    assert!(seed.text.contains("\u{201C}I know literally nothing about virtue\u{201D} (71b)"), "{}", seed.text);
    for point in seed.questions.iter().flat_map(|q| &q.covers) {
        assert!(!seed.text.contains(point.as_str()), "a point is given away");
    }
    assert_eq!(seed.next.as_ref().map(|(_, title)| title.as_str()), Some("A swarm"));
    assert_eq!(lessons::seed(&course(PLAIN), &at("question", None)), None, "only about an idea");
}

fn turn(role: TurnRole, content: &str) -> Turn {
    Turn {
        id: TurnId::new(),
        n: 0,
        role,
        content: content.into(),
        sent_content: content.into(),
        thinking: None,
        mode: cb_types::DialogueMode::Open,
        move_id: None,
        status: TurnStatus::Complete,
        model: None,
        metrics: None,
        problem: None,
        created_at: Timestamp::now(),
    }
}

#[test]
fn what_the_lesson_offers_follows_from_what_was_said() {
    let seed: LessonSeed = lessons::seed(&course(PLAIN), &at("question", Some("what-first"))).expect("a seed");
    let (first, second) = (&seed.questions[0], &seed.questions[1]);
    let offers = |turns: &[Turn]| {
        let now = lessons::now(&seed, turns);
        (now.hint, now.missing, now.next_question, now.next_idea.is_some())
    };
    let mut turns = vec![turn(TurnRole::User, ""), turn(TurnRole::Assistant, &first.text)];
    assert_eq!(offers(&turns), (true, false, true, false));
    turns.push(turn(TurnRole::Assistant, first.hint.as_deref().unwrap()));
    assert_eq!(offers(&turns), (false, false, true, false), "the hint is there already");
    turns.push(turn(TurnRole::User, "Yes, I think so."));
    assert_eq!(offers(&turns), (false, true, true, false));
    turns.push(turn(TurnRole::Assistant, &second.text));
    turns.push(turn(TurnRole::User, "That it can be taught."));
    assert_eq!(offers(&turns), (false, false, false, true), "that question has no points to compare with");
    turns[4].status = TurnStatus::Superseded;
    assert_eq!(offers(&turns), (false, true, true, false), "what was taken back is asked again");

    let said = |now: &str, most| lessons::said_to_it(&seed, &turns, now, most);
    let all = ["Yes, I think so.", "That it can be taught.", "And more."];
    assert_eq!(said(" And more. ", 900), all, "only their own words, oldest first");
    assert_eq!(said("And more.", 9), ["And more."]);
    turns.push(turn(TurnRole::Assistant, &lessons::answer(first).expect("it has points")));
    assert_eq!(offers(&turns), (false, false, true, false), "whoever was told the answer misses nothing");
    assert_eq!(lessons::answer(second), None);
}

#[test]
fn an_essay_is_called_by_its_question() {
    assert_eq!(lessons::essay_title("  What is\ntime? ").as_deref(), Some("What is time?"));
    let long = lessons::essay_title(&format!("Must we, {} know what it is?", "before anything else, ".repeat(6))).unwrap();
    assert!(long.chars().count() <= 80 && long.ends_with("else"), "{long}");
    assert_eq!(lessons::essay_title(&"a".repeat(200)).map(|t| t.len()), Some(80));
    assert_eq!(lessons::essay_title(" ?! "), None);
}
