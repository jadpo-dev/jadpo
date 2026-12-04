//! Sign-in providers (area 8, "Providers"; chunk A7b): each connection on
//! `Driver.oidc` or `Driver.github`, read with its settings, and the names
//! `sign_in: { providers: [...] }` gives, which `SignInMethod` gains a
//! value for.
//!
//! - **A connection on `Driver.oidc`** takes `issuer:` (a `Url`
//!   setting), `client_id:` (a `Text` setting) and `credential:` (a
//!   secret setting), each `config.<name>`, and optionally `organisation:`
//!   (a `Text` setting, chunk A10): the company whose accounts alone it
//!   signs in, which only a provider whose tokens name the company (Google
//!   and Microsoft) can keep to. The runtime reads the rest from the
//!   provider's discovery document.
//! - **A connection on `Driver.github`** (chunk N1) takes `client_id:` and
//!   `credential:` alone: GitHub's addresses are fixed, so it has no
//!   `issuer:`, and a GitHub sign-in names no company, so it has no
//!   `organisation:`.
//! - **`Driver.apple`** is decided and not built yet:
//!   `toolchain.not_built_yet` where it is written.
//! - **The names `providers:` gives** are read from the syntax alone
//!   ([`declared`]), since the type table reads them and the identity
//!   reads the type table.

use jadpo_db::{Db, Project};
use jadpo_diag::{Diagnostic, Span, rule};
use jadpo_syntax::ast::{self, AstNode, Expr};

use crate::config::config;
use crate::data::ConnectionKind;
use crate::lookups::Lookup;
use crate::tree::{self, name_text, node_span};
use crate::types::{Prim, TypeView};

/// One sign-in provider's connection, read cleanly: its driver and the
/// settings its issuer (OpenID Connect only), its client ID and its client
/// secret are read from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Provider {
    pub name: String,
    pub driver: jadpo_std::http::ProviderDriver,
    pub issuer: Option<String>,
    pub client_id: String,
    pub secret: String,
    /// `organisation:`'s `Text` setting: the company whose accounts alone
    /// the provider signs in (area 8, "Company accounts"; chunk A10).
    pub organisation: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Providers {
    /// Each that reads cleanly, as declared.
    pub list: Vec<Provider>,
    /// Every sign-in provider's connection, read cleanly or not.
    pub declared: Vec<String>,
    pub problems: Vec<Diagnostic>,
}

impl Providers {
    pub fn named(&self, name: &str) -> Option<&Provider> {
        self.list.iter().find(|provider| provider.name == name)
    }
}

/// Its settings, and the type each reads.
const SETTINGS: [(&str, &str); 3] = [
    ("issuer", "Url"),
    ("client_id", "Text"),
    ("credential", "Text { secret: true }"),
];

/// The driver a sign-in connection's `driver:` names.
fn driver_of(list: Option<ast::MemberList>) -> Option<jadpo_std::Driver> {
    for (setting, member) in tree::members(list) {
        if name_text(&setting).as_deref() != Some("driver") {
            continue;
        }
        let (first, rest) = tree::dotted(&member.value()?)?;
        let names: Vec<String> = std::iter::once(first)
            .chain(rest)
            .filter_map(|name| tree::name_ref_text(&name))
            .collect();
        return match names.as_slice() {
            [host, variant] if host == jadpo_std::Driver::NAME => {
                jadpo_std::Driver::from_name(variant)
            }
            _ => None,
        };
    }
    None
}

