//! The pictures of the pages near sight. They are drawn one after the other on a background thread, those in sight first.
//! After a change of size the old picture stays until the sharper one is there.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use cb_pdf::Drawn;
use gpui_kit::{Context, RenderImage, Window};

use super::ReaderScreen;

/// All of them together take no more memory than this.
const MOST: usize = 150 << 20;
/// Nor one of them more than this: a page that is made very large is a little less sharp.
const LARGEST: f32 = (48 << 20) as f32;

struct Picture {
    image: Arc<RenderImage>,
    /// Pixels of the screen to a point, in 64ths.
    scale: u32,
    bytes: usize,
}

#[derive(Default)]
pub(super) struct Pictures {
    there: HashMap<usize, Picture>,
    under_way: bool,
}

impl Pictures {
    pub(super) fn of(&self, page: usize) -> Option<Arc<RenderImage>> {
        self.there.get(&page).map(|p| p.image.clone())
    }

    pub(super) fn take_all(&mut self) -> Vec<Arc<RenderImage>> {
        self.there.drain().map(|(_, p)| p.image).collect()
    }

    /// Takes out those farthest from `near` until there is room. One that is near stays.
    fn make_room(&mut self, near: &Range<usize>) -> Vec<Arc<RenderImage>> {
        let mut out = Vec::new();
        let away = |page: usize| near.start.saturating_sub(page).max((page + 1).saturating_sub(near.end));
        while self.there.values().map(|p| p.bytes).sum::<usize>() > MOST {
            let far = self.there.keys().copied().max_by_key(|p| away(*p)).filter(|p| away(*p) > 0);
            let Some(far) = far else { break };
            out.extend(self.there.remove(&far).map(|p| p.image));
        }
        out
    }
}

fn picture(drawn: Drawn, scale: u32) -> Option<Picture> {
    let bytes = drawn.bgra.len();
    // gpui wants the colours in this order, whatever the type is called.
    let buffer = image::RgbaImage::from_raw(drawn.width, drawn.height, drawn.bgra)?;
    Some(Picture { image: Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])), scale, bytes })
}

impl ReaderScreen {
    /// Begins the next picture that is missing, or not of the right size, unless one is being drawn.
    pub(super) fn draw(&mut self, in_sight: Range<usize>, near: Range<usize>, window: &Window, cx: &mut Context<Self>) {
        self.read_pictures(in_sight.clone(), near.clone(), window, cx);
        let Some(open) = self.open.as_ref().filter(|_| !self.pictures.under_way) else { return };
        let (k, screen) = (self.laid.k, window.scale_factor());
        let scale_of = |page: usize| {
            let (w, h) = open.sizes[page];
            let most = (LARGEST / 4. / (w * h).max(1.)).sqrt();
            ((k * screen).min(most) * 64.).round().max(1.) as u32
        };
        let missing = |page: &usize| self.pictures.there.get(page).is_none_or(|p| p.scale != scale_of(*page));
        let Some(page) = in_sight.chain(near.clone()).find(missing) else { return };
        let (book, scale) = (open.book.clone(), scale_of(page));
        self.pictures.under_way = true;
        let drawn = cx.background_executor().spawn(async move { picture(book.draw(page, scale as f32 / 64.), scale) });
        cx.spawn(async move |this, cx| {
            let drawn = drawn.await;
            this.update(cx, |this, cx| {
                this.pictures.under_way = false;
                // A page that can't be drawn stays white, and is not tried again and again.
                let white = || picture(Drawn { width: 1, height: 1, bgra: vec![255; 4] }, scale);
                let Some(new) = drawn.or_else(white) else { return };
                let old = this.pictures.there.insert(page, new).map(|p| p.image);
                for gone in this.pictures.make_room(&near).into_iter().chain(old) {
                    cx.drop_image(gone, None);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pictures_far_away_go_first() {
        let mut all = Pictures::default();
        for page in 0..6 {
            let mut one = picture(Drawn { width: 1, height: 1, bgra: vec![255; 4] }, 64).expect("a picture");
            one.bytes = MOST / 4;
            all.there.insert(page, one);
        }
        assert_eq!(all.make_room(&(3..5)).len(), 2);
        let mut left: Vec<_> = all.there.keys().copied().collect();
        left.sort();
        assert_eq!(left, [2, 3, 4, 5]);
    }
}
