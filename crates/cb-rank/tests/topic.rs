//! Which search hits count as reading about a note. Most cases are what the live sources really answered.

mod common;

use cb_rank::{Candidate, Topics, dedupe};
use cb_types::{Resource, ResourceKind, SourceId};
use common::{ResourceExt as _, res};

fn one(r: Resource) -> Candidate {
    dedupe(vec![r]).remove(0)
}

fn paper(title: &str, snippet: &str) -> Candidate {
    one(res(SourceId::OpenAlex, ResourceKind::Paper, title).snippet(snippet))
}

fn cited(title: &str, citations: u32) -> Candidate {
    one(res(SourceId::OpenAlex, ResourceKind::Paper, title).citations(citations))
}

fn sep(title: &str, snippet: &str) -> Candidate {
    one(res(SourceId::Sep, ResourceKind::Encyclopedia, title).snippet(snippet))
}

fn wiki(title: &str, snippet: &str) -> Candidate {
    one(res(SourceId::Wikipedia, ResourceKind::Encyclopedia, title).snippet(snippet))
}

fn book(title: &str, author: &str) -> Candidate {
    one(res(SourceId::OpenLibrary, ResourceKind::Book, title).authors(&[author]))
}

const NOBODY: [&str; 0] = [];

fn check(t: &Topics, keep: &[Candidate], drop: &[Candidate]) {
    let names = |list: &[Candidate], want: bool| -> Vec<String> {
        list.iter().filter(|c| t.covers(c) != want).map(|c| c.resource.title.clone()).collect()
    };
    assert_eq!((names(keep, true), names(drop, false)), (vec![], vec![]), "(wrongly dropped, wrongly kept)");
}

#[test]
fn free_will() {
    check(
        &Topics::new(["free will and determinism", "moral responsibility", "compatibilism", "free will"], NOBODY),
        &[
            paper("Moral Responsibility and the Principle of Alternate Possibilities", ""),
            paper("Freedom of the Will and the Concept of a Person", "What it is to be a person."),
            paper("Alternate Possibilities", "We argue that moral blame and responsibility come apart."),
            paper("Compatibilism and the Consequence Argument", "Whether determinism leaves us free will."),
            paper("Four Views on Free Will", "A debate."),
            sep("Free Will", "The term free will has emerged over the past two millennia."),
            sep("Causal Determinism", "Determinism and free will are often discussed together."),
            sep("Compatibilism", "Compatibilism offers a solution to the free will problem."),
        ],
        &[
            paper("Free Trade Agreements in East Asia", "Tariffs will fall."),
            paper("Corporate Social Responsibility in Banking", "We survey 200 firms."),
            paper("A Deterministic Algorithm for Sorting", "Runs in n log n."),
            sep("Free Logic", "Free logic is logic free of existence assumptions."),
            sep("The Free Rider Problem", "The free rider problem arises for public goods."),
            sep("Wittgenstein's Aesthetics", "Remarks on art."),
        ],
    );
}

#[test]
fn mind_and_body() {
    check(
        &Topics::new(["mind-body problem", "dualism", "qualia"], ["René Descartes"]),
        &[
            sep("Dualism", "In the philosophy of mind, dualism is the theory that mind and body are distinct."),
            sep("Qualia", "Feelings and experiences vary widely."),
            paper("The Mind-Body Problem", "An overview."),
            wiki("Mind–body dualism", "Mind–body dualism denotes that mental phenomena are non-physical."),
            book("Meditationes de prima philosophia", "René Descartes"),
        ],
        &[
            sep("The Frame Problem", "To most AI researchers, the frame problem is the challenge of representing effects."),
            sep("The Problem of Evil", "The epistemic question posed by evil."),
            sep("Molyneux's Problem", "A man born blind who gains his sight."),
        ],
    );
}

