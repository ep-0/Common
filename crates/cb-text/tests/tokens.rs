//! Tokenization (§4.2, §13 `text`): contraction expansion tables for the seven supported languages (en, de, fr, es,
//! it, pt, nl), content words and stopwords.

use cb_text::tokens::{content_words, expand_contractions, stopwords, words};
use proptest::prelude::*;

fn check(lang: &str, cases: &[(&str, &str)]) {
    for &(input, want) in cases {
        assert_eq!(expand_contractions(input, lang), want, "{lang}: {input:?}");
        // The typographic apostrophe behaves the same; the expansion never contains one.
        let curly = input.replace('\'', "\u{2019}");
        if want.contains('\'') {
            continue;
        }
        assert_eq!(expand_contractions(&curly, lang), want, "{lang}: {curly:?}");
    }
}

#[test]
fn english() {
    check(
        "en",
        &[
            ("don't", "do not"),
            ("isn't", "is not"),
            ("Don't panic", "Do not panic"),
            ("DON'T PANIC", "DO NOT PANIC"),
            ("We can't stay", "We cannot stay"),
            ("won't", "will not"),
            ("shan't", "shall not"),
            ("ain't", "is not"),
            ("Let's go", "Let us go"),
            ("they're here", "they are here"),
            ("we've seen", "we have seen"),
            ("you'll see", "you will see"),
            ("I'm here", "I am here"),
            ("I'd say", "I would say"),
            ("she'd", "she would"),
            ("It's late", "It is late"),
            ("that's all", "that is all"),
            ("wouldn't've", "would not have"),
            ("y'all", "you all"),
            ("'Tis the season", "It is the season"),
            ("ma'am", "madam"),
            // Possessives and names are not contractions.
            ("Seneca's letters", "Seneca's letters"),
            ("O'Connor", "O'Connor"),
            ("the dogs' bowls", "the dogs' bowls"),
            // Quotation marks around words are left alone.
            ("'quoted' words", "'quoted' words"),
            // Everything else is copied unchanged.
            (
                "no contractions — here, 42 times!",
                "no contractions — here, 42 times!",
            ),
            ("", ""),
        ],
    );
    // Mixed apostrophes in one text, and the en_US style of tag.
    assert_eq!(
        expand_contractions("It’s fine, isn't it?", "en_US"),
        "It is fine, is not it?"
    );
}

#[test]
fn german() {
    check(
        "de",
        &[
            ("Wie geht's?", "Wie geht es?"),
            ("Gibt's das?", "Gibt es das?"),
            ("zum Beispiel", "zu dem Beispiel"),
            ("Zur Sache", "Zu der Sache"),
            ("im Haus", "in dem Haus"),
            ("ins Kino", "in das Kino"),
            ("am Ende", "an dem Ende"),
            ("ans Meer", "an das Meer"),
            ("vom Berg", "von dem Berg"),
            ("beim Essen", "bei dem Essen"),
            ("fürs Leben", "für das Leben"),
            ("übers Wasser", "über das Wasser"),
            ("ums Haus", "um das Haus"),
            ("IM HAUS", "IN DEM HAUS"),
            // German does not tell the rare apostrophe genitive of names apart; "es" is a stopword, so the
            // content words are the same either way.
            ("Andrea's Laden", "Andrea es Laden"),
            ("Die Zeit vergeht.", "Die Zeit vergeht."),
        ],
    );
}

#[test]
fn french() {
    check(
        "fr",
        &[
            (
                "L'homme n'est qu'un roseau",
                "Le homme ne est que un roseau",
            ),
            ("j'ai", "je ai"),
            ("J'ai", "Je ai"),
            ("c'est", "ce est"),
            ("C'EST", "CE EST"),
            ("d'accord", "de accord"),
            ("m'appelle", "me appelle"),
            ("t'aime", "te aime"),
            ("s'il vous plaît", "si il vous plaît"),
            ("s'ils", "si ils"),
            ("s'en va", "se en va"),
            ("lorsqu'il", "lorsque il"),
            ("puisqu'elle", "puisque elle"),
            ("jusqu'à", "jusque à"),
            ("ç'a été", "ça a été"),
            ("au jardin", "à le jardin"),
            ("Au jardin", "À le jardin"),
            ("aux enfants", "à les enfants"),
            ("du pain", "de le pain"),
            // Fixed words keep their apostrophe.
            ("aujourd'hui", "aujourd'hui"),
            ("quelqu'un", "quelqu'un"),
            ("presqu'île", "presqu'île"),
            ("Rien à signaler.", "Rien à signaler."),
        ],
    );
    assert_eq!(
        expand_contractions("aujourd\u{2019}hui", "fr"),
        "aujourd\u{2019}hui"
    );
}

#[test]
fn spanish() {
    check(
        "es",
        &[
            ("al final", "a el final"),
            ("Al final", "A el final"),
            ("del libro", "de el libro"),
            ("DEL LIBRO", "DE EL LIBRO"),
            ("la casa del pueblo", "la casa de el pueblo"),
            // Words that merely contain the forms are untouched.
            ("alto delgado", "alto delgado"),
            ("¿Qué pasa?", "¿Qué pasa?"),
        ],
    );
}

