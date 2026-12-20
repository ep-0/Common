//! A keyboard shortcut that works in every program, as the settings write it ("ctrl-alt-j") and as people read it
//! ("Ctrl+Alt+J").

use std::fmt;

/// One key with two or more of Ctrl, Alt, Shift and the Windows key held down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Shortcut {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    key: Key,
}

/// The keys that are in the same place, or at least on every keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Key {
    /// A to Z or 0 to 9, upper case.
    Char(char),
    /// F1 to F12.
    F(u8),
    Space,
}

impl Key {
    fn parse(name: &str) -> Option<Self> {
        let mut chars = name.chars();
        match (chars.next()?, chars.next()) {
            (c, None) if c.is_ascii_alphanumeric() => Some(Self::Char(c.to_ascii_uppercase())),
            _ if name.eq_ignore_ascii_case("space") => Some(Self::Space),
            ('f' | 'F', Some(_)) => name[1..].parse().ok().filter(|n| (1..=12).contains(n)).map(Self::F),
            _ => None,
        }
    }
}

impl Shortcut {
    /// `None` for a key that is not on every keyboard, and with fewer than two others held: the shortcut is taken from
    /// every program, and they need Ctrl+C and Alt+F4 themselves.
    #[must_use]
    pub fn new(ctrl: bool, alt: bool, shift: bool, win: bool, key: &str) -> Option<Self> {
        ([ctrl, alt, shift, win].into_iter().filter(|held| *held).count() >= 2).then_some(())?;
        Some(Self { ctrl, alt, shift, win, key: Key::parse(key)? })
    }

    /// Reads `ctrl-alt-j`, with the modifiers in any order.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('-');
        let key = parts.next_back()?;
        let (mut ctrl, mut alt, mut shift, mut win) = (false, false, false, false);
        for part in parts {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" => ctrl = true,
                "alt" => alt = true,
                "shift" => shift = true,
                "win" => win = true,
                _ => return None,
            }
        }
        Self::new(ctrl, alt, shift, win, key)
    }

    /// As the settings write it.
    #[must_use]
    pub fn setting(&self) -> String {
        self.join("-").to_ascii_lowercase()
    }

    /// Windows' number for the key.
    #[must_use]
    pub fn virtual_key(&self) -> u32 {
        match self.key {
            Key::Char(c) => u32::from(c),
            Key::F(n) => 0x6F + u32::from(n),
            Key::Space => 0x20,
        }
    }

    fn join(&self, between: &str) -> String {
        let held = [(self.ctrl, "Ctrl"), (self.alt, "Alt"), (self.shift, "Shift"), (self.win, "Win")];
        let mut parts: Vec<String> = held.into_iter().filter(|(on, _)| *on).map(|(_, name)| name.to_owned()).collect();
        parts.push(match self.key {
            Key::Char(c) => c.to_string(),
            Key::F(n) => format!("F{n}"),
            Key::Space => "Space".to_owned(),
        });
        parts.join(between)
    }
}

impl fmt::Display for Shortcut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.join("+"))
    }
}

#[cfg(test)]
mod tests {
    use super::Shortcut;

    #[test]
    fn a_shortcut_is_read_written_and_shown() {
        let s = Shortcut::parse("ctrl-alt-j").unwrap();
        assert_eq!((s.to_string().as_str(), s.setting().as_str(), s.virtual_key()), ("Ctrl+Alt+J", "ctrl-alt-j", 0x4A));
        let s = Shortcut::parse("shift-win-F9").unwrap();
        assert_eq!((s.to_string().as_str(), s.virtual_key()), ("Shift+Win+F9", 0x78));
        assert_eq!(Shortcut::parse(&s.setting()), Some(s));
        assert_eq!(Shortcut::parse("ctrl-shift-space").unwrap().virtual_key(), 0x20);
    }

    #[test]
    fn what_other_programs_need_is_refused() {
        for no in ["j", "f5", "", "ctrl-c", "alt-f4", "ctrl-alt-", "ctrl-alt", "ctrl-alt-f13", "ctrl-alt-ö", "ctrl-alt-enter"] {
            assert_eq!(Shortcut::parse(no), None, "{no}");
        }
    }
}
