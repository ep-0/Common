//! A trial on a real scanned book (an archive scan: JPEG 2000 pictures with JBIG2 masks and a hidden OCR text layer).
//! The book's path is read from CB_REAL_SCAN; ignored in the normal suite.

use std::time::Instant;

use cb_pdf::{Book, find};

fn path() -> std::path::PathBuf {
    std::env::var("CB_REAL_SCAN").expect("CB_REAL_SCAN names the book").into()
}

/// Share of dark pixels (green under 128) and of not-white pixels (under 240).
fn ink(d: &cb_pdf::Drawn) -> (f64, f64) {
    let n = (d.width as usize * d.height as usize).max(1) as f64;
    let dark = d.bgra.chunks_exact(4).filter(|p| p[1] < 128).count() as f64;
    let grey = d.bgra.chunks_exact(4).filter(|p| p[1] < 240).count() as f64;
    (dark / n, grey / n)
}

/// Candidate Bekker numbers in a text: 980a, 980a21, 981b 5 ... (pages 980 to 1093).
fn bekker_like(text: &str) -> Vec<(usize, String)> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 4 <= b.len() {
        let start_ok = i == 0 || !b[i - 1].is_ascii_alphanumeric();
        if start_ok && b[i].is_ascii_digit() {
            let mut j = i;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            let num = &text[i..j];
            if (num.len() == 3 || num.len() == 4)
                && let Ok(n) = num.parse::<u32>()
                && (980..=1093).contains(&n)
                && j < b.len()
                && (b[j] == b'a' || b[j] == b'b')
                && (j + 1 >= b.len() || !b[j + 1].is_ascii_alphabetic())
            {
                let mut k = j + 1;
                while k < b.len() && b[k].is_ascii_digit() {
                    k += 1;
                }
                out.push((i, text[i..k].to_owned()));
                i = k;
                continue;
            }
            i = j;
            continue;
        }
        i += 1;
    }
    out
}

#[test]
#[ignore]
fn real_scan_opens_draws_and_reads() {
    let path = path();
    let started = Instant::now();
    let book = Book::open(&path).expect("it opens");
    eprintln!("OPEN: {:?}, {} pages, title {:?}, author {:?}", started.elapsed(), book.pages(), book.title(), book.author());
    eprintln!("LABELS: {:?}", (0..book.pages().min(30)).map(|p| book.label(p)).collect::<Vec<_>>());
    eprintln!("CONTENTS: {:?}", book.contents());
    eprintln!("SIZE 0: {:?}, SIZE 50: {:?}", book.size(0), book.size(50));
    let last = book.pages() - 1;

    for page in [0, 10, 50, last] {
        for (what, scale) in [("screen 1.0", 1.0f32), ("screen 1.5", 1.5), ("300dpi", 300. / 72.)] {
            let t = Instant::now();
            let d = book.draw(page, scale);
            let took = t.elapsed();
            let (dark, grey) = ink(&d);
            eprintln!(
                "DRAW page {page} {what}: {}x{} in {took:?}; dark {:.2}% not-white {:.2}%",
                d.width,
                d.height,
                dark * 100.,
                grey * 100.
            );
        }
        // Drawn again: is anything kept?
        let t = Instant::now();
        let _ = book.draw(page, 1.0);
        eprintln!("DRAW AGAIN page {page} 1.0: {:?}", t.elapsed());
    }

    // The hidden text layer.
    let mut all_text_time = std::time::Duration::ZERO;
    let mut empty = Vec::new();
    let mut candidates = Vec::new();
    for page in 0..book.pages() {
        let t = Instant::now();
        let text = book.text(page);
        all_text_time += t.elapsed();
        if text.text.trim().is_empty() {
            empty.push(page);
        }
        if [0, 4, 5, 6, 10, 11, 20, 30, 50, 51, 100, 120, 150, last].contains(&page) {
            eprintln!("=== TEXT page {page} (label {}) {} chars {} boxes, read in {:?} ===", book.label(page), text.text.len(), text.chars.len(), t.elapsed());
            let shown: String = text.text.chars().take(1400).collect();
            eprintln!("{shown}\n=== END {page} ===");
        }
        let found = bekker_like(&text.text);
        if !found.is_empty() {
            candidates.push((page, found));
        }
    }
    eprintln!("TEXT ALL PAGES: {all_text_time:?}; pages without text: {empty:?}");
    eprintln!("BEKKER-LIKE in text: {} pages", candidates.len());
    for (page, found) in candidates.iter().take(40) {
        eprintln!("  page {page} (label {}): {:?}", book.label(*page), found.iter().map(|f| &f.1).collect::<Vec<_>>());
    }

    // reference_at on pages that print Bekker-like numbers, and on a spread of pages.
    let mut with_ref = 0;
    for page in 0..book.pages() {
        let text = book.text(page);
        let n = text.text.len();
        if n == 0 {
            continue;
        }
        let refs: Vec<Option<String>> =
            [0, n / 4, n / 2, 3 * n / 4, n - 1].iter().map(|&o| book.reference_at(page, o.min(n - 1))).collect();
        if refs.iter().any(Option::is_some) {
            with_ref += 1;
            if with_ref <= 30 {
                let cands = candidates.iter().find(|c| c.0 == page).map(|c| c.1.iter().map(|f| f.1.clone()).collect::<Vec<_>>());
                eprintln!("REF page {page} (label {}): {refs:?}; printed: {cands:?}", book.label(page));
            }
        }
    }
    eprintln!("PAGES WITH A REFERENCE: {with_ref}");
    // Where reference_at says None on pages with Bekker numbers printed.
    for (page, found) in candidates.iter().take(12) {
        let text = book.text(*page);
        let after: Vec<_> = found
            .iter()
            .map(|(at, s)| (s.clone(), book.reference_at(*page, (*at + s.len() + 5).min(text.text.len().saturating_sub(1)))))
            .collect();
        eprintln!("REF AFTER PRINTED page {page}: {after:?}");
    }

    // Find over the whole book.
    for word in ["wisdom", "Wisdom", "first principles", "Thales", "the", "zzzqqq"] {
        let t = Instant::now();
        let mut hits = 0;
        let mut pages = Vec::new();
        find(&book, word, &mut |page, ranges| {
            hits += ranges.len();
            if !ranges.is_empty() && pages.len() < 12 {
                pages.push(page);
            }
            true
        });
        eprintln!("FIND {word:?}: {hits} hits, first pages {pages:?}, {:?}", t.elapsed());
    }
    // A fresh book: the first find pays for the text.
    let fresh = Book::open(&path).expect("it opens");
    let t = Instant::now();
    let mut hits = 0;
    find(&fresh, "wisdom", &mut |_, r| {
        hits += r.len();
        true
    });
    eprintln!("FIND FRESH 'wisdom': {hits} hits in {:?}", t.elapsed());
}

