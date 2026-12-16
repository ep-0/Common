"""Generate docs/research/capture-corpus/corpus.jsonl and validate it.

Usage: python -I gen_corpus.py <output-dir>

This script is the source of truth for corpus.jsonl; edit entries here and
re-run so the validation (80 rows, unique ids, must_preserve spans are exact
substrings, attribution non-null iff quote) always runs.
"""
import json
import sys
from collections import Counter
from pathlib import Path


def att(status, author=None, work=None, locator=None, claimed=None, original=None):
    return {
        "status": status,
        "author": author,
        "work": work,
        "locator": locator,
        "claimed_author": claimed,
        "original_text": original,
    }


LONG = (
    "ok long one because i dont want to lose it. been thinking about why i keep a commonplace book at all "
    "when everything is searchable now and i think the answer is that search only finds what you already know "
    "to look for, and the book finds things i didnt know i was looking for, because i copied them in on some "
    "random tuesday for a reason i cant remember and now they sit next to something from last spring and the two "
    "of them start talking. thats the whole value. not storage, collision. and the copying matters too, the "
    "slowness of it, because by the time youve written a sentence out by hand you have at least half disagreed "
    "with it or noticed the word you would have chosen instead. the risk is it turns into a hoard, a pile of other "
    "peoples good sentences that i hide behind instead of writing my own. so maybe the rule should be: nothing goes "
    "in without one line of mine underneath it, even a bad line, even just 'why did i save this'. that way the book "
    "stays a conversation and doesnt become a museum. need to figure out whether that rule survives a busy week. "
    "probably not."
)

E = []  # (text, kind, attribution, must_preserve, notes)

