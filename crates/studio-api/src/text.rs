//! Text for descriptions that don't come from the program itself.
//!
//! Names in a description are `&'static str`, so that the many that are written in
//! code cost nothing, and can be copied and compared anywhere. A plugin that reads its
//! description from a file keeps its text here. Each different text is kept once, for
//! as long as the program runs, so that reading a plugin again takes no more room.

use std::collections::BTreeSet;
use std::sync::Mutex;

pub fn keep(text: &str) -> &'static str {
    static ALL: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(found) = all.get(text) {
        return found;
    }
    let new: &'static str = Box::leak(text.into());
    all.insert(new);
    new
}

/// The same for a list, such as the options of a choice.
pub fn keep_all<T: AsRef<str>>(list: &[T]) -> &'static [&'static str] {
    static ALL: Mutex<BTreeSet<&'static [&'static str]>> = Mutex::new(BTreeSet::new());
    let list: Vec<&'static str> = list.iter().map(|t| keep(t.as_ref())).collect();
    let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(found) = all.get(&*list) {
        return found;
    }
    let new: &'static [&'static str] = Box::leak(list.into());
    all.insert(new);
    new
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_text_is_kept_once() {
        let [a, b] = [keep("text of a test"), keep(&"text of a test".to_string())];
        assert!(std::ptr::eq(a, b));
        assert!(std::ptr::eq(keep_all(&["a", "b"]), keep_all(&["a".to_string(), "b".to_string()])));
        assert_eq!(keep_all(&["b", "a"]), ["b", "a"]);
    }
}
