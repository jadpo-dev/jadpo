//! The apps an application's pages are made into (area 22, "An app for
//! Android"; chunk PG24): `application { phone_apps: }`, which says what a
//! phone knows each by.
//!
//! An app is made of the pages and needs nothing else said, but for what the
//! pages can't be read without on a phone: a name to go under its icon, and a
//! way to sign in that works outside a browser.

use jadpo_db::{Db, Project};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_std::AuthenticationMethod;
use jadpo_syntax::ast::{self, AstNode};

use crate::emails::{application, literal_text};
use crate::tree::{self, name_text, node_span};

const PHONE_APPS: &str = "phone_apps";
const ANDROID: &str = "android";
const ID: &str = "application_id";

/// The words Java and Kotlin keep, which no part of an id may be.
const KEPT: [&str; 64] = [
    "abstract",
    "as",
    "assert",
    "boolean",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extends",
    "false",
    "final",
    "finally",
    "float",
    "for",
    "fun",
    "goto",
    "if",
    "implements",
    "import",
    "in",
    "instanceof",
    "int",
    "interface",
    "is",
    "long",
    "native",
    "new",
    "null",
    "object",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "short",
    "static",
    "strictfp",
    "super",
    "switch",
    "synchronized",
    "this",
    "throw",
    "throws",
    "transient",
    "true",
    "try",
    "typealias",
    "typeof",
    "val",
    "var",
    "void",
    "volatile",
    "when",
    "while",
    "yield",
];

/// `phone_apps:` as read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PhoneApps {
    /// `None` while anything of it is wrong.
    pub android: Option<Android>,
    pub problems: Vec<Diagnostic>,
}

/// The app for Android.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Android {
    /// What every phone, and the store, tells it from other apps by:
    /// `com.leaf.shop`.
    pub application_id: String,
}

/// `application { phone_apps: }`.
#[salsa::tracked(returns(ref))]
pub fn phone_apps(db: &dyn Db, project: Project) -> PhoneApps {
    let sections = application(db, project);
    // One given twice is the sections' own problem.
    let given = sections
        .iter()
        .find(|(_, key, _)| name_text(key).as_deref() == Some(PHONE_APPS));
    let Some((path, key, member)) = given else {
        return PhoneApps::default();
    };
    let mut reader = Reader {
        path,
        out: Vec::new(),
    };
    let at = node_span(path, key.syntax());
    let android = reader.apps(member, at.clone());
    if reader.out.is_empty() {
        reader.needs(db, project, at);
    }
    PhoneApps {
        android: android.filter(|_| reader.out.is_empty()),
        problems: reader.out,
    }
}

/// Whether `id` is one Android takes: two parts or more with a dot between,
/// each a letter and then letters, digits and `_`.
fn is_id(id: &str) -> bool {
    let part = |part: &str| {
        part.starts_with(|first: char| first.is_ascii_lowercase())
            && part
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
            && !KEPT.contains(&part)
    };
    id.len() <= 150 && id.contains('.') && id.split('.').all(part)
}

struct Reader<'r> {
    path: &'r str,
    out: Vec<Diagnostic>,
}

