//! The names other languages give standard operations (area 19, "Names
//! from other languages").
//!
//! The standard library keeps one name for each operation. A call through
//! a namespace by a name it doesn't have, such as `list.length(items)`, is
//! `semantic.unknown_callee`, and when the name is one another language uses
//! for an operation the library has, the error says which. The list is
//! kept short and holds only names real code in other languages uses. It
//! never adds an alias: a name here is never callable.

/// One name written in another language and the operation that does the
/// same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OtherName {
    /// The namespace the name was written in.
    pub namespace: &'static str,
    /// The name as another language writes it.
    pub written: &'static str,
    /// The operation that does the same, as `namespace.name`.
    pub means: &'static str,
    /// Whether writing the operation's name over this one makes the call
    /// right. It doesn't when the operation takes more, as `list.sort_by`
    /// takes the key to sort by.
    pub same_call: bool,
}

const fn other(namespace: &'static str, written: &'static str, means: &'static str) -> OtherName {
    OtherName {
        namespace,
        written,
        means,
        same_call: true,
    }
}

/// A name whose operation takes something more than the call has.
const fn reshaped(
    namespace: &'static str,
    written: &'static str,
    means: &'static str,
) -> OtherName {
    OtherName {
        namespace,
        written,
        means,
        same_call: false,
    }
}

/// Every name another language gives an operation the library has.
pub const OTHER_NAMES: &[OtherName] = &[
    // Lists.
    other("list", "length", "list.count"),
    other("list", "len", "list.count"),
    other("list", "size", "list.count"),
    other("list", "push", "list.append"),
    other("list", "add", "list.append"),
    other("list", "includes", "list.contains"),
    other("list", "where", "list.filter"),
    other("list", "some", "list.any"),
    other("list", "every", "list.all"),
    reshaped("list", "sort", "list.sort_by"),
    reshaped("list", "sorted", "list.sort_by"),
    other("list", "unique", "list.distinct"),
    other("list", "take", "list.keep_first"),
    other("list", "skip", "list.drop_first"),
    other("list", "get", "list.at"),
    reshaped("list", "zip", "list.zip_with"),
    other("list", "join", "text.join"),
    // Sets.
    other("set", "size", "set.count"),
    other("set", "length", "set.count"),
    other("set", "add", "set.with"),
    other("set", "remove", "set.without"),
    other("set", "has", "set.contains"),
    // Maps.
    other("map", "size", "map.count"),
    other("map", "length", "map.count"),
    other("map", "put", "map.with"),
    other("map", "set", "map.with"),
    other("map", "remove", "map.without"),
    other("map", "delete", "map.without"),
    other("map", "contains_key", "map.has"),
    other("map", "update", "map.merge"),
    // Text.
    other("text", "len", "text.length"),
    other("text", "size", "text.length"),
    other("text", "includes", "text.contains"),
    reshaped("text", "find", "text.index_of"),
    other("text", "substr", "text.slice"),
    other("text", "to_lowercase", "text.lower"),
    other("text", "to_uppercase", "text.upper"),
    other("text", "strip", "text.trim"),
    other("text", "lstrip", "text.trim_start"),
    other("text", "rstrip", "text.trim_end"),
    other("text", "replace_all", "text.replace"),
];

/// A name with its case and underscores taken out, so `startsWith`,
/// `starts_with` and `startswith` are one name.
pub fn plain(name: &str) -> String {
    name.chars()
        .filter(|c| *c != '_')
        .flat_map(char::to_lowercase)
        .collect()
}

/// The operation that does what `written` means in another language, when
/// `namespace` has no operation called `written`: the list's entry, matched
/// ignoring case and underscores.
pub fn other_name(namespace: &str, written: &str) -> Option<&'static OtherName> {
    let plain = plain(written);
    OTHER_NAMES
        .iter()
        .find(|entry| entry.namespace == namespace && self::plain(entry.written) == plain)
}

/// Every namespace's entry for `written`, where it is written bare, as in
/// `length(items)`: the operations other languages call by that name.
pub fn named(written: &str) -> Vec<&'static OtherName> {
    let plain = plain(written);
    OTHER_NAMES
        .iter()
        .filter(|entry| self::plain(entry.written) == plain)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn a_name_is_listed_once_and_points_at_a_real_operation() {
        let mut seen = BTreeSet::new();
        for entry in OTHER_NAMES {
            assert!(
                seen.insert((entry.namespace, plain(entry.written))),
                "{}.{} is listed twice",
                entry.namespace,
                entry.written
            );
            assert_ne!(
                format!("{}.{}", entry.namespace, entry.written),
                entry.means,
                "{} points at itself",
                entry.means
            );
        }
    }

    #[test]
    fn a_name_is_found_however_it_is_cased() {
        let found = other_name("text", "toLowercase").expect("listed");
        assert_eq!(found.means, "text.lower");
        assert_eq!(
            other_name("map", "containsKey").map(|entry| entry.means),
            Some("map.has")
        );
        assert!(other_name("list", "count").is_none());
        assert!(other_name("map", "push").is_none());
    }
}