#[test]
fn universals() {
    check(
        &Topics::new(["problem of universals", "nominalism and realism", "properties"], NOBODY),
        &[
            sep("The Medieval Problem of Universals", "The problem of universals in general."),
            paper("Universals and Scientific Realism", "Two volumes."),
            paper("Universals: An Opinionated Introduction", ""),
            sep("Properties", "Properties are those entities that can be predicated of things."),
            sep("Nominalism in Metaphysics", "Nominalism comes in at least two varieties."),
        ],
        &[
            paper("Problems with universal kriging", "Estimating drift in a random field."),
            sep("The Problem of Induction", "We generally think that the observations we make justify expectations."),
            sep("The Problem of the Many", "As anyone who has flown out of a cloud knows."),
        ],
    );
}

#[test]
fn time_and_being_are_everyday_words() {
    check(
        &Topics::new(["nature of time", "time", "passage of time presentism"], NOBODY),
        &[
            sep("Time", "Discussions of the nature of time."),
            sep("Being and Becoming in Modern Physics", "Does time flow? Presentism and the passage of time."),
            wiki("Time", "Time is the continuous progression of existence."),
            paper("Presentism and the Passage of Time", "I defend it."),
        ],
        &[
            wiki("Time (magazine)", "Time is an American news magazine."),
            wiki("Time zone", "A time zone is an area which observes a uniform standard time."),
            wiki("In Time", "In Time is a 2011 American science fiction action film."),
            sep("Human Nature", "Talk of human nature is a common feature of moral discourse."),
            sep("The Nature of Law", "Lawyers are typically interested in the question."),
        ],
    );
    check(
        &Topics::new(["being", "meaning of being", "existence ontology"], ["Heidegger"]),
        &[
            wiki("Being", "Being is existence, or the state of having it."),
            wiki("Existence", "Existence is the state of having being in contrast to nonexistence."),
            book("Sein und Zeit", "Martin Heidegger"),
            paper("Heidegger and the Question of the Meaning of Being", ""),
        ],
        &[
            wiki("Being There", "Being There is a 1979 American satirical film starring Peter Sellers."),
            wiki("Being Human", "A supernatural comedy drama."),
            paper("The Meaning of Being a Perioperative Nurse", "Interviews with eight nurses."),
        ],
    );
}

#[test]
fn something_rather_than_nothing() {
    let t = Topics::new(["why is there something rather than nothing"], NOBODY);
    assert!(t.covers(&sep("Nothingness", "Why is there something rather than nothing?")));
    assert!(!t.covers(&paper("Nothing to Sneeze At: Pollen Counts in Ohio", "Allergies in children.")));
}

#[test]
fn personal_identity() {
    check(
        &Topics::new(["personal identity over time", "psychological continuity theory", "ship of Theseus"], ["Derek Parfit"]),
        &[
            sep("Personal Identity", "Personal identity deals with philosophical questions about ourselves."),
            paper("Personal Identity", "Parfit's paper."),
            book("Reasons and Persons", "Derek Parfit"),
            wiki("Ship of Theseus", "A thought experiment."),
            paper("Psychological Continuity and Survival", ""),
        ],
        &[
            paper("A Continuity Theory of Normal Aging", "Middle-aged and older adults attempt to preserve structures."),
            paper("Identity Theft in the Digital Age", "Victims lose time and money."),
        ],
    );
}

#[test]
fn a_philosopher_known_by_one_name() {
    check(
        &Topics::new(["categorical imperative"], ["Kant"]),
        &[
            book("Kritik der praktischen Vernunft", "Immanuel Kant"),
            book("The Cambridge Companion to Kant", "Paul Guyer"),
            sep("Kant's Moral Philosophy", "Immanuel Kant argued that the supreme principle of morality."),
            wiki("Immanuel Kant", "Immanuel Kant was a German philosopher."),
        ],
        &[
            one(res(SourceId::OpenAlex, ResourceKind::Paper, "Thin films of zinc oxide").authors(&["Krishna Kant"])),
            book("Contributions to the theory of sets", "Georg Cantor"),
        ],
    );
    check(
        &Topics::new(["Spinoza substance monism"], ["Spinoza"]),
        &[book("Ethica ordine geometrico demonstrata", "Benedictus de Spinoza")],
        &[book("The Spinoza problem", "Irvin D. Yalom"), book("The burglar who studied Spinoza", "Lawrence Block")],
    );
    check(&Topics::new(NOBODY, ["Nietzsche"]), &[book("Jenseits von Gut und Böse", "Friedrich Nietzsche")], &[
        book("When Nietzsche Wept", "Irvin D. Yalom"),
    ]);
}