impl Reader<'_> {
    fn report(
        &mut self,
        title: impl Into<String>,
        (span, label): (Span, &str),
        reason: impl Into<String>,
        next: impl Into<String>,
    ) {
        self.out.push(
            Diagnostic::new(&rule::PAGE_PHONE_APP_INVALID, title)
                .at(span, label.to_string())
                .reason(reason)
                .next(next),
        );
    }

    fn apps(&mut self, member: &ast::Member, at: Span) -> Option<Android> {
        const HOLDS: &str =
            "`phone_apps:` holds `android:`, the app `jadpo pages android` makes of your pages.";
        let apps = tree::members(member.block());
        if apps.is_empty() {
            self.report(
                "`phone_apps:` names no app",
                (at, "no `android:`"),
                HOLDS,
                "Write `phone_apps: { android: { application_id: \"com.leaf.shop\" } }`, or remove it",
            );
            return None;
        }
        let mut android = None;
        for (key, entry) in apps {
            let name = name_text(&key).unwrap_or_default();
            let span = node_span(self.path, key.syntax());
            match name.as_str() {
                ANDROID if android.is_some() => self.report(
                    "`android:` is given twice",
                    (span, "given again"),
                    "An application has one app for Android.",
                    "Remove one `android:`",
                ),
                ANDROID => android = Some(self.android(&entry, span)),
                "ios" => self.report(
                    "Jadpo can't make an app for iPhones yet",
                    (span, "not built"),
                    HOLDS,
                    "Remove `ios:` for now",
                ),
                _ => self.report(
                    format!("`{name}` isn't a phone Jadpo makes an app for"),
                    (span, "not a phone"),
                    HOLDS,
                    match nearest(&name, [ANDROID]) {
                        Some(meant) => format!("Write `{meant}:`"),
                        None => format!("Remove `{name}:`"),
                    },
                ),
            }
        }
        android.flatten()
    }

    /// `android: { application_id: "com.leaf.shop" }`.
    fn android(&mut self, member: &ast::Member, at: Span) -> Option<Android> {
        const WHY: &str = "A phone and the Play Store tell your app from every other by it, and it can never change once the app is published. It is a name only you would use, usually your web address backwards: parts of lower-case letters, digits and `_`, each starting with a letter, with dots between.";
        const NEXT: &str =
            "Write `application_id: \"com.leaf.shop\"` with your own web address backwards";
        let mut id = None;
        let mut given = false;
        for (key, entry) in tree::members(member.block()) {
            let name = name_text(&key).unwrap_or_default();
            let span = node_span(self.path, key.syntax());
            if name != ID {
                self.report(
                    format!("`{name}` isn't something `android:` has"),
                    (span, "not a setting"),
                    "`android:` holds `application_id:`. The app's name, colours, icon and words are those of its pages.",
                    match nearest(&name, [ID]) {
                        Some(meant) => format!("Write `{meant}:`"),
                        None => format!("Remove `{name}:`"),
                    },
                );
                continue;
            }
            if given {
                self.report(
                    "`application_id:` is given twice",
                    (span, "given again"),
                    WHY,
                    "Remove one `application_id:`",
                );
                continue;
            }
            given = true;
            id = entry.value().as_ref().and_then(literal_text);
            id = id.filter(|id| is_id(id));
            if id.is_none() {
                let value = entry.value().map_or_else(
                    || node_span(self.path, entry.syntax()),
                    |value| node_span(self.path, value.syntax()),
                );
                self.report(
                    "`application_id:` isn't a name Android takes",
                    (value, "not like `com.leaf.shop`"),
                    WHY,
                    NEXT,
                );
            }
        }
        if !given {
            self.report(
                "`android:` has no `application_id:`",
                (at, "no `application_id:`"),
                WHY,
                NEXT,
            );
        }
        id.map(|application_id| Android { application_id })
    }

    /// What else the application says that its apps can't do without.
    fn needs(&mut self, db: &dyn Db, project: Project, at: Span) {
        if crate::emails::settings(db, project).display_name.is_none() {
            self.report(
                "An app for a phone needs a name",
                (at.clone(), "no `display_name:` beside it"),
                "It goes under the app's icon. `display_name:` is the application's name as its readers see it.",
                "Add `display_name: \"Leaf\"` to `application { }`, with your app's name",
            );
        }
        let identity = crate::identity::identity(db, project);
        // Pages sign people in with a browser's session, however it starts.
        if identity
            .method(AuthenticationMethod::BrowserSession)
            .is_none()
        {
            return;
        }
        if identity.method(AuthenticationMethod::ApiToken).is_none() {
            self.report(
                "Nobody could sign in from the app",
                (at.clone(), "no `api_token:` to sign in with"),
                "A browser keeps a cookie, and an app keeps an API token in its place.",
                "Add `api_token: {}` to `authentication { }`, and to the `authentication:` of any API that lists its own",
            );
        }
        if identity.magic_link_routes().is_none() {
            self.report(
                "Nobody could sign in from the app",
                (at, "no `magic_link:` to sign in with"),
                "An app signs someone in by the code in an email. It can't go through a provider or use a passkey yet.",
                "Add `magic_link:` to `sign_in:` in `authentication { }`",
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{KEPT, is_id};

    #[test]
    fn an_id_is_one_android_takes() {
        for id in ["com.leaf.shop", "a.b", "uk.co.leaf_shop.app2"] {
            assert!(is_id(id), "{id}");
        }
    }

    #[test]
    fn nothing_else_is() {
        for id in [
            "",
            "leaf",
            ".leaf",
            "com.",
            "com..leaf",
            "com.Leaf",
            "com.leaf-shop",
            "com.2leaf",
            "com._leaf",
            "com.leaf shop",
            "com.leaf.class",
            "in.leaf.shop",
            "com.leaf\nx",
            "com.l\u{e9}af",
            "com.leaf\"+x",
        ] {
            assert!(!is_id(id), "{id}");
        }
        assert!(!is_id(&format!("com.{}", "a".repeat(150))));
    }

    #[test]
    fn the_kept_words_are_in_order() {
        assert!(KEPT.is_sorted());
    }
}
