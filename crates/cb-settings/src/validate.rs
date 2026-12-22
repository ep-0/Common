//! Per-field validation of `Settings` (private). Used by `apply_edit` (an edit whose result has a problem changes
//! nothing) and by the store when loading (an invalid field read from disk is reset to its recommended value).
//!
//! Every rule looks at exactly one field. There are deliberately no cross-field rules, so the validity of one field
//! never depends on another and edits to different fields commute (§12).

use std::path::{Component, Path, Prefix};

use cb_types::llm::Lane;
use cb_types::settings::{EmbedProfile, ModelProfile, Settings};

/// One invalid field: its JSON pointer and a reason a person can read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Problem {
    pub(crate) pointer: String,
    pub(crate) reason: String,
}

/// Longest `keep_alive` accepted. A profile's keep_alive must be finite so an external server unloads our model by
/// itself even if the app crashes (§4.3); a day is far beyond any useful idle time.
const MAX_KEEP_ALIVE_SECS: f64 = 24.0 * 60.0 * 60.0;

/// Shortest `keep_alive` accepted. A shorter one unloads the model between the calls of one task, so every call pays a
/// reload (seconds for the 9B, about 30 s for Deep), which the fixed per-profile load options exist to prevent.
const MIN_KEEP_ALIVE_SECS: f64 = 60.0;

/// Every problem in `s` (empty when it is valid).
///
/// An empty `library_dir` is a problem too: a relative library root would resolve against the process's current
/// folder. The store fills an empty one from `AppDirs::default_library` before it validates a loaded file, so only
/// `Settings::default()` (never handed out by this crate) and an edit setting it to `""` have one.
pub(crate) fn problems(s: &Settings) -> Vec<Problem> {
    let mut out = Problems(Vec::new());

    if !s.library_dir.is_absolute() {
        out.add("/library_dir", "must be an absolute folder path");
    }

    let m = &s.models;
    if let Some(url) = &m.ollama_url {
        check_ollama_url(&mut out, "/models/ollama_url", url);
    }
    if let Some(exe) = &m.ollama_exe {
        check_ollama_exe(&mut out, "/models/ollama_exe", exe);
    }
    check_chat_profile(&mut out, "/models/primary", &m.primary);
    check_chat_profile(&mut out, "/models/fast", &m.fast);
    if let Some(deep) = &m.deep {
        check_chat_profile(&mut out, "/models/deep", deep);
    }
    if let Some(embedding) = &m.embedding {
        check_embed_profile(&mut out, "/models/embedding", embedding);
    }
    out.range_i(
        "/models/gpu_reservation_secs",
        m.gpu_reservation_secs,
        0,
        3600,
    );
    out.range_f(
        "/models/primary_min_decode_tok_s",
        f64::from(m.primary_min_decode_tok_s),
        0.0,
        1000.0,
    );

    let n = &s.network;
    out.range_i(
        "/network/max_requests_per_entry",
        n.max_requests_per_entry,
        0,
        64,
    );
    out.range_f(
        "/network/openalex_reserve_frac",
        n.openalex_reserve_frac,
        0.0,
        1.0,
    );
    if let Some(email) = &n.polite_email
        && !is_plausible_email(email)
    {
        out.add(
            "/network/polite_email",
            "must be an email address like name@example.org",
        );
    }

    let e = &s.editor;
    if !is_label(&e.font_family, 128, true) {
        out.add("/editor/font_family", "must be a font name");
    }
    out.range_f("/editor/font_size", f64::from(e.font_size), 6.0, 96.0);
    out.range_i("/editor/measure_chars", e.measure_chars, 20, 400);
    out.range_i("/editor/autosave_idle_ms", e.autosave_idle_ms, 250, 600_000);
    out.range_i(
        "/editor/autosave_max_ms",
        e.autosave_max_ms,
        1000,
        3_600_000,
    );
    let language_ok = (2..=35).contains(&e.language.len())
        && e.language
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if !language_ok {
        out.add(
            "/editor/language",
            "must be a language tag like en_US (letters, digits, '_' or '-')",
        );
    }

    out.range_f(
        "/dialogue/presence_penalty",
        f64::from(s.dialogue.presence_penalty),
        -2.0,
        2.0,
    );

    if let Some(hotkey) = &s.capture.global_hotkey
        && cb_types::Shortcut::parse(hotkey).is_none()
    {
        out.add(
            "/capture/global_hotkey",
            "must be a shortcut like ctrl-alt-j: one key with two of ctrl, alt, shift and win",
        );
    }

    out.range_f("/ui/ui_scale", f64::from(s.ui.ui_scale), 0.5, 3.0);

    let v = &s.video;
    out.range_i("/video/resume_delay_ms", v.resume_delay_ms, 500, 30_000);
    out.range_i(
        "/video/rewind_on_resume_secs",
        v.rewind_on_resume_secs,
        0,
        15,
    );
    out.range_i("/video/pause_after_chars", v.pause_after_chars, 1, 10);
    out.range_i("/video/skip_secs", v.skip_secs, 1, 60);
    out.range_f(
        "/video/default_speed",
        f64::from(v.default_speed),
        0.5,
        2.5,
    );

    out.0
}