/// Where the lines of the text layer stand: the first letter's box of each line, and of the margin numbers.
#[test]
#[ignore]
fn real_scan_layer_places() {
    let book = Book::open(&path()).expect("it opens");
    for page in [20, 74, 77] {
        let text = book.text(page);
        eprintln!("=== PLACES page {page} ===");
        let mut start = 0;
        for line in text.text.split('\n') {
            let boxes: Vec<_> = text.chars.iter().filter(|c| c.at >= start && c.at < start + line.len()).collect();
            if let (Some(a), Some(b)) = (boxes.first(), boxes.last()) {
                eprintln!("  x {:.1}..{:.1} y {:.1}..{:.1}: {line}", a.x0, b.x1, a.y0, a.y1);
            }
            start += line.len() + 1;
        }
        for word in ["980b", "981", "knowl", "intelli", "Hence"] {
            if let Some(at) = text.text.find(word) {
                let near: Vec<_> = text
                    .chars
                    .iter()
                    .filter(|c| c.at + 12 >= at && c.at <= at + 14)
                    .map(|c| format!("{:?}@{:.1}-{:.1}", &text.text[c.at..c.at + text.text[c.at..].chars().next().map_or(1, char::len_utf8)], c.x0, c.x1))
                    .collect();
                eprintln!("  boxes near {word:?}: {near:?}");
            }
        }
        // A quotation across the end of the first line of the translation.
        if let (Some(a), Some(b)) = (text.text.find("All mankind"), text.text.find("edge.")) {
            eprintln!("  QUOTE: {:?}", text.quote(a..b + 5));
        }
        if let (Some(a), Some(b)) = (text.text.find("Hence the latter"), text.text.find("than those which")) {
            eprintln!("  QUOTE: {:?}", text.quote(a..b + 16));
        }
    }
    // Pages without a text layer: how much ink (a blank page, or a page whose words the archive left out?).
    for page in [1, 2, 3, 4, 5, 6, 7, 11, 13, 19, 49, 71, 73, 147, 149, 184, 185, 186, 187, 189] {
        let d = book.draw(page, 1.0);
        let (dark, grey) = ink(&d);
        let n = d.bgra.len() / 4;
        let mean: [f64; 3] = [0, 1, 2].map(|c| d.bgra.chunks_exact(4).map(|p| f64::from(p[c])).sum::<f64>() / n as f64);
        eprintln!("NO TEXT page {page} (label {}): dark {:.2}% not-white {:.2}% mean bgr {mean:.0?}", book.label(page), dark * 100., grey * 100.);
    }
}

