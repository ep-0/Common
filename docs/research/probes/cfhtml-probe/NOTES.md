# CF_HTML probe: notes

The crate (`src/lib.rs`) holds pure functions only. None of the APIs below are called in it.
Paths and signatures were read from the local registry copies of **windows-sys 0.101.0**
(the workspace pins `windows-sys = "0.101"`) and **0.61.2**. They are identical in both versions.

## windows-sys 0.101 items for "HTML + plain text in one session"

| Item | Path | Signature / value | Cargo feature |
|---|---|---|---|
| `RegisterClipboardFormatW` | `Win32::System::DataExchange` | `(lpszformat: PCWSTR) -> u32` (0 = failure) | `Win32_System_DataExchange` |
| `OpenClipboard` | `Win32::System::DataExchange` | `(hwndnewowner: HWND) -> BOOL` | same |
| `EmptyClipboard` | `Win32::System::DataExchange` | `() -> BOOL` | same |
| `SetClipboardData` | `Win32::System::DataExchange` | `(uformat: u32, hmem: HANDLE) -> HANDLE` (null = failure) | same |
| `CloseClipboard` | `Win32::System::DataExchange` | `() -> BOOL` | same |
| `GetClipboardData` (read) | `Win32::System::DataExchange` | `(uformat: u32) -> HANDLE` | same |
| `IsClipboardFormatAvailable` (read) | `Win32::System::DataExchange` | `(format: u32) -> BOOL` | same |
| `GetClipboardSequenceNumber` (optional) | `Win32::System::DataExchange` | `() -> u32` | same |
| `GlobalAlloc` | `Win32::System::Memory` | `(uflags: GLOBAL_ALLOC_FLAGS, dwbytes: usize) -> HGLOBAL` | `Win32_System_Memory` |
| `GlobalLock` / `GlobalUnlock` / `GlobalSize` | `Win32::System::Memory` | `(HGLOBAL) -> *mut c_void` / `-> BOOL` / `-> usize` | same |
| `GMEM_MOVEABLE` | `Win32::System::Memory` | `GLOBAL_ALLOC_FLAGS = 2` | same |
| `GlobalFree` | `Win32::Foundation` | `(hmem: HGLOBAL) -> HGLOBAL` | `Win32_Foundation` (already on) |
| `CF_UNICODETEXT` | `Win32::System::Ole` | `CLIPBOARD_FORMAT (u16) = 13`, so pass `CF_UNICODETEXT as u32` | `Win32_System_Ole` |

Types: `HANDLE`, `HGLOBAL` and `HWND` are all `*mut c_void`, and `BOOL` is `i32` (`windows_sys::core`).
`w!` / `PCWSTR` come from `windows_sys::core`.

**Workspace change needed (not made, because the root Cargo.toml is out of scope):** add `Win32_System_DataExchange`
and `Win32_System_Memory` to the workspace `windows-sys` features. `Win32_System_Ole` is a large
module that exists here only for the constant `13`. Prefer a local `const CF_UNICODETEXT: u32 = 13;`
over turning on that feature.

### Write sequence (one session; do not run it in this probe)

```text
fmt_html = RegisterClipboardFormatW(w!("HTML Format"))       // cache once; same id process-wide
OpenClipboard(hwnd)            // retry ~5x with ~10 ms sleeps: another process may hold it
EmptyClipboard()               // takes ownership; bumps GetClipboardSequenceNumber
put(fmt_html,        cfhtml::encode_nul_terminated(fragment, None))      // richest format first
put(CF_UNICODETEXT,  cfhtml::encode_unicode_text(plain) as bytes)        // u16 slice, NUL-terminated
[optional] put(private "CommonBook.Markdown" fmt, utf-8 markdown + NUL)  // lossless in-app paste
CloseClipboard()               // always, including on error paths (use a guard)

put(fmt, bytes):
  h = GlobalAlloc(GMEM_MOVEABLE, bytes.len());  null -> error
  p = GlobalLock(h); copy bytes; GlobalUnlock(h)
  if SetClipboardData(fmt, h).is_null() { GlobalFree(h) }   // on success the system owns h: never free it
```

- Order matters. `EnumClipboardFormats` returns formats in the order they were set, and readers
  (gpui among them) take the first one they recognise. Put the richest format first.
