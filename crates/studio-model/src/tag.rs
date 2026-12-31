//! The tags on nodes and groups, which come in colors.

use crate::json::{Fields, Result, Value};

/// A tag, by its color. What each color stands for is up to the user.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tag {
    /// The one that new drawings and older files have.
    #[default]
    Strawberry,
    Orange,
    Lemon,
    Lime,
    Mint,
    Blueberry,
    Grape,
    Vanilla,
}

impl Tag {
    /// In the order that lists sort them.
    pub const ALL: [Tag; 8] = [Tag::Strawberry, Tag::Orange, Tag::Lemon, Tag::Lime, Tag::Mint, Tag::Blueberry, Tag::Grape, Tag::Vanilla];

    pub fn label(self) -> &'static str {
        match self {
            Tag::Strawberry => "Strawberry",
            Tag::Orange => "Orange",
            Tag::Lemon => "Lemon",
            Tag::Lime => "Lime",
            Tag::Mint => "Mint",
            Tag::Blueberry => "Blueberry",
            Tag::Grape => "Grape",
            Tag::Vanilla => "Vanilla",
        }
    }

    /// Files from before the colors only have `tagged`. A color from a later
    /// version is still a tag.
    pub(crate) fn read(f: &mut Fields) -> Result<Option<Tag>> {
        let tagged = f.read_or("tagged", false, |v| v.as_bool())?;
        let color = f.read_or("tagColor", None, |v| Ok(Some(v.as_str()?.to_string())))?;
        let find = |name: String| Tag::ALL.into_iter().find(|t| t.label().eq_ignore_ascii_case(&name));
        Ok(tagged.then(|| color.and_then(find).unwrap_or_default()))
    }

    pub(crate) fn write(tag: Option<Tag>) -> impl Iterator<Item = (&'static str, Value)> {
        let color = tag.filter(|t| *t != Tag::default()).map(|t| ("tagColor", Value::text(&t.label().to_lowercase())));
        tag.map(|_| ("tagged", Value::Bool(true))).into_iter().chain(color)
    }
}
