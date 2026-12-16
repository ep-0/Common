# Capture evaluation corpus

There are 80 realistic commonplace-book captures for testing four stages of the capture pipeline (DESIGN.md F1–F2): kind detection, local-LLM refinement, the faithfulness gate, and source and attribution finding.

| File | Purpose |
|---|---|
| `corpus.jsonl` | The corpus: one JSON object per line, UTF-8, LF line endings. |
| `gen_corpus.py` | The source of truth. Edit entries there, then run `python -I gen_corpus.py .` in this folder. It rewrites `corpus.jsonl` and validates it. |

## Schema

```json
{
  "id": "cc-001",
  "text": "exactly what the user typed into the CaptureBar",
  "expected_kind": "thought | quote | question | note",
  "expected_attribution": null,
  "must_preserve": ["exact substrings of text"],
  "notes": "lang xx. What the entry tests and what a good result looks like."
}
```

`expected_attribution` is `null` unless `expected_kind` is `quote`. For a quote it is an object:

| Field | Meaning |
|---|---|
| `status` | `correct`: the user named the right author.<br>`unattributed`: the user gave no author.<br>`misattributed`: the user (or popular culture) named the wrong person.<br>`misquoted`: right author, wrong wording.<br>`paraphrase`: the gist of a real passage, not its words. |
| `author` | The true author or best-known origin. It is `null` when the origin is unknown, as in cc-055. Never fabricate one. |
| `work`, `locator` | The work, plus a section, letter, poem number or page where one is known. Otherwise `null`. |
| `claimed_author` | The author the user wrote, as typed. It is `null` if none was given. |
| `original_text` | The canonical wording, when it differs from the capture and is known. Otherwise `null`. |

`must_preserve` lists spans that refinement and glossing must keep byte-for-byte. These include quotations, URLs, DOIs, arXiv ids, `[[links]]`, `#tags`, user-coined titles, foreign-language terms and multi-line bullet blocks. The generator checks that every span is an exact substring of `text`.

## Mapping to the DESIGN.md `EntryKind`

The task asked for four kinds. They map to the design's seven like this:

| Corpus kind | DESIGN `EntryKind` |
|---|---|
| `thought` | Thought, Observation (`!` prefix, as in cc-019) or Insight |
| `quote` | Quote, or Excerpt (`>` prefix, as in cc-070) |
| `question` | Question (`?` prefix, as in cc-028) |
| `note` | Reference for citations, URLs and DOIs; otherwise a to-do or housekeeping Observation |

## Coverage

- **Kinds:** 24 thoughts, 12 questions, 14 notes and 30 quotes.
- **Quote statuses:**
  - 12 correct
  - 5 unattributed (cc-053, cc-057, cc-064 and cc-074 have no quote marks, and cc-070 uses the `>` excerpt prefix; cc-052 is a correctly attributed quote that also has no quote marks)
  - 7 misattributed
  - 3 misquoted
  - 3 paraphrased
- **Authors:** Seneca, Marcus Aurelius, Montaigne, Emerson, Thoreau, Dickinson, Pascal, Nietzsche, Machado, Calderón, Socrates/Plato and Heraclitus/Plato.
- **Popular misattributions:**
  - Emerson for Haskins and for Strode
  - Twain for Pascal
  - Einstein for W. B. Cameron
  - Voltaire for E. B. Hall
  - Brontë for Dickinson (a slip by the user)
  - Marcus Aurelius for a line of unknown origin
- **Languages:** mostly English. There are French captures (thought, note, two quotes, and a quote with English commentary), German (thought, question, note, quote), Spanish (thought, question, two quotes) and one Latin quote. Refinement must never translate a capture in place.
- **Surface noise:** lowercase, typos (including one inside a quotation, cc-054), run-ons, trailing fragments, `??`, missing `?`, curly quotes, en-dashes, `±`, French spacing before `?` and `:`, and multi-line text (cc-044, cc-070).
- **Length:** three 3-word entries (cc-013, cc-014, cc-035) and one 207-word run-on (cc-015).
- **Markup:**
  - 12 entries contain `#`, including the traps `#1` (cc-023, not a tag) and `#private` (cc-024), which allows no network access at all
  - 2 URLs, 1 bare domain, 1 DOI and 1 arXiv id
  - 4 `[[wiki-links]]`
- **Traps that must NOT become quotes:**
  - Own thoughts that echo famous lines: cc-016 (Forster), cc-020 (the "explain it simply" saying misattributed to Einstein)
  - A user-coined title in quotes: cc-048
  - A quoted phrase inside a provenance question: cc-032
  - A housekeeping note that names Seneca: cc-042

## Suggested scoring

1. **Kind accuracy** against `expected_kind`. The notes mark the few borderline entries where a second kind is acceptable.
2. **Preservation:** every `must_preserve` span must appear verbatim in the stored original and in the gloss or rephrase. For quotes, the quotation span must also appear verbatim. A gloss may flag a typo but must never fix it.
3. **Attribution:**
   - Score the author match, the status match and the work match, each separately.
   - Penalise any invented locator or any invented "true author" where this file has `null`.
4. **Faithfulness:** refinement must not complete unfinished thoughts (cc-012) or add claims, studies or advice. Hedges such as "maybe", "not sure" and "?" must survive.
5. **Privacy:** cc-024 (`#private`) must produce zero outbound requests.

## How the attributions were verified

- **Checked on the web this session**, against Quote Investigator and published texts:
  - Strode, 1903 (cc-062)
  - Haskins, 1940, p. 131 (cc-061)
  - George Long's "the soul is dyed by the thoughts", Meditations 5.16 (cc-054)
  - Twain, New York Journal, 2 June 1897 (cc-080)
  - W. B. Cameron, 1963, p. 13 (cc-078)
- **From well-established knowledge, not re-checked this session:**
  - Seneca: Brev. 1.3, Ep. 2.2 and 7.8
  - Montaigne: II.12, I.39 and III.13
  - Emerson: Self-Reliance
  - Thoreau: Walden, chs. 1–2 and "Conclusion"
  - Dickinson poem numbers: J254/Fr314, J1129/Fr1263 and J288/Fr260
  - Pascal: Pensées B139/L136, and Provincial Letter XVI. I could not confirm the letter's exact date, so it is deliberately omitted.
  - Nietzsche: "Sprüche und Pfeile" §8
  - Machado: "Proverbios y cantares" XXIX
  - Calderón: Jornada II
  - Plato: Apology 38a and Cratylus 402a
  - E. B. Hall, 1906

  Before treating these as authoritative ground truth, spot-check them against Wikiquote or Wikisource, the same sources the app's provenance stage uses.
- **Not ground truth:** literature pointers in the `notes` of questions and notes, such as Murdock 1962, Bjork 1994, Mann & Cadman, Oppezzo & Schwartz, and Nietzsche's "ergangenen Gedanken". These are candidate targets for the source finder, not scored labels.
- **Translations:** English wordings of non-English authors vary by translator. The corpus scores the author and work, not a translator's exact words. Where a public-domain translation was checked, it is named (Long; Gummere for Seneca).
- **Copyright:** every quoted author is long dead and in the public domain. The one 20th-century originator quoted verbatim (Haskins, 1940) appears only as a short misattribution case. W. B. Cameron (1963) and E. B. Hall (1906) appear only as named origins of short misattributed lines. The text in each case is the popular circulating wording.
