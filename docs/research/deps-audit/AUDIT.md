# Dependency audit: Cargo.lock as of 2026-12-16

Scope: `C:\Users\evanp\Common Book\Cargo.lock` (read-only), 21 workspace members (`cb-*` plus `xtask`).
Method: `cargo metadata --format-version 1 --locked` (all platforms, and again with `--filter-platform x86_64-pc-windows-msvc`), `cargo tree --locked --offline --target x86_64-pc-windows-msvc` (the real feature resolver), one OSV batch query covering every locked crate version, rustsec.org for cross-checking, and the existing build-script output under `target/p0` for build-tool evidence. Nothing was built or installed, and the lockfile was not modified.

> **Important caveat:** **gpui / gpui-kit is not in this lockfile.** No UI crate is a workspace member yet, so this audit covers only the backend crates. gpui will add a large subtree (font shaping, image codecs, DirectX/DirectWrite bindings and more). Re-run this audit once the UI crate lands.

## 1. Counts

| Set | External crates |
|---|---|
| Everything in Cargo.lock (all targets, including dev) | 344 |
| Reachable on x86_64-pc-windows-msvc (normal + build + dev) | 274 |
| Windows normal deps (incl. proc-macros) | 246 |
| **Linked into Windows binaries** (`-e normal,no-proc-macro`) | **219** (list: `shipped-crates.tsv`) |

The "linked" set is a superset of what the final app ships, because it also includes the `cb-testkit`, `cb-eval` and `xtask` binaries.

All 344 packages come from crates.io. None come from git or a path, and every one declares an SPDX `license` field, so none fall back to `license-file` or are UNKNOWN.

## 2. License families

