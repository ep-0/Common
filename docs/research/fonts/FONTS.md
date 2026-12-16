# Fonts for the Studio UI: plan

Status: research only. No font files were downloaded and no code was changed.
Date: 2026-12-16. Inputs: the `<helmet>` font link and the inline CSS in
`docs/mockups/project/Studio-*.dc.html` (read only), the gpui 0.3.0 and
gpui_platform_windows 0.3.0 sources in the cargo registry, the GitHub API and raw
files for google/fonts, and Microsoft Learn (DirectWrite).

## 1. What the mockups use

All nine Studio mockups (Write, Book, Capture, Command, Dialogue, History, Insert,
Settings, Welcome) load the same stylesheet:

```
https://fonts.googleapis.com/css2?family=Inter:wght@400;500;600
  &family=Source+Serif+4:ital,opsz,wght@0,8..60,400;0,8..60,600;1,8..60,400&display=swap
```

| Role | CSS stack in mockups | Weights/styles used |
|---|---|---|
| UI chrome (13 px base, 12.5 px meta) | `Inter, 'Segoe UI', sans-serif` | 400, 500, 600 roman (no Inter italic anywhere) |
| Prose, quotes, headings | `'Source Serif 4', Georgia, serif` | 400 roman (body 17/30, quotes 19/28), 600 roman (H1 36/44, H2 24/32), 400 italic (quote cards 15/22, 17/26) |

The mockups' own fallbacks are Segoe UI (sans) and Georgia (serif), and that is the
fallback plan here too. Note: `docs/DESIGN.md` (§2.1, `EditorSettings`) still says the
editor default is "Georgia 17 px". If these fonts ship, the default should become
"Source Serif 4" with Georgia as the fallback. That is for the DESIGN.md owners to
change; this task did not edit it.

## 2. Families, license, source

| Family | License | Official source (pin this) | Upstream |
|---|---|---|---|
| Inter | SIL OFL 1.1, no Reserved Font Name. `OFL.txt` header: "Copyright 2020 The Inter Project Authors (https://github.com/rsms/inter)" | `google/fonts` `ofl/inter/` (last commit touching it: `dbfdcd6cf817c18d0ea706577a40d9c490f2d821`, 2026-12-02) | rsms/inter v4.1 (GF build from the googlefonts/inter fork) |
| Source Serif 4 | SIL OFL 1.1. The `OFL.txt` header says "Copyright 2014 The Source Serif 4 Project Authors (https://github.com/adobe-fonts/source-serif)". The copyright embedded in the font (METADATA.pb) also says "with Reserved Font Name 'Source'". | `google/fonts` `ofl/sourceserif4/` (last commit: `b1748ccf964b7a3507317005b54e34c421cd2337`, 2026-11-18) | adobe-fonts/source-serif (release 4.005R) |

Because "Source" is a Reserved Font Name, ship the Source Serif 4 files unmodified:
don't subset, rename, or re-instance them. A modified copy can't use the name
"Source". Inter has no RFN, but the same rule keeps things simple.

## 3. Files we need (decision: variable TTFs from google/fonts)

Sizes are byte counts from the GitHub contents API (verified):

| File (google/fonts path) | Bytes | Provides |
|---|---|---|
| `ofl/inter/Inter[opsz,wght].ttf` | 876,576 | Inter roman. wght 100-900, opsz 14-32. Named instances give Regular 400, Medium 500, SemiBold 600 |
| `ofl/sourceserif4/SourceSerif4[opsz,wght].ttf` | 1,209,508 | Source Serif 4 roman. wght 200-900, opsz 8-60. Regular 400, Semibold 600 |
| `ofl/sourceserif4/SourceSerif4-Italic[opsz,wght].ttf` | 855,432 | Source Serif 4 italic. Italic 400, and Semibold Italic 600 for bold+italic Markdown runs |
| `ofl/inter/OFL.txt` | 4,377 | License text (ship it) |
| `ofl/sourceserif4/OFL.txt` | 4,400 | License text (ship it) |
| **Total fonts** | **2,941,516 (about 2.81 MiB)** | added to the .exe through `include_bytes!` |

Optional: `ofl/inter/Inter-Italic[opsz,wght].ttf` (906,596 B) is needed only if the UI
ever sets Inter in italic, which the mockups never do. Without it, an italic UI request
falls back to the closest Inter face, which is upright.