/// Each connection on `Driver.oidc` or `Driver.github`, and the one on
/// `Driver.apple` that isn't built yet.
#[salsa::tracked(returns(ref))]
pub fn oidc_connections(db: &dyn Db, project: Project) -> Providers {
    use jadpo_std::http::ProviderDriver;
    let mut out = Providers::default();
    let lookup = Lookup::new(db, project);
    for found in crate::config::singletons(db, project, "application") {
        for (key, member) in tree::members(found.list.clone()) {
            if name_text(&key).as_deref() != Some("connections") {
                continue;
            }
            for (name, entry) in tree::members(member.block()) {
                let Some(connection) = name_text(&name) else {
                    continue;
                };
                if crate::data::connection_kind(entry.block()) != ConnectionKind::SignIn {
                    continue;
                }
                out.declared.push(connection.clone());
                let driver = match driver_of(entry.block()) {
                    Some(jadpo_std::Driver::Github) => ProviderDriver::Github,
                    Some(jadpo_std::Driver::Apple) => {
                        let at = tree::members(entry.block())
                            .into_iter()
                            .find(|(setting, _)| name_text(setting).as_deref() == Some("driver"))
                            .and_then(|(_, option)| option.value())
                            .map_or_else(
                                || node_span(&found.path, name.syntax()),
                                |value| node_span(&found.path, value.syntax()),
                            );
                        out.problems.push(
                            Diagnostic::new(
                                &rule::TOOLCHAIN_NOT_BUILT_YET,
                                "Sign in with Apple isn't built yet",
                            )
                            .at(at, "decided, not built")
                            .reason("`Driver.apple` is decided (Sign-in and identity, \"Providers\") and not built yet: Apple's client secret is a token the app signs with its private key, and Apple sends the person back with a form post.")
                            .next(format!("Leave `{connection}` out for now, or sign in through `Driver.oidc` or `Driver.github`")),
                        );
                        continue;
                    }
                    _ => ProviderDriver::Oidc,
                };
                let github = driver == ProviderDriver::Github;
                let wanted_settings: &[(&str, &str)] =
                    if github { &SETTINGS[1..] } else { &SETTINGS };
                let mut read: [Option<String>; 3] = [None, None, None];
                let mut organisation = None;
                let mut clean = true;
                let members = tree::members(entry.block());
                for (setting, option) in &members {
                    let word = name_text(setting).unwrap_or_default();
                    let span = option.value().map_or_else(
                        || node_span(&found.path, option.syntax()),
                        |value| node_span(&found.path, value.syntax()),
                    );
                    if word == "driver" {
                        continue;
                    }
                    // GitHub's addresses are fixed, and its sign-in names
                    // no company (chunk N1).
                    if github && (word == "issuer" || word == "organisation") {
                        clean = false;
                        let (label, reason) = if word == "issuer" {
                            (
                                "GitHub's addresses are fixed",
                                "A sign-in provider on `Driver.github` signs people in at GitHub's own addresses, `github.com` and `api.github.com`, so it has no issuer to set; it takes `client_id:` and `credential:`.",
                            )
                        } else {
                            (
                                "GitHub names no company",
                                "`organisation:` is checked against the claim a provider's ID tokens name the account's company by, and GitHub's sign-in has no ID token and names no company, so a GitHub connection can't keep to one company's accounts.",
                            )
                        };
                        out.problems.push(
                            Diagnostic::new(
                                &rule::CONNECTION_KEY_INVALID,
                                format!("`{word}` isn't a setting of `{connection}`"),
                            )
                            .at(span, label)
                            .reason(reason)
                            .next(format!("Remove `{word}:`")),
                        );
                        continue;
                    }
                    // The company whose accounts alone it signs in (chunk
                    // A10): a `Text` setting, checked against the claim the
                    // provider's tokens name it by.
                    if word == "organisation" {
                        let field = option.value().as_ref().and_then(reads);
                        let declared = field
                            .as_ref()
                            .and_then(|field| config(db, project).setting(field));
                        match declared {
                            Some(setting) if lookup.base_prim(&setting.ty) == Some(Prim::Text) => {
                                organisation = field;
                            }
                            None if field.is_some() => clean = false,
                            _ => {
                                clean = false;
                                out.problems.push(
                                    Diagnostic::new(
                                        &rule::CONNECTION_VALUE_INVALID,
                                        format!("`{connection}`'s `organisation:` must read a `Text` setting"),
                                    )
                                    .at(span, "not the setting it needs")
                                    .reason("A sign-in provider's `organisation:` is deployment configuration: the company's Google Workspace domain or Microsoft tenant ID, as a `Text` setting read as `config.<name>`.")
                                    .next("Declare `<name>: Text` in `config.jadpo`, and write `organisation: config.<name>`"),
                                );
                            }
                        }
                        continue;
                    }
                    let Some(at) = SETTINGS.iter().position(|(known, _)| *known == word) else {
                        clean = false;
                        let (label, reason) = if github {
                            (
                                "not a GitHub setting",
                                "A sign-in provider on `Driver.github` takes `client_id:` and `credential:`, each read from a setting; GitHub's addresses are fixed.",
                            )
                        } else {
                            (
                                "not an OpenID Connect setting",
                                "A sign-in provider on `Driver.oidc` takes `issuer:`, `client_id:` and `credential:`, and optionally `organisation:`, each read from a setting; its discovery document gives the rest.",
                            )
                        };
                        out.problems.push(
                            Diagnostic::new(
                                &rule::CONNECTION_KEY_INVALID,
                                format!("`{word}` isn't a setting of `{connection}`"),
                            )
                            .at(span, label)
                            .reason(reason)
                            .next(format!("Remove `{word}:`")),
                        );
                        continue;
                    };
                    let (_, wanted) = SETTINGS[at];
                    let field = option.value().as_ref().and_then(reads);
                    let declared = field
                        .as_ref()
                        .and_then(|field| config(db, project).setting(field));
                    let fits = declared.is_some_and(|setting| {
                        let prim = lookup.base_prim(&setting.ty);
                        match word.as_str() {
                            "issuer" => prim == Some(Prim::Url),
                            "client_id" => prim == Some(Prim::Text),
                            _ => setting.secret,
                        }
                    });
                    if fits {
                        read[at] = field;
                        continue;
                    }
                    clean = false;
                    // A setting no one declared is the configuration's own
                    // error, reported where `config.` is read.
                    if field.is_some() && declared.is_none() {
                        continue;
                    }
                    let (title, reason) = if word == "credential" {
                        (
                            format!("`{connection}`'s `credential:` must read a secret setting"),
                            "The client secret is a credential, so it is read from a `secret: true` setting (Configuration), never written in source or kept where a plain setting is.".to_string(),
                        )
                    } else {
                        (
                            format!("`{connection}`'s `{word}:` must read a `{wanted}` setting"),
                            format!(
                                "A sign-in provider's `{word}:` is deployment configuration: a `{wanted}` setting, read as `config.<name>`, never written in source."
                            ),
                        )
                    };
                    out.problems.push(
                        Diagnostic::new(&rule::CONNECTION_VALUE_INVALID, title)
                            .at(span, "not the setting it needs")
                            .reason(reason)
                            .next(format!(
                                "Declare `<name>: {wanted}` in `config.jadpo`, and write `{word}: config.<name>`"
                            )),
                    );
                }
                for (word, wanted) in wanted_settings {
                    let written = members
                        .iter()
                        .any(|(setting, _)| name_text(setting).as_deref() == Some(*word));
                    if written {
                        continue;
                    }
                    clean = false;
                    let reason = if github {
                        "A sign-in provider on `Driver.github` needs the client ID GitHub gave the app and its client secret, each read from a setting."
                    } else {
                        "A sign-in provider on `Driver.oidc` needs its issuer, the client ID the provider gave the app and its client secret, each read from a setting."
                    };
                    out.problems.push(
                        Diagnostic::new(
                            &rule::CONNECTION_KEY_MISSING,
                            format!("`{connection}` has no `{word}:`"),
                        )
                        .at(
                            node_span(&found.path, name.syntax()),
                            format!("no `{word}:`"),
                        )
                        .reason(reason)
                        .next(format!(
                            "Add `{word}: config.<name>`, reading a `{wanted}` setting"
                        )),
                    );
                }
                // A provider whose tokens name no company can't keep to
                // one: its issuer, where a value is written, must be
                // Google's or a Microsoft tenant's.
                if let (Some(_), Some(issuer)) = (&organisation, &read[0]) {
                    let written = config(db, project).setting(issuer).map(|setting| {
                        [setting.default.clone(), setting.test.clone()]
                            .into_iter()
                            .flatten()
                            .collect::<Vec<String>>()
                    });
                    let other = written
                        .unwrap_or_default()
                        .into_iter()
                        .find(|value| jadpo_std::http::organisation_claim(value).is_none());
                    if let Some(other) = other {
                        clean = false;
                        let at = members
                            .iter()
                            .find(|(setting, _)| {
                                name_text(setting).as_deref() == Some("organisation")
                            })
                            .map_or_else(
                                || node_span(&found.path, name.syntax()),
                                |(setting, _)| node_span(&found.path, setting.syntax()),
                            );
                        out.problems.push(
                            Diagnostic::new(
                                &rule::CONNECTION_KEY_INVALID,
                                format!("`{connection}` can't keep to one company's accounts"),
                            )
                            .at(at, "its provider's tokens name no company")
                            .reason(format!(
                                "`organisation:` is checked against the claim a provider's ID tokens name the account's company by: Google's `hd` (issuer `https://accounts.google.com`) or Microsoft's `tid` (issuer `https://login.microsoftonline.com/<tenant-id>/v2.0`). `{connection}`'s issuer is `{other}`, whose tokens name none."
                            ))
                            .next(format!("Remove `organisation:` from `{connection}`, or give it Google's or a Microsoft tenant's issuer")),
                        );
                    }
                }
                let [issuer, client_id, secret] = read;
                if !clean {
                    continue;
                }
                let (Some(client_id), Some(secret)) = (client_id, secret) else {
                    continue;
                };
                if !github && issuer.is_none() {
                    continue;
                }
                out.list.push(Provider {
                    name: connection,
                    driver,
                    issuer,
                    client_id,
                    secret,
                    organisation,
                });
            }
        }
    }
    out
}

