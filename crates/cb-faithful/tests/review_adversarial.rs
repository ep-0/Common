//! Adversarial review tests (reviewer-owned). Each test asserts the behaviour the design asks for and lists every
//! case that does not hold, so one run shows the whole picture.

use cb_faithful::{
    FaithOptions, align_verbatim, check, fuzzy_contains, hedges, negations, protected_terms,
    unified_diff, word_diff,
};
use cb_types::RefineStyle;

fn gate_hard_fails(original: &str, rewrite: &str, lang: &str) -> (bool, String) {
    let protected = protected_terms(original, &[], lang);
    let r = check(
        original,
        rewrite,
        &protected,
        RefineStyle::Clarify,
        lang,
        &FaithOptions::for_style(RefineStyle::Clarify),
        None,
    );
    (
        r.hard_fail,
        format!("protected {protected:?}, violations {:?}", r.violations),
    )
}

/// §8.4: the author basis must not be granted by unrelated words or by a different person.
#[test]
fn review_fuzzy_contains_does_not_attribute_to_the_wrong_person() {
    let cases = [
        ("This is a huge idea.", "David Hume"),
        ("I drink milk every morning.", "John Stuart Mill"),
        ("The Senate voted against it.", "Seneca"),
        (
            "Marcus Tullius Tiro kept the letters.",
            "Marcus Tullius Cicero",
        ),
        (
            "Quintus Tullius Cicero wrote to his brother.",
            "Marcus Tullius Cicero",
        ),
        ("I went home early.", "David Hume"),
        ("We rented a cart for the move.", "Immanuel Kant"),
    ];
    let wrong: Vec<String> = cases
        .iter()
        .filter(|(hay, name)| fuzzy_contains(hay, name, 0.85))
        .map(|(hay, name)| format!("{name:?} matched in {hay:?}"))
        .collect();
    assert!(
        wrong.is_empty(),
        "false author basis:\n{}",
        wrong.join("\n")
    );
}

/// §8.4: quote text is replaced by the aligned original substring (similarity >= 0.9), so the range must not take
/// in words the quotation does not have.
#[test]
fn review_align_verbatim_does_not_grow_over_unmatched_leading_words() {
    let hay = "Today I read this: \u{201C}We suffer more often in imagination than in reality.\u{201D} \u{2014} Seneca";
    let needle = "Seneca: We suffer more often in imagination than in reality.";
    let (range, sim) = align_verbatim(hay, needle).expect("aligns");
    let text = &hay[range];
    assert!(
        !text.starts_with("this"),
        "aligned text {text:?} (similarity {sim}) starts with a word that is not in the quotation"
    );
}

/// §8.5: polarity and number changes the deterministic gate is there to catch.
#[test]
fn review_meaning_flips_hard_fail() {
    let cases = [
        // antonym prefix: no negation word, no hedge involved
        (
            "I agree with Kant that lying is always wrong.",
            "I disagree with Kant that lying is always wrong.",
            "en",
        ),
        // a hedge flipped into its opposite still counts as "a hedge is present"
        (
            "It is likely that habits matter more than goals.",
            "It is unlikely that habits matter more than goals.",
            "en",
        ),
        // the modal "could" (de "könnte", fr "pourrait", it "potrebbe" are all hedges)
        (
            "Habits could matter more than talent.",
            "Habits matter more than talent.",
            "en",
        ),
        // near-negation adverbs
        (
            "I rarely finish the books I start.",
            "I finish the books I start.",
            "en",
        ),
        // compound number words are not protected at all
        (
            "I read two hundred pages last night.",
            "I read a few pages last night.",
            "en",
        ),
        // the sign of a number
        (
            "The temperature fell to -5 degrees.",
            "The temperature fell to 5 degrees.",
            "en",
        ),
        // a URL changed to a longer one that contains the original as a prefix
        (
            "See https://plato.stanford.edu/entries/kant/ for the overview.",
            "See https://plato.stanford.edu/entries/kant-moral/ for the overview.",
            "en",
        ),
        // a citation key changed to a longer one
        (
            "This contradicts the claim [@kant1781].",
            "This contradicts the claim [@kant17810].",
            "en",
        ),
    ];
    let missed: Vec<String> = cases
        .iter()
        .filter_map(|(o, r, lang)| {
            let (hard, why) = gate_hard_fails(o, r, lang);
            (!hard).then(|| format!("MISSED {o:?} -> {r:?}: {why}"))
        })
        .collect();
    assert!(
        missed.is_empty(),
        "{} of {} meaning changes pass the gate:\n{}",
        missed.len(),
        cases.len(),
        missed.join("\n")
    );
}

