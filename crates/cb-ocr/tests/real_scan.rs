//! A trial on a real scanned book: Windows reads pages drawn at 300 dpi, compared with the archive's own text layer.
//! The book's path is read from CB_REAL_SCAN, the pages from CB_REAL_PAGES ("0,12,40"); ignored in the normal suite.

use std::collections::HashMap;
use std::time::Instant;

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| c.is_whitespace())
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase())
        .filter(|w| !w.is_empty())
        .collect()
}

/// Share of the layer's words that the reading has too (as many times), and the other way round.
fn overlap(read: &[String], layer: &[String]) -> (f64, f64) {
    let mut counts: HashMap<&str, i32> = HashMap::new();
    for w in read {
        *counts.entry(w).or_default() += 1;
    }
    let mut both = 0;
    for w in layer {
        if let Some(n) = counts.get_mut(w.as_str())
            && *n > 0
        {
            *n -= 1;
            both += 1;
        }
    }
    (both as f64 / layer.len().max(1) as f64, both as f64 / read.len().max(1) as f64)
}

#[cfg(windows)]
#[test]
#[ignore]
fn real_scan_pages_are_read() {
    let path: std::path::PathBuf = std::env::var("CB_REAL_SCAN").expect("CB_REAL_SCAN").into();
    let pages: Vec<usize> = std::env::var("CB_REAL_PAGES")
        .unwrap_or_else(|_| "0,10,50".to_owned())
        .split(',')
        .filter_map(|p| p.trim().parse().ok())
        .collect();
    let book = cb_pdf::Book::open(&path).expect("it opens");
    for page in pages {
        let (wide, high) = book.size(page);
        // As the reader does: 300 dpi, unless the longest side would be too long.
        let scale = (300f32 / 72.).min(10_000. / wide.max(high).max(1.));
        let t = Instant::now();
        let drawn = book.draw(page, scale);
        let drawing = t.elapsed();
        let t = Instant::now();
        let lines = cb_ocr::read(&drawn.bgra, drawn.width, drawn.height);
        let reading = t.elapsed();
        let lines = match lines {
            Ok(lines) => lines,
            Err(e) => {
                eprintln!("OCR page {page}: FAILED {e:?} ({}x{})", drawn.width, drawn.height);
                continue;
            }
        };
        let read_text: String =
            lines.iter().map(|l| l.words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n");
        let layer = book.text(page).text;
        let (r, l) = (words(&read_text), words(&layer));
        let (of_layer, of_read) = overlap(&r, &l);
        eprintln!(
            "OCR page {page} (label {}): {}x{} drawn in {drawing:?}, read in {reading:?}: {} lines, {} words; layer {} words; \
             layer words also read {:.1}%, read words in layer {:.1}%",
            book.label(page),
            drawn.width,
            drawn.height,
            lines.len(),
            r.len(),
            l.len(),
            of_layer * 100.,
            of_read * 100.
        );
        eprintln!("--- READ page {page} ---\n{read_text}\n--- LAYER page {page} ---\n{layer}\n--- END {page} ---");
        // Where the first and last lines stand (pixels), to see running heads and margin numbers.
        for line in lines.iter().take(3).chain(lines.iter().rev().take(2)) {
            if let (Some(a), Some(b)) = (line.words.first(), line.words.last()) {
                eprintln!("  line at x {:.0}..{:.0} y {:.0}..{:.0}: {:?}", a.x0, b.x1, a.y0, a.y1, line.words.iter().map(|w| &w.text).collect::<Vec<_>>());
            }
        }
        // Lone short "words" far left or right: margin numbers read as words of a line?
        let margin: Vec<_> = lines
            .iter()
            .flat_map(|l| l.words.iter())
            .filter(|w| w.x1 < drawn.width as f32 * 0.15 || w.x0 > drawn.width as f32 * 0.85)
            .map(|w| w.text.clone())
            .collect();
        eprintln!("  words in the outer 15% margins: {margin:?}");
    }
}