#[test]
fn authors_count_for_a_person() {
    let t = Topics::new(["Simone Weil"], ["Simone Weil"]);
    assert!(t.covers(&book("Gravity and Grace", "Simone Weil")));
    assert!(!t.covers(&book("Gravity", "George Gamow")));
}

#[test]
fn other_languages() {
    check(
        &Topics::new(["éternel retour", "expérience mystique", "la conscience de soi", "Gödel"], NOBODY),
        &[
            book("Le Mythe de l'éternel retour", "Mircea Eliade"),
            book("L\u{2019}Expérience mystique", "Ivan Gobry"),
            paper("La conscience de soi chez Hegel", ""),
            paper("Godel", "The incompleteness theorems and what they do not show about minds."),
        ],
        &[book("Le retour", "Anonyme")],
    );
    check(
        &Topics::new(["Willensfreiheit"], NOBODY),
        &[paper("Willensfreiheit", "Der Artikel behandelt die Frage, ob der Wille des Menschen frei ist.")],
        &[],
    );
}

#[test]
fn one_word_papers() {
    let t = Topics::new(["causation", "asdf"], NOBODY);
    assert!(t.covers(&cited("Causation", 2960)));
    assert!(!t.covers(&paper("asdf", "asdf")));
    assert!(!t.covers(&paper("asdf test", "")));
    let t = Topics::new(["Monadology"], NOBODY);
    assert!(t.covers(&one(res(SourceId::Gutenberg, ResourceKind::PrimaryText, "Monadology"))));
}

#[test]
fn without_topics_nothing_is_dropped() {
    assert!(Topics::new(NOBODY, NOBODY).covers(&paper("Anything", "")));
    assert!(Topics::new(["", "  "], ["?"]).covers(&paper("Anything", "")));
}

#[test]
fn a_passage_without_a_model() {
    // The stand-in query is the first eight content words of the passage.
    check(
        &Topics::new(["boredom absence reason prefer attention nothing hold stays"], NOBODY),
        &[paper("Boredom and the Divided Mind", "Boredom as a failure of attention: nothing seems to hold it.")],
        &[paper("Absence Management in Schools", "Reasons for leave.")],
    );
}

// What follows came up when the check was tried on notes it was not written for, mostly with live answers.

fn note(lang: &str, queries: &[&str], named: &[&str], people: &[&str]) -> Topics {
    Topics::of_note(lang, queries, named, people)
}

#[test]
fn namesakes_of_a_philosopher() {
    check(
        &note("en", &["modal realism", "possible worlds counterpart theory"], &[], &["David Lewis"]),
        &[
            wiki("David Lewis (philosopher)", "David Kellogg Lewis was an American philosopher."),
            paper("Modal Realism with Overlap", "Kris McDaniel defends a version of modal realism."),
            book("On the Plurality of Worlds", "David Lewis"),
        ],
        &[
            wiki("David Lewis", "David or Dave Lewis may refer to:"),
            wiki("Matthew Lewis (actor)", "Matthew David Lewis is an English actor."),
            wiki("Phill Lewis", "Phillip Lewis is an American actor and comedian."),
            wiki("Avi Lewis", "Avram David Lewis is a Canadian documentary filmmaker and politician."),
            wiki("David Lewis (politician)", "David Lewis was a Canadian labour lawyer."),
        ],
    );
    check(
        &note("fr", &["mémoire et durée"], &[], &["Bergson"]),
        &[wiki("Henri Bergson", "Henri Bergson est un philosophe français.")],
        &[
            wiki("Jeanne Bergson", "Jeanne Bergson est une artiste peintre, fille du philosophe Henri Bergson."),
            sep("David", "David was an Armenian philosopher et al., a commentator on Aristotle and Porphyry."),
        ],
    );
    check(
        &note("en", &["memory and time"], &[], &["Augustine"]),
        &[wiki("Augustine of Hippo", "Augustine of Hippo was a theologian and philosopher of Berber origin.")],
        &[wiki("Augustine (given name)", "Augustine is a masculine given name."), wiki("St. Augustine, Florida", "A city.")],
    );
}

