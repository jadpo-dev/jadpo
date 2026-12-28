//! A button that leaves for another site (area 22, "Leaving for another
//! site"; chunk PG11): `leaves_for: OrderView.pay_at { only: config.pay_host }`.
//! The address comes from what the button's route answers, or from what the
//! page's own route did, so it could lead anywhere: the page names the
//! setting that holds the one site it may lead to.

use jadpo_diag::{Diagnostic, Span, rule};
use jadpo_std::Builtin;
use jadpo_syntax::ast;

use super::Reader;
use crate::tree;
use crate::types::{FieldDef, Ty, TypeView};

/// Where a button leaves for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LeaveModel {
    /// The field of the answer that holds the address.
    pub field: String,
    /// The setting that holds the one site it may be on.
    pub only: String,
}

impl Reader<'_> {
    /// `leaves_for:` on the button `name`, held to `output`, what `route`
    /// answers with.
    pub(super) fn leaves(
        &mut self,
        name: &str,
        member: &ast::Member,
        key: &Span,
        route: &str,
        output: Option<&str>,
    ) -> Option<LeaveModel> {
        let before = self.out.len();
        // `OrderView.pay_at { ... }`, or without its block.
        let (value, list) = match member.value() {
            Some(ast::Expr::RecordExpr(record)) => (record.expr(), record.member_list()),
            value => (value, member.block()),
        };
        let span = value
            .as_ref()
            .map_or_else(|| key.clone(), |value| self.span(value));
        let written = value
            .as_ref()
            .and_then(tree::dotted)
            .and_then(|(first, rest)| {
                let [field] = rest.as_slice() else {
                    return None;
                };
                Some((
                    self.lookup.canonical_name(&tree::name_ref_text(&first)?),
                    tree::name_ref_text(field)?,
                ))
            });
        let addresses: Vec<&FieldDef> = output
            .and_then(|output| self.lookup.fields(output))
            .unwrap_or_default()
            .iter()
            .filter(|field| {
                let ty = match &field.declared {
                    Ty::Nullable(inner) => inner,
                    other => other,
                };
                self.lookup.base_prim(ty) == Some(Builtin::Url)
            })
            .collect();
        let field = written.and_then(|(ty, field)| {
            (Some(ty.as_str()) == output && addresses.iter().any(|held| held.name == field))
                .then_some(field)
        });
        if field.is_none() {
            let all: Vec<String> = addresses
                .iter()
                .map(|field| format!("`{}.{}`", output.unwrap_or_default(), field.name))
                .collect();
            let next = match (all.is_empty(), output) {
                (false, _) => format!("Use {}", crate::or_list(&all)),
                (true, Some(output)) => format!(
                    "Add a `Url` field to `{output}`, and name it here: `leaves_for: {output}.<field>`"
                ),
                (true, None) => {
                    format!("Have `{route}` return an output with a `Url` field, and name it here")
                }
            };
            self.report(
                &rule::JOURNEY_LEAVE_ADDRESS_INVALID,
                format!("`{route}` doesn't return the address `{name}` leaves for"),
                (span, "not a `Url` it returns"),
                "A button that leaves this site goes to an address the app gives it: a `Url` its own route returns, or the page's route when it calls none.",
                next,
            );
        }
        let only = self.only_site(name, list, key);
        if self.out.len() > before {
            return None;
        }
        Some(LeaveModel {
            field: field?,
            only: only?,
        })
    }

    /// `{ only: config.pay_host }`.
    fn only_site(
        &mut self,
        name: &str,
        list: Option<ast::MemberList>,
        key: &Span,
    ) -> Option<String> {
        let before = self.out.len();
        let items = self.items(list, "`leaves_for:`", &["only"], &[]);
        if self.out.len() > before {
            return None;
        }
        let given = items.first();
        let value = given.and_then(|(_, member, _)| member.value());
        let config = crate::config::config(self.db, self.project);
        let reads = value.as_ref().and_then(crate::emails::reads);
        let is_site = |setting: &crate::config::Setting| {
            !setting.secret && self.lookup.base_prim(&setting.ty) == Some(Builtin::Url)
        };
        if let Some(read) = &reads {
            if config.setting(read).is_some_and(is_site) {
                return reads;
            }
            // A setting that doesn't read has said so already.
            if config.setting(read).is_none() && config.written.contains(read) {
                return None;
            }
        }
        let sites: Vec<String> = config
            .settings
            .iter()
            .filter(|setting| is_site(setting))
            .map(|setting| format!("`config.{}`", setting.name))
            .collect();
        let (span, label) = match (&value, given) {
            (Some(value), _) => (self.span(value), "not a `Url` setting"),
            (None, Some((_, _, at))) => (at.clone(), "names no setting"),
            (None, None) => (key.clone(), "to wherever the address leads"),
        };
        self.out.push(
            Diagnostic::new(
                &rule::JOURNEY_LEAVE_SITE_REQUIRED,
                format!("`{name}` could send people to any site"),
            )
            .at(span, label)
            .reason("The address is only known when the button is pressed, so the page says whose site it may be on. Someone sent anywhere else could be asked for their card by a stranger.")
            .next(if sites.is_empty() {
                "Declare `<name>: Url` in `config.jadpo` for that site's address, and add `{ only: config.<name> }`".to_string()
            } else {
                format!(
                    "Add `{{ only: config.<setting> }}`, naming the setting that holds that site's address: {}",
                    crate::or_list(&sites)
                )
            }),
        );
        None
    }
}
