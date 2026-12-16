mod prepass;
use std::{fs, path::PathBuf, time::Instant};

type Conv = fn(&str) -> String;

fn c_htmd(h: &str) -> String { htmd::convert(h).unwrap_or_else(|e| format!("<<ERR {e}>>")) }
fn c_htmd_cfg(h: &str) -> String {
    use htmd::options::*;
    htmd::HtmlToMarkdown::builder()
        .options(Options { bullet_list_marker: BulletListMarker::Dash, hr_style: HrStyle::Dashes,
            ul_bullet_spacing: 1, ol_number_spacing: 1, br_style: BrStyle::Backslash,
            nesting_depth_limit: NestingDepthLimit::Omit(256), ..Default::default() })
        .skip_tags(vec!["script", "style", "head", "noscript", "template", "iframe", "svg", "button", "title"])
        .build().convert(h).unwrap_or_else(|e| format!("<<ERR {e}>>"))
}
fn c_h2m(h: &str) -> String {
    match html_to_markdown_rs::convert(h, None) { Ok(r) => r.content.unwrap_or_default(), Err(e) => format!("<<ERR {e}>>") }
}
fn c_mdka(h: &str) -> String { mdka::html_to_markdown(h) }
fn c_quick(h: &str) -> String { quick_html2md::html_to_markdown(h) }

const CONVS: &[(&str, Conv)] = &[("htmd", c_htmd), ("htmd_cfg", c_htmd_cfg), ("html-to-markdown-rs", c_h2m), ("mdka", c_mdka), ("quick_html2md", c_quick)];

const LEAKS: &[&str] = &["<script", "alert(", "onerror", "onclick", "onload", "javascript:", "data:text", "steal()", "window.evil",
    "color:red", "display:none", "mso-", "font-family", "o:p", "[if", "endif", "supportLists", "Enable JS", "HIDDEN TEXT", "file:///",
    "evil.example", "<span", "style=", "<iframe", "<svg", "·", "docs-internal-guid"];

fn leaks(md: &str) -> Vec<&'static str> { LEAKS.iter().copied().filter(|l| md.contains(l)).collect() }

fn deep(kind: &str, n: usize) -> String {
    let (o, c) = match kind { "div" => ("<div>", "</div>"), "bq" => ("<blockquote>", "</blockquote>"), "ul" => ("<ul><li>", "</li></ul>"), _ => ("<span>", "</span>") };
    let mut s = String::with_capacity(n * (o.len() + c.len()) + 1);
    for _ in 0..n { s.push_str(o); } s.push('x'); for _ in 0..n { s.push_str(c); } s
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // child mode: run one converter on a deeply nested input on a 1 MiB stack (Windows main-thread size)
    if args.len() == 5 && args[1] == "depth" {
        let (conv, kind, n) = (args[2].clone(), args[3].clone(), args[4].parse::<usize>().unwrap());
        let h = std::thread::Builder::new().stack_size(1 << 20).spawn(move || {
            let html = deep(&kind, n);
            let t = Instant::now();
            let out = if conv == "prepass" { prepass::sanitize(&html).unwrap_or_default() } else {
                CONVS.iter().find(|c| c.0 == conv).unwrap().1(&html) };
            println!("ok {:.1}ms outlen={}", t.elapsed().as_secs_f64() * 1e3, out.len());
        }).unwrap();
        let _ = h.join().map_err(|_| println!("panic"));
        return;
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let outdir = root.join("out"); fs::create_dir_all(&outdir).unwrap();
    let mut summary = String::new();
    let fixtures = ["word", "gdocs", "article"];
    for fx in fixtures {
        let raw = fs::read_to_string(root.join("fixtures").join(format!("{fx}.html"))).unwrap();
        let clean = prepass::sanitize(&raw).unwrap();
        fs::write(outdir.join(format!("{fx}.sanitized.html")), &clean).unwrap();
        for (name, f) in CONVS {
            let raw_md = f(&raw);
            let cl_md = prepass::md_post(&f(&clean));
            fs::write(outdir.join(format!("{fx}.raw.{name}.md")), &raw_md).unwrap();
            fs::write(outdir.join(format!("{fx}.clean.{name}.md")), &cl_md).unwrap();
            summary += &format!("{fx:8} {name:20} raw-leaks={:?}\n{:29} clean-leaks={:?}\n", leaks(&raw_md), "", leaks(&cl_md));
        }
    }
    // speed on ~1 MB
    let mut big = String::new();
    let frags: Vec<String> = fixtures.iter().map(|fx| { let r = fs::read_to_string(root.join("fixtures").join(format!("{fx}.html"))).unwrap(); prepass::extract_fragment(&r).html.to_string() }).collect();
    while big.len() < 1 << 20 { for f in &frags { big.push_str(f); } }
    summary += &format!("\nSPEED on {} bytes (best of 3, release)\n", big.len());
    let best = |f: &dyn Fn() -> usize| { let mut b = f64::MAX; let mut l = 0; for _ in 0..3 { let t = Instant::now(); l = f(); b = b.min(t.elapsed().as_secs_f64() * 1e3); } (b, l) };
    let (t, l) = best(&|| prepass::sanitize(&big).unwrap().len());
    summary += &format!("  prepass (sanitize)      {t:8.1} ms  out={l}\n");
    let clean_big = prepass::sanitize(&big).unwrap();
    for (name, f) in CONVS {
        let (tr, lr) = best(&|| f(&big).len());
        let (tc, lc) = best(&|| f(&clean_big).len());
        summary += &format!("  {name:22} raw {tr:8.1} ms (out={lr})   sanitized {tc:8.1} ms (out={lc})\n");
    }
    // deep nesting, each in a child process (stack overflow aborts)
    summary += "\nDEPTH (child process, 1 MiB stack thread)\n";
    let exe = std::env::current_exe().unwrap();
    let mut names: Vec<&str> = vec!["prepass"]; names.extend(CONVS.iter().map(|c| c.0));
    for kind in ["div", "bq", "ul"] { for n in [1_000usize, 10_000, 100_000] { for name in &names {
        let o = std::process::Command::new(&exe).args(["depth", name, kind, &n.to_string()]).output().unwrap();
        let so = String::from_utf8_lossy(&o.stdout).trim().to_string();
        let status = if o.status.success() { so } else { format!("CRASH code={:?} {}", o.status.code().map(|c| format!("{:#x}", c as u32)), so) };
        summary += &format!("  {kind:4} n={n:<7} {name:22} {status}\n");
    }}}
    fs::write(outdir.join("summary.txt"), &summary).unwrap();
    print!("{summary}");
}