/// Writes a picture-only PDF of 12 pages of the book, drawn at 300 dpi in grey, as `made::scanned` writes one.
#[test]
#[ignore]
fn real_scan_writes_picture_only_pages() {
    use std::io::Write as _;
    let book = Book::open(&path()).expect("it opens");
    let out = std::path::PathBuf::from(std::env::var("CB_REAL_OUT").expect("CB_REAL_OUT"));
    std::fs::create_dir_all(&out).expect("the folder");
    let first = 72;
    let mut objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R /PageLabels << /Nums [0 << /S /D /St 65 >>] >> >>".to_vec(),
        Vec::new(),
        b"<< /Title (Aristotle on his Predecessors) /Author (Aristotle) >>".to_vec(),
    ];
    let mut kids = String::new();
    let t = Instant::now();
    for page in first..first + 12 {
        let (wide, high) = book.size(page);
        let drawn = book.draw(page, 300. / 72.);
        let grey: Vec<u8> = drawn.bgra.chunks_exact(4).map(|p| p[1]).collect();
        let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        let packed = packed.write_all(&grey).and_then(|()| packed.finish()).expect("packed");
        let at = objects.len() + 1;
        kids.push_str(&format!("{at} 0 R "));
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {wide} {high}] /Contents {} 0 R /Resources << /XObject << /Im0 {} 0 R >> >> >>",
                at + 1,
                at + 2
            )
            .into_bytes(),
        );
        let draw = format!("q {wide} 0 0 {high} 0 0 cm /Im0 Do Q");
        objects.push(format!("<< /Length {} >>\nstream\n{draw}\nendstream", draw.len()).into_bytes());
        let mut image = format!(
            "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceGray /BitsPerComponent 8 \
             /Filter /FlateDecode /Length {} >>\nstream\n",
            drawn.width,
            drawn.height,
            packed.len()
        )
        .into_bytes();
        image.extend(packed);
        image.extend(b"\nendstream");
        objects.push(image);
    }
    let pages = (objects.len() - 3) / 3;
    objects[1] = format!("<< /Type /Pages /Kids [{kids}] /Count {pages} >>").into_bytes();
    let mut file = b"%PDF-1.7\n".to_vec();
    let mut places = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        places.push(file.len());
        file.extend(format!("{} 0 obj\n", i + 1).into_bytes());
        file.extend(object);
        file.extend(b"\nendobj\n");
    }
    let start = file.len();
    file.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).into_bytes());
    for place in places {
        file.extend(format!("{place:010} 00000 n \n").into_bytes());
    }
    file.extend(format!("trailer\n<< /Size {} /Root 1 0 R /Info 3 0 R >>\nstartxref\n{start}\n%%EOF\n", objects.len() + 1).into_bytes());
    let written = out.join("taylor-pictures.pdf");
    std::fs::write(&written, &file).expect("written");
    eprintln!("PICTURES: {pages} pages, {} bytes, in {:?}", file.len(), t.elapsed());
    let again = Book::open(&written).expect("it opens");
    eprintln!("PICTURES: opens, {} pages, page 2 text {:?}, label {}", again.pages(), again.text(2).text, again.label(2));
}

