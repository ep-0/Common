//! Small EPUBs written here, for trials and tests of what reads them: two books of Plato's *Republic* in Benjamin
//! Jowett's translation (an EPUB 3 book, with `nav.xhtml`), the opening of Aristotle's *Nicomachean Ethics* in W. D.
//! Ross's (an older EPUB 2 book, with `toc.ncx`), and books with what can go wrong. All the words are in the public
//! domain.

use std::io::{Cursor, Write as _};

use zip::CompressionMethod;
use zip::write::SimpleFileOptions;

/// The first words of the *Republic*.
pub const PIRAEUS: &str = "I went down yesterday to the Piraeus with Glaucon the son of Ariston, that I might offer up my \
prayer to the goddess; and also because I wanted to see in what manner they would celebrate the festival, which was a new \
thing.";
/// The first words of its seventh book.
pub const CAVE: &str = "And now, I said, let me show in a figure how far our nature is enlightened or unenlightened:\u{2014}Behold! \
human beings living in an underground den, which has a mouth open towards the light and reaching all along the den; here \
they have been from their childhood, and have their legs and necks chained so that they cannot move, and can only see \
before them, being prevented by the chains from turning round their heads.";
const FIRE: &str = "Above and behind them a fire is blazing at a distance, and between the fire and the prisoners there is a \
raised way; and you will see, if you look, a low wall built along the way, like the screen which marionette players have \
in front of them, over which they show the puppets.";
/// The first words of the *Ethics*.
pub const EVERY_ART: &str = "Every art and every inquiry, and similarly every action and pursuit, is thought to aim at \
some good; and for this reason the good has rightly been declared to be that at which all things aim.";
/// From its second chapter.
pub const SOME_END: &str = "If, then, there is some end of the things we do, which we desire for its own sake (everything \
else being desired for the sake of this), and if we do not choose everything for the sake of something else, clearly this \
must be the good and the chief good.";

const CONTAINER: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#;

/// An EPUB 3 page around these blocks.
fn page(title: &str, body: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<!DOCTYPE html>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" lang="en">
<head><title>{title}</title><link href="../css/core.css" rel="stylesheet" type="text/css"/></head>
<body epub:type="bodymatter">{body}</body>
</html>"#
    )
}

