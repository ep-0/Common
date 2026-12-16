//! `cite::base_key` table (§12 `cb-text`, §13 `text`): ASCII folding, `[a-z][a-z0-9-]*`, at most 40 characters,
//! absent parts skipped, "note" fallback.

use cb_text::cite::base_key;
use proptest::prelude::*;

/// `(author, work, locator, year, title, expected key)`.
type Case = (
    Option<&'static str>,
    Option<&'static str>,
    Option<&'static str>,
    Option<i32>,
    &'static str,
    &'static str,
);

#[test]
fn base_key_table() {
    #[rustfmt::skip]
    let cases: &[Case] = &[
        // The design example.
        (Some("Seneca"), Some("Letters"), Some("13"), None, "Suffering in imagination", "seneca-letters-13"),
        // ASCII folding and transliteration.
        (Some("Søren Kierkegaard"), Some("Frygt og Bæven"), None, Some(1843), "", "kierkegaard-frygt-1843"),
        (Some("Émile Durkheim"), Some("Le Suicide"), Some("p. 12"), None, "", "durkheim-suicide-12"),
        (Some("Maurice Merleau-Ponty"), Some("Phénoménologie de la perception"), None, Some(1945), "",
            "merleau-ponty-phenomenologie-1945"),
        (Some("Πλάτων"), Some("Πολιτεία"), Some("514a"), None, "", "platon-politeia-514"),
        (Some("Лев Толстой"), Some("Война и мир"), None, None, "", "tolstoy-voyna"),
        (Some("Flannery O'Connor"), Some("Mystery and Manners"), None, None, "", "oconnor-mystery"),
        // Surname rules.
        (Some("Marcus Aurelius"), Some("Meditations"), Some("Book 4"), None, "", "aurelius-meditations-4"),
        (Some("Beauvoir, Simone de"), Some("The Second Sex"), None, Some(1949), "", "beauvoir-second-1949"),
        (Some("Martin Luther King Jr."), None, None, Some(1963), "Letter from Birmingham Jail",
            "king-letter-birmingham-1963"),
        (Some("Gilles Deleuze and Félix Guattari"), Some("A Thousand Plateaus"), None, None, "", "deleuze-thousand"),
        // A comma followed only by suffixes does not invert the name.
        (Some("Martin Luther King, Jr."), Some("Letters"), None, None, "", "king-letters"),
        (Some("Sammy Davis, Jr."), Some("Yes I Can"), None, None, "", "davis-yes"),
        (Some("Oliver Wendell Holmes, Jr., Esq."), None, None, None, "The Common Law", "holmes-common-law"),
        (Some("King, Martin Luther, Jr."), Some("Letters"), None, None, "", "king-letters"),
        (Some("King, Jr., Martin Luther"), Some("Letters"), None, None, "", "king-letters"),
        // Elided articles are not fused into the work's first word; elided pronouns stay.
        (Some("Albert Camus"), Some("L'Étranger"), None, Some(1942), "", "camus-etranger-1942"),
        (Some("Jean-Paul Sartre"), Some("L’Être et le néant"), None, None, "", "sartre-etre"),
        (Some("Giorgio Vasari"), Some("Dell'arte"), None, None, "", "vasari-arte"),
        (Some("Émile Zola"), Some("J'accuse"), None, None, "", "zola-jaccuse"),
        (Some("Camus"), None, None, None, "L'homme révolté", "camus-homme-revolte"),
        // The work's first significant word skips articles and short prepositions.
        (None, Some("On the Shortness of Life"), None, None, "", "shortness"),
        (None, Some("The Republic"), Some("514a"), None, "", "republic-514"),
        // Without a work, the title's first two content words.
        (Some("Seneca"), None, None, None, "Suffering in imagination", "seneca-suffering-imagination"),
        (None, None, None, None, "Writing as discovery, not transcription", "writing-discovery"),
        (Some("Smith"), None, None, Some(2019), "Stoic ethics today", "smith-stoic-ethics-2019"),
        (None, Some("The"), None, None, "Idle hours", "idle-hours"),
        (None, None, None, None, "Why we die", "why-we"),
        // The locator's digits, else the year.
        (Some("Cervantes"), Some("Don Quijote"), Some("II.25"), Some(1615), "", "cervantes-don-25"),
        (Some("Kant"), Some("Critique"), Some("pp. 12–14"), None, "", "kant-critique-12-14"),
        (Some("Smith"), None, Some("Preface"), Some(2019), "Stoicism", "smith-stoicism-2019"),
        (Some("Aristotle"), None, None, Some(-350), "Ethics", "aristotle-ethics-350"),
        // Absent and empty parts are skipped.
        (Some("  "), Some(" "), Some(" "), None, "Idle hours", "idle-hours"),
        (Some("漢字"), None, None, None, "", "note"),
        // Keys start with a letter.
        (Some("George Orwell"), Some("1984"), None, None, "", "orwell-1984"),
        (None, Some("1984"), None, None, "", "note-1984"),
        (None, None, Some("13"), None, "", "note-13"),
        // Fallback.
        (None, None, None, None, "", "note"),
        (None, None, None, None, "!!! ???", "note"),
    ];
    for &(author, work, locator, year, title, want) in cases {
        assert_eq!(
            base_key(author, work, locator, year, title),
            want,
            "{author:?} {work:?} {locator:?} {year:?} {title:?}"
        );
    }
}

#[test]
fn base_key_is_capped_at_forty_characters() {
    let long = "Wolfeschlegelsteinhausenbergerdorffvoralternwarengewissenhaft";
    let key = base_key(Some(long), Some("Letters"), Some("13"), None, "");
    assert_eq!(key, "wolfeschlegelsteinhausenbergerdorffvoral");
    assert_eq!(key.len(), 40);
    // A cut right after a separator drops the dangling dash.
    let author = "a".repeat(39);
    let key = base_key(Some(&author), Some("Letters"), None, None, "");
    assert_eq!(key, author);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn base_key_is_always_well_formed(
        author in prop::option::of(".{0,30}"),
        work in prop::option::of(".{0,30}"),
        locator in prop::option::of(".{0,12}"),
        year in prop::option::of(any::<i32>()),
        title in ".{0,40}",
    ) {
        let key = base_key(author.as_deref(), work.as_deref(), locator.as_deref(), year, &title);
        prop_assert!(key.len() <= 40, "{key}");
        prop_assert!(key.starts_with(|c: char| c.is_ascii_lowercase()), "{key}");
        prop_assert!(key.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'), "{key}");
        prop_assert!(!key.ends_with('-') && !key.contains("--"), "{key}");
    }
}
