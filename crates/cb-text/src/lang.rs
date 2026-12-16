//! Per-language word lists and rules: stopwords, contraction tables and light stemmers for the seven languages the
//! faithfulness gate supports (en, de, fr, es, it, pt, nl). Anything else falls back to English.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use crate::fold::strip_accents;

/// A supported language.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Lang {
    En,
    De,
    Fr,
    Es,
    It,
    Pt,
    Nl,
}

impl Lang {
    pub(crate) const ALL: [Lang; 7] = [
        Lang::En,
        Lang::De,
        Lang::Fr,
        Lang::Es,
        Lang::It,
        Lang::Pt,
        Lang::Nl,
    ];

    /// Resolves a language tag ("en", "en_US", "de-AT", "FR", "deu"); unknown tags fall back to English.
    pub(crate) fn from_tag(tag: &str) -> Lang {
        let primary = tag
            .trim()
            .split(['-', '_'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        match primary.as_str() {
            "de" | "deu" | "ger" => Lang::De,
            "fr" | "fra" | "fre" => Lang::Fr,
            "es" | "spa" => Lang::Es,
            "it" | "ita" => Lang::It,
            "pt" | "por" => Lang::Pt,
            "nl" | "nld" | "dut" => Lang::Nl,
            _ => Lang::En,
        }
    }

    fn index(self) -> usize {
        match self {
            Lang::En => 0,
            Lang::De => 1,
            Lang::Fr => 2,
            Lang::Es => 3,
            Lang::It => 4,
            Lang::Pt => 5,
            Lang::Nl => 6,
        }
    }

    pub(crate) fn stopwords(self) -> &'static [&'static str] {
        match self {
            Lang::En => EN_STOPWORDS,
            Lang::De => DE_STOPWORDS,
            Lang::Fr => FR_STOPWORDS,
            Lang::Es => ES_STOPWORDS,
            Lang::It => IT_STOPWORDS,
            Lang::Pt => PT_STOPWORDS,
            Lang::Nl => NL_STOPWORDS,
        }
    }

    /// The stopwords as a set (lowercase, ASCII apostrophes).
    pub(crate) fn stopword_set(self) -> &'static HashSet<&'static str> {
        &STOP_SETS[self.index()]
    }

    /// Whole-word contractions (lowercase key with ASCII apostrophes -> expansion).
    pub(crate) fn whole_words(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Lang::En => EN_WHOLE,
            Lang::De => DE_WHOLE,
            Lang::Fr => FR_WHOLE,
            Lang::Es => ES_WHOLE,
            Lang::It => IT_WHOLE,
            Lang::Pt => PT_WHOLE,
            Lang::Nl => NL_WHOLE,
        }
    }

    /// The whole-word expansion of a lowercase key with ASCII apostrophes. An identity entry (a lexicalized word such
    /// as "aujourd'hui") means "leave this word alone".
    pub(crate) fn whole_word(self, key: &str) -> Option<&'static str> {
        WHOLE_MAPS[self.index()].get(key).copied()
    }

    /// Whether some whole-word contraction has no apostrophe ("zum", "del"), so plain words must be looked up too.
    pub(crate) fn has_plain_whole_words(self) -> bool {
        matches!(self, Lang::De | Lang::Fr | Lang::Es | Lang::It | Lang::Pt)
    }

    /// Elided prefixes (lowercase, ending in an ASCII apostrophe -> expansion ending in a space), longest first.
    pub(crate) fn elisions(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Lang::Fr => FR_ELISIONS,
            Lang::It => IT_ELISIONS,
            Lang::Pt => PT_ELISIONS,
            Lang::En | Lang::De | Lang::Es | Lang::Nl => &[],
        }
    }

    /// Clitic suffixes (lowercase, starting with an ASCII apostrophe -> expansion starting with a space). A suffix
    /// with a non-empty stem list applies only to those stems.
    pub(crate) fn clitics(self) -> &'static [Clitic] {
        match self {
            Lang::En => EN_CLITICS,
            Lang::De => DE_CLITICS,
            Lang::Fr | Lang::Es | Lang::It | Lang::Pt | Lang::Nl => &[],
        }
    }

    /// Light stemming of one lowercase word.
    pub(crate) fn stem(self, word: &str) -> String {
        match self {
            Lang::En => stem_en(word),
            Lang::De => stem_de(word),
            Lang::Fr => stem_fr(word),
            Lang::Es => stem_es(word),
            Lang::It => stem_it(word),
            Lang::Pt => stem_pt(word),
            Lang::Nl => stem_nl(word),
        }
    }
}

