//! Adversarial review: user-supplied Hunspell dictionaries (`<data>\dict\<lang>.aff/.dic`, SpellConfig::dictionary)
//! are untrusted input to `Speller::load` / `load_paths`. A malformed file must give `SpellError::Dictionary`, never
//! a panic (DESIGN §13 risk 19: "spell check degrades to off with a settings notice, never blocking the editor").

mod common;

use std::panic::{AssertUnwindSafe, catch_unwind};

use cb_spell::Speller;

const AFF: &str = include_str!("../../../assets/dict/en_US.aff");

/// Mutates one line of `text`: truncates it, drops a field, duplicates a field, or replaces a count with a big number.
fn mutate(rng: &mut common::Rng, text: &str) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    for _ in 0..1 + rng.below(4) {
        let i = rng.below(lines.len());
        let fields: Vec<&str> = lines[i].split_whitespace().collect();
        let new = match rng.below(6) {
            0 => {
                let cut = rng.below(lines[i].len() + 1);
                let mut cut = cut;
                while !lines[i].is_char_boundary(cut) {
                    cut -= 1;
                }
                lines[i][..cut].to_owned()
            }
            1 if fields.len() > 1 => {
                let drop = rng.below(fields.len());
                fields
                    .iter()
                    .enumerate()
                    .filter(|(k, _)| *k != drop)
                    .map(|(_, f)| *f)
                    .collect::<Vec<_>>()
                    .join(" ")
            }
            2 => fields
                .iter()
                .map(|f| {
                    if f.chars().all(|c| c.is_ascii_digit()) {
                        "4294967296"
                    } else {
                        f
                    }
                })
                .collect::<Vec<_>>()
                .join(" "),
            3 => fields
                .iter()
                .map(|f| if *f == "." { "[a" } else { f })
                .collect::<Vec<_>>()
                .join(" "),
            4 => fields
                .iter()
                .map(|f| {
                    if f.len() == 1 && rng.unit() < 0.5 {
                        "\u{10FFFF}"
                    } else {
                        f
                    }
                })
                .collect::<Vec<_>>()
                .join(" "),
            _ => String::new(),
        };
        lines[i] = new;
    }
    lines.join("\n")
}

#[test]
fn review_malformed_dictionaries_never_panic() {
    let dic = "6\nwalk/SDG\nhapax/M\nZettelkasten\nrun/1\nbook/MS\nquote/DSG\n";
    let mut rng = common::Rng::new(19);
    let dir = tempfile::tempdir().unwrap();
    let mut panics = Vec::new();
    for case in 0..300 {
        let aff = mutate(&mut rng, AFF);
        let user = dir.path().join(format!("user{case}.dic"));
        let result = catch_unwind(AssertUnwindSafe(|| {
            if let Ok(s) = Speller::load(&aff, dic, user) {
                let _ = s.check_paragraph(
                    "walking hapaxes Zettelkasten runs books quoted teh 1st 2nd 3rd",
                );
                let _ = s.suggest("walkng");
            }
        }));
        if result.is_err() {
            panics.push(case);
        }
    }
    // Hand-written cases.
    let hand: &[(&str, &str)] = &[
        ("SFX A Y 1\nSFX A 0 s [a\n", "1\nword/A\n"),
        ("SFX A Y 2\nSFX A 0 s .\n", "1\nword/A\n"),
        ("FLAG long\n", "1\nword/ABC\n"),
        ("FLAG num\nAF 1\nAF 1\n", "1\nword/2\n"),
        ("AF 1\nAF A\n", "1\nword/9\n"),
        ("COMPOUNDRULE 1\nCOMPOUNDRULE (\n", "1\nword\n"),
        ("COMPOUNDRULE 1\nCOMPOUNDRULE *\n", "1\nword\n"),
        ("REP 1\nREP\n", "1\nword\n"),
        ("MAP 1\nMAP (\n", "1\nword\n"),
        ("PFX A Y 1\nPFX A 0 re [^\n", "1\nword/A\n"),
        ("", ""),
        ("", "not-a-number\nword\n"),
        ("", "99999999999999999999\nword\n"),
    ];
    for (i, (aff, dic)) in hand.iter().enumerate() {
        let user = dir.path().join(format!("hand{i}.dic"));
        let result = catch_unwind(AssertUnwindSafe(|| {
            if let Ok(s) = Speller::load(aff, dic, user) {
                let _ = s.check_paragraph("word words reword teh");
                let _ = s.suggest("wrd");
            }
        }));
        if result.is_err() {
            panics.push(10_000 + i);
        }
    }
    assert!(panics.is_empty(), "panicked on cases {panics:?}");
}