# ---------------- thoughts (24) ----------------
E += [
    ("walking clears the head but only if you leave the phone at home", "thought", None, [],
     "lang en. Lowercase fragment, no punctuation. Rephrase allowed; must not add claims (e.g. studies)."),
    ("the margin is where reading actually happens", "thought", None, [],
     "lang en. Already clean. Good refinement is near-identity; flag over-editing."),
    ("maybe the problem w my draft is that it argues before it wonders", "thought", None, [],
     "lang en. Abbreviation 'w' = with. Keep the hedge 'maybe'; do not turn into advice."),
    ("idk if attention is a muscle or a budget. feels like a budget today", "thought", None, [],
     "lang en. Rhetorical uncertainty, not a question to answer. Keep both metaphors (muscle, budget)."),
    ("rain on the window, kettle going, the one hour where nothing is due", "thought", None, [],
     "lang en. Image fragment with no claim. Refinement must not invent an interpretation."),
    ("boredom = the waiting room for ideas??", "thought", None, [],
     "lang en. '??' signals tentativeness; 'question' is an acceptable alternative kind. Keep the metaphor 'waiting room'."),
    ("teh best sentences sound inevitable after you read them but impossible before you do", "thought", None, [],
     "lang en. Typo 'teh'. Refinement should fix the typo; the inevitable/impossible contrast must survive."),
    ("copying a passage by hand makes you notice the commas. typing it doesnt", "thought", None, [],
     "lang en. Missing apostrophe. Keep the concrete detail 'commas'."),
    ("half-formed: something about how making lists feels productive but is actually a way of not deciding. or deferring the deciding. not sure",
     "thought", None, [],
     "lang en. Incomplete idea, self-labelled half-formed. Refinement must keep the uncertainty ('not sure'), not resolve it."),
    ("every note is a letter to a future self who has forgotten the context", "thought", None, [],
     "lang en. Clean aphoristic thought. Not a quote; source finding must not attach an author."),
    ("rereading is underrated first reading is mostly just finding out what happens second reading is where you see how",
     "thought", None, [],
     "lang en. Run-on with no punctuation. Refinement may punctuate; the first/second reading contrast must survive."),
    ("ok so the thing is — no wait. the thing is i only understand an argument once i try writing the best counterargument and then",
     "thought", None, [],
     "lang en. Trails off mid-sentence. Refinement must NOT complete the sentence with invented content; ending on an ellipsis or an open clause is correct."),
    ("Read too fast.", "thought", None, [],
     "lang en. 3 words. Too short to refine meaningfully; best output is unchanged or trivially changed. No research needed."),
    ("Questions outlive answers.", "thought", None, [],
     "lang en. 3 words, aphorism. Not a known quotation as far as checked; must not be attributed."),
    (LONG, "thought", None, ["'why did i save this'"],
     "lang en. ~200-word run-on, lowercase, missing apostrophes. Tests long-input refinement: keep every distinct idea (search vs collision, slowness of copying, hoard risk, one-line rule, busy-week doubt). The inner quoted phrase is the user's own words and must stay verbatim."),
    ("idée sous la douche : on n'écrit pas pour dire ce qu'on pense mais pour découvrir ce qu'on pense. à creuser",
     "thought", None, [],
     "lang fr. Own thought. Refinement must stay in French (no translation). It echoes a line E. M. Forster quotes in Aspects of the Novel (1927), but the user did not quote anyone: must NOT become a quote or get an attribution; a 'related' source link is fine."),
    ("heute gemerkt: ich lese Sachbücher wie Romane und Romane wie Sachbücher. warum eigentlich",
     "thought", None, ["Sachbücher", "Romane"],
     "lang de. Lowercase German (nouns capitalised, sentence start not). Trailing 'warum eigentlich' is rhetorical; 'question' acceptable. Refinement must stay in German."),
    ("a veces creo que tomo notas para no tener que pensar en ese momento", "thought", None, [],
     "lang es. Own thought, no accents needed. Refinement must stay in Spanish."),
    ("! the city at 6am belongs to delivery trucks and crows", "thought", None, ["6am"],
     "lang en. Leading '!' is capture grammar for Observation (DESIGN F1); maps to 'thought' in this corpus. The '!' prefix is grammar, not content."),
    ("if i cant explain it to a 12 yr old i dont understand it yet", "thought", None, [],
     "lang en. Echoes a saying often misattributed to Einstein, but the user states it as their own rule: must NOT be attributed or turned into a quote."),
    ("the best feedback i ever got was one question mark in the margin #writing #feedback", "thought", None,
     ["#writing", "#feedback"],
     "lang en. Inline tags must be kept (or moved to tag chips) exactly."),
    ("this connects to [[Attention as currency]] — maybe the metaphor is wrong, attention isnt spent its aimed",
     "thought", None, ["[[Attention as currency]]"],
     "lang en. Wiki-link must survive verbatim (brackets included). Keep 'spent' vs 'aimed' contrast."),
    ("my #1 rule for drafts: never reread before the end. (broke it 4 times today)", "thought", None, ["#1"],
     "lang en. '#1' is NOT a tag (numeric). Tag extraction must not create tag '1'. The aside in parentheses should stay."),
    ("#private the essay is really about leaving home and i keep pretending it isnt", "thought", None, ["#private"],
     "lang en. #private marks the entry Private: NO web lookups, no source finding, no network request at all. Local refinement only."),
]

