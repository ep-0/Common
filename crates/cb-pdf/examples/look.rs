//! Looks at a PDF: `cargo run -p cb-pdf --example look -- book.pdf [pages] [folder for pictures]`. Prints what the file
//! says about itself and the text of its first pages, and writes their pictures as PPM files.

use std::path::{Path, PathBuf};
use std::time::Instant;

fn main() {
    let mut args = std::env::args_os().skip(1);
    let Some(path) = args.next() else {
        eprintln!("look <file.pdf> [pages] [folder for pictures]");
        std::process::exit(2);
    };
    let pages = args.next().and_then(|n| n.to_str()?.parse().ok()).unwrap_or(3);
    let folder = args.next().map(PathBuf::from);
    let begun = Instant::now();
    let book = match cb_pdf::Book::open(Path::new(&path)) {
        Ok(book) => book,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    println!("opened in {:?}: {} pages, {:?} by {:?}", begun.elapsed(), book.pages(), book.title(), book.author());
    for (depth, title, page) in book.contents().into_iter().take(40) {
        println!("{:indent$}{title} .. {}", "", book.label(page), indent = usize::from(depth) * 2);
    }
    for page in 0..pages.min(book.pages()) {
        let begun = Instant::now();
        let text = book.text(page);
        let told = begun.elapsed();
        let begun = Instant::now();
        let drawn = book.draw(page, 1.5);
        println!("\n=== {} {:?}: text {told:?}, picture {:?}", book.label(page), book.size(page), begun.elapsed());
        println!("{}", text.text);
        if let Some(folder) = &folder {
            let mut ppm = format!("P6 {} {} 255\n", drawn.width, drawn.height).into_bytes();
            drawn.bgra.as_chunks::<4>().0.iter().for_each(|[b, g, r, _]| ppm.extend([*r, *g, *b]));
            if let Err(e) = std::fs::write(folder.join(format!("page-{}.ppm", page + 1)), ppm) {
                eprintln!("the picture could not be written: {e}");
            }
        }
    }
}
