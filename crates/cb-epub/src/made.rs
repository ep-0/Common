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
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let packed = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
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