/// `problems` formatted as one message (`"<pointer>: <reason>; ..."`).
pub(crate) fn describe(problems: &[Problem]) -> String {
    problems
        .iter()
        .map(|p| format!("{}: {}", p.pointer, p.reason))
        .collect::<Vec<_>>()
        .join("; ")
}

struct Problems(Vec<Problem>);

impl Problems {
    fn add(&mut self, pointer: impl Into<String>, reason: impl Into<String>) {
        self.0.push(Problem {
            pointer: pointer.into(),
            reason: reason.into(),
        });
    }

    fn range_i(&mut self, pointer: impl Into<String>, value: impl Into<i64>, min: i64, max: i64) {
        let value = value.into();
        if !(min..=max).contains(&value) {
            self.add(
                pointer,
                format!("must be between {min} and {max} (got {value})"),
            );
        }
    }

    fn range_f(&mut self, pointer: impl Into<String>, value: f64, min: f64, max: f64) {
        if !value.is_finite() || value < min || value > max {
            self.add(
                pointer,
                format!("must be a number between {min} and {max} (got {value})"),
            );
        }
    }
}

fn check_chat_profile(out: &mut Problems, at: &str, p: &ModelProfile) {
    check_model_name(out, at, &p.name);
    if p.lane == Lane::Embed {
        out.add(
            format!("{at}/lane"),
            "a chat model runs on the gpu or cpu lane",
        );
    }
    out.range_i(format!("{at}/num_ctx"), p.num_ctx, 512, 1_048_576);
    if let Some(num_gpu) = p.num_gpu {
        out.range_i(format!("{at}/num_gpu"), num_gpu, -1, 9999);
    }
    if let Some(num_thread) = p.num_thread {
        out.range_i(format!("{at}/num_thread"), num_thread, 1, 1024);
    }
    if let Some(draft) = p.draft_num_predict {
        out.range_i(format!("{at}/draft_num_predict"), draft, 0, 256);
    }
    check_keep_alive(out, &format!("{at}/keep_alive"), &p.keep_alive);
}

fn check_embed_profile(out: &mut Problems, at: &str, p: &EmbedProfile) {
    check_model_name(out, at, &p.name);
    out.range_i(format!("{at}/dims"), p.dims, 32, 8192);
    out.range_i(format!("{at}/num_ctx"), p.num_ctx, 256, 1_048_576);
    if let Some(num_thread) = p.num_thread {
        out.range_i(format!("{at}/num_thread"), num_thread, 1, 1024);
    }
    check_keep_alive(out, &format!("{at}/keep_alive"), &p.keep_alive);
}

fn check_model_name(out: &mut Problems, at: &str, name: &str) {
    if !is_label(name, 200, false) {
        out.add(
            format!("{at}/name"),
            "must be an Ollama model name like qwen3.5:9b",
        );
    }
}

fn check_keep_alive(out: &mut Problems, at: &str, keep_alive: &str) {
    match parse_go_duration(keep_alive) {
        Some(secs) if (MIN_KEEP_ALIVE_SECS..=MAX_KEEP_ALIVE_SECS).contains(&secs) => {}
        _ => out.add(
            at,
            "must be a duration from 1m to 24h, like \"15m\" or \"1h30m\"",
        ),
    }
}