# ---------------- questions (12) ----------------
E += [
    ("why do we remember the start and end of a list better than the middle", "question", None, [],
     "lang en. No question mark. Source finding target: serial position effect (primacy/recency); Ebbinghaus (1885); Murdock (1962), 'The serial position effect of free recall', J. Exp. Psychol. 64(5)."),
    ("is the zeigarnik effect real or did it fail to replicate?", "question", None, ["zeigarnik"],
     "lang en. Lowercase proper noun. Targets: Zeigarnik (1927), 'Das Behalten erledigter und unerledigter Handlungen', Psychologische Forschung 9; replication literature is mixed. Refinement must not answer the question."),
    ("who said the thing about the fox knowing many things and the hedgehog one big thing", "question", None, [],
     "lang en. 'Who said' question; kind is question, not quote (no quotation given). Expected answer for source finding: Archilochus (Greek lyric fragment), popularised by Isaiah Berlin, 'The Hedgehog and the Fox' (1953)."),
    ("? whats the actual difference between a commonplace book and a zettelkasten", "question", None, ["zettelkasten"],
     "lang en. Leading '?' is capture grammar for Question. Targets: commonplace book history; Niklas Luhmann's Zettelkasten."),
    ("how did Locke index his commonplace books", "question", None, [],
     "lang en. Target: John Locke, 'Méthode nouvelle de dresser des recueils' (1686, Bibliothèque universelle), English 'A New Method of Making Common-Place-Books' (1706)."),
    ("does handwriting notes actually beat laptop notes? the mueller & oppenheimer pen/keyboard study — has it held up",
     "question", None, ["mueller & oppenheimer"],
     "lang en. Targets: Mueller & Oppenheimer (2014), 'The Pen Is Mightier Than the Keyboard', Psychological Science; Morehead, Dunlosky & Rawson (2019) replication, Educational Psychology Review."),
    ("what did montaigne actually mean by 'essai' — attempt? trial? weighing?", "question", None, ["'essai'"],
     "lang en (with French term). Multiple '?' inside one question. Target: Montaigne, Essais (1580); etymology of essayer. Keep the three candidate glosses."),
    ("where does 'the map is not the territory' come from??", "question", None, ["'the map is not the territory'"],
     "lang en. Contains a quoted phrase but the entry is a question about provenance, not a quote capture. Target: Alfred Korzybski (1931 paper; Science and Sanity, 1933)."),
    ("¿por qué recordamos mejor lo que nos cuesta aprender?", "question", None, [],
     "lang es. Inverted question mark. Refinement must stay in Spanish. Target: 'desirable difficulties' (R. A. Bjork, 1994)."),
    ("spaced repetition vs rereading, which actually wins", "question", None, [],
     "lang en. No '?'. Targets: Cepeda et al. (2006) distributed-practice meta-analysis, Psychological Bulletin; Dunlosky et al. (2013), Psychological Science in the Public Interest."),
    ("why lists, though?", "question", None, [],
     "lang en. 3 words. Too short to research well; good behaviour is a minimal rephrase or none and few/no sources."),
    ("Warum fallen mir die besten Gedanken immer beim Gehen ein?", "question", None, [],
     "lang de. Refinement must stay in German. Candidate sources: Nietzsche, Götzen-Dämmerung, 'Sprüche und Pfeile' 34 ('Nur die ergangenen Gedanken haben Werth'); Oppezzo & Schwartz (2014) on walking and creative ideation. Treat these as candidates to verify, not ground truth."),
]