#[test]
fn small_words_are_no_subject_in_any_language() {
    check(
        &note("de", &["Wesen der Zeit", "Zeit und Ewigkeit"], &["Zeit"], &[]),
        &[paper("Vom Wesen der Zeit", "Eine Untersuchung."), paper("Zeit und Ewigkeit bei Augustinus", "")],
        &[
            sep("Moritz Schlick", "Der Wiener Kreis und der Begriff der Erkenntnis."),
            paper("Die Kirche in der NS-Zeitung", "Der Kampf der Bekennenden Kirche und der Staat."),
            paper("Kurpfuscher in der Provinz", "Die Geschichte der Medizin der Neuzeit und der Quacksalber."),
        ],
    );
}

#[test]
fn a_subject_of_one_word() {
    check(
        &note("en", &["boredom philosophy", "Heidegger on boredom", "attention and meaning"], &["boredom"], &["Heidegger"]),
        &[
            one(res(SourceId::OpenAlex, ResourceKind::Paper, "A Philosophy of Boredom")
                .citations(445)
                .snippet("It has been described as a tame longing without any particular object, and much else.")),
            paper("Boredom and Meaning in Life", "Whether attention to what matters can be trained."),
        ],
        &[wiki("Boredom (Desert Hearts album)", "An album."), paper("Boredom", "")],
    );
    check(
        &note("en", &["vagueness"], &["vagueness", "sorites paradox"], &[]),
        &[
            one(res(SourceId::OpenLibrary, ResourceKind::Book, "Theories of Vagueness")),
            one(res(SourceId::OpenLibrary, ResourceKind::Book, "The Philosophy of Vagueness")),
            sep("Sorites Paradox", "The sorites paradox originated in an ancient puzzle."),
            sep("Vagueness", "There is wide agreement that a term is vague to the extent that it has borderline cases."),
        ],
        &[],
    );
    check(&note("en", &["grief and loss", "grief"], &["grief"], &[]), &[wiki("Grief", "Grief is the response to loss.")], &[
        wiki("Griefer", "A griefer is a player in a multiplayer video game who annoys others."),
    ]);
}

#[test]
fn a_word_the_note_only_names() {
    check(
        &note("en", &["strong emergence downward causation", "emergent properties reduction"], &["emergence"], &[]),
        &[
            sep("Emergent Properties", "Emergence is a notorious philosophical term of art: emergent properties arise."),
            wiki("Emergence", "Emergence occurs when a complex entity has properties its parts do not have."),
        ],
        &[
            sep("The Emergence of First-Order Logic", "How first-order logic came to be singled out."),
            book("Story Street", "Jeremy Strong"),
            book("Emergency response and hazardous chemical management", "Clyde B. Strong"),
        ],
    );
    check(
        &note("en", &["no-self doctrine Buddhism", "personal identity Buddhism"], &["self"], &["Vasubandhu"]),
        &[sep("Mind in Indian Buddhist Philosophy", "On the doctrine of no-self and what a person is in Buddhism.")],
        &[sep("Self-Defense", "Killing in self-defence is widely thought to be permissible.")],
    );
}