/// `ollama_url` is parsed like `OLLAMA_HOST` by cb-ollama-host (`host`, `host:port` or a URL), so only its shape is
/// checked here: no blanks or control characters, and an explicit scheme must be http or https.
fn check_ollama_url(out: &mut Problems, at: &str, url: &str) {
    let shape_ok = is_label(url, 2048, false);
    let scheme_ok = match url.split_once("://") {
        Some((scheme, rest)) => {
            (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
                && !rest.is_empty()
        }
        None => true,
    };
    if !shape_ok || !scheme_ok {
        out.add(
            at,
            "must be a host, host:port or an http(s) URL, like http://127.0.0.1:11434",
        );
    }
}

/// The app only ever launches `ollama.exe serve` (§0), so an override must name an absolute `ollama.exe` on a local
/// drive (`C:\..` or `\\?\C:\..`). Network shares (`\\host\share\..`) and device paths are refused: settings.json
/// roams, and an executable on a share is a needless way to run code that is not on this machine.
fn check_ollama_exe(out: &mut Problems, at: &str, exe: &Path) {
    let named_ollama = exe
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("ollama.exe"));
    let on_local_drive = matches!(
        exe.components().next(),
        Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
    );
    if !exe.is_absolute() || !on_local_drive || !named_ollama {
        out.add(at, "must be the full path of ollama.exe on a local drive");
    }
}

/// Non-blank, at most `max_chars` characters, no control characters, no surrounding blanks and (unless
/// `allow_spaces`) no whitespace at all.
fn is_label(s: &str, max_chars: usize, allow_spaces: bool) -> bool {
    !s.is_empty()
        && s.chars().count() <= max_chars
        && s.trim() == s
        && s.chars()
            .all(|c| !c.is_control() && (allow_spaces || !c.is_whitespace()))
}

/// A light shape check (one `@`, a dotted domain, no blanks); the address is only ever sent to Crossref and NCBI as
/// a contact, never used to send mail.
fn is_plausible_email(email: &str) -> bool {
    if !is_label(email, 254, false) {
        return false;
    }
    let Some((local, domain)) = email.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !domain.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !domain.contains("..")
}

