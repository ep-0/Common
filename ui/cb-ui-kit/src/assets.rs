//! Asset source for the app: gpui-kit's default icons plus the Lucide icons Studio uses that are
//! not in the default set. Pass `StudioAssets` to `application().with_assets(..)`.

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

gpui_kit::assets::icon_assets!(
    pub ExtraIcons,
    [
        MessagesSquare, Feather, X, Clock, Quote, ListOrdered, ListChecks, List, Bold, Italic, Underline, Strikethrough,
        Link, TextQuote, Trash,
        Link, TextQuote, Superscript, BookMarked,
    ]
);

pub struct StudioAssets;

impl AssetSource for StudioAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}
