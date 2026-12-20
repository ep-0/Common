//! The paper people print on here: Letter in North America, A4 nearly everywhere else.

/// A paper size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Paper {
    A4,
    Letter,
}

impl Paper {
    /// Width and height in twentieths of a point.
    pub(crate) fn twips(self) -> (u32, u32) {
        match self {
            Paper::A4 => (11_906, 16_838),
            Paper::Letter => (12_240, 15_840),
        }
    }

    /// The name CSS has for it.
    pub(crate) fn css(self) -> &'static str {
        match self {
            Paper::A4 => "A4",
            Paper::Letter => "letter",
        }
    }
}

/// The paper Windows expects for the region set on this PC.
#[allow(unsafe_code)]
pub(crate) fn usual() -> Paper {
    use windows_sys::Win32::Globalization::{GetLocaleInfoEx, LOCALE_IPAPERSIZE, LOCALE_RETURN_NUMBER};
    let mut size = 0u32;
    // SAFETY: a null name means the user's own region; with LOCALE_RETURN_NUMBER the call writes one u32, for which the
    // buffer length is given in UTF-16 units (two).
    let written = unsafe {
        GetLocaleInfoEx(
            std::ptr::null(),
            LOCALE_IPAPERSIZE | LOCALE_RETURN_NUMBER,
            std::ptr::from_mut(&mut size).cast(),
            2,
        )
    };
    // 1 is Letter and 5 Legal; the rest (8 for A3, 9 for A4) use the A sizes.
    if written > 0 && matches!(size, 1 | 5) { Paper::Letter } else { Paper::A4 }
}
