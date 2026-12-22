# Third-party notices: draft outline for the About page

Status: draft outline based on Cargo.lock as of 2026-12-16. Final text must be **generated** from the lockfile at release time (for example with `cargo about generate` or a small `xtask notices` that reads `cargo metadata` and each crate's LICENSE/COPYRIGHT/NOTICE files). Do not hand-maintain it. The full list of linked crates is in `shipped-crates.tsv` (219 crates, Windows x86_64). **The gpui/gpui-kit UI tree is not in the lockfile yet**, so regenerate this once it is.

## About page layout (UI)

1. **Header.** "Common Book includes open-source software. We are grateful to its authors." Add a link to "View all notices", which opens the full text, and an "Open source licenses" button that saves or opens the generated `THIRD-PARTY-NOTICES.txt` shipped next to the exe.
2. **Highlighted components.** A short list with one line each:
   - SQLite. Public domain.
   - AWS-LC (TLS crypto, via rustls). ISC / Apache-2.0 / OpenSSL heritage.
   - rustls. Apache-2.0 / ISC / MIT.
   - ICU4X Unicode data. Unicode License v3.
   - comrak and pulldown-cmark (Markdown). BSD-2-Clause and MIT.
   - spellbook (Hunspell-compatible spell checker). MPL-2.0.
   - The Tokio, reqwest and hyper stack. MIT.
   - gpui / gpui-kit. Pending, to be added when it lands.
3. **MPL-2.0 source availability statement.** This is required. Use wording such as: "The following components are licensed under the Mozilla Public License 2.0. Their unmodified source code is available at the links shown." Then list each crate with its version and repository URL:
   - cssparser 0.38.0
   - selectors 0.41.0
   - dtoa-short 0.3.5
   - nucleo-matcher 0.3.1
   - option-ext 0.2.0
   - spellbook 0.4.2
4. **Full notices.** These are grouped by license text, so each license text appears once, followed by its crate list and the per-crate copyright lines.

## Full notices file: section outline

### A. Components with bundled native code
- **SQLite** (via libsqlite3-sys 0.41.0, bundled amalgamation). Public-domain dedication. Credit only.
- **AWS-LC** (via aws-lc-sys 0.48.0 / aws-lc-rs 1.20.0). Reproduce the upstream `LICENSE` in full: the ISC, Apache-2.0, OpenSSL and SSLeay sections, plus the MIT and BSD-3-Clause parts for third-party files.
- **Microsoft WebView2 loader** (`WebView2LoaderStatic.lib`, linked in by webview2-com-sys 0.39.1; added 2026-12-21). BSD-3-Clause. The crate names only its own MIT licence and carries no notice for this file: take it from Microsoft's NuGet package `Microsoft.Web.WebView2`.

### B. Apache License 2.0
- License text once.
- Crates that are dual-licensed with MIT are listed under MIT (section C), because we elect MIT for them.
- Apache-2.0-only crates: `similar`, `sync_wrapper`, `zopfli`.
- Append the content of any `NOTICE` file shipped by these crates. The release step must check for these files.

### C. MIT License
- About 181 crates: the 43 MIT-only crates plus the dual-licensed ones where we elect MIT. Examples include tokio, hyper, h2, tower*, tracing*, reqwest, serde, rusqlite, docx-rs, zip, quick-xml and sysinfo.
- Generate a copyright line per crate from its LICENSE file, or from `authors` as a fallback, and give the license text once.

### D. ISC License
- aws-lc-rs, rustls-webpki, untrusted, scraper, ego-tree. rustls itself is listed under C, elected as MIT.

### E. BSD-3-Clause
- subtle 2.6.1.
- encoding_rs 0.8.44. Its BSD-3-Clause part covers the WHATWG-derived index data.

### F. BSD-2-Clause
- comrak 1.4.0

### G. Mozilla Public License 2.0
- Full MPL-2.0 text, plus the source links from layout item 3.

### H. Unicode License v3 / Unicode-DFS-2016
- icu_collections, icu_locale_core, icu_normalizer(_data), icu_properties(_data), icu_provider, litemap, potential_utf, tinystr, writeable, yoke, zerofrom, zerotrie, zerovec (all Unicode-3.0).
- unicode-normalization: the Unicode part of its (MIT OR Apache-2.0) AND Unicode-3.0 expression.
- finl_unicode: Unicode-DFS-2016.

### I. Zlib License
- foldhash 0.2.0, zlib-rs 0.6.10. Attribution is not required in binaries, but list them as a courtesy.

### J. Boost Software License 1.0
- xxhash-rust 0.8.21. Not required for binary-only distribution, but list it as a courtesy.

### K. Non-crate assets (to be filled in; not covered by the cargo audit)
- Spell-check dictionaries (`.dic`/`.aff`) used by cb-spell. The license depends on the source, for example SCOWL/en_US. **Required if bundled.**
- Fonts bundled by the UI.
- Icons and other assets from the UI kit.
- AI model: the Qwen model is downloaded and run by the user's Ollama install, not shipped by us. A courtesy credit is enough, but confirm the license of the model variant (Apache-2.0 for most Qwen releases).
- Ollama (MIT): credit only if we bundle or launch-install it. Otherwise mention it as a required external dependency.

## Generation checklist (release step)
- [ ] Run `cargo metadata --locked --filter-platform x86_64-pc-windows-msvc` for license fields, and restrict the set to the shipped app binary's normal, non-proc-macro dependencies (for example via `cargo tree --locked --target x86_64-pc-windows-msvc -e normal,no-proc-macro`; `cargo metadata` has no `-e` flag), excluding `xtask`, `cb-eval` and `cb-testkit`.
- [ ] Fail the build if any license is outside the allow-list: MIT, Apache-2.0, ISC, BSD-2/3-Clause, Zlib, BSL-1.0, Unicode-3.0, Unicode-DFS-2016, MPL-2.0, 0BSD, Unlicense, CC0-1.0, MIT-0, CDLA-Permissive-2.0.
- [ ] Collect LICENSE*/COPYRIGHT*/NOTICE* from each crate's registry source.
- [ ] Emit `THIRD-PARTY-NOTICES.txt` next to the exe and embed the same text in the About page.