/// Words pulled out of their line (a short line on the same height as the line before it), and line ends that divide a
/// word without a hyphen, over the whole book.
#[test]
#[ignore]
fn real_scan_lines_over_the_book() {
    use std::collections::HashSet;
    let book = Book::open(&path()).expect("it opens");
    let texts: Vec<_> = (0..book.pages()).map(|p| book.text(p)).collect();
    let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for t in &texts {
        for w in t.text.split(|c: char| !c.is_alphabetic()) {
            if w.len() > 1 {
                *counts.entry(w.to_lowercase()).or_default() += 1;
            }
        }
    }
    let known: HashSet<String> = counts.iter().filter(|(_, n)| **n >= 2).map(|(w, _)| w.clone()).collect();
    let (mut displaced, mut lines_all, mut divided, mut hyphened) = (0, 0, 0, 0);
    let mut shown = 0;
    for (page, t) in texts.iter().enumerate() {
        let mut rows: Vec<(String, f32, f32, f32)> = Vec::new();
        let mut start = 0;
        for line in t.text.split('\n') {
            let boxes: Vec<_> = t.chars.iter().filter(|c| c.at >= start && c.at < start + line.len()).collect();
            if let (Some(a), Some(_)) = (boxes.first(), boxes.last()) {
                let y0 = boxes.iter().fold(f32::MAX, |m, c| m.min(c.y0));
                let y1 = boxes.iter().fold(f32::MIN, |m, c| m.max(c.y1));
                rows.push((line.to_owned(), y0, y1, a.x0));
            }
            start += line.len() + 1;
        }
        lines_all += rows.len();
        for pair in rows.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            let overlap = a.2.min(b.2) - a.1.max(b.1);
            let short = b.0.split_whitespace().count() <= 2;
            if short && overlap > 0.6 * (b.2 - b.1) {
                displaced += 1;
                if shown < 25 {
                    shown += 1;
                    eprintln!("DISPLACED page {page}: {:?} after {:?}", b.0, a.0);
                }
            }
            // A line end inside a word.
            let last = a.0.split_whitespace().last().unwrap_or("");
            let first = b.0.split_whitespace().next().unwrap_or("");
            if last.ends_with('-') {
                hyphened += 1;
            } else if last.chars().last().is_some_and(char::is_alphabetic)
                && first.chars().next().is_some_and(char::is_lowercase)
            {
                let head = last.trim_matches(|c: char| !c.is_alphabetic()).to_lowercase();
                let tail = first.trim_matches(|c: char| !c.is_alphabetic()).to_lowercase();
                let joined = format!("{head}{tail}");
                if !known.contains(&head) && (known.contains(&joined) || !known.contains(&tail)) {
                    divided += 1;
                    if divided <= 10 {
                        eprintln!("DIVIDED page {page}: {last:?} / {first:?}");
                    }
                }
            }
        }
    }
    eprintln!("LINES {lines_all}; DISPLACED short lines {displaced}; line ends with a hyphen {hyphened}; divided without one {divided}");
    let t = &texts[77];
    for word in ["remainder", "ARISTOTLE"] {
        if let Some(at) = t.text.find(word) {
            let near: Vec<_> = t
                .chars
                .iter()
                .filter(|c| c.at >= at + 7 && c.at <= at + 16)
                .map(|c| format!("{}@{:.1}-{:.1}/{:.1}-{:.1}", &t.text[c.at..c.at + 1], c.x0, c.x1, c.y0, c.y1))
                .collect();
            eprintln!("BOXES near {word:?}: {near:?}");
        }
    }
    if let Some(at) = t.text.find("\nof\n") {
        let c = t.chars.iter().find(|c| c.at == at + 1).expect("a box");
        eprintln!("BOX of 'of': {:.1}-{:.1}/{:.1}-{:.1}", c.x0, c.x1, c.y0, c.y1);
    }
}

/// The text of page 74 as the file writes it: is there a hyphen after "knowl"?
#[test]
#[ignore]
fn real_scan_raw_line_end() {
    let pdf = hayro_syntax::Pdf::new(std::fs::read(path()).expect("read")).expect("parsed");
    let pages = pdf.pages();
    let page = pages.get(74).expect("page 74");
    let stream = page.page_stream().unwrap_or_default();
    let text = String::from_utf8_lossy(stream);
    eprintln!("RAW page 74: {} bytes; start: {:?}", stream.len(), text.chars().take(600).collect::<String>());
    // Hex strings decoded as UTF-16BE.
    let mut decoded = String::new();
    let mut rest = text.as_ref();
    while let Some(open) = rest.find('<') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('>') else { break };
        let hex = &after[..close];
        if hex.len() % 4 == 0 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            let units: Vec<u16> = (0..hex.len() / 4).filter_map(|i| u16::from_str_radix(&hex[i * 4..i * 4 + 4], 16).ok()).collect();
            decoded.push_str(&String::from_utf16_lossy(&units));
            decoded.push('|');
        }
        rest = &after[close + 1..];
    }
    eprintln!("RAW DECODED page 74: {:?}", decoded.chars().take(900).collect::<String>());
    if let Some(at) = decoded.find("knowl") {
        let tail: String = decoded[at..].chars().take(30).collect();
        eprintln!("RAW after knowl: {tail:?} {:?}", tail.chars().map(|c| c as u32).collect::<Vec<_>>());
    }
}

/// A passage that goes on to the next page, put together as the reader does (the rest of the first page, then the
/// next page from its start, joined by a space).
#[test]
#[ignore]
fn real_scan_across_pages() {
    let book = Book::open(&path()).expect("it opens");
    for (page, from) in [(74, "Hence the latter"), (30, "And it will be for this")] {
        let (a, b) = (book.text(page), book.text(page + 1));
        let Some(at) = a.text.find(from) else { continue };
        let first = a.quote(at..a.text.len());
        let end = b.text.char_indices().nth(160).map_or(b.text.len(), |(i, _)| i);
        let second = b.quote(0..end);
        eprintln!("ACROSS {page}->{}: {:?}", page + 1, format!("{} {}", first.trim(), second.trim()));
    }
}