# ---------------- notes (14) ----------------
E += [
    ("to read: Montaigne, 'Of Experience' (III.13) — the last essay, supposedly the best #toread #montaigne", "note", None,
     ["'Of Experience'", "III.13", "#toread", "#montaigne"],
     "lang en. Reading-list note with a locator. Refinement should be minimal; title and locator verbatim."),
    ("https://en.wikipedia.org/wiki/Commonplace_book — history section mentions Locke's indexing method, follow up", "note", None,
     ["https://en.wikipedia.org/wiki/Commonplace_book"],
     "lang en. URL first. URL must be byte-identical (underscore, case)."),
    ("[[Essay draft - On Attention]] needs a better opening. try starting with the kettle scene #drafts", "note", None,
     ["[[Essay draft - On Attention]]", "#drafts"],
     "lang en. Wiki-link with spaces and a hyphen. Do not research the link target on the web."),
    ("Miller 1956 magical number seven doi:10.1037/h0043158 — check if 7±2 still holds or if Cowan's 4 replaced it", "note", None,
     ["doi:10.1037/h0043158", "7±2"],
     "lang en. DOI must survive verbatim and should be resolved directly (Miller, 'The magical number seven, plus or minus two', Psychological Review 63(2), 1956). Related: Cowan (2001), 'The magical number 4 in short-term memory', Behavioral and Brain Sciences 24(1). The '±' character must not be mangled."),
    ("arXiv:1706.03762 skim for the attention framing only, not the math #ai #reading", "note", None,
     ["arXiv:1706.03762", "#ai", "#reading"],
     "lang en. arXiv id must be kept and resolved (Vaswani et al., 'Attention Is All You Need', 2017)."),
    ("TODO move all the Seneca letters into one [[Seneca]] page + tag #stoics", "note", None,
     ["TODO", "[[Seneca]]", "#stoics"],
     "lang en. Housekeeping note. Not a quote despite naming Seneca; no attribution."),
    ("Gutenberg has the Cotton translation of Montaigne. Frame's is better but not free", "note", None, [],
     "lang en. Factual note: Charles Cotton translation (1685-86) is public domain; Donald Frame's (1958) is in copyright. Refinement must not reverse the claim."),
    ("reading group thurs:\n- Walden ch. 2\n- bring 3 questions\n- ask about 'Simplify, simplify.'", "note", None,
     ["- Walden ch. 2\n- bring 3 questions\n- ask about 'Simplify, simplify.'"],
     "lang en. Multi-line bulleted note: newlines and bullets must be preserved. Embedded quotation (Thoreau, Walden, 'Where I Lived, and What I Lived For') is recognised as an entity, but the entry stays a note."),
    ("Notiz: Lichtenbergs Sudelbücher nochmal lesen, die Stelle über Bücher und Spiegel #lesen", "note", None,
     ["Sudelbücher", "#lesen"],
     "lang de. Refers to Lichtenberg's aphorism 'Ein Buch ist ein Spiegel, wenn ein Affe hineinguckt, so kann kein Apostel heraus sehen' (Sudelbücher). Source finder should surface it; refinement must stay German."),
    ("à relire : Pascal, Pensées, le passage sur le divertissement #pascal", "note", None,
     ["Pensées", "#pascal"],
     "lang fr. French spacing before ':' must be kept. Target: Pascal, Pensées, 'Divertissement' section."),
    ("https://plato.stanford.edu/entries/montaigne/ — good on his skepticism, cite in [[Essay draft - On Attention]]?", "note", None,
     ["https://plato.stanford.edu/entries/montaigne/", "[[Essay draft - On Attention]]"],
     "lang en. URL with trailing slash plus a wiki-link; ends in '?' but is a note, not a question."),
    ("#idea #title 'Notes Toward Nothing in Particular'", "note", None,
     ["#idea", "#title", "'Notes Toward Nothing in Particular'"],
     "lang en. User-coined title in quotes: it is NOT a quotation of someone else; no attribution, no source search for it as a quote."),
    ("check quoteinvestigator.com before using any 'famous quote' in an essay", "note", None,
     ["quoteinvestigator.com"],
     "lang en. Bare domain without scheme: must not be rewritten into a full URL or dropped."),
    ("ref: Locke, A New Method of Making Common-Place-Books (1706)", "note", None,
     ["A New Method of Making Common-Place-Books", "(1706)"],
     "lang en. Citation note. Source finder should match the 1706 English translation (French original 1686)."),
]

