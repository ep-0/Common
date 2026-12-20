//! An essay as a file for other people: Word, PDF, a web page or Markdown, and the page the print dialog opens on.
//!
//! The text comes from the editor, so what was typed a moment ago is in it. Nothing here writes to the essay's own file.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use cb_api::CoreError;
use cb_docs::cite::BibItem;
use cb_docs::export;
use cb_types::{CiteTargetView, DocId, ExportFormat};

use crate::api::{Ce as _, Core};

/// The longest wait for Edge to write a PDF. A long essay takes it about two seconds.
const PDF_LIMIT: Duration = Duration::from_secs(60);
/// How long the file may take to appear once Edge has ended: if it starts itself anew after all, the one that was
/// started here ends at once and the other one writes the file.
const AFTER_EDGE: Duration = Duration::from_secs(10);
/// `CREATE_NO_WINDOW`.
const NO_WINDOW: u32 = 0x0800_0000;

/// Writes `text` in `fmt` to `dest` and gives back the file written.
pub(crate) async fn export(
    c: &Core,
    doc: DocId,
    text: &str,
    fmt: ExportFormat,
    dest: PathBuf,
) -> Result<PathBuf, CoreError> {
    let title = c.doc_meta(doc).await?.title;
    let style = c.settings().editor.cite_style;
    let bib = bibliography(c, text).await;
    let titled = export::with_title(text, &title);
    let bytes = match fmt {
        ExportFormat::Markdown => export::markdown_with_bib(text, &bib, style).into_bytes(),
        ExportFormat::Html => export::html_page(&titled, &bib, style, &title).into_bytes(),
        ExportFormat::Docx => export::docx(&titled, &bib, style).ce("Couldn't make the Word file")?,
        ExportFormat::Pdf => {
            let html = export::pdf_html(&titled, &bib, style, &title);
            let dir = c.dirs.cache.join("print");
            tokio::task::spawn_blocking(move || pdf(&html, &dir))
                .await
                .map_err(|e| CoreError::internal(e.to_string()))??
        }
    };
    let dest = with_extension(dest, fmt.extension());
    cb_settings::fsx::atomic_write(&dest, &bytes).map_err(|e| {
        tracing::warn!(error = %e, "an export could not be written");
        CoreError::new(
            "Couldn't save the file",
            "It may be open in another program. Close it there, or save it under another name.",
            true,
        )
    })?;
    Ok(dest)
}

/// Writes the page that opens the print dialog, and gives back its path.
pub(crate) async fn print(c: &Core, doc: DocId, text: &str) -> Result<PathBuf, CoreError> {
    let title = c.doc_meta(doc).await?.title;
    let style = c.settings().editor.cite_style;
    let bib = bibliography(c, text).await;
    let html = export::print_html(&export::with_title(text, &title), &bib, style, &title);
    let dir = c.dirs.cache.join("print");
    std::fs::create_dir_all(&dir).ce("Couldn't prepare the page to print")?;
    let page = dir.join(format!("{}.html", doc.0));
    cb_settings::fsx::atomic_write(&page, html.as_bytes()).ce("Couldn't prepare the page to print")?;
    Ok(page)
}

/// `dest`, ending in `ext`. A name the person typed with another ending gets `ext` after it, numbered if that file
/// exists: the save dialog did not ask about replacing it.
fn with_extension(dest: PathBuf, ext: &str) -> PathBuf {
    if dest.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) {
        return dest;
    }
    let name = dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let numbered = (2..10_000).map(|n| format!("{name} {n}.{ext}"));
    std::iter::once(format!("{name}.{ext}"))
        .chain(numbered)
        .map(|n| dest.with_file_name(n))
        .find(|p| !p.exists())
        .unwrap_or(dest)
}

/// What the `[@key]` citations in `text` stand for. A key nothing is known about stays in the text as it is.
async fn bibliography(c: &Core, text: &str) -> Vec<BibItem> {
    let mut keys: Vec<String> = cb_text::md::cite_keys(text).into_iter().map(|(k, _)| k).collect();
    keys.sort();
    keys.dedup();
    let mut items = Vec::new();
    for key in keys {
        let item = match c.store.entries().resolve_cite_key(key.clone()).await {
            Ok(Some(CiteTargetView::Entry(e))) => BibItem {
                key,
                authors: e.author.into_iter().collect(),
                title: e.title,
                ..BibItem::default()
            },
            Ok(Some(CiteTargetView::Resource { resource: r, .. })) => BibItem {
                key,
                authors: r.authors,
                year: r.year,
                title: r.title,
                venue: r.venue,
                url: (!r.url.is_empty()).then_some(r.url),
                doi: r.doi,
            },
            Ok(None) => continue,
            Err(e) => {
                tracing::warn!(error = %e, "a citation could not be looked up");
                continue;
            }
        };
        items.push(item);
    }
    items
}