/// A clitic suffix rule ("n't" -> " not").
pub(crate) struct Clitic {
    pub(crate) suffix: &'static str,
    pub(crate) expansion: &'static str,
    /// When non-empty, the rule applies only when the stem (lowercase) is one of these.
    pub(crate) stems: &'static [&'static str],
}

static STOP_SETS: LazyLock<[HashSet<&'static str>; 7]> =
    LazyLock::new(|| Lang::ALL.map(|l| l.stopwords().iter().copied().collect()));

static WHOLE_MAPS: LazyLock<[HashMap<&'static str, &'static str>; 7]> =
    LazyLock::new(|| Lang::ALL.map(|l| l.whole_words().iter().copied().collect()));

// ---------------------------------------------------------------------------------------------------------------
// Stopwords
// ---------------------------------------------------------------------------------------------------------------

static EN_STOPWORDS: &[&str] = &[
    "a",
    "about",
    "above",
    "after",
    "again",
    "against",
    "all",
    "also",
    "am",
    "an",
    "and",
    "any",
    "are",
    "aren't",
    "as",
    "at",
    "be",
    "because",
    "been",
    "before",
    "being",
    "below",
    "between",
    "both",
    "but",
    "by",
    "can",
    "can't",
    "cannot",
    "could",
    "couldn't",
    "did",
    "didn't",
    "do",
    "does",
    "doesn't",
    "doing",
    "don't",
    "down",
    "during",
    "each",
    "even",
    "ever",
    "every",
    "few",
    "for",
    "from",
    "further",
    "had",
    "hadn't",
    "has",
    "hasn't",
    "have",
    "haven't",
    "having",
    "he",
    "he'd",
    "he'll",
    "he's",
    "her",
    "here",
    "here's",
    "hers",
    "herself",
    "him",
    "himself",
    "his",
    "how",
    "how's",
    "i",
    "i'd",
    "i'll",
    "i'm",
    "i've",
    "if",
    "in",
    "into",
    "is",
    "isn't",
    "it",
    "it's",
    "its",
    "itself",
    "just",
    "let's",
    "may",
    "me",
    "might",
    "more",
    "most",
    "must",
    "mustn't",
    "my",
    "myself",
    "no",
    "nor",
    "not",
    "now",
    "of",
    "off",
    "on",
    "once",
    "only",
    "or",
    "other",
    "ought",
    "our",
    "ours",
    "ourselves",
    "out",
    "over",
    "own",
    "same",
    "shall",
    "shan't",
    "she",
    "she'd",
    "she'll",
    "she's",
    "should",
    "shouldn't",
    "so",
    "some",
    "such",
    "than",
    "that",
    "that's",
    "the",
    "their",
    "theirs",
    "them",
    "themselves",
    "then",
    "there",
    "there's",
    "these",
    "they",
    "they'd",
    "they'll",
    "they're",
    "they've",
    "this",
    "those",
    "through",
    "to",
    "too",
    "under",
    "until",
    "up",
    "upon",
    "us",
    "very",
    "was",
    "wasn't",
    "we",
    "we'd",
    "we'll",
    "we're",
    "we've",
    "were",
    "weren't",
    "what",
    "what's",
    "when",
    "when's",
    "where",
    "where's",
    "which",
    "while",
    "who",
    "who's",
    "whom",
    "why",
    "why's",
    "will",
    "with",
    "won't",
    "would",
    "wouldn't",
    "yet",
    "you",
    "you'd",
    "you'll",
    "you're",
    "you've",
    "your",
    "yours",
    "yourself",
    "yourselves",
];

static DE_STOPWORDS: &[&str] = &[
    "aber", "alle", "allem", "allen", "aller", "alles", "als", "also", "am", "an", "ander",
    "andere", "anderem", "anderen", "anderer", "anderes", "auch", "auf", "aus", "bei", "beim",
    "bin", "bis", "bist", "da", "damit", "dann", "das", "dass", "daß", "dazu", "dein", "deine",
    "deinem", "deinen", "deiner", "dem", "den", "denn", "der", "derer", "des", "dessen", "dich",
    "die", "dies", "diese", "diesem", "diesen", "dieser", "dieses", "dir", "doch", "dort", "du",
    "durch", "ein", "eine", "einem", "einen", "einer", "eines", "einige", "einigem", "einigen",
    "einiger", "einiges", "einmal", "er", "es", "etwas", "euch", "euer", "eure", "eurem", "euren",
    "eurer", "für", "gegen", "gewesen", "hab", "habe", "haben", "hat", "hatte", "hatten", "hier",
    "hin", "hinter", "ich", "ihm", "ihn", "ihnen", "ihr", "ihre", "ihrem", "ihren", "ihrer", "im",
    "in", "indem", "ins", "ist", "jede", "jedem", "jeden", "jeder", "jedes", "jene", "jenem",
    "jenen", "jener", "jenes", "jetzt", "kann", "kein", "keine", "keinem", "keinen", "keiner",
    "man", "manche", "mein", "meine", "meinem", "meinen", "meiner", "mich", "mir", "mit", "muss",
    "musste", "nach", "nicht", "nichts", "noch", "nun", "nur", "ob", "oder", "ohne", "sehr",
    "sein", "seine", "seinem", "seinen", "seiner", "selbst", "sich", "sie", "sind", "so", "solche",
    "soll", "sollte", "sondern", "sonst", "über", "um", "und", "uns", "unser", "unsere", "unter",
    "viel", "vom", "von", "vor", "war", "waren", "warst", "was", "weil", "weiter", "welche",
    "welchem", "welchen", "welcher", "welches", "wenn", "werde", "werden", "wie", "wieder", "will",
    "wir", "wird", "wirst", "wo", "wollen", "wollte", "würde", "würden", "zu", "zum", "zur",
    "zwar", "zwischen",
];

static FR_STOPWORDS: &[&str] = &[
    "à", "ai", "aie", "ainsi", "alors", "as", "au", "aura", "aurai", "auraient", "aurais",
    "aurait", "aux", "avaient", "avais", "avait", "avec", "avez", "aviez", "avions", "avons",
    "ayant", "c", "ça", "ce", "ceci", "cela", "ces", "cet", "cette", "comme", "d", "dans", "de",
    "des", "donc", "du", "elle", "elles", "en", "encore", "es", "est", "et", "étaient", "étais",
    "était", "étant", "été", "êtes", "étiez", "étions", "eu", "eux", "fut", "ici", "il", "ils",
    "j", "je", "l", "la", "le", "les", "leur", "leurs", "lui", "m", "ma", "mais", "me", "même",
    "mes", "moi", "mon", "n", "ne", "non", "nos", "notre", "nous", "on", "ont", "ou", "où", "par",
    "pas", "plus", "pour", "qu", "quand", "que", "quel", "quelle", "quelles", "quels", "qui", "s",
    "sa", "sans", "se", "sera", "serait", "ses", "si", "soi", "sommes", "son", "sont", "suis",
    "sur", "t", "ta", "te", "tes", "toi", "ton", "tous", "tout", "toute", "toutes", "très", "tu",
    "un", "une", "vos", "votre", "vous", "y",
];

static ES_STOPWORDS: &[&str] = &[
    "a", "al", "algo", "algunas", "algunos", "ante", "antes", "como", "con", "contra", "cual",
    "cuando", "de", "del", "desde", "donde", "durante", "e", "el", "él", "ella", "ellas", "ellos",
    "en", "entre", "era", "eran", "eras", "eres", "es", "esa", "esas", "ese", "eso", "esos",
    "esta", "está", "estaba", "están", "estar", "estas", "este", "esto", "estos", "estoy", "fue",
    "fueron", "ha", "había", "han", "has", "hasta", "hay", "he", "hemos", "la", "las", "le", "les",
    "lo", "los", "me", "mi", "mí", "mis", "mucho", "muchos", "muy", "más", "nada", "ni", "no",
    "nos", "nosotras", "nosotros", "nuestra", "nuestro", "o", "os", "otra", "otras", "otro",
    "otros", "para", "pero", "poco", "por", "porque", "que", "qué", "quien", "quienes", "se",
    "sea", "ser", "si", "sí", "sido", "sin", "sobre", "sois", "somos", "son", "soy", "su", "sus",
    "también", "tanto", "te", "tener", "tengo", "ti", "tiene", "tienen", "todo", "todos", "tu",
    "tú", "tus", "un", "una", "uno", "unos", "vosotras", "vosotros", "vuestra", "vuestro", "y",
    "ya", "yo",
];

static IT_STOPWORDS: &[&str] = &[
    "a", "abbiamo", "ad", "agli", "ai", "al", "alla", "alle", "allo", "anche", "ancora", "avere",
    "avete", "c", "che", "chi", "ci", "coi", "col", "come", "con", "contro", "cui", "da", "dagli",
    "dai", "dal", "dalla", "dalle", "dallo", "degli", "dei", "del", "della", "delle", "dello",
    "di", "dove", "e", "è", "ed", "era", "erano", "essere", "fu", "gli", "ha", "hai", "hanno",
    "ho", "i", "il", "in", "io", "l", "la", "le", "lei", "li", "lo", "loro", "lui", "ma", "mi",
    "mia", "mie", "miei", "mio", "molto", "ne", "negli", "nei", "nel", "nella", "nelle", "nello",
    "noi", "non", "nostra", "nostre", "nostri", "nostro", "o", "per", "perché", "più", "poi",
    "quale", "quanto", "quella", "quelle", "quelli", "quello", "questa", "queste", "questi",
    "questo", "se", "sei", "sempre", "si", "siamo", "siete", "solo", "sono", "stata", "stato",
    "su", "sua", "sue", "sugli", "sui", "sul", "sulla", "sulle", "sullo", "suo", "suoi", "ti",
    "tra", "tu", "tua", "tue", "tuo", "tuoi", "tutti", "tutto", "un", "una", "uno", "vi", "voi",
    "vostra", "vostre", "vostri", "vostro",
];

static PT_STOPWORDS: &[&str] = &[
    "a", "à", "ao", "aos", "aquela", "aquelas", "aquele", "aqueles", "aquilo", "as", "às", "até",
    "com", "como", "da", "das", "de", "dela", "delas", "dele", "deles", "depois", "do", "dos", "e",
    "é", "ela", "elas", "ele", "eles", "em", "entre", "era", "essa", "essas", "esse", "esses",
    "esta", "está", "estão", "estas", "este", "estes", "estou", "eu", "foi", "foram", "há", "isso",
    "isto", "já", "lhe", "lhes", "mais", "mas", "me", "mesmo", "meu", "meus", "minha", "minhas",
    "muito", "na", "não", "nas", "nem", "no", "nos", "nós", "nossa", "nossas", "nosso", "nossos",
    "num", "numa", "o", "os", "ou", "para", "pela", "pelas", "pelo", "pelos", "por", "qual",
    "quando", "que", "quem", "se", "sem", "ser", "seu", "seus", "só", "sobre", "sou", "sua",
    "suas", "também", "te", "tem", "têm", "ter", "teu", "tinha", "tu", "tua", "um", "uma", "você",
    "vocês",
];

static NL_STOPWORDS: &[&str] = &[
    "aan", "al", "alles", "als", "altijd", "andere", "ben", "bij", "daar", "dan", "dat", "de",
    "der", "deze", "die", "dit", "doch", "doen", "door", "dus", "een", "eens", "en", "er", "ge",
    "geen", "geweest", "haar", "had", "heb", "hebben", "heeft", "hem", "het", "hier", "hij", "hoe",
    "hun", "iemand", "iets", "ik", "in", "is", "ja", "je", "jij", "jullie", "kan", "kon", "kunnen",
    "maar", "me", "meer", "men", "met", "mij", "mijn", "moet", "na", "naar", "niet", "niets",
    "nog", "nu", "of", "om", "omdat", "ons", "onze", "ook", "op", "over", "reeds", "te", "tegen",
    "toch", "toen", "tot", "u", "uit", "uw", "van", "veel", "voor", "waar", "want", "waren", "was",
    "wat", "we", "wel", "werd", "wezen", "wie", "wij", "wil", "worden", "wordt", "zal", "ze",
    "zelf", "zich", "zij", "zijn", "zo", "zonder", "zou",
];

// ---------------------------------------------------------------------------------------------------------------
// Contractions
// ---------------------------------------------------------------------------------------------------------------

static EN_WHOLE: &[(&str, &str)] = &[
    ("can't", "cannot"),
    ("won't", "will not"),
    ("shan't", "shall not"),
    ("ain't", "is not"),
    ("let's", "let us"),
    ("y'all", "you all"),
    ("ma'am", "madam"),
    ("'tis", "it is"),
    ("'twas", "it was"),
    ("'em", "them"),
    ("'cause", "because"),
];

static EN_CLITICS: &[Clitic] = &[
    Clitic {
        suffix: "n't",
        expansion: " not",
        stems: &[],
    },
    Clitic {
        suffix: "'re",
        expansion: " are",
        stems: &[],
    },
    Clitic {
        suffix: "'ve",
        expansion: " have",
        stems: &[],
    },
    Clitic {
        suffix: "'ll",
        expansion: " will",
        stems: &[],
    },
    Clitic {
        suffix: "'m",
        expansion: " am",
        stems: &["i"],
    },
    Clitic {
        suffix: "'d",
        expansion: " would",
        stems: &[
            "i", "you", "he", "she", "it", "we", "they", "that", "who", "there", "what", "where",
            "how",
        ],
    },
    Clitic {
        suffix: "'s",
        expansion: " is",
        stems: &[
            "it",
            "he",
            "she",
            "that",
            "what",
            "where",
            "who",
            "there",
            "here",
            "how",
            "when",
            "why",
            "this",
            "everyone",
            "everything",
            "nobody",
            "someone",
            "something",
            "nothing",
        ],
    },
];

static DE_WHOLE: &[(&str, &str)] = &[
    ("zum", "zu dem"),
    ("zur", "zu der"),
    ("im", "in dem"),
    ("ins", "in das"),
    ("am", "an dem"),
    ("ans", "an das"),
    ("vom", "von dem"),
    ("beim", "bei dem"),
    ("aufs", "auf das"),
    ("durchs", "durch das"),
    ("fürs", "für das"),
    ("ums", "um das"),
    ("übers", "über das"),
    ("unters", "unter das"),
    ("vors", "vor das"),
    ("hinters", "hinter das"),
];

static DE_CLITICS: &[Clitic] = &[Clitic {
    suffix: "'s",
    expansion: " es",
    stems: &[],
}];

static FR_WHOLE: &[(&str, &str)] = &[
    ("au", "à le"),
    ("aux", "à les"),
    ("du", "de le"),
    ("s'il", "si il"),
    ("s'ils", "si ils"),
    // Lexicalized words that look like elisions stay as they are.
    ("aujourd'hui", "aujourd'hui"),
    ("quelqu'un", "quelqu'un"),
    ("quelqu'une", "quelqu'une"),
    ("presqu'île", "presqu'île"),
    ("prud'homme", "prud'homme"),
];

static FR_ELISIONS: &[(&str, &str)] = &[
    ("lorsqu'", "lorsque "),
    ("puisqu'", "puisque "),
    ("quoiqu'", "quoique "),
    ("jusqu'", "jusque "),
    ("qu'", "que "),
    ("n'", "ne "),
    ("j'", "je "),
    ("c'", "ce "),
    ("ç'", "ça "),
    ("d'", "de "),
    ("l'", "le "),
    ("m'", "me "),
    ("t'", "te "),
    ("s'", "se "),
];

static ES_WHOLE: &[(&str, &str)] = &[("al", "a el"), ("del", "de el")];

static IT_WHOLE: &[(&str, &str)] = &[
    ("po'", "poco"),
    ("del", "di il"),
    ("dello", "di lo"),
    ("della", "di la"),
    ("dei", "di i"),
    ("degli", "di gli"),
    ("delle", "di le"),
    ("al", "a il"),
    ("allo", "a lo"),
    ("alla", "a la"),
    ("ai", "a i"),
    ("agli", "a gli"),
    ("alle", "a le"),
    ("dal", "da il"),
    ("dallo", "da lo"),
    ("dalla", "da la"),
    ("dai", "da i"),
    ("dagli", "da gli"),
    ("dalle", "da le"),
    ("nel", "in il"),
    ("nello", "in lo"),
    ("nella", "in la"),
    ("nei", "in i"),
    ("negli", "in gli"),
    ("nelle", "in le"),
    ("sul", "su il"),
    ("sullo", "su lo"),
    ("sulla", "su la"),
    ("sui", "su i"),
    ("sugli", "su gli"),
    ("sulle", "su le"),
    ("col", "con il"),
    ("coi", "con i"),
];

static IT_ELISIONS: &[(&str, &str)] = &[
    ("qualcos'", "qualcosa "),
    ("nessun'", "nessuna "),
    ("quest'", "questo "),
    ("quell'", "quello "),
    ("dell'", "di lo "),
    ("dall'", "da lo "),
    ("nell'", "in lo "),
    ("sull'", "su lo "),
    ("all'", "a lo "),
    ("anch'", "anche "),
    ("bell'", "bello "),
    ("sant'", "santo "),
    ("com'", "come "),
    ("dov'", "dove "),
    ("cos'", "cosa "),
    ("un'", "una "),
    ("l'", "lo "),
    ("c'", "ci "),
    ("d'", "di "),
    ("m'", "mi "),
    ("t'", "ti "),
    ("s'", "si "),
    ("v'", "vi "),
    ("n'", "ne "),
];

static PT_WHOLE: &[(&str, &str)] = &[
    ("do", "de o"),
    ("da", "de a"),
    ("dos", "de os"),
    ("das", "de as"),
    ("no", "em o"),
    ("na", "em a"),
    ("nas", "em as"),
    ("ao", "a o"),
    ("aos", "a os"),
    ("à", "a a"),
    ("às", "a as"),
    ("pelo", "por o"),
    ("pela", "por a"),
    ("pelos", "por os"),
    ("pelas", "por as"),
    ("num", "em um"),
    ("numa", "em uma"),
    ("nuns", "em uns"),
    ("numas", "em umas"),
    ("dum", "de um"),
    ("duma", "de uma"),
    ("dele", "de ele"),
    ("dela", "de ela"),
    ("deles", "de eles"),
    ("delas", "de elas"),
    ("deste", "de este"),
    ("desta", "de esta"),
    ("destes", "de estes"),
    ("destas", "de estas"),
    ("desse", "de esse"),
    ("dessa", "de essa"),
    ("desses", "de esses"),
    ("dessas", "de essas"),
    ("disto", "de isto"),
    ("disso", "de isso"),
    ("daquele", "de aquele"),
    ("daquela", "de aquela"),
    ("daqueles", "de aqueles"),
    ("daquelas", "de aquelas"),
    ("daquilo", "de aquilo"),
    ("neste", "em este"),
    ("nesta", "em esta"),
    ("nestes", "em estes"),
    ("nestas", "em estas"),
    ("nesse", "em esse"),
    ("nessa", "em essa"),
    ("nesses", "em esses"),
    ("nessas", "em essas"),
    ("nisto", "em isto"),
    ("nisso", "em isso"),
    ("naquele", "em aquele"),
    ("naquela", "em aquela"),
    ("naqueles", "em aqueles"),
    ("naquelas", "em aquelas"),
    ("naquilo", "em aquilo"),
    ("àquele", "a aquele"),
    ("àquela", "a aquela"),
    ("àquilo", "a aquilo"),
];

static PT_ELISIONS: &[(&str, &str)] = &[("d'", "de ")];

static NL_WHOLE: &[(&str, &str)] = &[
    ("'t", "het"),
    ("'n", "een"),
    ("'k", "ik"),
    ("'m", "hem"),
    ("'s", "des"),
    ("z'n", "zijn"),
    ("m'n", "mijn"),
    ("d'r", "haar"),
    ("zo'n", "zo een"),
    ("da's", "dat is"),
];

// ---------------------------------------------------------------------------------------------------------------
// Light stemmers (each keeps a minimum stem length, so short words pass through unchanged)
// ---------------------------------------------------------------------------------------------------------------

fn chars_of(word: &str) -> Vec<char> {
    word.chars().collect()
}

fn ends(s: &[char], suffix: &str) -> bool {
    let suffix: Vec<char> = suffix.chars().collect();
    s.len() >= suffix.len() && s[s.len() - suffix.len()..] == suffix[..]
}

fn cut(s: &[char], n: usize) -> String {
    s[..s.len().saturating_sub(n)].iter().collect()
}

/// English: possessive removal plus Harman's S-stemmer (plural only).
fn stem_en(word: &str) -> String {
    let w = word.strip_suffix("'s").unwrap_or(word);
    let s = chars_of(w);
    if s.len() > 3 && ends(&s, "ies") && !ends(&s, "eies") && !ends(&s, "aies") {
        return format!("{}y", cut(&s, 3));
    }
    if s.len() > 3 && ends(&s, "es") && !ends(&s, "aes") && !ends(&s, "ees") && !ends(&s, "oes") {
        return cut(&s, 1);
    }
    if s.len() > 2 && ends(&s, "s") && !ends(&s, "us") && !ends(&s, "ss") {
        return cut(&s, 1);
    }
    w.to_owned()
}

/// German: Savoy's light stemmer (as in Lucene's GermanLightStemmer), umlauts folded.
fn stem_de(word: &str) -> String {
    let s: Vec<char> = word
        .chars()
        .map(|c| match c {
            'ä' | 'à' | 'á' | 'â' => 'a',
            'ö' | 'ò' | 'ó' | 'ô' => 'o',
            'ï' | 'ì' | 'í' | 'î' => 'i',
            'ü' | 'ù' | 'ú' | 'û' => 'u',
            _ => c,
        })
        .collect();
    let st_ending =
        |c: char| matches!(c, 'b' | 'd' | 'f' | 'g' | 'h' | 'k' | 'l' | 'm' | 'n' | 't');
    let mut len = s.len();
    // Step 1.
    if len > 5 && ends(&s[..len], "ern") {
        len -= 3;
    } else if len > 4 && ["em", "en", "er", "es"].iter().any(|x| ends(&s[..len], x)) {
        len -= 2;
    } else if len > 3 && (s[len - 1] == 'e' || (s[len - 1] == 's' && st_ending(s[len - 2]))) {
        len -= 1;
    }
    // Step 2.
    if len > 5 && ends(&s[..len], "est") {
        len -= 3;
    } else if len > 4
        && (["er", "en"].iter().any(|x| ends(&s[..len], x))
            || (ends(&s[..len], "st") && st_ending(s[len - 3])))
    {
        len -= 2;
    }
    s[..len].iter().collect()
}

/// French: plural and feminine endings, accents folded.
fn stem_fr(word: &str) -> String {
    let s = chars_of(&strip_accents(word));
    if s.len() > 5 && ends(&s, "aux") {
        return format!("{}al", cut(&s, 3));
    }
    let mut len = s.len();
    if len > 3 && matches!(s[len - 1], 's' | 'x') {
        len -= 1;
    }
    if len > 4 && s[len - 1] == 'e' {
        len -= 1;
    }
    s[..len].iter().collect()
}

/// Spanish: Savoy's light stemmer (as in Lucene's SpanishLightStemmer).
fn stem_es(word: &str) -> String {
    let mut s = chars_of(&strip_accents(word));
    let len = s.len();
    if len < 5 {
        return s.into_iter().collect();
    }
    match s[len - 1] {
        'o' | 'a' | 'e' => s.truncate(len - 1),
        's' => {
            if ends(&s, "eses") {
                s.truncate(len - 2);
            } else if ends(&s, "ces") {
                s[len - 3] = 'z';
                s.truncate(len - 2);
            } else if matches!(s[len - 2], 'o' | 'a' | 'e') {
                s.truncate(len - 2);
            }
        }
        _ => {}
    }
    s.into_iter().collect()
}

/// Italian: Savoy's light stemmer (as in Lucene's ItalianLightStemmer).
fn stem_it(word: &str) -> String {
    let s = chars_of(&strip_accents(word));
    let len = s.len();
    if len < 6 {
        return s.into_iter().collect();
    }
    let prev = s[len - 2];
    let n = match s[len - 1] {
        'e' if matches!(prev, 'i' | 'h') => 2,
        'i' if matches!(prev, 'h' | 'i') => 2,
        'a' | 'o' if prev == 'i' => 2,
        'e' | 'i' | 'a' | 'o' => 1,
        _ => 0,
    };
    cut(&s, n)
}

/// Portuguese: plural endings, then a final vowel, accents folded.
fn stem_pt(word: &str) -> String {
    let lower = word;
    let s = chars_of(lower);
    if s.len() < 4 {
        return lower.to_owned();
    }
    let base: String = if ends(&s, "ões") || ends(&s, "ães") {
        format!("{}ão", cut(&s, 3))
    } else if s.len() > 4 && ends(&s, "ns") {
        format!("{}m", cut(&s, 2))
    } else if s.len() > 4 && ends(&s, "ais") {
        format!("{}al", cut(&s, 3))
    } else if s.len() > 4 && ends(&s, "éis") {
        format!("{}el", cut(&s, 3))
    } else if s.len() > 4 && ends(&s, "óis") {
        format!("{}ol", cut(&s, 3))
    } else if s.len() > 4 && ends(&s, "es") && matches!(s[s.len() - 3], 'r' | 's' | 'z') {
        cut(&s, 2)
    } else if ends(&s, "s") {
        cut(&s, 1)
    } else {
        lower.to_owned()
    };
    let b = chars_of(&strip_accents(&base));
    if b.len() > 4 && matches!(b[b.len() - 1], 'a' | 'o' | 'e') {
        cut(&b, 1)
    } else {
        b.into_iter().collect()
    }
}

/// Dutch: plural `'s`, `-en` (undoubling a final double consonant), `-s` and a final `-e`.
fn stem_nl(word: &str) -> String {
    let word = word.strip_suffix("'s").unwrap_or(word);
    let s = chars_of(&strip_accents(word));
    let len = s.len();
    if len > 5 && ends(&s, "en") {
        let mut t: Vec<char> = s[..len - 2].to_vec();
        let n = t.len();
        if n >= 2 && t[n - 1] == t[n - 2] && !matches!(t[n - 1], 'a' | 'e' | 'i' | 'o' | 'u') {
            t.pop();
        }
        return t.into_iter().collect();
    }
    if len > 4 && s[len - 1] == 's' && s[len - 2] != 's' {
        return cut(&s, 1);
    }
    if len > 4 && s[len - 1] == 'e' {
        return cut(&s, 1);
    }
    s.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_tag_resolves_primary_subtags() {
        assert_eq!(Lang::from_tag("en_US"), Lang::En);
        assert_eq!(Lang::from_tag("de-AT"), Lang::De);
        assert_eq!(Lang::from_tag("FR"), Lang::Fr);
        assert_eq!(Lang::from_tag("pt_BR"), Lang::Pt);
        assert_eq!(Lang::from_tag("nld"), Lang::Nl);
        assert_eq!(Lang::from_tag("la"), Lang::En);
        assert_eq!(Lang::from_tag(""), Lang::En);
    }

    #[test]
    fn stopword_lists_are_lowercase_and_unique() {
        for lang in Lang::ALL {
            let list = lang.stopwords();
            let set: HashSet<_> = list.iter().collect();
            assert_eq!(set.len(), list.len(), "{lang:?} has duplicates");
            for w in list {
                assert_eq!(*w, w.to_lowercase(), "{lang:?}: {w}");
                assert!(
                    !w.contains('\u{2019}'),
                    "{lang:?}: {w} uses a typographic apostrophe"
                );
            }
            assert!(list.len() >= 90, "{lang:?} list is too short");
        }
    }

    #[test]
    fn contraction_tables_are_lowercase_with_ascii_apostrophes() {
        for lang in Lang::ALL {
            for (k, _) in lang.whole_words().iter().chain(lang.elisions()) {
                assert_eq!(*k, k.to_lowercase());
                assert!(!k.contains('\u{2019}'));
            }
            for (k, v) in lang.elisions() {
                assert!(k.ends_with('\''), "{k}");
                assert!(v.ends_with(' '), "{v}");
            }
            for c in lang.clitics() {
                assert!(c.suffix.contains('\''));
                assert!(c.expansion.starts_with(' '));
            }
        }
    }

    #[test]
    fn plain_whole_words_flag_matches_tables() {
        for lang in Lang::ALL {
            let plain = lang.whole_words().iter().any(|(k, _)| !k.contains('\''));
            assert_eq!(lang.has_plain_whole_words(), plain, "{lang:?}");
            for (k, v) in lang.whole_words() {
                assert_eq!(lang.whole_word(k), Some(*v));
            }
        }
    }

    #[test]
    fn light_stemmers() {
        let cases: &[(Lang, &str, &str)] = &[
            (Lang::En, "libraries", "library"),
            (Lang::En, "books", "book"),
            (Lang::En, "glass", "glass"),
            (Lang::En, "seneca's", "seneca"),
            (Lang::En, "status", "status"),
            (Lang::De, "häuser", "haus"),
            (Lang::De, "büchern", "buch"),
            (Lang::Fr, "chevaux", "cheval"),
            (Lang::Fr, "idées", "idee"),
            (Lang::Fr, "idée", "idee"),
            (Lang::Es, "canciones", "cancion"),
            (Lang::Es, "luces", "luz"),
            (Lang::It, "pensieri", "pensier"),
            (Lang::It, "pensiero", "pensier"),
            (Lang::It, "libri", "libri"),
            (Lang::Pt, "canções", "canca"),
            (Lang::Pt, "canção", "canca"),
            (Lang::Pt, "animais", "animal"),
            (Lang::Pt, "flores", "flor"),
            (Lang::Nl, "boeken", "boek"),
            (Lang::Nl, "katten", "kat"),
            (Lang::Nl, "auto's", "auto"),
        ];
        for (lang, word, want) in cases {
            assert_eq!(lang.stem(word), *want, "{lang:?} {word}");
        }
    }
}
