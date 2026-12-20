//! The folder that the next new essay is begun in. The sidebar, the tab strip and Ctrl+N say it right before they open the
//! page, and the page takes it as it is made.

use std::path::PathBuf;

use gpui_kit::{App, Global};

#[derive(Default)]
struct NewIn(Option<PathBuf>);
impl Global for NewIn {}

/// `None` is the top level.
pub fn set(dir: Option<PathBuf>, cx: &mut App) {
    cx.default_global::<NewIn>().0 = dir;
}

/// What was said last, once.
pub fn take(cx: &mut App) -> Option<PathBuf> {
    cx.default_global::<NewIn>().0.take()
}