/// The PDF of a page, made by the Edge that comes with Windows: without a window, with a profile of its own that is
/// deleted again, and without any connection, so a picture from the web in the essay is not fetched.
fn pdf(html: &str, dir: &Path) -> Result<Vec<u8>, CoreError> {
    let Some(edge) = edge() else {
        return Err(CoreError::new(
            "PDF needs Microsoft Edge",
            "It isn't on this PC. Choose Print, then \u{201c}Microsoft Print to PDF\u{201d}.",
            false,
        ));
    };
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let work = dir.join(format!("pdf-{}-{n}", std::process::id()));
    clear_leftovers(dir);
    std::fs::create_dir_all(&work).ce("Couldn't make the PDF")?;
    let made = print_to_pdf(&edge, html, &work);
    // Edge lets go of its profile a moment after it has ended.
    for _ in 0..20 {
        if std::fs::remove_dir_all(&work).is_ok() || !work.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    made.map_err(|why| {
        tracing::warn!(%why, "Edge made no PDF");
        CoreError::new(
            "Couldn't make the PDF",
            "Choose Print, then \u{201c}Microsoft Print to PDF\u{201d}, or try again.",
            true,
        )
    })
}

/// Removes working folders of an earlier run that ended halfway: they hold the essay's text.
fn clear_leftovers(dir: &Path) {
    let mine = format!("pdf-{}-", std::process::id());
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("pdf-") && !name.starts_with(&mine) && entry.path().is_dir() {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Windows sets this for a program opened from Explorer, and programs it starts inherit it. Edge starts itself anew
/// without it, and what was started here ends before there is a PDF.
const COMPAT_LAYER: &str = "__COMPAT_LAYER";

fn edge_command(edge: &Path, page: &Path, out: &Path, profile: &Path) -> Command {
    use std::os::windows::process::CommandExt as _;
    let mut command = Command::new(edge);
    command
        .args([
            "--headless",
            "--disable-gpu",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-extensions",
            "--disable-sync",
            "--disable-background-networking",
            "--disable-component-update",
            "--edge-skip-compat-layer-relaunch",
            "--host-resolver-rules=MAP * ~NOTFOUND",
            "--no-pdf-header-footer",
        ])
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg(format!("--print-to-pdf={}", out.display()))
        .arg(page)
        .env_remove(COMPAT_LAYER)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(NO_WINDOW);
    command
}

fn print_to_pdf(edge: &Path, html: &str, work: &Path) -> Result<Vec<u8>, String> {
    let (page, out) = (work.join("essay.html"), work.join("essay.pdf"));
    std::fs::write(&page, html).map_err(|e| e.to_string())?;
    let mut child = edge_command(edge, &page, &out, &work.join("profile")).spawn().map_err(|e| e.to_string())?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < PDF_LIMIT => std::thread::sleep(Duration::from_millis(50)),
            other => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("no PDF after {:?} ({other:?})", started.elapsed()));
            }
        }
    }
    let ended = Instant::now();
    loop {
        match std::fs::read(&out) {
            Ok(bytes) if whole_pdf(&bytes) => return Ok(bytes),
            read if ended.elapsed() > AFTER_EDGE => {
                return Err(read.map_or_else(|e| e.to_string(), |b| format!("not a whole PDF ({} bytes)", b.len())));
            }
            _ => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// Whether the file is written to its end: the last line of a PDF is `%%EOF`.
fn whole_pdf(bytes: &[u8]) -> bool {
    bytes.starts_with(b"%PDF") && bytes.trim_ascii_end().ends_with(b"%%EOF")
}

/// Edge where its installer puts it.
fn edge() -> Option<PathBuf> {
    ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(|root| PathBuf::from(root).join(r"Microsoft\Edge\Application\msedge.exe"))
        .find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ending_is_added_without_replacing_anything() {
        let dir = tempfile::tempdir().expect("a folder");
        let at = |n: &str| dir.path().join(n);
        assert_eq!(with_extension(at("On time.docx"), "docx"), at("On time.docx"));
        assert_eq!(with_extension(at("On time.DOCX"), "docx"), at("On time.DOCX"));
        assert_eq!(with_extension(at("What is 2.5"), "pdf"), at("What is 2.5.pdf"));
        assert_eq!(with_extension(at("essay.md"), "docx"), at("essay.md.docx"));
        std::fs::write(at("On time.pdf"), "mine").expect("written");
        assert_eq!(with_extension(at("On time"), "pdf"), at("On time 2.pdf"));
    }

    /// Opened from Explorer, the app got no PDF: Edge started itself anew and the app did not wait for that one.
    #[test]
    fn edge_does_not_start_itself_anew() {
        let p = Path::new("x");
        let command = edge_command(p, p, p, p);
        assert!(command.get_args().any(|a| a == "--edge-skip-compat-layer-relaunch"));
        assert!(command.get_envs().any(|(name, value)| name == COMPAT_LAYER && value.is_none()));
        assert!(whole_pdf(b"%PDF-1.4 ... %%EOF\n") && !whole_pdf(b"%PDF-1.4 ...") && !whole_pdf(b""));
    }

    /// Starts the Edge of this PC, so it only runs when asked for: `cargo test -p cb-core edge -- --ignored`. Set
    /// `__COMPAT_LAYER=DetectorsAppHealth` first to run it as a program opened from Explorer.
    #[test]
    #[ignore = "starts Edge"]
    fn edge_makes_a_pdf_and_leaves_nothing_behind() {
        let dir = tempfile::tempdir().expect("a folder");
        let html = export::pdf_html("# What is time?\n\nNobody asks me, and I *know*.\n", &[], cb_types::CiteStyle::Chicago, "t");
        let started = Instant::now();
        let bytes = pdf(&html, dir.path()).expect("a PDF");
        eprintln!("{} bytes in {:?}", bytes.len(), started.elapsed());
        assert!(bytes.starts_with(b"%PDF") && bytes.len() > 2_000);
        assert_eq!(std::fs::read_dir(dir.path()).expect("listed").count(), 0, "its profile is deleted");
    }
}