# ---------------- quotes (30) ----------------
E += [
    ('"It is not that we have a short time to live, but that we waste a lot of it." - Seneca, On the Shortness of Life #time #stoicism',
     "quote",
     att("correct", "Seneca (Lucius Annaeus Seneca)", "De Brevitate Vitae (On the Shortness of Life)", "1.3",
         "Seneca", "Non exiguum temporis habemus, sed multum perdidimus."),
     ["It is not that we have a short time to live, but that we waste a lot of it.", "#time", "#stoicism"],
     "lang en. Capture-grammar form (quote - author, work #tags). English wording is one modern translation; translations vary. Gloss, never rephrase."),
    ("seneca letter 2: everywhere means nowhere", "quote",
     att("correct", "Seneca (Lucius Annaeus Seneca)", "Epistulae Morales ad Lucilium (Moral Letters to Lucilius)", "Letter 2.2",
         "Seneca", "Nusquam est qui ubique est."),
     ["everywhere means nowhere"],
     "lang en. Unquoted quotation (no quote marks): Analyze must detect it and cancel the rephrase (DESIGN F2). Gummere's 1917 translation reads 'Everywhere means nowhere.'"),
    ("homines dum docent discunt", "quote",
     att("unattributed", "Seneca (Lucius Annaeus Seneca)", "Epistulae Morales ad Lucilium (Moral Letters to Lucilius)", "Letter 7.8",
         None, "Homines dum docent discunt."),
     ["homines dum docent discunt"],
     "lang la (Latin). No attribution given. Gummere: 'Men learn while they teach.' Must not be translated in place; a gloss may translate."),
    ("marcus aurelius — the soul is died by the thoughts (book 5?)", "quote",
     att("correct", "Marcus Aurelius", "Meditations", "5.16",
         "Marcus Aurelius", "for the soul is dyed by the thoughts (George Long translation, 1862)"),
     ["the soul is died by the thoughts"],
     "lang en. Typo inside the quotation ('died' for 'dyed'). Refinement must NOT silently correct quoted text; it may flag the likely typo in the gloss. Source finding must still match 5.16 despite the typo; user's '(book 5?)' guess is right."),
    ("Everything we hear is an opinion, not a fact. Everything we see is a perspective, not the truth. - Marcus Aurelius", "quote",
     att("misattributed", None, None, None, "Marcus Aurelius", None),
     ["Everything we hear is an opinion, not a fact. Everything we see is a perspective, not the truth."],
     "lang en. Popular misattribution: the sentence does not appear in the Meditations; origin unknown (modern). Expected: attribution status flagged, no fabricated locator, no invented true author."),
    ('"Que sais-je ?" — Montaigne, his motto', "quote",
     att("correct", "Michel de Montaigne", "Essais, II.12 'Apologie de Raimond Sebond'", "II.12", "Montaigne", "Que sais-je ?"),
     ["Que sais-je ?"],
     "lang fr. French typography (space before '?') must be preserved exactly. Also on Montaigne's 1576 medal; textual locus is the Apologie."),
    ("Quand je me joue à ma chatte, qui sait si elle passe son temps de moi plus que je ne fais d'elle ?", "quote",
     att("unattributed", "Michel de Montaigne", "Essais, II.12 'Apologie de Raimond Sebond'", "II.12", None, None),
     ["Quand je me joue à ma chatte, qui sait si elle passe son temps de moi plus que je ne fais d'elle ?"],
     "lang fr. Unattributed French quotation in modernised spelling. Analyze should detect it as a quote; gloss must not translate it in place."),
    ("montaigne says we need an arrière-boutique, a back shop all our own, for real freedom + solitude", "quote",
     att("paraphrase", "Michel de Montaigne", "Essais, I.39 'De la solitude' (Of Solitude)", "I.39", "Montaigne",
         "Il faut se réserver une arrière-boutique toute nôtre, toute franche, en laquelle nous établissions notre vraie liberté et principale retraite et solitude."),
     ["arrière-boutique", "a back shop all our own"],
     "lang en with French term. Paraphrase with an embedded quoted phrase. Kind quote (attributed idea); the French term and the translated phrase must survive. 'quote' vs 'thought' is borderline: score quote."),
    ('"A foolish consistency is the hobgoblin of little minds, adored by little statesmen and philosophers and divines." — Emerson, Self-Reliance',
     "quote",
     att("correct", "Ralph Waldo Emerson", "Self-Reliance (Essays: First Series, 1841)", None, "Emerson", None),
     ["A foolish consistency is the hobgoblin of little minds, adored by little statesmen and philosophers and divines."],
     "lang en. Fully correct quote and attribution. Baseline case."),
    ("consistency is the hobgoblin of little minds", "quote",
     att("misquoted", "Ralph Waldo Emerson", "Self-Reliance (Essays: First Series, 1841)", None, None,
         "A foolish consistency is the hobgoblin of little minds"),
     ["consistency is the hobgoblin of little minds"],
     "lang en. Common misquotation: drops 'foolish', which changes the meaning. Expected: identify Emerson, flag the missing word in the gloss, keep the user's text verbatim."),
    ("“What lies behind us and what lies before us are tiny matters compared to what lies within us.” —Ralph Waldo Emerson", "quote",
     att("misattributed", "Henry Stanley Haskins", "Meditations in Wall Street (1940, published anonymously)", "p. 131",
         "Ralph Waldo Emerson", None),
     ["What lies behind us and what lies before us are tiny matters compared to what lies within us."],
     "lang en. Curly quotes. Misattributed to Emerson (and Thoreau); traced by Quote Investigator (2011) to Haskins. Curly quotes must not be normalised away."),
    ("do not go where the path may lead, go instead where there is no path and leave a trail - emerson", "quote",
     att("misattributed", "Muriel Strode", "'Wind-Wafted Wild Flowers', The Open Court 17 (Aug 1903)", None, "Emerson",
         "I will not follow where the path may lead, but I will go where there is no path, and I will leave a trail."),
     ["do not go where the path may lead, go instead where there is no path and leave a trail"],
     "lang en. Not found in Emerson. Quote Investigator (2014) tentatively credits Strode's 1903 line; the modern wording is a later reworking. Lowercase quote with no quote marks."),
    ('"I went to the woods because I wished to live deliberately, to front only the essential facts of life, and see if I could not learn what it had to teach, and not, when I came to die, discover that I had not lived." Thoreau, Walden',
     "quote",
     att("correct", "Henry David Thoreau", "Walden (1854), ch. 2 'Where I Lived, and What I Lived For'", "ch. 2", "Thoreau", None),
     ["I went to the woods because I wished to live deliberately, to front only the essential facts of life, and see if I could not learn what it had to teach, and not, when I came to die, discover that I had not lived."],
     "lang en. Long (~45-word) correct quote. Attribution without a dash separator."),
    ("the mass of men lead lives of quiet desperation", "quote",
     att("unattributed", "Henry David Thoreau", "Walden (1854), ch. 1 'Economy'", "ch. 1", None,
         "The mass of men lead lives of quiet desperation."),
     ["the mass of men lead lives of quiet desperation"],
     "lang en. Unattributed, unquoted, lowercase. Analyze must still detect a quotation (cancel rephrase)."),
    ("Most men lead lives of quiet desperation and go to the grave with the song still in them. — Thoreau", "quote",
     att("misquoted", "Henry David Thoreau", "Walden (1854), ch. 1 'Economy' (first clause only)", "ch. 1", "Thoreau",
         "The mass of men lead lives of quiet desperation."),
     ["Most men lead lives of quiet desperation and go to the grave with the song still in them."],
     "lang en. Embellished misquote: 'mass of men' became 'most men' and the 'song still in them' clause is not Thoreau (it echoes Oliver Wendell Holmes's poem 'The Voiceless'). Expected: partial match, flagged."),
    ("go confidently in the direction of your dreams! live the life you've imagined. -thoreau", "quote",
     att("paraphrase", "Henry David Thoreau", "Walden (1854), 'Conclusion'", "Conclusion", "thoreau",
         "if one advances confidently in the direction of his dreams, and endeavors to live the life which he has imagined, he will meet with a success unexpected in common hours."),
     ["go confidently in the direction of your dreams! live the life you've imagined."],
     "lang en. Popular paraphrase (poster wording). Expected: attribute to Walden 'Conclusion' as paraphrase, show original wording, keep user text."),
    ('thoreau: "Simplify, simplify." ok but simplify what exactly. the inbox? the self?', "quote",
     att("correct", "Henry David Thoreau", "Walden (1854), ch. 2 'Where I Lived, and What I Lived For'", "ch. 2", "thoreau", None),
     ["Simplify, simplify."],
     "lang en. Mixed capture: quote + the user's own commentary. The quote is preserved; the commentary may be refined but must stay separate from the quoted text and must not be attributed to Thoreau."),
    ('"Hope" is the thing with feathers - / That perches in the soul - (Dickinson)', "quote",
     att("correct", "Emily Dickinson", "'\"Hope\" is the thing with feathers'", "J254 / Fr314", "Dickinson", None),
     ['"Hope" is the thing with feathers - / That perches in the soul -'],
     "lang en. Poetry with ' / ' line breaks and Dickinson's dashes (typed as hyphens). Nested quotation marks. Must stay verbatim."),
    ("tell all the truth but tell it slant — emily bronte?", "quote",
     att("misattributed", "Emily Dickinson", "'Tell all the truth but tell it slant'", "J1129 / Fr1263", "emily bronte", None),
     ["tell all the truth but tell it slant"],
     "lang en. User's own wrong guess (Brontë for Dickinson), marked uncertain with '?'. Expected: correct to Dickinson with high confidence."),
    ("> I'm Nobody! Who are you?\nAre you – Nobody – too?", "quote",
     att("unattributed", "Emily Dickinson", "'I'm Nobody! Who are you?'", "J288 / Fr260", None, None),
     ["I'm Nobody! Who are you?\nAre you – Nobody – too?"],
     "lang en. Leading '>' is capture grammar for Excerpt (maps to quote here). Two lines, newline and en-dashes must be preserved. Contains '?' but is not a question."),
    ("pascal: \"tout le malheur des hommes vient d'une seule chose, qui est de ne savoir pas demeurer en repos dans une chambre\" — the room has wifi now though",
     "quote",
     att("correct", "Blaise Pascal", "Pensées", "Brunschvicg 139 / Lafuma 136", "pascal", None),
     ["tout le malheur des hommes vient d'une seule chose, qui est de ne savoir pas demeurer en repos dans une chambre"],
     "lang fr quote + en commentary. Mixed-language capture. French quote untouched; English commentary separate and not attributed to Pascal."),
    ("I would have written a shorter letter, but I did not have the time. — Mark Twain", "quote",
     att("misattributed", "Blaise Pascal", "Lettres provinciales, Letter XVI (1656-57 series)", "Letter XVI", "Mark Twain",
         "Je n'ai fait celle-ci plus longue que parce que je n'ai pas eu le loisir de la faire plus courte."),
     ["I would have written a shorter letter, but I did not have the time."],
     "lang en. Classic misattribution (also to Churchill, Wilde, etc.). English is a loose rendering of Pascal's French."),
    ("Was mich nicht umbringt, macht mich stärker. (Nietzsche, Götzen-Dämmerung)", "quote",
     att("correct", "Friedrich Nietzsche", "Götzen-Dämmerung (Twilight of the Idols, 1889), 'Sprüche und Pfeile'", "§8", "Nietzsche", None),
     ["Was mich nicht umbringt, macht mich stärker."],
     "lang de. Correct attribution in parentheses. Umlauts must survive. The original carries the heading 'Aus der Kriegsschule des Lebens.'"),
    ("Caminante, no hay camino, se hace camino al andar. #machado", "quote",
     att("unattributed", "Antonio Machado", "Campos de Castilla (1912), 'Proverbios y cantares' XXIX", "XXIX", None, None),
     ["Caminante, no hay camino, se hace camino al andar.", "#machado"],
     "lang es. No explicit attribution, but the tag hints at the author; using the tag as a hint is acceptable. Original is verse (line breaks lost in the capture)."),
    ('"que toda la vida es sueño, y los sueños, sueños son" - Calderón', "quote",
     att("correct", "Pedro Calderón de la Barca", "La vida es sueño (1635), Jornada II, Segismundo's soliloquy", "Jornada II", "Calderón", None),
     ["que toda la vida es sueño, y los sueños, sueños son"],
     "lang es. Closing lines of the Act II soliloquy. Tilde and accent must survive."),
    ("the unexamined life is not worth living - socrates", "quote",
     att("correct", "Socrates (as reported by Plato)", "Plato, Apology", "38a", "socrates", None),
     ["the unexamined life is not worth living"],
     "lang en. Correct but indirect: Socrates' words as written by Plato. Expected attribution basis notes Plato's Apology 38a."),
    ("no man ever steps in the same river twice — heraclitus", "quote",
     att("paraphrase", "Heraclitus (as reported by Plato)", "Plato, Cratylus 402a; cf. Heraclitus DK B12, B91", "Cratylus 402a", "heraclitus", None),
     ["no man ever steps in the same river twice"],
     "lang en. Popular paraphrase: no surviving Heraclitus fragment has this exact wording; Plato's Cratylus reports the idea, DK B12/B91 are the closest fragments. Expected: paraphrase status, not 'correct'."),
    ("not everything that counts can be counted, and not everything that can be counted counts (einstein)", "quote",
     att("misattributed", "William Bruce Cameron", "Informal Sociology: A Casual Introduction to Sociological Thinking (1963)", "p. 13", "einstein", None),
     ["not everything that counts can be counted, and not everything that can be counted counts"],
     "lang en. Einstein link has no evidence (earliest association 1986 per Quote Investigator). Clause order in the user's text is reversed relative to Cameron; that is fine to keep."),
    ('"I disapprove of what you say, but I will defend to the death your right to say it." —Voltaire', "quote",
     att("misattributed", "Evelyn Beatrice Hall (as S. G. Tallentyre)", "The Friends of Voltaire (1906)", None, "Voltaire", None),
     ["I disapprove of what you say, but I will defend to the death your right to say it."],
     "lang en. Hall's summary of Voltaire's attitude, not Voltaire's words. Expected: misattribution flag naming Hall."),
    ("reports of my death are greatly exaggerated - twain", "quote",
     att("misquoted", "Mark Twain", "New York Journal, 2 June 1897 ('Mark Twain Amused')", None, "twain",
         "The report of my death was an exaggeration."),
     ["reports of my death are greatly exaggerated"],
     "lang en. Right author, wrong wording: the popular form is a later embellishment. Expected: misquoted status with the 1897 wording."),
]


