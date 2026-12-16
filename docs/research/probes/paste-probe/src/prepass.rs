//! Sanitizing pre-pass for clipboard HTML (CF_HTML) before HTML->Markdown.
//! Stages: (0) size cap, (1) CF_HTML fragment + SourceURL, (2) Word lists + conditional
//! comments, (3) tag-level style->semantic rewrite (+ drop script/style/hidden/non-http img),
//! (4) ammonia allowlist. Output is safe, structure-only HTML.
use regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;

pub const MAX_PASTE_BYTES: usize = 8 * 1024 * 1024;

pub struct Fragment<'a> { pub html: &'a str, pub source_url: Option<String> }

/// (1) CF_HTML: take the text between the StartFragment/EndFragment markers (the header
/// byte offsets are often wrong on non-ASCII text, so the comment markers are more reliable).
pub fn extract_fragment(raw: &str) -> Fragment<'_> {
    let source_url = raw.lines().take(12)
        .find_map(|l| l.strip_prefix("SourceURL:").map(|s| s.trim().to_string()));
    let html = match (raw.find("<!--StartFragment-->"), raw.find("<!--EndFragment-->")) {
        (Some(s), Some(e)) if e > s => &raw[s + "<!--StartFragment-->".len()..e],
        _ => raw,
    };
    Fragment { html, source_url }
}