/// `config.<name>` as the name it reads.
fn reads(value: &Expr) -> Option<String> {
    let (first, rest) = tree::dotted(value)?;
    if tree::name_ref_text(&first).as_deref() != Some("config") || rest.len() != 1 {
        return None;
    }
    rest.first().and_then(tree::name_ref_text)
}

/// The names `authentication { sign_in: { providers: [...] } }` gives, in
/// order and once each, read from the syntax alone: `SignInMethod`'s
/// values after its own, whatever they name.
#[salsa::tracked(returns(ref))]
pub fn declared(db: &dyn Db, project: Project) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for found in crate::config::singletons(db, project, "authentication") {
        for (key, member) in tree::members(found.list.clone()) {
            if name_text(&key).as_deref() != Some("sign_in") {
                continue;
            }
            for (way, entry) in tree::members(member.block()) {
                if name_text(&way).as_deref() != Some("providers") {
                    continue;
                }
                for (name, _) in written(&found.path, &entry).unwrap_or_default() {
                    if !name.is_empty()
                        && !names.contains(&name)
                        && !jadpo_std::SignInMethod::NAMES.contains(&name.as_str())
                    {
                        names.push(name);
                    }
                }
            }
        }
    }
    names
}

/// `providers: [...]`'s entries as written: each name, empty for an entry
/// that isn't one, and where; `None` when it isn't a list.
pub(crate) fn written(path: &str, member: &ast::Member) -> Option<Vec<(String, Span)>> {
    let Some(Expr::ListExpr(list)) = member.value() else {
        return None;
    };
    Some(
        list.exprs()
            .map(|entry| {
                let at = node_span(path, entry.syntax());
                let name = match &entry {
                    Expr::NameRef(name) => tree::name_ref_text(name).unwrap_or_default(),
                    _ => String::new(),
                };
                (name, at)
            })
            .collect(),
    )
}