#[test]
fn italian() {
    check(
        "it",
        &[
            ("l'anima", "lo anima"),
            ("L'uomo", "Lo uomo"),
            ("c'è", "ci è"),
            ("C'era una volta", "Ci era una volta"),
            ("un'idea", "una idea"),
            ("dell'arte", "di lo arte"),
            ("nell'acqua", "in lo acqua"),
            ("all'inizio", "a lo inizio"),
            ("dall'alto", "da lo alto"),
            ("sull'erba", "su lo erba"),
            ("quest'anno", "questo anno"),
            ("anch'io", "anche io"),
            ("d'accordo", "di accordo"),
            ("m'ama", "mi ama"),
            ("un po'", "un poco"),
            ("della vita", "di la vita"),
            ("nel mondo", "in il mondo"),
            ("sulla luna", "su la luna"),
            ("dai monti", "da i monti"),
            ("col tempo", "con il tempo"),
            ("Va bene.", "Va bene."),
        ],
    );
}

#[test]
fn portuguese() {
    check(
        "pt",
        &[
            ("do livro", "de o livro"),
            ("da casa", "de a casa"),
            ("dos homens", "de os homens"),
            ("das mulheres", "de as mulheres"),
            ("no mundo", "em o mundo"),
            ("na rua", "em a rua"),
            ("ao fim", "a o fim"),
            ("à noite", "a a noite"),
            ("pelo caminho", "por o caminho"),
            ("pela manhã", "por a manhã"),
            ("num dia", "em um dia"),
            ("numa noite", "em uma noite"),
            ("dele", "de ele"),
            ("nisto", "em isto"),
            ("naquele tempo", "em aquele tempo"),
            ("Do livro", "De o livro"),
            ("d'água", "de água"),
            // "nos" is also the pronoun ("nos disse"), so it is left alone.
            ("nos disse", "nos disse"),
            ("Bom dia.", "Bom dia."),
            // Glued to a digit, the letters are part of a longer word ("2do", "3da").
            ("2do", "2do"),
            ("o 3da série", "o 3da série"),
        ],
    );
    check("de", &[("2zum", "2zum"), ("zum 2", "zu dem 2")]);
    check("it", &[("4della", "4della")]);
}

#[test]
fn dutch() {
    check(
        "nl",
        &[
            ("'t is mooi", "het is mooi"),
            ("'s morgens", "des morgens"),
            ("een 'n", "een een"),
            ("zo'n boek", "zo een boek"),
            ("z'n hond", "zijn hond"),
            ("m'n huis", "mijn huis"),
            ("d'r fiets", "haar fiets"),
            ("da's waar", "dat is waar"),
            ("Zo'n dag", "Zo een dag"),
            // Plurals with an apostrophe are not contractions.
            ("auto's en foto's", "auto's en foto's"),
            ("Goedemorgen.", "Goedemorgen."),
        ],
    );
}

#[test]
fn unknown_languages_fall_back_to_english() {
    assert_eq!(expand_contractions("don't", "xx"), "do not");
    assert_eq!(expand_contractions("don't", ""), "do not");
    assert_eq!(stopwords("xx"), stopwords("en"));
    assert_eq!(stopwords("pt-BR"), stopwords("pt"));
    for lang in ["en", "de", "fr", "es", "it", "pt", "nl"] {
        assert!(stopwords(lang).len() >= 90, "{lang}");
    }
    assert_ne!(stopwords("de"), stopwords("nl"));
}

#[test]
fn content_words_table() {
    let cases: &[(&str, &str, &[&str])] = &[
        (
            "en",
            "We suffer more often in imagination than in reality.",
            &["suffer", "often", "imagination", "reality"],
        ),
        (
            "en",
            "Don't count the days; it's what you put in them.",
            &["count", "day", "put"],
        ),
        ("en", "Seneca's letters", &["seneca", "letter"]),
        (
            "de",
            "Zum Glück wohnen wir in Häusern.",
            &["gluck", "wohn", "haus"],
        ),
        ("fr", "L’homme n’est qu’un roseau", &["homm", "roseau"]),
        ("es", "Las canciones del pueblo", &["cancion", "puebl"]),
        ("it", "C'è un'idea nell'aria", &["idea", "aria"]),
        ("pt", "As canções do mar", &["canca", "mar"]),
        ("nl", "Zo'n boek over katten", &["boek", "kat"]),
        ("en", "In 1843, 2 books.", &["1843", "2", "book"]),
    ];
    for &(lang, text, want) in cases {
        assert_eq!(content_words(text, lang), want, "{lang}: {text:?}");
    }
}

#[test]
fn words_borrow_from_the_text() {
    let text = "Fear — and hope, too: they’re twins (2 of them).";
    assert_eq!(
        words(text),
        vec![
            "Fear",
            "and",
            "hope",
            "too",
            "they’re",
            "twins",
            "2",
            "of",
            "them"
        ]
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Text without apostrophes or contraction words comes back unchanged; nothing panics on any input.
    #[test]
    fn expansion_is_total(
        text in r"[a-zA-Zàéèüößç’' .,—\n]{0,60}",
        lang in prop::sample::select(vec!["en", "de", "fr", "es", "it", "pt", "nl", "zz"]),
    ) {
        let out = expand_contractions(&text, lang);
        if !text.contains(['\'', '’']) && lang == "en" {
            prop_assert_eq!(&out, &text);
        }
        let _ = content_words(&text, lang);
    }

    #[test]
    fn content_words_are_lowercase(text in r"[a-zA-ZÀ-ÿ’' .,0-9]{0,60}", lang in prop::sample::select(vec!["en", "de", "fr", "es", "it", "pt", "nl"])) {
        for w in content_words(&text, lang) {
            prop_assert!(!w.is_empty());
            prop_assert_eq!(w.to_lowercase(), w.clone());
            prop_assert!(!w.contains('’'));
        }
    }
}
