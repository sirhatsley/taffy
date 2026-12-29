use std::fmt;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::sync::atomic::{AtomicU64, Ordering};

/// A permanent record ID. IDs double as file names, so the allowed characters
/// are restricted to ones that are safe on every platform.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Id(String);

impl Id {
    /// The group that holds a scene's top-level rows.
    pub const ROOT: &'static str = "root";

    pub fn root() -> Id {
        Id(Self::ROOT.into())
    }

    /// Accepts lowercase letters, digits and `-`. Apart from `root`, an ID must
    /// contain a `-`, which rules out reserved Windows file names such as `con`.
    pub fn parse(text: &str) -> Option<Id> {
        let chars_ok = text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        let shape_ok = text == Self::ROOT
            || (text.contains('-') && !text.starts_with('-') && !text.ends_with('-'));
        (chars_ok && shape_ok && text.len() <= 64).then(|| Id(text.into()))
    }

    /// A new random ID such as `n-4k0q…`. `prefix` only helps people reading files.
    pub fn new(prefix: &str) -> Id {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        const ALPHABET: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";
        // RandomState is seeded by the operating system.
        let word = || {
            let mut h = RandomState::new().build_hasher();
            h.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
            h.finish()
        };
        let mut bits = ((word() as u128) << 64) | word() as u128;
        let mut text = format!("{prefix}-");
        for _ in 0..20 {
            text.push(ALPHABET[(bits & 31) as usize] as char);
            bits >>= 5;
        }
        Id::parse(&text).expect("ID prefixes are lowercase letters")
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