static RE_WORD_LI: LazyLock<Regex> = LazyLock::new(|| Regex::new(
    r#"(?is)<p\b([^>]*?mso-list:\s*l(\d+)\s+level(\d+)[^>]*)>(.*?)</p>"#).unwrap());
static RE_GLYPH: LazyLock<Regex> = LazyLock::new(|| Regex::new(
    r#"(?is)mso-list:\s*Ignore['"]?\s*>([^<]*)"#).unwrap());
static RE_SUPPORTLISTS: LazyLock<Regex> = LazyLock::new(|| Regex::new(
    r#"(?is)(<!--\[if !supportLists\]-->|<!\[if !supportLists\]>).*?(<!--\[endif\]-->|<!\[endif\]>)"#).unwrap());
static RE_COND_HIDDEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(
    r#"(?is)<!--\[if[^\]]*\]>.*?<!\[endif\]-->"#).unwrap());
static RE_COND_MARK: LazyLock<Regex> = LazyLock::new(|| Regex::new(
    r#"(?i)<!\[if[^\]]*\]>|<!\[endif\]>|<!--\[if[^\]]*\]-->|<!--\[endif\]-->"#).unwrap());
static RE_ORDERED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\(?[0-9a-zA-Z]{1,6}[.)]$").unwrap());

/// (2) Word: turn mso-list paragraphs into real nested <ul>/<ol>, then drop conditional comments.
pub fn word_fixups(html: &str) -> String {
    struct Item { start: usize, end: usize, level: usize, ordered: bool, body: String }
    let mut items: Vec<Item> = Vec::new();
    for c in RE_WORD_LI.captures_iter(html) {
        let m = c.get(0).unwrap();
        let inner = &c[4];
        let glyph = RE_GLYPH.captures(inner).map(|g| g[1].replace("&nbsp;", "").trim().to_string()).unwrap_or_default();
        let ordered = RE_ORDERED.is_match(&glyph);
        let body = RE_SUPPORTLISTS.replace_all(inner, "").into_owned();
        items.push(Item { start: m.start(), end: m.end(), level: c[3].parse().unwrap_or(1).clamp(1, 9), ordered, body });
    }
    let mut out = String::with_capacity(html.len());
    let mut pos = 0;
    let mut i = 0;
    while i < items.len() {
        // group contiguous items (only whitespace between)
        let mut j = i + 1;
        while j < items.len() && html[items[j - 1].end..items[j].start].trim().is_empty() { j += 1; }
        out.push_str(&html[pos..items[i].start]);
        let mut stack: Vec<&'static str> = Vec::new(); // open list tags
        for it in &items[i..j] {
            let tag = if it.ordered { "ol" } else { "ul" };
            while stack.len() > it.level { out.push_str("</li></"); out.push_str(stack.pop().unwrap()); out.push('>'); }
            if stack.len() == it.level { out.push_str("</li>"); }
            while stack.len() < it.level { out.push('<'); out.push_str(tag); out.push('>'); stack.push(tag); }
            out.push_str("<li>"); out.push_str(&it.body);
        }
        while let Some(t) = stack.pop() { out.push_str("</li></"); out.push_str(t); out.push('>'); }
        pos = items[j - 1].end;
        i = j;
    }
    out.push_str(&html[pos..]);
    let out = RE_SUPPORTLISTS.replace_all(&out, "");
    let out = RE_COND_HIDDEN.replace_all(&out, "");
    RE_COND_MARK.replace_all(&out, "").into_owned()
}

static RE_STYLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)\bstyle\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#).unwrap());
static RE_CLASS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)\bclass\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#).unwrap());
static RE_SRC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)\bsrc\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#).unwrap());

fn attr<'a>(re: &Regex, tag: &'a str) -> Option<&'a str> {
    re.captures(tag).and_then(|c| c.get(1).or(c.get(2)).or(c.get(3))).map(|m| m.as_str())
}
fn css(style: &str, prop: &str) -> Option<String> {
    style.split(';').filter_map(|d| d.split_once(':'))
        .filter(|(k, _)| k.trim().eq_ignore_ascii_case(prop))
        .map(|(_, v)| v.trim().to_ascii_lowercase()).last()
}

struct Entry { name: String, close: String, b: bool, i: bool, u: bool, s: bool, a: bool }

const VOID: &[&str] = &["br", "img", "hr", "meta", "input", "link", "col", "area", "base", "wbr", "source"];
const DROP_WITH_CONTENT: &[&str] = &["script", "style", "template", "title", "head", "xml"];

/// (3) Tag-level rewrite. Unwraps <span>/<font>, turns inline CSS into <strong>/<em>/<u>/<s>/<sup>/<sub>,
/// unwraps Google Docs' <b style="font-weight:normal"> wrapper, maps Word paragraph classes,
/// drops display:none subtrees, <script>/<style> blocks, and <img> without an http(s) src.
pub fn rewrite_styles(html: &str) -> String {
    let bytes = html.as_bytes();
    let mut out = String::with_capacity(html.len());
    let mut stack: Vec<Entry> = Vec::new();
    let mut skip: Option<(String, usize)> = None;
    let mut p = 0;
    let n = bytes.len();
    while p < n {
        let Some(off) = html[p..].find('<') else { if skip.is_none() { out.push_str(&html[p..]); } break; };
        if skip.is_none() { out.push_str(&html[p..p + off]); }
        p += off;
        // comments / doctype
        if html[p..].starts_with("<!--") {
            p = html[p..].find("-->").map(|e| p + e + 3).unwrap_or(n);
            continue;
        }
        if html[p..].starts_with("<!") || html[p..].starts_with("<?") {
            p = html[p..].find('>').map(|e| p + e + 1).unwrap_or(n);
            continue;
        }
        let rest = &bytes[p + 1..];
        let is_end = rest.first() == Some(&b'/');
        let name_start = p + 1 + is_end as usize;
        if !bytes.get(name_start).is_some_and(|c| c.is_ascii_alphabetic()) {
            if skip.is_none() { out.push_str("&lt;"); }
            p += 1;
            continue;
        }
        // scan to '>' honoring quotes
        let mut q = name_start; let mut quote = 0u8;
        while q < n { let c = bytes[q]; if quote != 0 { if c == quote { quote = 0; } } else if c == b'"' || c == b'\'' { quote = c; } else if c == b'>' { break; } q += 1; }
        let tag = &html[p..(q + 1).min(n)];
        p = (q + 1).min(n);
        let name: String = html[name_start..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == ':' || *c == '-').collect::<String>().to_ascii_lowercase();
        // skipping a hidden subtree
        if let Some((sn, depth)) = skip.as_mut() {
            if *sn == name { if is_end { *depth -= 1; } else if !tag.ends_with("/>") { *depth += 1; } }
            if *depth == 0 { skip = None; }
            continue;
        }
        if !is_end && DROP_WITH_CONTENT.contains(&name.as_str()) {
            let close = format!("</{name}");
            let lower = html[p..].to_ascii_lowercase(); // fine for a probe; production: memchr-based search
            p = lower.find(&close).map(|e| { let after = p + e; html[after..].find('>').map(|g| after + g + 1).unwrap_or(n) }).unwrap_or(n);
            continue;
        }
        if name.contains(':') { continue; } // <o:p>, <v:shape>, <w:...>
        if is_end {
            if let Some(ix) = stack.iter().rposition(|e| e.name == name) {
                // close everything opened above it (mis-nesting tolerant)
                while stack.len() > ix { let e = stack.pop().unwrap(); out.push_str(&e.close); }
            } else { out.push_str(tag); }
            continue;
        }
        let style = attr(&RE_STYLE, tag).unwrap_or("");
        if css(style, "display").as_deref() == Some("none") || css(style, "visibility").as_deref() == Some("hidden") {
            if !VOID.contains(&name.as_str()) && !tag.ends_with("/>") { skip = Some((name, 1)); }
            continue;
        }
        if name == "img" {
            let src = attr(&RE_SRC, tag).unwrap_or("").trim().to_ascii_lowercase();
            if src.starts_with("http://") || src.starts_with("https://") { out.push_str(tag); }
            continue;
        }
        if VOID.contains(&name.as_str()) { out.push_str(tag); continue; }
        let (pb, pi, pu, ps, pa) = stack.iter().fold((false, false, false, false, false), |a, e| (a.0 | e.b, a.1 | e.i, a.2 | e.u, a.3 | e.s, a.4 | e.a));
        let fw = css(style, "font-weight");
        let bold_css = fw.as_deref().map(|w| w == "bold" || w == "bolder" || w.parse::<u32>().is_ok_and(|n| n >= 600));
        let fs = css(style, "font-style");
        let td = format!("{} {}", css(style, "text-decoration").unwrap_or_default(), css(style, "text-decoration-line").unwrap_or_default());
        let va = css(style, "vertical-align").unwrap_or_default();
        let class = attr(&RE_CLASS, tag).unwrap_or("").to_ascii_lowercase();
        let mut open = String::new();
        let mut close = String::new();
        let mut e = Entry { name: name.clone(), close: String::new(), b: false, i: false, u: false, s: false, a: name == "a" };
        // what to do with the element itself
        let keep_tag = match name.as_str() {
            "span" | "font" => false,
            "b" | "strong" => { if bold_css == Some(false) { false } else { e.b = true; !pb } }
            "i" | "em" => { if fs.as_deref() == Some("normal") { false } else { e.i = true; !pi } }
            "u" | "ins" => { e.u = true; !(pu || pa) }
            "s" | "strike" | "del" => { e.s = true; !ps }
            _ => true,
        };
        let mut inner_tags: Vec<&str> = Vec::new();
        if name == "p" && (class.contains("msoquote") || class.contains("msointensequote")) { open.push_str("<blockquote>"); close = "</blockquote>".into(); }
        if name == "p" && class.contains("msotitle") {
            out.push_str("<h1>"); stack.push(Entry { close: "</h1>".into(), ..e }); continue;
        }
        if keep_tag { open.push_str(tag); }
        if bold_css == Some(true) && !pb && !e.b { inner_tags.push("strong"); e.b = true; }
        if matches!(fs.as_deref(), Some("italic") | Some("oblique")) && !pi && !e.i { inner_tags.push("em"); e.i = true; }
        if td.contains("underline") && !pu && !pa && !e.u && name != "a" { inner_tags.push("u"); e.u = true; }
        if td.contains("line-through") && !ps && !e.s { inner_tags.push("s"); e.s = true; }
        if va == "super" { inner_tags.push("sup"); } else if va == "sub" { inner_tags.push("sub"); }
        for t in &inner_tags { open.push('<'); open.push_str(t); open.push('>'); }
        let mut c = String::new();
        for t in inner_tags.iter().rev() { c.push_str("</"); c.push_str(t); c.push('>'); }
        if keep_tag { c.push_str("</"); c.push_str(&name); c.push('>'); }
        c.push_str(&close);
        out.push_str(&open);
        e.close = c;
        stack.push(e);
    }
    while let Some(e) = stack.pop() { out.push_str(&e.close); }
    out
}

/// (4) Allowlist sanitizer. Everything not listed is unwrapped (text kept); the
/// clean_content_tags are removed with their content.
pub fn ammonia_clean(html: &str, base: Option<&str>) -> String {
    let tags: HashSet<&str> = ["h1","h2","h3","h4","h5","h6","p","br","hr","div","strong","b","em","i","u","s","del","sup","sub",
        "a","ul","ol","li","blockquote","pre","code","table","thead","tbody","tr","th","td","img"].into_iter().collect();
    let mut b = ammonia::Builder::empty();
    b.tags(tags)
        .add_tag_attributes("a", &["href", "title"])
        .add_tag_attributes("img", &["src", "alt", "title"])
        .add_tag_attributes("ol", &["start"])
        .add_tag_attributes("code", &["class"])
        .attribute_filter(|el, at, v| match (el, at) {
            ("code", "class") => v.split_whitespace().find(|c| c.starts_with("language-")).map(|c| c.to_string().into()),
            _ => Some(v.into()),
        })
        .url_schemes(["http", "https", "mailto"].into_iter().collect())
        .link_rel(None)
        .strip_comments(true)
        .clean_content_tags(["script","style","template","noscript","iframe","object","embed","svg","math","textarea","select","button","title","head"].into_iter().collect());
    match base.and_then(|u| ammonia::Url::parse(u).ok()) {
        Some(u) => { b.url_relative(ammonia::UrlRelative::RewriteWithBase(u)); }
        None => { b.url_relative(ammonia::UrlRelative::Deny); }
    }
    b.clean(html).to_string()
}

pub fn sanitize(raw: &str) -> Result<String, &'static str> {
    if raw.len() > MAX_PASTE_BYTES { return Err("too large: fall back to CF_UNICODETEXT"); }
    let f = extract_fragment(raw);
    let w = word_fixups(f.html);
    let r = rewrite_styles(&w);
    Ok(ammonia_clean(&r, f.source_url.as_deref()))
}

static RE_BLANKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n[ \t\u{a0}]*(\n[ \t\u{a0}]*)+\n").unwrap());
/// Markdown post-pass: NBSP -> space, collapse blank-line runs, trim trailing spaces.
pub fn md_post(md: &str) -> String {
    let s = md.replace('\u{a0}', " ");
    let s: String = s.lines().map(|l| l.trim_end()).collect::<Vec<_>>().join("\n");
    RE_BLANKS.replace_all(&s, "\n\n").trim().to_string()
}