/// Parses a Go `time.ParseDuration` string (what Ollama accepts for a string `keep_alive`), returning seconds.
/// Accepts an optional sign, then one or more `<number><unit>` parts (`ns`, `us`, `µs`, `μs`, `ms`, `s`, `m`, `h`),
/// or the bare `"0"`. A unit-less number other than `0` is rejected, as Go does.
pub(crate) fn parse_go_duration(s: &str) -> Option<f64> {
    let (negative, mut rest) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    if rest == "0" {
        return Some(0.0);
    }
    if rest.is_empty() {
        return None;
    }
    let mut total = 0.0_f64;
    while !rest.is_empty() {
        let number_len = rest
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(rest.len());
        let (number, after) = rest.split_at(number_len);
        if !number.bytes().any(|b| b.is_ascii_digit()) || number.matches('.').count() > 1 {
            return None;
        }
        let unit_len = after
            .find(|c: char| c.is_ascii_digit() || c == '.')
            .unwrap_or(after.len());
        let (unit, next) = after.split_at(unit_len);
        let scale = match unit {
            "ns" => 1e-9,
            "us" | "\u{b5}s" | "\u{3bc}s" => 1e-6,
            "ms" => 1e-3,
            "s" => 1.0,
            "m" => 60.0,
            "h" => 3600.0,
            _ => return None,
        };
        let value: f64 = if number.starts_with('.') {
            format!("0{number}").parse().ok()?
        } else {
            number.parse().ok()?
        };
        total += value * scale;
        rest = next;
    }
    Some(if negative { -total } else { total })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn valid() -> Settings {
        Settings {
            library_dir: PathBuf::from(r"C:\Users\me\Documents\Common"),
            ..Settings::default()
        }
    }

    fn pointers(s: &Settings) -> Vec<String> {
        problems(s).into_iter().map(|p| p.pointer).collect()
    }

    #[test]
    fn defaults_and_recommended_profiles_are_valid() {
        assert_eq!(problems(&valid()), vec![]);
        assert_eq!(
            pointers(&Settings::default()),
            vec!["/library_dir".to_owned()],
            "an empty library_dir would be relative to the current folder; the store fills it before validating"
        );
        let mut s = valid();
        s.models.deep = Some(ModelProfile::recommended_deep());
        s.models.ollama_url = Some("http://127.0.0.1:11434".into());
        s.models.ollama_exe = Some(PathBuf::from(
            r"C:\Users\me\AppData\Local\Programs\Ollama\ollama.exe",
        ));
        s.network.polite_email = Some("me@example.org".into());
        assert_eq!(problems(&s), vec![]);
    }

    /// Makes one field of valid settings invalid.
    type Breaker = Box<dyn Fn(&mut Settings)>;

    #[test]
    fn each_rule_names_its_field() {
        let cases: Vec<(&str, Breaker)> = vec![
            (
                "/library_dir",
                Box::new(|s| s.library_dir = PathBuf::from(r"relative\lib")),
            ),
            ("/library_dir", Box::new(|s| s.library_dir = PathBuf::new())),
            (
                "/library_dir",
                Box::new(|s| s.library_dir = PathBuf::from(r"\no\drive")),
            ),
            (
                "/models/ollama_url",
                Box::new(|s| s.models.ollama_url = Some("ftp://host".into())),
            ),
            (
                "/models/ollama_url",
                Box::new(|s| s.models.ollama_url = Some(" host".into())),
            ),
            (
                "/models/ollama_url",
                Box::new(|s| s.models.ollama_url = Some(String::new())),
            ),
            (
                "/models/ollama_exe",
                Box::new(|s| s.models.ollama_exe = Some(PathBuf::from(r"C:\x\calc.exe"))),
            ),
            (
                "/models/ollama_exe",
                Box::new(|s| s.models.ollama_exe = Some(PathBuf::from("ollama.exe"))),
            ),
            (
                "/models/ollama_exe",
                Box::new(|s| {
                    s.models.ollama_exe = Some(PathBuf::from(r"\\203.0.113.9\share\ollama.exe"));
                }),
            ),
            (
                "/models/ollama_exe",
                Box::new(|s| {
                    s.models.ollama_exe = Some(PathBuf::from(r"\\?\UNC\host\share\ollama.exe"));
                }),
            ),
            (
                "/models/ollama_exe",
                Box::new(|s| s.models.ollama_exe = Some(PathBuf::from(r"\\.\C:\ollama.exe"))),
            ),
            (
                "/models/primary/name",
                Box::new(|s| s.models.primary.name = "qwen 9b".into()),
            ),
            (
                "/models/primary/lane",
                Box::new(|s| s.models.primary.lane = Lane::Embed),
            ),
            (
                "/models/primary/num_ctx",
                Box::new(|s| s.models.primary.num_ctx = 100),
            ),
            (
                "/models/fast/num_gpu",
                Box::new(|s| s.models.fast.num_gpu = Some(-2)),
            ),
            (
                "/models/fast/num_thread",
                Box::new(|s| s.models.fast.num_thread = Some(0)),
            ),
            (
                "/models/primary/draft_num_predict",
                Box::new(|s| s.models.primary.draft_num_predict = Some(-1)),
            ),
            (
                "/models/primary/keep_alive",
                Box::new(|s| s.models.primary.keep_alive = "-1".into()),
            ),
            (
                "/models/primary/keep_alive",
                Box::new(|s| s.models.primary.keep_alive = "0".into()),
            ),
            (
                "/models/primary/keep_alive",
                Box::new(|s| s.models.primary.keep_alive = "300".into()),
            ),
            (
                "/models/primary/keep_alive",
                Box::new(|s| s.models.primary.keep_alive = "48h".into()),
            ),
            (
                "/models/primary/keep_alive",
                Box::new(|s| s.models.primary.keep_alive = "1ns".into()),
            ),
            (
                "/models/fast/keep_alive",
                Box::new(|s| s.models.fast.keep_alive = "59s".into()),
            ),
            (
                "/models/deep/num_ctx",
                Box::new(|s| {
                    s.models.deep = Some(ModelProfile {
                        num_ctx: 0,
                        ..ModelProfile::recommended_deep()
                    });
                }),
            ),
            (
                "/models/embedding/dims",
                Box::new(|s| {
                    if let Some(e) = s.models.embedding.as_mut() {
                        e.dims = 0
                    }
                }),
            ),
            (
                "/models/gpu_reservation_secs",
                Box::new(|s| s.models.gpu_reservation_secs = 7200),
            ),
            (
                "/models/primary_min_decode_tok_s",
                Box::new(|s| s.models.primary_min_decode_tok_s = f32::NAN),
            ),
            (
                "/network/max_requests_per_entry",
                Box::new(|s| s.network.max_requests_per_entry = 1000),
            ),
            (
                "/network/openalex_reserve_frac",
                Box::new(|s| s.network.openalex_reserve_frac = 1.5),
            ),
            (
                "/network/polite_email",
                Box::new(|s| s.network.polite_email = Some("not an email".into())),
            ),
            (
                "/network/polite_email",
                Box::new(|s| s.network.polite_email = Some("a@b".into())),
            ),
            (
                "/editor/font_family",
                Box::new(|s| s.editor.font_family = "  ".into()),
            ),
            (
                "/editor/font_size",
                Box::new(|s| s.editor.font_size = 500.0),
            ),
            (
                "/editor/font_size",
                Box::new(|s| s.editor.font_size = f32::INFINITY),
            ),
            (
                "/editor/measure_chars",
                Box::new(|s| s.editor.measure_chars = 5),
            ),
            (
                "/editor/autosave_idle_ms",
                Box::new(|s| s.editor.autosave_idle_ms = 0),
            ),
            (
                "/editor/autosave_max_ms",
                Box::new(|s| s.editor.autosave_max_ms = 10),
            ),
            (
                "/editor/language",
                Box::new(|s| s.editor.language = "en US".into()),
            ),
            (
                "/dialogue/presence_penalty",
                Box::new(|s| s.dialogue.presence_penalty = 3.0),
            ),
            (
                "/capture/global_hotkey",
                Box::new(|s| s.capture.global_hotkey = Some("win shift j".into())),
            ),
            ("/ui/ui_scale", Box::new(|s| s.ui.ui_scale = 0.0)),
            (
                "/video/resume_delay_ms",
                Box::new(|s| s.video.resume_delay_ms = 100),
            ),
            (
                "/video/rewind_on_resume_secs",
                Box::new(|s| s.video.rewind_on_resume_secs = 30),
            ),
            (
                "/video/pause_after_chars",
                Box::new(|s| s.video.pause_after_chars = 0),
            ),
            ("/video/skip_secs", Box::new(|s| s.video.skip_secs = 0)),
            (
                "/video/default_speed",
                Box::new(|s| s.video.default_speed = 4.0),
            ),
        ];
        for (pointer, break_it) in cases {
            let mut s = valid();
            break_it(&mut s);
            assert_eq!(pointers(&s), vec![pointer.to_owned()], "case {pointer}");
            assert!(!describe(&problems(&s)).is_empty());
        }
    }

    #[test]
    fn optional_fields_may_be_absent() {
        let mut s = valid();
        s.models.embedding = None;
        s.models.deep = None;
        s.capture.global_hotkey = None;
        s.network.polite_email = None;
        s.models.primary.num_thread = None;
        s.models.primary.num_gpu = Some(-1);
        assert_eq!(problems(&s), vec![]);
    }

    #[test]
    fn boundary_values_are_accepted() {
        let mut s = valid();
        s.models.primary.keep_alive = "1m".into();
        s.models.fast.keep_alive = "60s".into();
        s.models.deep = Some(ModelProfile {
            keep_alive: "24h".into(),
            ..ModelProfile::recommended_deep()
        });
        s.models.ollama_exe = Some(PathBuf::from(r"\\?\D:\Tools\Ollama\OLLAMA.EXE"));
        s.library_dir = PathBuf::from(r"\\nas\home\Common");
        assert_eq!(
            problems(&s),
            vec![],
            "a library on a network share is allowed"
        );
    }

    #[test]
    fn go_durations_parse_like_ollama() {
        for (text, secs) in [
            ("15m", 900.0),
            ("10m", 600.0),
            ("30m", 1800.0),
            ("1h30m", 5400.0),
            ("1.5h", 5400.0),
            ("90s", 90.0),
            ("500ms", 0.5),
            (".5s", 0.5),
            ("1.s", 1.0),
            ("+5m", 300.0),
            ("2h0m0s", 7200.0),
            ("0", 0.0),
            ("-1m", -60.0),
        ] {
            let got = parse_go_duration(text).unwrap_or(f64::NAN);
            assert!((got - secs).abs() < 1e-9, "{text}: {got}");
        }
        for bad in [
            "", "-", "300", "5", "m", "5x", "1..5s", ".s", "5 m", "5M", "1h 30m", "∞",
        ] {
            assert_eq!(parse_go_duration(bad), None, "{bad:?}");
        }
    }
}