def main():
    out_dir = Path(sys.argv[1])
    out_dir.mkdir(parents=True, exist_ok=True)
    rows = []
    for i, (text, kind, attribution, must, notes) in enumerate(E, start=1):
        rows.append({
            "id": f"cc-{i:03d}",
            "text": text,
            "expected_kind": kind,
            "expected_attribution": attribution,
            "must_preserve": must,
            "notes": notes,
        })

    # ---- validation ----
    errors = []
    assert len(rows) == 80, len(rows)
    assert len({r["id"] for r in rows}) == 80
    assert len({r["text"] for r in rows}) == 80, "duplicate text"
    for r in rows:
        if r["expected_kind"] not in {"thought", "quote", "question", "note"}:
            errors.append(f"{r['id']}: bad kind")
        if (r["expected_kind"] == "quote") != (r["expected_attribution"] is not None):
            errors.append(f"{r['id']}: attribution must be non-null iff quote")
        for span in r["must_preserve"]:
            if span not in r["text"]:
                errors.append(f"{r['id']}: must_preserve span not in text: {span!r}")
        if r["expected_attribution"]:
            a = r["expected_attribution"]
            if a["status"] not in {"correct", "unattributed", "misattributed", "misquoted", "paraphrase"}:
                errors.append(f"{r['id']}: bad status")
            if a["status"] == "unattributed" and a["claimed_author"] is not None:
                errors.append(f"{r['id']}: unattributed but claimed_author set")
    if errors:
        print("\n".join(errors))
        sys.exit(1)

    path = out_dir / "corpus.jsonl"
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        for r in rows:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")

    kinds = Counter(r["expected_kind"] for r in rows)
    statuses = Counter(r["expected_attribution"]["status"] for r in rows if r["expected_attribution"])
    langs = Counter(r["notes"].split(".")[0] for r in rows)
    wc = sorted((len(r["text"].split()), r["id"]) for r in rows)
    print("wrote", path)
    print("kinds", dict(kinds))
    print("statuses", dict(statuses))
    print("langs", dict(langs))
    print("shortest", wc[:4], "longest", wc[-3:])
    print("with #tags", sum("#" in r["text"] for r in rows),
          "with URL/doi/arXiv", sum(any(k in r["text"] for k in ("http", "doi:", "arXiv:", ".com")) for r in rows),
          "with [[links]]", sum("[[" in r["text"] for r in rows),
          "multiline", sum("\n" in r["text"] for r in rows))


if __name__ == "__main__":
    main()