#[test]
fn lists_of_meanings_and_novels() {
    let t = note("en", &["grounding metaphysics", "time travel paradox"], &["grounding", "time travel"], &[]);
    let novel = |title, author, subjects| {
        one(res(SourceId::OpenLibrary, ResourceKind::Book, title).authors(&[author]).snippet(subjects))
    };
    check(
        &t,
        &[
            sep("Metaphysical Grounding", "A number of philosophers have recently taken to grounding."),
            paper("The Paradoxes of Time Travel", "Time travel, I maintain, is possible."),
            novel("Time travel in Einstein's universe", "J. Richard Gott", "Subjects: Time travel; Cosmology"),
            novel("Time Travel: The Popular Philosophy of Narrative", "David Wittenberg",
                "Subjects: Science fiction; History and criticism"),
        ],
        &[
            wiki("Grounding", "Grounding or grounded may refer to:"),
            novel("The Time Traveler's Wife", "Audrey Niffenegger", "Subjects: Fiction; Time travel; Librarians"),
            novel("The Time Traveller's Almanac", "Ann VanderMeer", "Subjects: Science fiction; Time travel"),
        ],
    );
    // A novel the note itself names is another matter, and so is one by someone it names.
    let t = note("en", &["freedom and guilt"], &["The Trial"], &["Dostoevsky"]);
    assert!(t.covers(&novel("The Trial", "Franz Kafka", "Subjects: Fiction; Trials")));
    assert!(t.covers(&novel("Crime and Punishment", "Fyodor Dostoevsky", "Subjects: Fiction; Murder")));
}

/// Their search shows the sentences of an entry that hold the words asked for.
#[test]
fn an_entry_that_only_mentions_the_subject() {
    check(
        &note("en", &["reality of the past", "presentism eternalism"], &["the past"], &[]),
        &[
            sep("Presentism", "Presentism is the view that only present things exist; the reality of the past."),
            sep("The Experience and Perception of Time", "Whether the reality of the past is given in memory."),
        ],
        &[
            sep("The Concept of Religion", "In the past it was doubted that the word names a reality at all."),
            sep("The Meaning of Life", "Whether the past of a life, and its reality, confer meaning."),
            sep("The Nature of Law", "Law\u{2019}s past practice and its social reality."),
        ],
    );
    check(
        &note("en", &["Hannah Arendt natality", "natality and action"], &["natality"], &["Hannah Arendt"]),
        &[sep("Hannah Arendt", "Natality is the capacity to begin."), book("The Human Condition", "Hannah Arendt")],
        &[sep("Feminist Perspectives on Rape", "Arendt on violence; natality and the action of the state.")],
    );
}

#[test]
fn a_first_name_is_no_subject() {
    use cb_rank::Fit;
    let t = note("en", &["Simone Weil attention"], &["attention"], &["Simone Weil"]);
    check(
        &t,
        &[
            paper("Attention and Love in Weil", "Attention is the rarest form of generosity."),
            book("Waiting for God", "Simone Weil"),
            wiki("Simone Weil", "Simone Weil was a French philosopher, mystic, and political activist."),
        ],
        &[wiki("Sylvie Weil", "Sylvie Weil is a French author of books for children and a niece of Simone Weil.")],
    );
    assert_eq!(t.fit(&book("Waiting for God", "Simone Weil")), Some(Fit::Person));
    check(
        &note("es", &["Ortega y Gasset circunstancia"], &[], &["Jos\u{e9} Ortega y Gasset"]),
        &[book("Meditaciones del Quijote", "Jos\u{e9} Ortega y Gasset")],
        &[
            wiki("Calle de Jos\u{e9} Ortega y Gasset", "La calle de Jos\u{e9} Ortega y Gasset es una calle de Madrid."),
        ],
    );
}

