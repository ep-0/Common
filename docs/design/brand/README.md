# Common Book app icon

The app icon is the sidebar mark from the Studio mockups (`docs/mockups/project/Studio-Write.dc.html`, the 20x20 tile in the sidebar header) at full size: a rounded indigo square (`accent.brand` `#5E5CE6` in `docs/design/studio-tokens.json`) with a white open-book glyph (Lucide `book-open`, the same glyph the mark uses). It has no text.

## Files

| File | What it is |
|---|---|
| `app-icon.svg` | Master vector, 256x256 viewBox. Tile inset 8, `rx` 56; glyph stroke 16 on an 8-unit grid, so stroke edges land on whole pixels at 32, 64, 128 and 256 px. |
| `png/app-icon-{16,20,24,32,40,48,64,128,256}.png` | RGBA renders. |
| `app.ico` | Multi-resolution icon with all nine sizes above, 32-bit RGBA, PNG-compressed frames. |
| `build_icons.py` | Rebuilds the PNGs and `app.ico` (needs Pillow ≥ 10 and Chrome). |

How each size is made:

- **16, 20, 24 px: hand-tuned bitmaps.** The glyphs are pixel grids in `build_icons.py` (`GLYPHS`). The tile fills the whole square, with an anti-aliased corner. The page outlines are 1 px at 16 and 20, and 2 px at 24. The spine is 2 px so the glyph stays centred on the even grid. The top has a 2x1 notch so the pages read as an open book, not as the letter Φ. Without that notch the plain downsample loses it, because the master's notch is less than 1 px deep at those sizes.
- **32, 64, 128, 256 px:** an exact box-filter reduction of one 3840 px headless-Chrome render of `app-icon.svg`. 3840 is the LCM of all nine sizes, and the reduction is done in premultiplied alpha.
- **40, 48 px:** the same drawing with its geometry snapped to that size's own pixel grid (`hinted_svg()`): an even stroke width (2 px and 4 px) and every edge on a whole pixel. The master's grid would put these edges mid-pixel and blur them.

Regenerate with `python docs/design/brand/build_icons.py`.

## Using it in the app (Windows)

1. Copy `app.ico` into the binary crate, for example `crates/<app>/assets/app.ico`.
2. Add a resource script next to it, `crates/<app>/app.rc`:

   ```rc
   // Ordinal 1 = the lowest icon ID. Explorer, the taskbar and Alt+Tab use it as the .exe icon.
   1 ICON "assets/app.ico"
   ```

3. Add the build dependency and a `build.rs`:

   ```toml
   [build-dependencies]
   embed-resource = "3"
   ```

   ```rust
   // build.rs
   fn main() {
       // Compiles app.rc with rc.exe (MSVC) and links the .res into the binary.
       embed_resource::compile("app.rc", embed_resource::NONE)
           .manifest_optional()
           .unwrap();
       println!("cargo:rerun-if-changed=app.rc");
       println!("cargo:rerun-if-changed=assets/app.ico");
   }
   ```

   If the workspace has another `embed-resource` major version, check its `compile` signature. 2.x returns a `CompilationResult` that you also unwrap with `.manifest_optional()`. Older 1.x/2.0 returned `()`.

4. Window and taskbar icon at run time: Windows uses the class icon (`WNDCLASSEX.hIcon` / `hIconSm`), not just the file icon. Check that gpui 0.3 registers its window class with `LoadIconW(hinstance, MAKEINTRESOURCE(1))`. If it does not, set the icon with `WM_SETICON` from the raw HWND (`ICON_BIG` gets 32 px and `ICON_SMALL` gets 16 px at 100 % scaling). Load both with `LoadImageW(..., IMAGE_ICON, GetSystemMetricsForDpi(SM_CXICON / SM_CXSMICON, dpi), ...)` so Windows picks the matching frame.

Windows picks these frames by scale: 16/20/24/32 at 100/125/150/200 % for small icons and title bars, 24/32/48 for the taskbar, and 48/64/128/256 for Explorer views. Every one of them is in `app.ico`.

## Notes

- Colours: tile `#5E5CE6` and glyph `#FFFFFF`, both flat with no gradient, the same as the mockup mark. The tile is opaque, so the icon looks the same on light and dark taskbars.
- Do not draw the in-app 20 px sidebar mark from `png/app-icon-20.png`. It is a 12 px Lucide glyph at stroke 1.5 on a 20 px tile with a 5 px radius, drawn by the UI.