- Windows synthesises `CF_TEXT`, `CF_OEMTEXT` and `CF_LOCALE` from `CF_UNICODETEXT`, so do not write them.
- Read path: `OpenClipboard`, then `IsClipboardFormatAvailable(fmt_html)`, then `GetClipboardData`,
  `GlobalSize` and `GlobalLock`. Copy **all** `GlobalSize` bytes out (the decoder strips the NUL
  padding), then `GlobalUnlock`, then `CloseClipboard`, then `cfhtml::decode`. Never `GlobalFree` a
  handle you got from `GetClipboardData`.

## Coexisting with gpui's clipboard (from `gpui_platform_windows-0.3.0/src/clipboard.rs`)

- `write_to_clipboard(item)` runs `OpenClipboard(None)`, then `EmptyClipboard()`, and then for each entry
  writes `CF_UNICODETEXT` (CRLF, NUL-terminated). If the string has metadata it also writes
  `"GPUI internal text hash"` and `"GPUI internal metadata"`. Images go out as PNG/GIF/JFIF/SVG
  formats. `CloseClipboard` runs from a drop guard. It never writes `"HTML Format"`.
- `read_from_clipboard()` reads only `CF_UNICODETEXT`, images and `CF_HDROP`. **It ignores `"HTML Format"`**,
  so pasting rich text needs our own read path, shown above.
- Because each side calls `EmptyClipboard`, **two separate writes can never be combined.** Whichever
  session runs second wipes the first. Writing HTML in our session and then text through
  `cx.write_to_clipboard` leaves only text. Appending in a second session without
  `EmptyClipboard` is unsupported (it needs clipboard ownership) and would fire two change
  notifications to Win+V history and clipboard managers.
- **Decision:** for the essay editor's Copy and Cut, bypass `cx.write_to_clipboard`. Write HTML, plain text and
  (optionally) private Markdown in **one** session we own. Everything else in the UI (gpui-component
  inputs and so on) keeps using gpui's clipboard unchanged. On Paste in the editor, try our private
  format first, then `"HTML Format"` through `cfhtml::decode`, then fall back to `cx.read_from_clipboard()`.
- Run the session on the UI thread, synchronously inside the action handler, as gpui does. Never
  hold the clipboard open across an `await`. Use `OpenClipboard` and `CloseClipboard` on the same thread.
- gpui passes `None` (NULL) as the owner. MSDN says a NULL owner makes `SetClipboardData` fail after
  `EmptyClipboard`. In practice immediate (non-delayed) rendering works with NULL: gpui, arboard and
  clipboard-win all rely on it. Passing the real HWND is the documented-safe choice. gpui's `Window`
  implements `raw_window_handle::HasWindowHandle` (`gpui-0.3.0/src/window.rs`), which yields a
  `Win32WindowHandle { hwnd, .. }`.

## Codec decisions

- The encoder is **byte-identical to Chromium's `HtmlToCFHtml` layout**: `Version:0.9`, 10-digit
  offsets, `SourceURL` after `EndFragment` and a `<html>\r\n<body>\r\n<!--StartFragment-->` wrapper.
  A test asserts this against a Chrome-style fixture. Offsets count UTF-8 bytes and exclude the trailing NUL.
- The decoder **prefers the markers over the offsets**, as Chromium does. It takes the *first*
  `<!--StartFragment-->` and the *last* `<!--EndFragment-->`, matching any case and allowing whitespace.
  It falls back to the offsets when the markers are absent (LibreOffice writes none). After that it
  uses the `<body>` inner HTML, and finally the whole context. Wrong offsets (counted in UTF-16 units,
  an LF header with CRLF math, a removed SourceURL line, `-1`, past the end) are therefore harmless
  whenever markers exist.
- The `FragmentSource` in the result says which path was taken. That helps logging and decides whether to trust
  the fragment boundaries.

## Not done / not verified

- No real captures from Word, Chrome, Edge, Firefox or Google Docs. The task forbids touching the
  clipboard. The fixtures are reconstructions of each producer's known layout. The Firefox 8-digit
  offset width comes from memory and the decoder accepts any width anyway. Before shipping, add 3–5
  real `GlobalSize`-length dumps to the tests.
- No Win32 calls were compiled or run. The table above comes from reading windows-sys source, not from a build
  that uses it.
