//! The patterns written in this crate (standard types, object parts, phone
//! and postal metadata), matched on the runtime's request paths.
//!
//! Each is compiled once in the process. Each thread then matches with a
//! clone of its own: a clone shares the compiled program and has its own
//! working memory, which threads matching one [`Pattern`] wait on each
//! other for, and which a clone made for one match builds again each time
//! (chunk 9.6).
//!
//! What is kept is bounded. Only patterns written in this crate are, and a
//! thread keeps at most [`KEPT`] clones: there are some two thousand in the
//! phone metadata, which request text chooses between, and a clone of every
//! one on each of twelve threads took over 700 MB.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Mutex, OnceLock};

use crate::Pattern;

/// The clones a thread keeps, about 30 KB each once matched. A region's
/// phone numbers reach some tens of patterns. A thread that reaches more
/// starts again, and pays for a clone as it uses it.
const KEPT: usize = 128;

/// Where a match of a written pattern must end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Anchor {
    /// At the end of the text: it matches the whole of it.
    Whole,
    /// Anywhere: it matches from the start (libphonenumber's `lookingAt`).
    Start,
}

/// A written pattern's text's place and length, which say which it is
/// without reading it, and its anchor.
type Key = (usize, usize, Anchor);

fn key(source: &'static str, anchor: Anchor) -> Key {
    (source.as_ptr() as usize, source.len(), anchor)
}

/// `source` compiled, once in the process; `None` where it doesn't compile,
/// which the crate's tests keep from happening.
fn shared(source: &'static str, anchor: Anchor) -> Option<Pattern> {
    type Compiled = Mutex<HashMap<Key, Option<Pattern>>>;
    static COMPILED: OnceLock<Compiled> = OnceLock::new();
    COMPILED
        .get_or_init(Mutex::default)
        .lock()
        .ok()?
        .entry(key(source, anchor))
        .or_insert_with(|| match anchor {
            Anchor::Whole => crate::compile_pattern(source).ok(),
            Anchor::Start => Pattern::new(&format!("^(?:{source})")).ok(),
        })
        .clone()
}

type Own = RefCell<HashMap<Key, Option<Rc<Pattern>>>>;

thread_local! {
    static OWN: Own = Own::default();
}

/// This thread's clone of `source` compiled.
fn here(source: &'static str, anchor: Anchor) -> Option<Rc<Pattern>> {
    OWN.with(|own| {
        if let Some(kept) = own.borrow().get(&key(source, anchor)) {
            return kept.clone();
        }
        let made = shared(source, anchor).map(Rc::new);
        let mut own = own.borrow_mut();
        if own.len() >= KEPT {
            own.clear();
        }
        own.insert(key(source, anchor), made.clone());
        made
    })
}

/// What `matching` says of `source` compiled; `None` where it doesn't
/// compile.
pub(crate) fn with<T>(
    source: &'static str,
    anchor: Anchor,
    matching: impl FnOnce(&Pattern) -> T,
) -> Option<T> {
    here(source, anchor).map(|pattern| matching(&pattern))
}

/// Whether `source` matches the whole of `text`.
pub(crate) fn matches_whole(source: &'static str, text: &str) -> bool {
    with(source, Anchor::Whole, |pattern| pattern.is_match(text)).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIGITS: &str = "[0-9]{3}";

    /// A thread keeps one clone, and each thread its own: what one builds
    /// as it matches is there for its next match, and no other thread waits
    /// for it.
    #[test]
    fn each_thread_keeps_one_clone_of_its_own() {
        let first = here(DIGITS, Anchor::Whole).expect("compiles");
        let again = here(DIGITS, Anchor::Whole).expect("compiles");
        assert!(Rc::ptr_eq(&first, &again), "a clone made for each match");
        let elsewhere = std::thread::spawn(|| {
            let own = here(DIGITS, Anchor::Whole).expect("compiles");
            (Rc::as_ptr(&own) as usize, own.is_match("123"))
        })
        .join()
        .expect("the thread");
        assert!(elsewhere.0 != Rc::as_ptr(&first) as usize);
        assert!(elsewhere.1);
    }

    /// However many patterns a thread reaches, it keeps no more than
    /// [`KEPT`] clones, and matches as before.
    #[test]
    fn a_thread_keeps_a_bounded_number_of_clones() {
        for n in 0..KEPT * 3 {
            let source: &'static str = Box::leak(format!("n{n}").into_boxed_str());
            assert!(matches_whole(source, source));
            assert!(!matches_whole(source, "n"));
            assert!(OWN.with(|own| own.borrow().len()) <= KEPT);
        }
    }

    #[test]
    fn an_anchor_says_where_a_match_ends() {
        assert!(matches_whole(DIGITS, "123"));
        assert!(!matches_whole(DIGITS, "1234"));
        assert!(!matches_whole(DIGITS, "a123"));
        assert_eq!(
            with(DIGITS, Anchor::Start, |p| p.is_match("1234")),
            Some(true)
        );
        assert_eq!(
            with(DIGITS, Anchor::Start, |p| p.is_match("a123")),
            Some(false)
        );
        assert_eq!(with("(", Anchor::Whole, |_| ()), None);
        assert!(!matches_whole("(", "("));
    }
}
