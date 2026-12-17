//! `email.sent_in_bulk` (area 16, "Bulk mail"; chunk L2e): a transactional
//! email sent as bulk mail is, without bulk mail's unsubscribe.
//!
//! A transactional email (`EmailMessage`) tells one person about their own
//! account, order or request. Bulk mail (`BulkEmailMessage`) is the same
//! words sent to many, and must carry a one-click unsubscribe and skip the
//! addresses that used it. The checker can't read what an email means, but
//! it can see one sent the way bulk mail is: emitted for each item of a
//! `for` loop, or in the action a batch's `each:` calls, with every field
//! besides `to:` and `locale:` the same whichever item it is sent for. That
//! is reported, and declinable on the action with the reason, since a
//! notice can rightly say the same thing to everyone (a service outage).
//! An email whose words depend on the item, such as a reminder naming the
//! book a person borrowed, is never reported.

use std::collections::BTreeSet;

use jadpo_db::{Db, Project};
use jadpo_diag::{Diagnostic, Span, rule};
use jadpo_graph::Key;
use jadpo_graph::body::{Body, Expr, LocalId, Node, SiteId, Stmt};

use crate::types::{Fact, body_facts, callables_of, site_children, typed_body};

/// Every transactional email sent as bulk mail is.
pub fn sent_in_bulk(db: &dyn Db, project: Project) -> Vec<Diagnostic> {
    let bulk = crate::emails::bulk_keys(db, project);
    let transactional: BTreeSet<Key> = crate::emails::email_keys(db, project)
        .into_iter()
        .filter(|key| !bulk.contains(key))
        .collect();
    if transactional.is_empty() {
        return Vec::new();
    }
    // The actions a batch's `each:` calls, once for each item.
    let mut per_item: BTreeSet<Key> = BTreeSet::new();
    for &file in project.files(db) {
        for callable in callables_of(db, file) {
            for fact in &body_facts(db, project, callable).facts {
                if let Fact::Batch(batch) = fact
                    && let Some(each) = &batch.each
                {
                    per_item.insert(each.clone());
                }
            }
        }
    }
    let mut out = Vec::new();
    for &file in project.files(db) {
        for callable in callables_of(db, file) {
            let checked = typed_body(db, project, callable);
            let body = &checked.body;
            let key = body_facts(db, project, callable).key.clone();
            let mut walk = Walk {
                body,
                transactional: &transactional,
                found: Vec::new(),
            };
            if key.as_ref().is_some_and(|key| per_item.contains(key)) {
                // Everything an action a batch calls holds may differ from
                // one item to the next.
                let varying: BTreeSet<LocalId> = (0..body.locals.len())
                    .filter_map(|at| u32::try_from(at).ok().map(LocalId))
                    .collect();
                walk.block(&body.block, Some(&varying), Sent::Batch);
            } else {
                walk.block(&body.block, None, Sent::Loop);
            }
            for (email, (start, end), how) in walk.found {
                let name = email
                    .name()
                    .rsplit('.')
                    .next()
                    .unwrap_or_default()
                    .to_string();
                let (label, reason) = match how {
                    Sent::Loop => (
                        "emitted for each item, the same words to each",
                        format!(
                            "`{name}` is a transactional email, which tells one person about their own account, and it is emitted for each item of a loop with nothing in it but the address differing from one item to the next: that is bulk mail, which carries a one-click unsubscribe and isn't sent to an address that used it."
                        ),
                    ),
                    Sent::Batch => (
                        "emitted for each item of a batch, the same words to each",
                        format!(
                            "`{name}` is a transactional email, which tells one person about their own account, and it is emitted by the action a batch calls for each item, with nothing in it but the address differing from one item to the next: that is bulk mail, which carries a one-click unsubscribe and isn't sent to an address that used it."
                        ),
                    ),
                };
                out.push(
                    Diagnostic::new(
                        &rule::EMAIL_SENT_IN_BULK,
                        format!("`{name}` is sent as bulk mail is"),
                    )
                    .at(Span::new(file.path(db), start, end), label)
                    .reason(reason)
                    .next(format!(
                        "Declare `type {name} = BulkEmailMessage {{ ... }}` if it is the same news for everyone"
                    )),
                );
            }
        }
    }
    out
}

/// How an email was sent for each item.
#[derive(Clone, Copy)]
enum Sent {
    Loop,
    Batch,
}

struct Walk<'a> {
    body: &'a Body,
    transactional: &'a BTreeSet<Key>,
    found: Vec<(Key, (u32, u32), Sent)>,
}

impl Walk<'_> {
    /// Walks `block`, inside a loop or a batch's action when `varying`
    /// holds the locals that may differ from one item to the next.
    fn block(&mut self, block: &[SiteId], varying: Option<&BTreeSet<LocalId>>, how: Sent) {
        for &site in block {
            self.site(site, varying, how);
        }
    }

    fn site(&mut self, id: SiteId, varying: Option<&BTreeSet<LocalId>>, how: Sent) {
        let body = self.body;
        let site = body.site(id);
        match &site.node {
            Node::Stmt(Stmt::For {
                item,
                list,
                body: inner,
            }) => {
                if let Some(list) = list {
                    self.site(*list, varying, how);
                }
                // The item, and every local set inside the loop.
                let mut held: BTreeSet<LocalId> = varying.cloned().unwrap_or_default();
                held.extend(*item);
                let mut stack: Vec<SiteId> = inner.clone();
                while let Some(at) = stack.pop() {
                    let node = &body.site(at).node;
                    if let Node::Stmt(Stmt::Var {
                        local: Some(local), ..
                    }) = node
                    {
                        held.insert(*local);
                    }
                    if let Node::Stmt(Stmt::For {
                        item: Some(local), ..
                    }) = node
                    {
                        held.insert(*local);
                    }
                    stack.extend(site_children(node));
                }
                self.block(inner, Some(&held), Sent::Loop);
            }
            Node::Stmt(Stmt::Emit { value: Some(value) }) => {
                if let Some(varying) = varying
                    && let jadpo_graph::TypeRef::Node(email) = &body.site(*value).ty
                    && self.transactional.contains(email)
                    && !self.varies(*value, varying)
                {
                    self.found
                        .push((email.clone(), (site.start, site.end), how));
                }
            }
            node => {
                for child in site_children(node) {
                    self.site(child, varying, how);
                }
            }
        }
    }

    /// Whether any field of the email built at `value`, besides `to:` and
    /// `locale:`, reads a local in `varying`.
    fn varies(&self, value: SiteId, varying: &BTreeSet<LocalId>) -> bool {
        let Node::Expr(Expr::Build { fields, .. }) = &self.body.site(value).node else {
            // Built elsewhere: it may hold anything.
            return true;
        };
        fields.iter().any(|(field, site)| {
            let name = field.name().rsplit('.').next().unwrap_or_default();
            if crate::types::EMAIL_FIELDS
                .iter()
                .any(|(own, _)| *own == name)
            {
                return false;
            }
            let mut stack = vec![*site];
            while let Some(at) = stack.pop() {
                let node = &self.body.site(at).node;
                if let Node::Expr(Expr::Local(local)) = node
                    && varying.contains(local)
                {
                    return true;
                }
                stack.extend(site_children(node));
            }
            false
        })
    }
}