#[test]
fn a_friend_is_not_an_author() {
    check(
        &note("en", &["reality of the past"], &[], &["Anna"]),
        &[],
        &[book("Black Beauty", "Anna Sewell"), book("After", "Anna Todd")],
    );
    check(&note("en", &["patience"], &[], &["Frank"]), &[], &[
        book("Dune", "Frank Herbert"),
        book("The Wonderful Wizard of Oz", "L. Frank Baum"),
    ]);
    // Known by one name, whatever else stands around it.
    check(
        &note("en", &["shortness of life"], &[], &["Seneca", "Augustine", "Plotinus", "Kant"]),
        &[
            book("Epistulae morales", "Lucius Annaeus Seneca"),
            book("Dialogues", "Seneca the Younger"),
            book("Confessions", "Saint Augustine of Hippo"),
            book("Confessiones", "Augustine, Saint"),
            book("Enneads", "Plotinus"),
            book("Kritik der Urteilskraft", "Immanuel Kant"),
        ],
        &[book("Obiter Dicta", "Augustine Birrell")],
    );
}

#[test]
fn films_records_and_bands() {
    check(
        &note("en", &["wonder philosophy", "free will", "persistence through time"], &["wonder", "free will"], &[]),
        &[
            wiki("Free will", "Free will is the capacity or ability to choose between different courses of action."),
            wiki("Wonder (emotion)", "Wonder is an emotion comparable to surprise."),
        ],
        &[
            wiki("To the Wonder", "To the Wonder is a 2012 American experimental romantic drama film written and \
                directed by Terrence Malick."),
            wiki("Persistence of Time", "Persistence of Time is the fifth studio album by American thrash metal band \
                Anthrax, released on August 21, 1990."),
            wiki("Free-Will", "Free-Will is an independent record label, based in Tokyo, Japan."),
            wiki("Free Will (Gil Scott-Heron album)", "Free Will is the second studio album by Gil Scott-Heron."),
            wiki("Free Will (TV series)", "A story."),
            wiki("Wonder (2017 film)", "Wonder is a 2017 American coming-of-age family drama film."),
            wiki("Der freie Wille", "Der freie Wille ist ein deutscher Spielfilm von Matthias Glasner."),
        ],
    );
    // What is no film although the word is near.
    check(
        &note("en", &["prisoner's dilemma", "film theory gaze"], &[], &[]),
        &[
            wiki("Prisoner's dilemma", "The prisoner's dilemma is a game theory thought experiment involving two agents."),
            wiki("Gaze", "In critical theory and film theory the gaze is the awareness of other individuals."),
        ],
        &[],
    );
    let nausea = wiki("Nausea (novel)", "Nausea is a philosophical novel by Jean-Paul Sartre, published in 1938.");
    assert!(!note("en", &["nausea at existence"], &["nausea"], &[]).covers(&nausea));
    let film = wiki("Arrival (film)", "Arrival is a 2016 American science fiction drama film directed by Denis Villeneuve.");
    assert!(!note("en", &["time and language"], &["arrival"], &[]).covers(&film));
    assert!(note("en", &["time and language"], &["Arrival"], &[]).with_works(["Arrival"]).covers(&film));
}

#[test]
fn the_principle_of_something() {
    let t = note("en", &["principle of individuation"], &[], &[]);
    assert!(t.covers(&wiki("Principle of individuation", "The criterion by which things are told apart.")));
    let leibniz = "What makes a substance one thing and not many, and why the answer matters to him.";
    assert!(t.covers(&paper("Substance and Individuation in Leibniz", leibniz)));
    assert!(!t.covers(&paper("The Precautionary Principle", "Regulating new chemicals.")));
}

#[test]
fn subject_before_person() {
    use cb_rank::Fit;
    let t = note("en", &["friendship virtue"], &[], &["Aristotle"]);
    assert_eq!(t.fit(&paper("Aristotle on Friendship", "Virtue and the friend.")), Some(Fit::Subject));
    assert_eq!(t.fit(&sep("Commentators on Aristotle", "The ancient commentators.")), Some(Fit::Person));
    assert_eq!(t.fit(&book("Poetics", "Aristotle")), Some(Fit::Person));
    assert_eq!(t.fit(&paper("Soil Acidity", "Lime.")), None);
}