/// §8.5: faithful rewrites a small model plausibly writes must not be rejected.
#[test]
fn review_faithful_rewrites_do_not_hard_fail() {
    let cases = [
        // hedge paraphrases outside the lexicon
        (
            "Maybe habits matter more than goals.",
            "It is possible that habits matter more than goals.",
            "en",
        ),
        (
            "The argument seems sound to me.",
            "The argument appears sound to me.",
            "en",
        ),
        (
            "I think solitude is underrated.",
            "In my view, solitude is underrated.",
            "en",
        ),
        // "nor" outside "neither ... nor" counts as a second negation
        (
            "I don't drink, nor do I smoke.",
            "I neither drink nor smoke.",
            "en",
        ),
        // German "noch" ("still", "yet", "again") is counted as a negation
        (
            "Ich will das Buch noch einmal lesen.",
            "Ich will das Buch erneut lesen.",
            "de",
        ),
        (
            "Ich habe noch Zeit zum Lesen.",
            "Ich habe weiterhin Zeit zum Lesen.",
            "de",
        ),
        // German thousands separator
        (
            "Ich habe 1.000 Seiten gelesen.",
            "Ich habe 1000 Seiten gelesen.",
            "de",
        ),
        // ordinal spelled out
        (
            "I read it for the 2nd time.",
            "I read it for the second time.",
            "en",
        ),
        // note-taking acronym expanded
        (
            "IMO the second chapter drags.",
            "In my opinion, the second chapter drags.",
            "en",
        ),
        // French "pas" as a noun ("a step")
        (
            "Il a fait un pas vers la paix.",
            "Il s'est rapproché de la paix.",
            "fr",
        ),
    ];
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|(o, r, lang)| {
            let (hard, why) = gate_hard_fails(o, r, lang);
            hard.then(|| format!("FALSE ALARM {o:?} -> {r:?}: {why}"))
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "{} of {} faithful rewrites hard-fail:\n{}",
        wrong.len(),
        cases.len(),
        wrong.join("\n")
    );
}

/// No public function may panic on arbitrary text (deterministic pseudo-random fuzz over a hostile alphabet).
#[test]
fn review_no_panics_on_hostile_text() {
    const PIECES: &[&str] = &[
        "a",
        "Z",
        "\u{0130}",
        "\u{00DF}",
        "\u{1F600}",
        "\u{200D}",
        "\u{FEFF}",
        "\u{00AD}",
        "\u{0301}",
        "'",
        "\u{2019}",
        "\u{2018}",
        "\"",
        "\u{201C}",
        "\u{201D}",
        "\u{201E}",
        "\u{00AB}",
        "\u{00BB}",
        "?",
        "\u{00BF}",
        "\u{FF1F}",
        "!",
        ".",
        "\u{2026}",
        ",",
        ";",
        ":",
        "-",
        "\u{2014}",
        "(",
        ")",
        "[",
        "]",
        "{",
        "}",
        "@",
        "[@",
        "www.",
        "http://",
        "https://",
        "1",
        "9",
        "1,000",
        "3.5",
        " ",
        "  ",
        "\n",
        "\r\n",
        "\u{2028}",
        "\t",
        "no",
        "not",
        "don't",
        "n't",
        "Kant",
        "NASA",
        "ne",
        "pas",
        "que",
        "no ",
        "weder",
        "noch",
        "maybe",
        "I think",
        "\\",
        "--- ",
        "+++ ",
        "@@ ",
        "'s",
        "\u{301D}",
        "\u{300C}",
        "\u{300D}",
        "\u{2033}",
    ];
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let langs = ["en", "de", "fr", "es", "it", "pt", "nl", "la", ""];
    for round in 0..4000 {
        let mut text = |len: u64| {
            let n = next() % len;
            (0..n)
                .map(|_| PIECES[(next() % PIECES.len() as u64) as usize])
                .collect::<String>()
        };
        let a = text(40);
        let b = text(40);
        let lang = langs[round % langs.len()];
        let protected = protected_terms(&a, &[], lang);
        let r = check(
            &a,
            &b,
            &protected,
            RefineStyle::ALL[round % RefineStyle::ALL.len()],
            lang,
            &FaithOptions::default(),
            Some(0.5),
        );
        assert!(r.metrics.word_ratio.is_finite() && r.metrics.retention.is_finite());
        let _ = negations(&a, lang);
        let _ = hedges(&a, lang);
        if let Some((range, sim)) = align_verbatim(&a, &b) {
            assert!(a.is_char_boundary(range.start) && a.is_char_boundary(range.end));
            assert!(range.start <= range.end && sim.is_finite());
        }
        let _ = fuzzy_contains(&a, &b, 0.85);
        let _ = unified_diff(&a, &b);
        let _ = word_diff(&a, &b);
    }
}

/// Timings (run with `--release -- --ignored --nocapture`): §4.4 reconcile aligns each NoteText row's stored
/// paragraph against the saved essay on every save (50k words is the §10 reference size), and `protected_terms`
/// over a long, number-heavy text.
#[test]
#[ignore = "review timing probe"]
fn review_perf_alignment_and_protected_terms() {
    let mut state: u64 = 0x2545_F491_4F6C_DD1D;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let letters = |mut n: u64| {
        let mut w = String::from("w");
        loop {
            w.push(char::from(b'a' + (n % 26) as u8));
            n /= 26;
            if n == 0 {
                break w;
            }
        }
    };
    let essay: String = (0..50_000).map(|_| letters(next() % 8_000) + " ").collect();
    let paragraph: String = (0..300)
        .map(|_| letters(10_000 + next() % 150) + " ")
        .collect();
    let t = std::time::Instant::now();
    let r = align_verbatim(&essay, &paragraph);
    println!(
        "align: 50k-word essay x 300-word paragraph: {} ms, similarity {:?}",
        t.elapsed().as_millis(),
        r.map(|(_, s)| s)
    );

    let mut text = String::new();
    for i in 0..20_000 {
        text.push_str(&format!("word{} ", i % 4000));
        if i % 12 == 0 {
            text.push_str("Kant 1781. ");
        }
    }
    let t = std::time::Instant::now();
    let terms = protected_terms(&text, &[], "en");
    println!(
        "protected_terms over 20k number-heavy words: {} ms ({} terms)",
        t.elapsed().as_millis(),
        terms.len()
    );
}
