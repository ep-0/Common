//! Small serde helpers shared by the data modules.

use serde::de::IgnoredAny;
use serde::{Deserialize, Deserializer};

/// Deserializes a field of type `Option<Option<T>>` so that an absent field stays `None` (with `#[serde(default)]`),
/// an explicit `null` becomes `Some(None)` ("clear it") and a value becomes `Some(Some(v))` ("set it").
pub(crate) fn double_option<'de, T, D>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

/// Anything but `true` and `false` is `false`.
pub(crate) fn bool_or_false<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Told {
        Is(bool),
        Other(IgnoredAny),
    }
    Ok(match Told::deserialize(d)? {
        Told::Is(is) => is,
        Told::Other(_) => false,
    })
}