Why variable files rather than statics:
- google/fonts carries only the variable TTFs for these two families. The static TTFs
  are only in the foundry zips (Inter-4.1.zip is 33.7 MB; source-serif-4.005_Desktop.zip
  is 17.6 MB). Those are larger to fetch and harder to pin, and we didn't measure the
  size of the static files inside them.
- Three files cover all six faces we use (plus semibold italic), at about 2.8 MiB.
- gpui's Windows backend handles named instances: see section 4.

Fallback option if the section 6 smoke test fails: use the static TTFs from the foundry
releases. For Inter v4.1 zip that is `extras/ttf/Inter-Regular.ttf`, `Inter-Medium.ttf`
and `Inter-SemiBold.ttf`. For source-serif 4.005R Desktop it is the TTF
`SourceSerif4-Regular`, `-It`, `-Semibold` and `-SemiboldIt`. The file paths inside the
zips are assumed and have not been checked. The embedding code doesn't change, only the
file list.

## 4. How gpui 0.3 loads bundled fonts (verified in source)

- API: `cx.text_system().add_fonts(Vec<Cow<'static, [u8]>>) -> anyhow::Result<()>`
  (`gpui-0.3.0/src/text_system.rs:304`). It clears the font-id cache and bumps the
  font generation. `App::text_system()` is at `app.rs:398`. gpui's own examples
  (`examples/example_support/fonts.rs`, `examples/text.rs`) do exactly
  `Cow::Borrowed(include_bytes!(...).as_slice())`.
- gpui-kit 1.0 / gpui-kit-assets 1.0 have no font assets or font loading: the assets
  crate bundles only Lucide SVG icons. gpui-component's `Theme` defaults
  `font_family` to `".SystemUIFont"`, which resolves to the Windows UI font (Segoe UI),
  and the app can set `Theme::global_mut(cx).font_family`. So fonts are the app's
  job: `include_bytes!` plus `add_fonts` at startup. No `AssetSource` is involved.
- Windows backend (`gpui_platform_windows-0.3.0/src/direct_write.rs`):
  - `add_fonts` (lines 300-336) wraps each slice with
    `IDWriteInMemoryFontFileLoader::CreateInMemoryFontFileReference` (owner = None),
    calls `IDWriteFontSetBuilder1::AddFontFile`, then rebuilds a custom
    `IDWriteFontCollection1` with `CreateFontCollectionFromFontSet`. This needs
    Windows 10 1703 or later, which gpui already requires.
  - Font selection (lines 254-298, 405-462) searches the custom collection first, then
    the system collection, with `IDWriteFontSet::GetMatchingFonts(family, weight,
    STRETCH_NORMAL, style)`. It takes the matching `IDWriteFontFaceReference`, calls
    `CreateFontFace()` and keeps an `IDWriteFontFace3`. Our "Inter" is found before any
    system-installed Inter.
  - Layout, shaping and rasterization all go through DirectWrite
    (`CreateTextLayout`, `CreateGlyphRunAnalysis`, `TranslateColorGlyphRun`) with that
    face. Nothing in the crate parses font tables itself: a grep for
    skrifa/read-fonts/swash/GetFontTable found nothing.
- Variable fonts: Microsoft's "OpenType variable font support in DirectWrite"
  (Learn) says that since Windows 10 Creators Update (1703), the existing APIs fully
  support named instances: enumeration, selection, layout, shaping and rendering. Arbitrary
  (non-named) instances aren't reachable through those APIs, and gpui calls nothing
  axis-related (no `IDWriteFontFace5` axis values, no `SetAutomaticFontAxes`). The
  exceptions Microsoft lists (third-party rasterizer, reading the font data directly)
  don't apply to gpui's Windows path. Conclusion: requests for 400, 500 or 600 should
  map to the Regular, Medium and SemiBold named instances. That is inferred from the
  source and the docs; it hasn't been run.
  - Limitation: opsz stays at each named instance's value, so there's no automatic
    optical sizing. Browsers use opsz equal to the px size, so the mockup's 36 px
    serif H1 gets display-style opsz there. In gpui it will look slightly heavier and
    looser. Inter's UI text is unaffected (opsz minimum is 14 and the UI is 12.5-13 px).
- Missing family: `TextSystem::resolve_font_uncached` (text_system.rs:578-640) logs a
  warning and falls back through a fixed stack (`.ZedMono`, `.ZedSans`, Helvetica,
  **Segoe UI**, ..., Arial). It never falls back to a serif, so the app must pick
  Georgia itself.