/// The *Republic*: a cover that is only a picture, then books I and VII. The contents are in `nav.xhtml`.
pub fn republic() -> Vec<u8> {
    let opf = r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:identifier id="uid">url:https://example.org/republic</dc:identifier>
    <dc:title id="title">The Republic</dc:title>
    <dc:creator id="author">Plato</dc:creator>
    <dc:contributor id="translator">Benjamin Jowett</dc:contributor>
    <dc:language>en-GB</dc:language>
  </metadata>
  <manifest>
    <item id="nav" href="toc.xhtml" media-type="application/xhtml+xml" properties="nav"/>
    <item id="cover" href="text/cover.xhtml" media-type="application/xhtml+xml"/>
    <item id="cover-image" href="images/cover.jpg" media-type="image/jpeg" properties="cover-image"/>
    <item id="book-1" href="text/book-1.xhtml" media-type="application/xhtml+xml"/>
    <item id="book-7" href="text/book%207.xhtml" media-type="application/xhtml+xml"/>
    <item id="css" href="css/core.css" media-type="text/css"/>
  </manifest>
  <spine><itemref idref="cover"/><itemref idref="book-1"/><itemref idref="book-7"/></spine>
</package>"#;
    let nav = r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
<head><title>Table of Contents</title></head>
<body>
  <nav epub:type="landmarks"><ol><li><a href="text/book-1.xhtml" epub:type="bodymatter">Body</a></li></ol></nav>
  <nav id="toc" epub:type="toc"><h2>Contents</h2>
    <ol>
      <li><a href="text/book-1.xhtml">Book I</a></li>
      <li><a href="text/book%207.xhtml#book-7">Book VII</a></li>
    </ol>
  </nav>
</body>
</html>"#;
    let cover = page("Cover", r#"<section epub:type="cover"><img src="../images/cover.jpg" alt=""/></section>"#);
    let book_1 = page(
        "Book I",
        &format!(
            r#"<section id="book-1" epub:type="chapter"><h2 epub:type="title">Book <span epub:type="z3998:roman">I</span></h2>
<p>{PIRAEUS}</p>
<p>When we had finished our prayers and viewed the spectacle, we turned in the direction of the city.</p></section>"#
        ),
    );
    let book_7 = page(
        "Book VII",
        &format!(
            r#"<section id="book-7" epub:type="chapter"><h2 epub:type="title">Book <span epub:type="z3998:roman">VII</span></h2>
<p>{}</p>
<p>I see.</p>
<p>{FIRE}</p>
<p>You have shown me a strange image, and they are strange prisoners.</p>
<p>Like <i>ourselves</i>, I replied; and they see only their own shadows, or the shadows of one another, which the fire throws on the opposite wall of the cave?</p>
<p>Would he not say with Homer,</p>
<blockquote><p>Better to be the poor servant of a poor master,</p></blockquote>
<p>and to endure anything, rather than think as they do and live after their manner?</p></section>"#,
            CAVE.replace('\u{2014}', "&#x2014;")
        ),
    );
    epub(&[
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("OEBPS/content.opf", opf.as_bytes()),
        ("OEBPS/toc.xhtml", nav.as_bytes()),
        ("OEBPS/text/cover.xhtml", cover.as_bytes()),
        ("OEBPS/images/cover.jpg", &[0xFF, 0xD8, 0xFF, 0xD9]),
        ("OEBPS/text/book-1.xhtml", book_1.as_bytes()),
        ("OEBPS/text/book 7.xhtml", book_7.as_bytes()),
        ("OEBPS/css/core.css", b"p { margin: 0; }"),
    ])
}

/// The opening of the *Ethics*, as older books are made: a title page, then the first book with two chapters in one
/// file, its HTML with HTML's names for letters, and the contents in `toc.ncx`.
pub fn ethics() -> Vec<u8> {
    let opf = r#"<?xml version="1.0" encoding="UTF-8"?>
<package xmlns="http://www.idpf.org/2007/opf" xmlns:opf="http://www.idpf.org/2007/opf" version="2.0" unique-identifier="id">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:title>Nicomachean Ethics</dc:title>
    <dc:creator opf:role="aut" opf:file-as="Aristotle">Aristotle</dc:creator>
    <dc:creator opf:role="trl">W. D. Ross</dc:creator>
    <dc:identifier id="id">urn:example:ethics</dc:identifier>
  </metadata>
  <manifest>
    <item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>
    <item id="title" href="title.html" media-type="application/xhtml+xml"/>
    <item id="book1" href="book1.html" media-type="application/xhtml+xml"/>
  </manifest>
  <spine toc="ncx"><itemref idref="title"/><itemref idref="book1"/></spine>
</package>"#;
    let ncx = r#"<?xml version="1.0" encoding="UTF-8"?>
<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1">
  <head/><docTitle><text>Nicomachean Ethics</text></docTitle>
  <navMap>
    <navPoint id="np1" playOrder="1"><navLabel><text>Title Page</text></navLabel><content src="title.html"/></navPoint>
    <navPoint id="np2" playOrder="2"><navLabel><text>BOOK I</text></navLabel><content src="book1.html"/>
      <navPoint id="np3" playOrder="3"><navLabel><text>Chapter 1</text></navLabel><content src="book1.html#chap1"/></navPoint>
      <navPoint id="np4" playOrder="4"><navLabel><text>Chapter 2</text></navLabel><content src="book1.html#chap2"/></navPoint>
    </navPoint>
  </navMap>
</ncx>"#;
    let head = r#"<?xml version="1.0" encoding="utf-8"?>
<!DOCTYPE html PUBLIC "-//W3C//DTD XHTML 1.1//EN" "http://www.w3.org/TR/xhtml11/DTD/xhtml11.dtd">
<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Ethics</title>
<script type="text/javascript">alert("never run")</script></head>"#;
    let title = format!(
        "{head}<body><h1>NICOMACHEAN&nbsp;ETHICS</h1><p>By Aristotle</p><p>Translated by W.&nbsp;D.&nbsp;Ross</p></body></html>"
    );
    let book1 = format!(
        r#"{head}<body><h2>BOOK I</h2>
<div class="chapter"><h3 id="chap1">1</h3>
<p>{EVERY_ART}</p>
<p>But a certain difference is found among <i>ends</i>&mdash;some are activities, others are products apart from the activities.</p></div>
<div class="chapter"><h3 id="chap2">2</h3>
<p>{SOME_END}</p>
<p>For one swallow does not make a summer, nor does one day.</p></div></body></html>"#
    );
    epub(&[
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("OEBPS/content.opf", opf.as_bytes()),
        ("OEBPS/toc.ncx", ncx.as_bytes()),
        ("OEBPS/title.html", title.as_bytes()),
        ("OEBPS/book1.html", book1.as_bytes()),
    ])
}

/// A zip file with nothing of a book in it.
pub fn broken() -> Vec<u8> {
    epub(&[("OEBPS/text/chapter.xhtml", page("x", "<p>Words without a book.</p>").as_bytes())])
}

/// A book whose chapters are locked (DRM).
pub fn locked() -> Vec<u8> {
    let encryption = r#"<?xml version="1.0"?>
<encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container" xmlns:enc="http://www.w3.org/2001/04/xmlenc#">
  <enc:EncryptedData><enc:EncryptionMethod Algorithm="http://www.w3.org/2001/04/xmlenc#aes128-cbc"/>
    <enc:CipherData><enc:CipherReference URI="OEBPS/text/book-1.xhtml"/></enc:CipherData></enc:EncryptedData>
</encryption>"#;
    let mut files = unpacked(&republic());
    files.push(("META-INF/encryption.xml".into(), encryption.as_bytes().to_vec()));
    let files: Vec<(&str, &[u8])> = files.iter().filter(|(n, _)| n != "mimetype").map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    epub(&files)
}

/// A book with a chapter that unpacks to more than any chapter may be, from a file of a few kilobytes.
pub fn bomb() -> Vec<u8> {
    let big = format!("<p>{}</p>", "a ".repeat((crate::MOST_PART as usize) / 2 + 1000));
    with_chapter(&page("Big", &big))
}

/// A book with a chapter whose elements are nested far deeper than any book's are.
pub fn nested() -> Vec<u8> {
    const DEEP: usize = 50_000;
    let deep = format!("{}<p>Deep down.</p>{}<p>On the surface.</p>", "<div>".repeat(DEEP), "</div>".repeat(DEEP));
    with_chapter(&page("Deep", &deep))
}

/// Several of Plato's dialogues in one book, as his collected works are made: each work is a line at the top of the
/// contents, and the *Republic* and the *Laws* have books under them, so that "Book VII" is a line of both.
pub fn dialogues() -> Vec<u8> {
    let opf = r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>The Dialogues of Plato</dc:title><dc:creator>Plato</dc:creator></metadata>
  <manifest>
    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
    <item id="e" href="euthyphro.xhtml" media-type="application/xhtml+xml"/>
    <item id="r1" href="republic-1.xhtml" media-type="application/xhtml+xml"/>
    <item id="r7" href="republic-7.xhtml" media-type="application/xhtml+xml"/>
    <item id="l7" href="laws-7.xhtml" media-type="application/xhtml+xml"/>
  </manifest>
  <spine><itemref idref="e"/><itemref idref="r1"/><itemref idref="r7"/><itemref idref="l7"/></spine>
</package>"#;
    let nav = r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Contents</title></head>
<body><nav epub:type="toc"><ol>
  <li><a href="euthyphro.xhtml">Euthyphro</a></li>
  <li><a href="republic-1.xhtml">The Republic</a>
    <ol><li><a href="republic-1.xhtml#book">Book I</a></li><li><a href="republic-7.xhtml">Book VII</a></li></ol></li>
  <li><a href="laws-7.xhtml">THE LAWS</a><ol><li><a href="laws-7.xhtml">Book VII</a></li></ol></li>
</ol></nav></body></html>"#;
    let euthyphro = page(
        "Euthyphro",
        "<h2>Euthyphro</h2><p>Why have you left the Lyceum, Socrates? and what are you doing in the Porch of the King Archon?</p>",
    );
    let republic_1 = page("Book I", &format!(r#"<h1>The Republic</h1><h2 id="book">Book I</h2><p>{PIRAEUS}</p>"#));
    let republic_7 = page("Book VII", &format!("<h2>Book VII</h2><p>{}</p><p>{FIRE}</p>", CAVE.replace('\u{2014}', "&#x2014;")));
    let laws_7 = page("Book VII", "<h2>Book VII</h2><p>Of the nurture and education of children.</p>");
    epub(&[
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("OEBPS/content.opf", opf.as_bytes()),
        ("OEBPS/nav.xhtml", nav.as_bytes()),
        ("OEBPS/euthyphro.xhtml", euthyphro.as_bytes()),
        ("OEBPS/republic-1.xhtml", republic_1.as_bytes()),
        ("OEBPS/republic-7.xhtml", republic_7.as_bytes()),
        ("OEBPS/laws-7.xhtml", laws_7.as_bytes()),
    ])
}

/// The beginning of the Republic in Jowett's "Introduction and Analysis", which is his and not Plato's.
pub const LONGEST_OF_HIS_WORKS: &str = "The Republic of Plato is the longest of his works with the exception of the Laws, \
and is certainly the greatest of them.";

/// Plato's works as a book of his complete works is made: front matter, a long preface, then a line that holds all the
/// works, each with Jowett's introduction and its text in a file of its own, and an appendix of more works. The
/// *Republic* and the *Laws* both have a "Book VII", and both an "Introduction and Analysis".
pub fn collected() -> Vec<u8> {
    let opf = r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>The Works of Plato</dc:title><dc:creator>Plato</dc:creator></metadata>
  <manifest>
    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
    <item id="t" href="titlepage.xhtml" media-type="application/xhtml+xml"/>
    <item id="i" href="imprint.xhtml" media-type="application/xhtml+xml"/>
    <item id="p" href="preface.xhtml" media-type="application/xhtml+xml"/>
    <item id="w" href="works.xhtml" media-type="application/xhtml+xml"/>
    <item id="r" href="republic.xhtml" media-type="application/xhtml+xml"/>
    <item id="l" href="laws.xhtml" media-type="application/xhtml+xml"/>
    <item id="a" href="appendix.xhtml" media-type="application/xhtml+xml"/>
    <item id="c" href="colophon.xhtml" media-type="application/xhtml+xml"/>
  </manifest>
  <spine><itemref idref="t"/><itemref idref="i"/><itemref idref="p"/><itemref idref="w"/><itemref idref="r"/><itemref idref="l"/><itemref idref="a"/><itemref idref="c"/></spine>
</package>"#;
    let nav = r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Contents</title></head>
<body><nav epub:type="toc"><ol>
  <li><a href="titlepage.xhtml">Titlepage</a></li>
  <li><a href="imprint.xhtml">Imprint</a></li>
  <li><a href="preface.xhtml">Preface to the Second and Third Editions</a></li>
  <li><a href="works.xhtml">Complete Works</a><ol>
    <li><a href="republic.xhtml">The Republic</a><ol>
      <li><a href="republic.xhtml#intro">Introduction and Analysis</a></li>
      <li><a href="republic.xhtml#text">The Republic</a><ol><li><a href="republic.xhtml#book-7">Book VII</a></li></ol></li>
    </ol></li>
    <li><a href="laws.xhtml">Laws</a><ol>
      <li><a href="laws.xhtml#intro">Introduction and Analysis</a><ol>
        <li><a href="laws.xhtml#excursus">Excursus on the Relation of the Laws of Plato to the Institutions of Crete</a></li>
      </ol></li>
      <li><a href="laws.xhtml#text">Laws</a><ol><li><a href="laws.xhtml#book-7">Book VII</a></li></ol></li>
    </ol></li>
  </ol></li>
  <li><a href="appendix.xhtml">Appendix</a><ol>
    <li><a href="appendix.xhtml#one">Appendix I</a><ol>
      <li><a href="appendix.xhtml#hippias">Lesser Hippias</a><ol>
        <li><a href="appendix.xhtml#hippias-intro">Introduction</a></li>
        <li><a href="appendix.xhtml#hippias-text">Lesser Hippias</a></li>
      </ol></li>
      <li><a href="appendix.xhtml#menexenus">Menexenus</a></li>
    </ol></li>
  </ol></li>
  <li><a href="colophon.xhtml">Colophon</a></li>
</ol></nav></body></html>"#;
    let titlepage = page("Titlepage", "<h1>The Works of Plato</h1><p>Translated by Benjamin Jowett</p>");
    let imprint = page("Imprint", "<h2>Imprint</h2><p>Made for trials.</p>");
    let preface = page("Preface", "<h2>Preface to the Second and Third Editions</h2><p>Words of the preface.</p>");
    let works = page("Complete Works", "<h2>Complete Works</h2>");
    let republic = page(
        "The Republic",
        &format!(
            r#"<h2>The Republic</h2><h3 id="intro">Introduction and Analysis</h3><p>{LONGEST_OF_HIS_WORKS}</p>
<h3 id="text">The Republic</h3><h4 id="book-7">Book VII</h4><p>{}</p>"#,
            CAVE.replace('\u{2014}', "&#x2014;")
        ),
    );
    let laws = page(
        "Laws",
        r#"<h2>Laws</h2><h3 id="intro">Introduction and Analysis</h3><p>Words of the analysis.</p>
<h4 id="excursus">Excursus on the Relation of the Laws of Plato to the Institutions of Crete</h4><p>Words of the excursus.</p>
<h3 id="text">Laws</h3><h4 id="book-7">Book VII</h4><p>Of the nurture and education of children.</p>"#,
    );
    let appendix = page(
        "Appendix",
        r#"<h2>Appendix</h2><h3 id="one">Appendix I</h3><h4 id="hippias">Lesser Hippias</h4>
<h5 id="hippias-intro">Introduction</h5><p>Words of the introduction.</p>
<h5 id="hippias-text">Lesser Hippias</h5><p>Words of the dialogue.</p>
<h4 id="menexenus">Menexenus</h4><p>Words of another dialogue.</p>"#,
    );
    let colophon = page("Colophon", "<h2>Colophon</h2><p>Made for trials.</p>");
    epub(&[
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("OEBPS/content.opf", opf.as_bytes()),
        ("OEBPS/nav.xhtml", nav.as_bytes()),
        ("OEBPS/titlepage.xhtml", titlepage.as_bytes()),
        ("OEBPS/imprint.xhtml", imprint.as_bytes()),
        ("OEBPS/preface.xhtml", preface.as_bytes()),
        ("OEBPS/works.xhtml", works.as_bytes()),
        ("OEBPS/republic.xhtml", republic.as_bytes()),
        ("OEBPS/laws.xhtml", laws.as_bytes()),
        ("OEBPS/appendix.xhtml", appendix.as_bytes()),
        ("OEBPS/colophon.xhtml", colophon.as_bytes()),
    ])
}

/// The first words of *Pride and Prejudice*.
pub const TRUTH: &str = "It is a truth universally acknowledged, that a single man in possession of a good fortune, \
must be in want of a wife.";

/// A novel whose title the book gives as "Pride & Prejudice" and its contents as "Pride and Prejudice", with the
/// chapters under that line, and words with letters in them that are not seen (as many books have them): a
/// zero-width no-break space, a word joiner, a zero-width space and a soft hyphen.
pub fn novel() -> Vec<u8> {
    let opf = r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Pride &amp; Prejudice</dc:title><dc:creator>Jane Austen</dc:creator></metadata>
  <manifest>
    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
    <item id="t" href="titlepage.xhtml" media-type="application/xhtml+xml"/>
    <item id="c1" href="chapter-1.xhtml" media-type="application/xhtml+xml"/>
    <item id="c2" href="chapter-2.xhtml" media-type="application/xhtml+xml"/>
  </manifest>
  <spine><itemref idref="t"/><itemref idref="c1"/><itemref idref="c2"/></spine>
</package>"#;
    let nav = "<?xml version=\"1.0\" encoding=\"utf-8\"?>
<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\"><head><title>Contents</title></head>
<body><nav epub:type=\"toc\"><ol>
  <li><a href=\"titlepage.xhtml\">Title Page</a></li>
  <li><a href=\"chapter-1.xhtml\">Pride and Prejudice</a><ol>
    <li><a href=\"chapter-1.xhtml#c1\">Chapter\u{2060} 1\u{feff}</a></li>
    <li><a href=\"chapter-2.xhtml\">Chapter 2</a></li>
  </ol></li>
</ol></nav></body></html>";
    let titlepage = page("Title Page", "<h1>Pride and Prejudice</h1><p>By Jane Austen</p>");
    let unseen = "It is a truth uni\u{ad}versally acknowledged,\u{feff} that a single man in possession of a good \
fortune\u{2060}, must be in want of a\u{200b} wife.";
    let chapter_1 = page("Chapter 1", &format!(r#"<h2 id="c1">Chapter 1</h2><p>{unseen}</p>"#));
    let chapter_2 = page("Chapter 2", "<h2>Chapter 2</h2><p>Mr. Bennet was among the earliest of those who waited on Mr. Bingley.</p>");
    epub(&[
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("OEBPS/content.opf", opf.as_bytes()),
        ("OEBPS/nav.xhtml", nav.as_bytes()),
        ("OEBPS/titlepage.xhtml", titlepage.as_bytes()),
        ("OEBPS/chapter-1.xhtml", chapter_1.as_bytes()),
        ("OEBPS/chapter-2.xhtml", chapter_2.as_bytes()),
    ])
}

/// A book without contents, whose chapter has a heading with its number and then one with its title, as *Alice's
/// Adventures in Wonderland* has them.
pub fn wonderland() -> Vec<u8> {
    let opf = r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Alice's Adventures in Wonderland</dc:title><dc:creator>Lewis Carroll</dc:creator></metadata>
  <manifest><item id="c3" href="chapter-3.xhtml" media-type="application/xhtml+xml"/></manifest>
  <spine><itemref idref="c3"/></spine>
</package>"#;
    let chapter_3 = page(
        "Chapter III",
        "<h2>CHAPTER III.</h2><h3>A Caucus-Race and a Long Tale</h3><p>They were indeed a queer-looking party that \
assembled on the bank&#x2014;the birds with draggled feathers, the animals with their fur clinging close to them, and all \
dripping wet, cross, and uncomfortable.</p>",
    );
    epub(&[
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("OEBPS/content.opf", opf.as_bytes()),
        ("OEBPS/chapter-3.xhtml", chapter_3.as_bytes()),
    ])
}

/// A book whose contents are `count` lines, each inside the link (in `nav.xhtml`) or the label (in `toc.ncx`) of the
/// one before, as a hostile book could make them, so that each line would take in the words of all those inside it.
pub fn lines_in_links(count: usize, ncx: bool) -> Vec<u8> {
    let mut lines = String::new();
    for ix in 0..count {
        lines.push_str(&match ncx {
            true => format!(r#"<navPoint id="p{ix}"><navLabel><text>Line {ix}</text>"#),
            false => format!(r#"<ol><li><a href="c.xhtml">Line {ix} "#),
        });
    }
    lines.push_str(&(if ncx { r#"</navLabel><content src="c.xhtml"/></navPoint>"# } else { "</a></li></ol>" }).repeat(count));
    with_contents(&lines, ncx)
}

/// A book whose every part declares names that stand for others, and uses them: each is a quarter of a megabyte of
/// laughter, and the chapter has four hundred, so that a reader of XML that unpacks them makes a hundred megabytes of
/// a few kilobytes (and gigabytes of a part as large as a part may be). The names are not HTML's names for letters.
pub fn laughter() -> Vec<u8> {
    // Longer than any name of a letter, and with the stops and lines that those do not have.
    const NAME: &str = "laughter_of_the-gods.at_the_end_of_all_things";
    let declared = |root: &str| {
        let (ha, more) = ("ha".repeat(500), "&ha.ha-ha;".repeat(250));
        format!("<!DOCTYPE {root} [\n<!ENTITY ha.ha-ha \"{ha}\">\n<!ENTITY {NAME} \"{more}\">\n]>")
    };
    let laughs = |times: usize| format!("&{NAME};").repeat(times);
    let container = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
{}
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container" class="{}">
  <rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#,
        declared("container"),
        laughs(4)
    );
    let opf = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
{}
<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Laughter{}</dc:title></metadata>
  <manifest>
    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
    <item id="c" href="c.xhtml" media-type="application/xhtml+xml"/>
  </manifest>
  <spine><itemref idref="c"/></spine>
</package>"#,
        declared("package"),
        laughs(4)
    );
    let nav = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
{}
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Contents</title></head>
<body><nav epub:type="toc"><ol><li><a href="c.xhtml">Chapter One{}</a></li></ol></nav></body></html>"#,
        declared("html"),
        laughs(4)
    );
    let chapter = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
{}
<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Laughter</title></head>
<body><p>Before.</p><p>{}</p><p>After.</p></body></html>"#,
        declared("html"),
        laughs(400)
    );
    epub(&[
        ("META-INF/container.xml", container.as_bytes()),
        ("OEBPS/content.opf", opf.as_bytes()),
        ("OEBPS/nav.xhtml", nav.as_bytes()),
        ("OEBPS/c.xhtml", chapter.as_bytes()),
    ])
}

/// A book of `files` chapters of a line each ("Chapter 0."), whose spine names each of them `times` times. Before
/// them the spine names `missing` chapters that are not in the zip, which holds `others` pictures besides.
pub fn long_spine(files: usize, times: usize, missing: usize, others: usize) -> Vec<u8> {
    let (mut manifest, mut spine) = (String::new(), String::new());
    for ix in 0..missing {
        manifest.push_str(&format!(r#"<item id="m{ix}" href="gone/m{ix}.xhtml" media-type="application/xhtml+xml"/>"#));
        spine.push_str(&format!(r#"<itemref idref="m{ix}"/>"#));
    }
    for ix in 0..files {
        manifest.push_str(&format!(r#"<item id="c{ix}" href="c{ix}.xhtml" media-type="application/xhtml+xml"/>"#));
    }
    for _ in 0..times {
        for ix in 0..files {
            spine.push_str(&format!(r#"<itemref idref="c{ix}"/>"#));
        }
    }
    let opf = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Spine</dc:title></metadata>
  <manifest>{manifest}</manifest>
  <spine>{spine}</spine>
</package>"#
    );
    let chapters = (0..files).map(|ix| (format!("OEBPS/c{ix}.xhtml"), page("Chapter", &format!("<p>Chapter {ix}.</p>")).into_bytes()));
    let pictures = (0..others).map(|ix| (format!("OEBPS/images/p{ix}.jpg"), vec![0xFF, 0xD8, 0xFF, 0xD9]));
    let files: Vec<(String, Vec<u8>)> = chapters.chain(pictures).collect();
    let mut all: Vec<(&str, &[u8])> = vec![("META-INF/container.xml", CONTAINER.as_bytes()), ("OEBPS/content.opf", opf.as_bytes())];
    all.extend(files.iter().map(|(n, b)| (n.as_str(), b.as_slice())));
    zipped(&all, CompressionMethod::Stored)
}

/// A book whose contents are `deep` lines, each inside the one before, in `nav.xhtml` or, as older books have them, in
/// `toc.ncx`.
pub fn deep_contents(deep: usize, ncx: bool) -> Vec<u8> {
    let mut lines = String::new();
    for ix in 0..deep {
        lines.push_str(&match ncx {
            true => format!(r#"<navPoint id="p{ix}"><navLabel><text>Line {ix}</text></navLabel><content src="c.xhtml"/>"#),
            false => format!(r#"<ol><li><a href="c.xhtml">Line {ix}</a>"#),
        });
    }
    lines.push_str(&(if ncx { "</navPoint>" } else { "</li></ol>" }).repeat(deep));
    with_contents(&lines, ncx)
}

/// A book of one chapter whose contents are these lines, in `nav.xhtml` or in `toc.ncx`.
fn with_contents(lines: &str, ncx: bool) -> Vec<u8> {
    let (item, toc, contents) = match ncx {
        true => (
            r#"<item id="toc" href="toc.ncx" media-type="application/x-dtbncx+xml"/>"#,
            r#" toc="toc""#,
            format!(r#"<?xml version="1.0"?><ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1"><navMap>{lines}</navMap></ncx>"#),
        ),
        false => (
            r#"<item id="toc" href="toc.xhtml" media-type="application/xhtml+xml" properties="nav"/>"#,
            "",
            format!(r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body><nav epub:type="toc">{lines}</nav></body></html>"#),
        ),
    };
    let opf = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Deep</dc:title></metadata>
  <manifest>{item}<item id="c" href="c.xhtml" media-type="application/xhtml+xml"/></manifest>
  <spine{toc}><itemref idref="c"/></spine>
</package>"#
    );
    let chapter = page("Deep", "<p>Deep contents.</p>");
    epub(&[
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("OEBPS/content.opf", opf.as_bytes()),
        (if ncx { "OEBPS/toc.ncx" } else { "OEBPS/toc.xhtml" }, contents.as_bytes()),
        ("OEBPS/c.xhtml", chapter.as_bytes()),
    ])
}

/// A book of one chapter.
fn with_chapter(xhtml: &str) -> Vec<u8> {
    let opf = r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Trial</dc:title></metadata>
  <manifest><item id="c" href="c.xhtml" media-type="application/xhtml+xml"/></manifest>
  <spine><itemref idref="c"/></spine>
</package>"#;
    epub(&[
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("OEBPS/content.opf", opf.as_bytes()),
        ("OEBPS/c.xhtml", xhtml.as_bytes()),
    ])
}

/// The files of an EPUB, the `mimetype` first and not packed, as the format asks.
fn epub(files: &[(&str, &[u8])]) -> Vec<u8> {
    zipped(files, CompressionMethod::Deflated)
}

/// The files of an EPUB, the others packed as `how` says (not packing is quicker, for books of many files).
fn zipped(files: &[(&str, &[u8])], how: CompressionMethod) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let packed = SimpleFileOptions::default().compression_method(how);
    zip.start_file("mimetype", stored).expect("a file in memory");
    zip.write_all(b"application/epub+zip").expect("a file in memory");
    for (name, bytes) in files {
        zip.start_file(*name, packed).expect("a file in memory");
        zip.write_all(bytes).expect("a file in memory");
    }
    zip.finish().expect("a file in memory").into_inner()
}

/// The files of a zip that was made here.
fn unpacked(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("made here");
    (0..zip.len())
        .map(|ix| {
            let mut file = zip.by_index(ix).expect("made here");
            let mut out = Vec::new();
            std::io::Read::read_to_end(&mut file, &mut out).expect("made here");
            (file.name().to_owned(), out)
        })
        .collect()
}