### Flags: GPL / AGPL / LGPL / SSPL / unknown
**None are in effect.**
- `r-efi 7.2.0` is licensed `MIT OR Apache-2.0 OR LGPL-2.1-or-later`. That is a disjunction, so we take MIT. It is also UEFI-only and is not compiled on Windows (it appears only through `getrandom`'s UEFI target). No action needed.
- Nothing under GPL, AGPL, SSPL, or any non-SPDX or unknown license appears anywhere in the lockfile.

### Shipped set (219 crates) by family
| Family | Count | Obligation in a binary distribution |
|---|---|---|
| MIT / Apache-2.0 dual or multi (incl. Unlicense OR MIT, 0BSD, Zlib OR ..., Apache-2.0 OR BSL-1.0) | 138 | Pick MIT and include the copyright and license text |
| MIT only | 43 | Include the copyright and license text |
| Apache-2.0 only (`similar`, `sync_wrapper`, `zopfli`) | 3 | Include the license, and include NOTICE content if the crate has a NOTICE file |
| **MPL-2.0** (`cssparser`, `dtoa-short`, `selectors`, `nucleo-matcher`, `option-ext`, `spellbook`) | 6 | **File-level weak copyleft.** Fine in a binary of any license if (a) we tell recipients where the MPL source is (crates.io/repo URL) and (b) we publish any modifications we make to those files. **Do not patch or vendor these crates.** |
| Unicode-3.0 / Unicode-DFS-2016 (ICU4X `icu_*`, `zerovec`, `yoke`, `tinystr`, `litemap`, `writeable`, `zerotrie`, `zerofrom`, `potential_utf`, `finl_unicode`, `unicode-normalization`) | 17 | Include the Unicode license text in the documentation |
| ISC (`aws-lc-rs`, `aws-lc-sys`, `rustls-webpki`, `untrusted`, `scraper`, `ego-tree`) | 6 | Include the copyright and license text |
| BSD-3-Clause (`subtle`, plus `encoding_rs` as an AND component) | 2 | Include the copyright, conditions and disclaimer. The third clause forbids using the authors' names for endorsement. |
| BSD-2-Clause (`comrak`) | 1 | Include the copyright, conditions and disclaimer |
| Zlib (`foldhash`, `zlib-rs`) | 2 | Attribution not required in binaries (only misrepresentation is barred). List them anyway. |
| BSL-1.0 (`xxhash-rust`) | 1 | Not required for binary-only distribution. List it anyway. |

Where the MPL crates come from: `scraper` (cb-scholar) brings in `cssparser`, `selectors` and `dtoa-short`. `cb-core` uses `nucleo-matcher` directly. `cb-spell` uses `spellbook` directly. `directories` (cb-settings) brings in `option-ext` through `dirs-sys`. `cssparser-macros` (MPL) is a proc-macro, so it runs only at build time.

C code built into the binary that is not obvious from crate names:
- **AWS-LC**, via `aws-lc-sys`. It is OpenSSL/BoringSSL-derived and the crate's license expression covers ISC, Apache-2.0, MIT, BSD-3-Clause and MIT-0. The notice must reproduce its upstream LICENSE file, which includes the OpenSSL/SSLeay heritage text.
- **SQLite amalgamation**, via `libsqlite3-sys` with `bundled`. SQLite itself is public domain. Acknowledge it anyway.

Decision: **the license set is acceptable for a closed or any-licensed desktop app.** It needs a generated third-party notices file (see `THIRD-PARTY-NOTICES.md`) and the MPL source pointers.

## 3. Duplicate versions

The real Windows tree (`cargo tree -d -e normal,build --target x86_64-pc-windows-msvc`) contains these duplicates:

| Crate | Versions | Pulled by |
|---|---|---|
| `windows` / `windows-core` / `-collections` / `-future` / `-implement` / `-interface` / `-numerics` / `-result` / `-strings` / `-threading` / `-link` | 0.62.x line (`windows-link` 0.2.1) and 0.101.0 | `sysinfo 0.40.5` uses the 0.62 line. `process-wrap 11.1.0` uses 0.101. |
| `windows-sys` | 0.61.2 and 0.101.0 | 0.61 comes from tokio, mio, socket2, tempfile, quinn-udp, rustls-platform-verifier and nu-ansi-term. 0.101 comes from `cb-docs`, `cb-ollama-host` and `cb-settings` directly, plus `dirs-sys`. |
| `base64` | 0.22.1 and 0.23.1 | `docx-rs` uses 0.22 and `reqwest` uses 0.23 |
| `syn` | 2.0.119 and 3.0.10 | `phf_macros`/comrak and others use syn 2. `jiff-static` uses syn 3. This costs build time only, since both are proc-macro deps. |

These exist in the lockfile but are not built on Windows: `getrandom 0.2.17` (via `ring`), `windows-sys 0.52`, `windows-targets 0.52` with its `windows_*` 0.52 shims, and `windows-link 0.100`.

Impact: mostly compile time, from two full `windows` crate trees. Binary size is a minor concern. Optional cleanup: our three crates could use `windows-sys = "0.61"` to match the tokio ecosystem, which would remove one `windows-sys` copy, but the 0.101 `windows` tree from `process-wrap` stays regardless. The other duplicates come from upstream crates and cannot be fixed by us. This is not a blocker.

## 4. Build scripts and native tools

Tools on this machine (checked with `Get-Command`): **cmake, nasm, perl, clang/libclang and ninja are absent.** `LIBCLANG_PATH` is unset. Go is present. MSVC cl/link are not on the plain PATH, but the `cc` crate finds VS 18 BuildTools (MSVC 14.50) through the registry.

| Crate | Native work | Needs cmake/nasm/perl/libclang? | Evidence |
|---|---|---|---|
| `aws-lc-sys 0.48.0` (via rustls → reqwest, quinn) | Compiles AWS-LC C with the `cc` builder | **No.** It uses pregenerated "universal" bindings, so no bindgen or libclang. The `prebuilt-nasm` feature is on, and with NASM absent it links the shipped `.obj` files. It uses the CC builder, not cmake. | **Verified.** `target/p0/debug/build/aws-lc-sys/*/run/stdout` contains `Building with: CC`, `rustc-cfg=universal`, `NASM command not found` and the prebuilt `.obj` files in `out/`. The builder logic is in `aws-lc-sys-0.48.0/builder/main.rs`. |
| `libsqlite3-sys 0.41.0` (`bundled`) | Compiles the SQLite amalgamation with cc | No. It uses `bundled_bindings`. | **Verified:** the build output links `static=sqlite3` |
| `ring 0.17.14` | Would compile C and asm | Never built on Windows | **Verified:** `cargo tree --target x86_64-pc-windows-msvc -i ring` prints nothing. It is enabled only by feature unification for other targets. |
| `sqlite-wasm-rs`, `jni`, `nix`, `objc2-*`, `security-framework`, `wasm-bindgen` | n/a | Not built on Windows | metadata `--filter-platform` |
| All others (`serde`, `libc`, `proc-macro2`, `httparse`, `icu_*_data`, `winapi`, `windows_*` shims and the rest) | Pure-Rust cfg probes | No | Inspection of crate types |

Watch-outs that would turn on cmake or NASM:
- Setting `AWS_LC_SYS_CMAKE_BUILDER=1`, `AWS_LC_SYS_NO_ASM` or `AWS_LC_SYS_PREBUILT_NASM=0`.
- Enabling the `fips` or `bindgen` features of `aws-lc-rs`.
- Cross-building for a target without pregenerated bindings.

Keep CI environments free of those variables. Alternatively, switch reqwest to `rustls-no-provider` with the `ring` provider; ring ships pregenerated Windows assembly and also needs no NASM. That would also drop the ~1 MB AWS-LC C build.

## 5. Security advisories (RustSec)

Method: one OSV `querybatch` over all 344 crate@version pairs (the request contained only crate names and versions). OSV mirrors the RustSec advisory-db, including informational and unmaintained entries. That coverage was checked against known positives: `atty 0.2.14` returned RUSTSEC-2021-0145 and 2024-0375, `instant 0.1.13` returned 2024-0384, and `paste 1.0.15` returned 2024-0436. The `zip` findings were cross-checked on rustsec.org/packages/zip.html. Because this covered every crate, it is a superset of the requested "top 40".

**Result: exactly one crate is affected: `zip 8.6.0`.** It is pulled in only by `docx-rs 0.4.22` (cb-docs), with `default-features = false, features = ["deflate"]`.

| Advisory | Summary | Fixed in | Reachable for us? |
|---|---|---|---|
| RUSTSEC-2026-0548 (CVE-2026-115905) | `ZipStreamReader` local vs. central header name differential | 9.0.5 | No. docx-rs does not use `ZipStreamReader`. |
| RUSTSEC-2026-0546 (CVE-2026-115908) | `ZipArchive::extract` writes outside the destination via symlinks | 9.0.0 | No. We never call `extract`. |
| RUSTSEC-2026-0369 | `extract()` applies Unix permissions through symlinks | 9.0.0 | No. `extract` is not used, and these are Unix permissions. |
| RUSTSEC-2026-0368 | `extract` creates symlinks pointing outside the destination | 9.0.0 | No |
| RUSTSEC-2026-0367 | SUID/SGID bits preserved on extraction | 9.0.0 | No. Unix-only, and `extract` is not used. |
| RUSTSEC-2026-0429 (CVE-2026-115909) | `extract` aborts on a symlink entry with a huge declared size | 9.0.0 | No |
| RUSTSEC-2026-0547 (CVE-2026-115907) | Legacy Shrink/Reduce/Implode decoders preallocate the declared size | 9.0.0 | No. The `legacy-zip` feature is not enabled. |
| RUSTSEC-2026-0545 (CVE-2026-115906) | AES entries returned without an HMAC check | 9.0.0 | No. The `aes-crypto` feature is not enabled. |

Upstream state on crates.io (checked 2026-12-16): `docx-rs` 0.4.22 is the latest release (2026-07-21) and requires `zip ^8.6.0`. `zip` is at 9.9.0. **We cannot reach a fixed zip without a docx-rs release or a fork.**

Decision: the risk is **acceptable for now**. cb-docs uses docx-rs to write DOCX (export), and a grep of `crates/` found no `read_docx` or `ZipArchive` use. Three follow-ups:
1. Add these 8 IDs to the `deny.toml` / audit ignore list, with the justification "zip used only by docx-rs for writing; extract/stream/AES/legacy not reachable". Re-check whenever docx-rs updates.
2. If DOCX **import** is ever added, re-evaluate, because docx-rs reading parses untrusted zips. The reachable paths are still not `extract`, but this needs a fresh look.
3. File or track an upstream docx-rs issue to bump to zip 9.

No other crate (rustls, aws-lc-rs, reqwest, hyper, h2, tokio, rusqlite/SQLite, quick-xml, html5ever, scraper, comrak, pulldown-cmark, tracing-subscriber, sysinfo and the rest) has an advisory matching its locked version. OSV also returned no unmaintained or unsound advisories.

## 6. Verified vs. assumed

Verified:
- Every package and license comes from `cargo metadata --locked`. The Windows-only sets come from `cargo tree --target x86_64-pc-windows-msvc`.
- The OSV results for all 344 versions, the zip advisory details, the rustsec.org cross-check, and the crates.io latest versions of docx-rs and zip.
- The aws-lc-sys and libsqlite3-sys build behaviour, from real build-script output in `target/p0` produced by another workflow, plus the builder source.
- That `ring` is not compiled on Windows.

Assumed or not checked:
- Reachability of the zip advisories rests on a grep of `crates/` and on what docx-rs is known to do, not on a call-graph analysis.
- Which crates carry Apache NOTICE files was not checked.
- Yanked status of locked versions was not checked; cargo-audit/cargo-deny would report it.
- Dictionary data for `spellbook` (Hunspell `.dic`/`.aff`) and any bundled fonts or model files are **not crates**, so they are not covered here.
- OSV mirror lag relative to advisory-db HEAD is possible, but small.