- `Font::fallbacks` (per-glyph cascade, `generate_font_fallbacks`, lines 338-394)
  looks names up **only in the system collection**, then appends the system fallback
  mappings. Embedded fonts can't be listed there. "Segoe UI", "Georgia",
  "Segoe UI Symbol" and "Segoe UI Emoji" can.

## 5. Embedding plan

Layout, in the future UI crate (name to be decided, for example `crates/cb-app`):

```
assets/fonts/Inter[opsz,wght].ttf
assets/fonts/SourceSerif4[opsz,wght].ttf
assets/fonts/SourceSerif4-Italic[opsz,wght].ttf
assets/fonts/OFL-Inter.txt            (verbatim ofl/inter/OFL.txt)
assets/fonts/OFL-SourceSerif4.txt     (verbatim ofl/sourceserif4/OFL.txt)
assets/fonts/SOURCES.md               (google/fonts commit SHA + SHA-256 of each file)
```

Sketch (not compiled):

```rust
// fonts.rs
use std::borrow::Cow;
use gpui::{App, SharedString};

pub const UI_SANS: &str = "Inter";
pub const PROSE_SERIF: &str = "Source Serif 4";
const UI_FALLBACK: &str = "Segoe UI";
const PROSE_FALLBACK: &str = "Georgia";

static EMBEDDED: [&[u8]; 3] = [
    include_bytes!("../assets/fonts/Inter[opsz,wght].ttf"),
    include_bytes!("../assets/fonts/SourceSerif4[opsz,wght].ttf"),
    include_bytes!("../assets/fonts/SourceSerif4-Italic[opsz,wght].ttf"),
];

pub struct Families { pub ui: SharedString, pub prose: SharedString }

/// Call once at startup, before the first window lays out text.
pub fn install(cx: &mut App) -> Families {
    let fonts = EMBEDDED.iter().map(|b| Cow::Borrowed(*b)).collect();
    if let Err(e) = cx.text_system().add_fonts(fonts) {
        log::warn!("embedded fonts failed to load, using system fonts: {e:#}");
    }
    let names = cx.text_system().all_font_names();
    let pick = |want: &'static str, fallback: &'static str| -> SharedString {
        if names.iter().any(|n| n == want) { want.into() } else { fallback.into() }
    };
    Families { ui: pick(UI_SANS, UI_FALLBACK), prose: pick(PROSE_SERIF, PROSE_FALLBACK) }
}
```

Then set `Theme::global_mut(cx).font_family = families.ui`, and have the editor, quote
cards and headings use `families.prose`. When the user's `EditorSettings.font_family`
names a font that isn't installed, use `families.prose` instead.

- One `add_fonts` call with all three files. It is all-or-nothing in practice: the
  first bad file returns `Err`, and the collection is rebuilt only on success.
- The 2.8 MiB of bytes is baked into the binary through `include_bytes!`. The in-memory
  loader with `owner = None` probably copies the data again at runtime, about +2.8 MiB
  of RAM. That comes from the DirectWrite API docs as remembered, not re-checked.
- Licensing obligations (OFL 1.1 sections 2 and 4): ship both OFL files beside the exe
  in the installer or zip, and show them in Settings > About > Licenses (for example
  `include_str!` of the two files). Don't sell the fonts on their own. Don't modify the
  Source Serif 4 files.
- Get the files with one pinned fetch script run by a developer, using the raw URLs at
  the commit SHAs above. Commit the TTFs to the repo so builds don't need the network.
  Check SHA-256 in `SOURCES.md`.

## 6. Verification still needed (cheap, after the files are fetched)

1. `all_font_names()` lists exactly "Inter" and "Source Serif 4", and no extra
   optical-size families such as "Source Serif 4 Display". If the VF's named instances
   include opsz variants, DirectWrite's WSS projection may expose them as separate
   families. That would be useful, for example a Subhead/Display family for headings,
   but the names must be known.
2. Named-instance switching: in a small gpui test window, `layout_line("Hamburgefonstiv")`
   in Inter at 13 px with `FontWeight(400.)` and with `FontWeight(600.)` should give
   different widths. Do the same for Source Serif 4 at 400 and 600, and for italic.
   If the widths are equal, gpui is rendering the default instance, and we switch to
   the statics from section 3.
3. Visual check against `Studio-Write.dc.html` at 100%, 125% and 150% scaling. This
   includes the serif H1 at 36 px, where the opsz difference shows.
4. Rename `Inter[opsz,wght].ttf` to a name without brackets only if a tool such as the
   installer chokes on them. `include_bytes!` accepts brackets fine.
