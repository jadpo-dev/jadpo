//! A test's `fakes:` (area 13, "Fakes for integrations"; area 11, "Tests
//! and fakes"; chunk 7.2d): the answers a provider operation gives the
//! test, in order, each a value of the operation's output type, one of its
//! package failures by its code, or a condition the runtime raises in the
//! provider's place. Every call the test reaches answers through the
//! package's fake: with the next scripted answer, or with the operation's
//! generated default when the test scripts none.
//!
//! The compiler checks every scripted answer against the package, so a
//! fake can't give an answer the provider never would: a value is checked
//! as the operation's output type, and a name must be one of its failures'
//! codes or a condition.

use jadpo_diag::{Diagnostic, nearest, rule};
use jadpo_graph::body::{AiFakeAnswer, FakeAnswer, FakeCondition};
use jadpo_syntax::ast::{self, AstNode, Expr};

use super::super::rules::Const;
use super::super::ty::{Prim, Ty};
use super::facts::{NodeKey, node_key};
use super::{Body, Context};

/// What one scripted answer is, for the typed body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FakeFact {
    pub connection: String,
    /// `pickups.create`.
    pub operation: String,
    pub answer: FakeAnswer,
}

impl Body<'_> {
    /// A test's `fakes: { connection.resource.operation: [answers] }`.
    pub(super) fn fakes(&mut self, member: &ast::Member) {
        let key_span = member
            .member_key()
            .map_or_else(|| self.span(member), |key| self.span(&key));
        let Some(list) = member.block() else {
            self.out.push(
                invalid(
                    "`fakes:` lists each provider operation's answers in a block".to_string(),
                    key_span,
                    "not a block",
                )
                .reason("A test scripts the answers of the provider operations it reaches, each written `<connection>.<resource>.<operation>: [<answer>, ...]`.")
                .next("Write `fakes: { <connection>.<resource>.<operation>: [<answer>] }`"),
            );
            return;
        };
        let mut seen: Vec<String> = Vec::new();
        for item in list.member_items() {
            let ast::MemberItem::Member(entry) = item else {
                continue;
            };
            let Some(key) = entry.member_key() else {
                continue;
            };
            let names: Vec<String> = key
                .names()
                .filter_map(|name| crate::tree::name_text(&name))
                .collect();
            let written = names.join(".");
            let span = self.span(&key);
            // A model's answers to a prompt (area 21, "Tests"; chunk
            // 5.5v3).
            if let [head, prompt] = names.as_slice()
                && head == jadpo_std::standard::ai::AI
            {
                if seen.contains(&written) {
                    self.out.push(
                        invalid(format!("`{written}` is scripted twice"), span, "scripted again")
                            .reason("A test lists each prompt's answers once, in the order the model is asked.")
                            .next(format!("Put every answer of `{written}` in one list")),
                    );
                    continue;
                }
                seen.push(written.clone());
                self.ai_fakes(&entry, prompt, &written, span);
                continue;
            }
            // A store of files told to fail as a whole (area 13, "Files").
            if let [store] = names.as_slice()
                && crate::data::connections(self.db, self.project).kind(store)
                    == Some(crate::data::ConnectionKind::Files)
            {
                if seen.contains(&written) {
                    self.out.push(
                        invalid(format!("`{written}` is told twice"), span, "told again")
                            .reason("A test tells a store of files one thing, which it answers for the rest of the test.")
                            .next(format!("Keep one `{written}:`")),
                    );
                    continue;
                }
                seen.push(written.clone());
                self.store_fake(&entry, store, span);
                continue;
            }
            // The bot check's answers (area 13, "Bot checks"; chunk C5).
            if let [capability] = names.as_slice()
                && capability == jadpo_std::bot_check::CAPABILITY
            {
                if seen.contains(&written) {
                    self.out.push(
                        invalid(format!("`{written}` is scripted twice"), span, "scripted again")
                            .reason("A test lists the bot check's answers once, in the order its requests are checked.")
                            .next(format!("Put every answer of `{written}` in one list")),
                    );
                    continue;
                }
                seen.push(written.clone());
                self.bot_check_fakes(&entry, span);
                continue;
            }
            // A Matter cluster's call (area 11, "Matter in development and
            // tests"; chunk MT5).
            if let [connection, cluster, call] = names.as_slice()
                && crate::data::connections(self.db, self.project).kind(connection)
                    == Some(crate::data::ConnectionKind::Matter)
            {
                if seen.contains(&written) {
                    self.out.push(
                        invalid(format!("`{written}` is scripted twice"), span, "scripted again")
                            .reason("A test lists each call's answers once, in the order the calls take them.")
                            .next(format!("Put every answer of `{written}` in one list")),
                    );
                    continue;
                }
                seen.push(written.clone());
                self.cluster_fakes(&entry, connection, cluster, call, &written, span);
                continue;
            }
            let [connection, resource, name] = names.as_slice() else {
                self.out.push(
                    invalid(
                        format!("`{written}` isn't a provider operation"),
                        span,
                        "not `connection.resource.operation`",
                    )
                    .reason("`fakes:` scripts a provider operation by its connection, resource and operation, as the code calls it: `<connection>.<resource>.<operation>`.")
                    .next("Name the operation as the action calls it"),
                );
                continue;
            };
            let Some(operation) = self.operation_named(
                connection,
                resource,
                name,
                &span,
                Naming::scripting(&written),
            ) else {
                continue;
            };
            if seen.contains(&written) {
                self.out.push(
                    invalid(format!("`{written}` is scripted twice"), span, "scripted again")
                        .reason("A test lists each operation's answers once, in the order the calls take them.")
                        .next(format!("Put every answer of `{written}` in one list")),
                );
                continue;
            }
            seen.push(written.clone());
            let Some(Expr::ListExpr(answers)) = entry.value() else {
                let at = entry
                    .value()
                    .map_or_else(|| span.clone(), |value| self.span(&value));
                self.out.push(
                    invalid(
                        format!("`{written}`'s answers aren't a list"),
                        at,
                        "not a list",
                    )
                    .reason(
                        "A fake's answers are a list, taken in order by the calls the test makes.",
                    )
                    .next(format!("Write `{written}: [<answer>]`")),
                );
                continue;
            };
            let items: Vec<Expr> = answers.exprs().collect();
            if items.is_empty() {
                self.out.push(
                    invalid(
                        format!("`{written}` is scripted with no answers"),
                        self.span(&answers),
                        "no answers",
                    )
                    .reason("An operation the test doesn't script answers with its generated default, so an empty list says nothing.")
                    .next(format!("Remove `{written}:`, or list the answers its calls take")),
                );
                continue;
            }
            // The codes of its failures, and the failure each names.
            let codes: Vec<String> = operation
                .failures
                .iter()
                .filter_map(|failure| {
                    self.failures
                        .failure_info(failure)
                        .map(|info| info.code.clone())
                })
                .collect();
            let gives = !matches!(operation.output, Ty::Prim(Prim::Unit));
            for answer in items {
                let fact = |answer: FakeAnswer| FakeFact {
                    connection: connection.clone(),
                    operation: operation.full_name(),
                    answer,
                };
                if let Expr::NameRef(named) = &answer {
                    let word = super::text(named);
                    let given = if codes.contains(&word) {
                        Some(FakeAnswer::Failed(word.clone()))
                    } else if word == jadpo_std::http::GRANT_REVOKED_CONDITION
                        && self.grant_connection(connection)
                    {
                        // The provider no longer honours the owner's grant
                        // (area 13, "OAuth grants"; chunk K12b).
                        Some(FakeAnswer::Failed(word.clone()))
                    } else {
                        FakeCondition::named(&word).map(FakeAnswer::Condition)
                    };
                    match given {
                        Some(given) => {
                            self.facts
                                .fakes
                                .insert(node_key(answer.syntax()), fact(given));
                        }
                        None => {
                            let mut allowed: Vec<String> = codes.clone();
                            allowed.extend(
                                FakeCondition::ALL
                                    .iter()
                                    .map(|condition| condition.word().to_string()),
                            );
                            let near = nearest(&word, allowed.iter().map(String::as_str));
                            let mut problem = invalid(
                                format!("`{word}` isn't an answer `{written}` gives"),
                                self.span(&answer),
                                "not a failure or a condition",
                            )
                            .reason(format!(
                                "A scripted answer is {}one of `{written}`'s failures by its code{}, or a condition: `unavailable`, `lost`, `in_use` or `misconfigured`.",
                                if gives {
                                    format!("a value of `{}`, ", operation.output)
                                } else {
                                    String::new()
                                },
                                if codes.is_empty() {
                                    ", and it declares none".to_string()
                                } else {
                                    format!(
                                        " ({})",
                                        crate::and_list(
                                            &codes
                                                .iter()
                                                .map(|code| format!("`{code}`"))
                                                .collect::<Vec<_>>()
                                        )
                                    )
                                }
                            ));
                            problem = match near {
                                Some(near) => problem
                                    .next(format!("Use `{near}` instead of `{word}`"))
                                    .edit(self.span(&answer), near),
                                None => problem.next(format!("Remove `{word}`")),
                            };
                            self.out.push(problem);
                        }
                    }
                    continue;
                }
                if !gives {
                    self.out.push(
                        invalid(
                            format!("`{written}` gives nothing, and this answer is a value"),
                            self.span(&answer),
                            "a value",
                        )
                        .reason("An operation without `output:` gives nothing, so its fake answers only with one of its failures or a condition.")
                        .next("Script one of its failures by its code, or a condition"),
                    );
                    continue;
                }
                self.check(&answer, &operation.output);
                self.facts
                    .fakes
                    .insert(node_key(answer.syntax()), fact(FakeAnswer::Value));
            }
        }
    }

    /// `fakes: { <store>: unavailable }` or `storage_full` (area 13,
    /// "Files"): every call the store is sent answers `unavailable`, or
    /// every write `storage_full`, for the rest of the test.
    fn store_fake(&mut self, entry: &ast::Member, store: &str, span: jadpo_diag::Span) {
        let reason = format!(
            "A test tells a store of files how to fail for the rest of the test: `{store}: unavailable` answers every read and write `unavailable`, as a store that can't be reached does, and `{store}: storage_full` answers every write `storage_full`, as a store with no room does."
        );
        let word = match entry.value() {
            Some(Expr::NameRef(named)) => Some((super::text(&named), named)),
            _ => None,
        };
        let Some((word, named)) = word else {
            let at = entry
                .value()
                .map_or_else(|| span.clone(), |value| self.span(&value));
            self.out.push(
                invalid(
                    format!("`{store}` is told something other than how to fail"),
                    at,
                    "not `unavailable` or `storage_full`",
                )
                .reason(reason)
                .next(format!(
                    "Write `{store}: unavailable` or `{store}: storage_full`"
                )),
            );
            return;
        };
        let Some(fails) = jadpo_std::files::StoreFails::named(&word) else {
            let words: Vec<&str> = jadpo_std::files::StoreFails::ALL
                .iter()
                .map(|fails| fails.word())
                .collect();
            let near = nearest(&word, words.iter().copied());
            let mut problem = invalid(
                format!("`{word}` isn't how a store of files fails"),
                self.span(&named),
                "not `unavailable` or `storage_full`",
            )
            .reason(reason);
            problem = match near {
                Some(near) => problem
                    .next(format!("Use `{near}` instead of `{word}`"))
                    .edit(self.span(&named), near),
                None => problem.next(format!(
                    "Write `{store}: unavailable` or `{store}: storage_full`"
                )),
            };
            self.out.push(problem);
            return;
        };
        let answer = match fails {
            jadpo_std::files::StoreFails::Unavailable => {
                FakeAnswer::Condition(FakeCondition::Unavailable)
            }
            jadpo_std::files::StoreFails::StorageFull => {
                FakeAnswer::Failed(jadpo_std::files::STORAGE_FULL.to_string())
            }
        };
        self.facts.fakes.insert(
            node_key(named.syntax()),
            FakeFact {
                connection: store.to_string(),
                operation: jadpo_std::files::WHOLE_STORE.to_string(),
                answer,
            },
        );
    }

    /// `fakes: { bot_check: [answers] }` (area 13, "Bot checks"; chunk
    /// C5): each answer one request's check takes, in order: `passed`,
    /// `bot_check_failed`, or `unavailable`, a provider that can't be
    /// reached. Each travels as the word it is, a failure's code where it
    /// is one; the local driver reads it.
    fn bot_check_fakes(&mut self, entry: &ast::Member, span: jadpo_diag::Span) {
        let words = jadpo_std::bot_check::ANSWERS;
        let reason = "A test scripts the bot check's answers in order, one for each request it checks: `passed`, `bot_check_failed`, a token its provider refuses, or `unavailable`, a provider that can't be reached. A test that scripts none passes every check; one that scripts the check gives every check it makes an answer.";
        let Some(connection) = crate::bot_check::settings(self.db, self.project)
            .connection
            .clone()
        else {
            self.out.push(
                invalid(
                    "`bot_check` is scripted, and the application checks no tokens".to_string(),
                    span,
                    "no bot check",
                )
                .reason("`fakes: { bot_check: }` scripts the answers of the check `application { bot_check: }` makes, which this application doesn't name a connection for.")
                .next("Add `bot_check: { connection: <name> }` to `application { }`, or remove `bot_check:` from `fakes:`"),
            );
            return;
        };
        let Some(Expr::ListExpr(answers)) = entry.value() else {
            let at = entry
                .value()
                .map_or_else(|| span.clone(), |value| self.span(&value));
            self.out.push(
                invalid(
                    "`bot_check`'s answers aren't a list".to_string(),
                    at,
                    "not a list",
                )
                .reason(reason)
                .next("Write `bot_check: [bot_check_failed]`"),
            );
            return;
        };
        let items: Vec<Expr> = answers.exprs().collect();
        if items.is_empty() {
            self.out.push(
                invalid(
                    "`bot_check` is scripted with no answers".to_string(),
                    self.span(&answers),
                    "no answers",
                )
                .reason(reason)
                .next("Remove `bot_check:`, or list the answers its checks take"),
            );
            return;
        }
        for answer in items {
            let word = match &answer {
                Expr::NameRef(named) => super::text(named),
                _ => String::new(),
            };
            let given = match word.as_str() {
                jadpo_std::bot_check::UNAVAILABLE => {
                    Some(FakeAnswer::Condition(FakeCondition::Unavailable))
                }
                known if words.contains(&known) => Some(FakeAnswer::Failed(known.to_string())),
                _ => None,
            };
            let Some(given) = given else {
                let mut problem = invalid(
                    format!(
                        "`{}` isn't an answer the bot check gives",
                        crate::tree::written(answer.syntax())
                    ),
                    self.span(&answer),
                    "not `passed`, `bot_check_failed` or `unavailable`",
                )
                .reason(reason);
                problem = match nearest(&word, words.iter().copied()).filter(|_| !word.is_empty()) {
                    Some(near) => problem
                        .next(format!("Use `{near}` instead of `{word}`"))
                        .edit(self.span(&answer), near),
                    None => problem.next("Write `passed`, `bot_check_failed` or `unavailable`"),
                };
                self.out.push(problem);
                continue;
            };
            self.facts.fakes.insert(
                node_key(answer.syntax()),
                FakeFact {
                    connection: connection.clone(),
                    operation: jadpo_std::bot_check::CHECK.to_string(),
                    answer: given,
                },
            );
        }
    }

    /// `fakes: { home.<cluster>.<call>: [answers] }`: each a condition the
    /// device raises, `lost` for an answer that never came, or for a read a
    /// state of the cluster's.
    fn cluster_fakes(
        &mut self,
        entry: &ast::Member,
        connection: &str,
        cluster: &str,
        call: &str,
        written: &str,
        span: jadpo_diag::Span,
    ) {
        let Some(found) = self.cluster_call_named(
            connection,
            cluster,
            call,
            &span,
            &rule::SEMANTIC_FAKE_INVALID,
        ) else {
            return;
        };
        let Some(Expr::ListExpr(answers)) = entry.value() else {
            let at = entry
                .value()
                .map_or_else(|| span.clone(), |value| self.span(&value));
            self.out.push(
                invalid(
                    format!("`{written}`'s answers aren't a list"),
                    at,
                    "not a list",
                )
                .reason("A fake's answers are a list, taken in order by the calls the test makes.")
                .next(format!("Write `{written}: [<answer>]`")),
            );
            return;
        };
        let reads = matches!(found.kind, jadpo_std::matter::CallKind::Read);
        let state = self
            .table
            .canonical(&format!("Matter.{}.State", found.cluster));
        let words: Vec<&str> = jadpo_std::matter::CALL_CONDITIONS
            .iter()
            .map(|(word, _)| *word)
            .chain(std::iter::once(FakeCondition::Lost.word()))
            .collect();
        for answer in answers.exprs() {
            let fact = |answer: FakeAnswer| FakeFact {
                connection: connection.to_string(),
                operation: found.operation(),
                answer,
            };
            if let Expr::NameRef(named) = &answer {
                let word = super::text(named);
                let given = if word == FakeCondition::Lost.word() {
                    Some(FakeAnswer::Condition(FakeCondition::Lost))
                } else if words.contains(&word.as_str()) {
                    Some(FakeAnswer::Failed(word.clone()))
                } else {
                    None
                };
                match given {
                    Some(given) => {
                        self.facts
                            .fakes
                            .insert(node_key(answer.syntax()), fact(given));
                    }
                    None => {
                        let near = nearest(&word, words.iter().copied());
                        let mut problem = invalid(
                            format!("`{word}` isn't an answer `{written}` gives"),
                            self.span(&answer),
                            "not a condition",
                        )
                        .reason(format!(
                            "A device's call answers {}with a condition: `unreachable`, `unsupported`, `refused` or `device_gone`, or `lost` for an answer that never came.",
                            if reads {
                                format!("with a `{state}`, or ")
                            } else {
                                String::new()
                            }
                        ));
                        problem = match near {
                            Some(near) => problem
                                .next(format!("Use `{near}` instead of `{word}`"))
                                .edit(self.span(&answer), near),
                            None => problem.next(format!("Remove `{word}`")),
                        };
                        self.out.push(problem);
                    }
                }
                continue;
            }
            if !reads {
                self.out.push(
                    invalid(
                        format!("`{written}` gives nothing, and this answer is a value"),
                        self.span(&answer),
                        "a value",
                    )
                    .reason("A command or a write answers done, or with a condition; only a read answers with the cluster's state.")
                    .next("Script a condition, or `lost`"),
                );
                continue;
            }
            self.check(&answer, &Ty::Named(state.clone()));
            self.facts
                .fakes
                .insert(node_key(answer.syntax()), fact(FakeAnswer::Value));
        }
    }

    /// `home.<cluster>.<command>.requests` in a test: the commands the
    /// code sent, each its command's type with its endpoint and fields.
    pub(super) fn cluster_requests(
        &mut self,
        expr: &Expr,
        connection: &str,
        rest: &[String],
    ) -> Option<Ty> {
        let [cluster, call, _requests] = rest else {
            return None;
        };
        let cluster_known = super::clusters::cluster_named(cluster)?;
        let span = self.span(expr);
        let written = crate::tree::written(expr.syntax());
        if self.context != Context::Test || !self.test {
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_NOT_CALLABLE,
                    format!("Only a test reads `{written}`"),
                )
                .at(span, "what a fake was sent")
                .reason("`.requests` lists what the code sent a device, which only a test's fake keeps; a running app never sees what another call sent.")
                .next(format!("Read `{written}` in a test")),
            );
            return Some(Ty::Error);
        }
        let found = self.cluster_call_named(
            connection,
            cluster,
            call,
            &span,
            &rule::SEMANTIC_UNKNOWN_NAME,
        )?;
        let jadpo_std::matter::CallKind::Command(command) = &found.kind else {
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_UNKNOWN_NAME,
                    format!("`{connection}.{cluster}.{call}` isn't a command, so it has no `.requests`"),
                )
                .at(span, "not a command")
                .reason("`.requests` lists the commands the code sent a cluster, each with its endpoint and fields; a write or a read is checked by what the code does with its answer.")
                .next(format!("Read the `.requests` of one of `{}`'s commands", cluster_known.snake)),
            );
            return Some(Ty::Error);
        };
        self.facts.operation_requests.insert(
            node_key(expr.syntax()),
            (connection.to_string(), found.operation()),
        );
        let request = self
            .table
            .canonical(&format!("Matter.{}.{command}", found.cluster));
        Some(Ty::List(Box::new(Ty::Named(request))))
    }

    /// The call `cluster.call` names on Matter connection `connection`,
    /// or `None` with the problem reported.
    fn cluster_call_named(
        &mut self,
        connection: &str,
        cluster: &str,
        call: &str,
        span: &jadpo_diag::Span,
        reported: &'static jadpo_diag::Rule,
    ) -> Option<jadpo_std::matter::ClusterCall> {
        let Some(known) = super::clusters::cluster_named(cluster) else {
            let near = nearest(
                cluster,
                jadpo_std::matter::model::CLUSTERS
                    .iter()
                    .map(|known| known.snake),
            );
            let mut problem = Diagnostic::new(
                reported,
                format!("`{connection}` has no cluster `{cluster}`"),
            )
            .at(span.clone(), "not a cluster Jadpo knows")
            .reason("A Matter connection's calls are its clusters', each named in snake case: `home.on_off.toggle`.");
            problem = match near {
                Some(near) => problem.next(format!("Use `{near}` instead of `{cluster}`")),
                None => problem.next("Name a cluster Jadpo knows"),
            };
            self.out.push(problem);
            return None;
        };
        let kind = if call == "read" {
            Some(jadpo_std::matter::CallKind::Read)
        } else if let Some(attribute) = call.strip_prefix("write_") {
            known
                .attributes
                .iter()
                .find(|known| known.name == attribute && known.writable)
                .map(|_| jadpo_std::matter::CallKind::Write(attribute.to_string()))
        } else {
            known
                .commands
                .iter()
                .find(|command| command.snake == call)
                .map(|command| jadpo_std::matter::CallKind::Command(command.name.to_string()))
        };
        let Some(kind) = kind else {
            let calls: Vec<String> = known
                .commands
                .iter()
                .map(|command| command.snake.to_string())
                .chain(
                    known
                        .attributes
                        .iter()
                        .filter(|attribute| attribute.writable)
                        .map(|attribute| format!("write_{}", attribute.name)),
                )
                .chain(std::iter::once("read".to_string()))
                .collect();
            let near = nearest(call, calls.iter().map(String::as_str));
            let mut problem = Diagnostic::new(
                reported,
                format!("`{connection}.{cluster}` has no `{call}`"),
            )
            .at(span.clone(), "no such call")
            .reason(format!(
                "`{cluster}`'s calls are its commands, a write of each attribute a client writes, and `read`."
            ));
            problem = match near {
                Some(near) => problem.next(format!("Use `{near}` instead of `{call}`")),
                None => problem.next(format!("Name one of `{cluster}`'s calls")),
            };
            self.out.push(problem);
            return None;
        };
        Some(jadpo_std::matter::ClusterCall {
            cluster: known.name.to_string(),
            kind,
            given: Vec::new(),
            subject: None,
            mapped: Vec::new(),
        })
    }

    /// `connection.resource.operation.requests` in a test: what the code
    /// sent the operation, in order, each typed as its input (area 13,
    /// "What the code sent"). `rest` is what follows the connection, its
    /// `requests` last.
    pub(super) fn operation_requests(
        &mut self,
        expr: &Expr,
        connection: &str,
        rest: &[String],
    ) -> Ty {
        let span = self.span(expr);
        let written = crate::tree::written(expr.syntax());
        if self.context != Context::Test || !self.test {
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_NOT_CALLABLE,
                    format!("Only a test reads `{written}`"),
                )
                .at(span, "what a fake was sent")
                .reason("`.requests` lists what the code sent a provider, which only a test's fake keeps; a running app never sees what another call sent.")
                .next(format!("Read `{written}` in a test")),
            );
            return Ty::Error;
        }
        let [resource, name, _requests] = rest else {
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_UNKNOWN_NAME,
                    format!("`{written}` isn't a provider operation"),
                )
                .at(span, "not `connection.resource.operation.requests`")
                .reason("`.requests` follows a provider operation, named by its connection, resource and operation as the code calls it.")
                .next("Write `<connection>.<resource>.<operation>.requests`"),
            );
            return Ty::Error;
        };
        let reading = format!("`{connection}.{resource}.{name}`");
        let Some(operation) =
            self.operation_named(connection, resource, name, &span, Naming::reading(&reading))
        else {
            return Ty::Error;
        };
        let full_name = operation.full_name();
        let input = operation.input.map_or(Ty::Prim(Prim::Unit), |(ty, _)| ty);
        self.facts
            .operation_requests
            .insert(node_key(expr.syntax()), (connection.to_string(), full_name));
        Ty::List(Box::new(input))
    }

    /// The operation `connection.resource.name` names, or `None` with the
    /// problem reported at `span`.
    fn operation_named(
        &mut self,
        connection: &str,
        resource: &str,
        name: &str,
        span: &jadpo_diag::Span,
        naming: Naming<'_>,
    ) -> Option<crate::providers::Operation> {
        let connections = crate::connections::package_connections(self.db, self.project);
        let Some(found) = connections
            .connections
            .iter()
            .find(|known| known.name == *connection)
        else {
            let known: Vec<String> = connections
                .connections
                .iter()
                .map(|known| known.name.clone())
                .collect();
            let near = nearest(connection, known.iter().map(String::as_str));
            let mut problem = naming
                .problem(
                    format!("`{connection}` isn't a connection to a provider"),
                    span.clone(),
                    "no such connection",
                )
                .reason(format!(
                    "{} the operations of the app's connections to provider packages{}.",
                    naming.doing,
                    if known.is_empty() {
                        ", and the app has none".to_string()
                    } else {
                        format!(
                            ": {}",
                            crate::and_list(
                                &known
                                    .iter()
                                    .map(|name| format!("`{name}`"))
                                    .collect::<Vec<_>>()
                            )
                        )
                    }
                ));
            problem = match near {
                Some(near) => problem.next(format!("Use `{near}` instead of `{connection}`")),
                None => problem.next(naming.otherwise.clone()),
            };
            self.out.push(problem);
            return None;
        };
        let operations = crate::providers::operations(self.db, self.project);
        // A package's actions call its operations whether public or
        // not, so a test names those too (chunk 7.6).
        let acts = crate::package_code::actions(self.db, self.project)
            .iter()
            .any(|action| action.folder == found.folder);
        if let Some(operation) = operations
            .find(&found.folder, resource, name)
            .filter(|operation| operation.public || acts)
            .cloned()
        {
            return Some(operation);
        }
        if crate::providers::has_problems(self.db, self.project, &found.folder) {
            return None;
        }
        let known: Vec<String> = operations
            .of(&found.folder)
            .filter(|operation| operation.public)
            .map(crate::providers::Operation::full_name)
            .collect();
        let asked = format!("{resource}.{name}");
        let near = nearest(&asked, known.iter().map(String::as_str));
        let mut problem = naming
            .problem(
                format!("`{connection}` has no operation `{asked}`"),
                span.clone(),
                "no such operation",
            )
            .reason(format!(
                "{} the public operations of `{}`{}.",
                naming.doing,
                found.package,
                if known.is_empty() {
                    ", and it has none".to_string()
                } else {
                    format!(
                        ": {}",
                        crate::and_list(
                            &known
                                .iter()
                                .map(|name| format!("`{name}`"))
                                .collect::<Vec<_>>()
                        )
                    )
                }
            ));
        problem = match near {
            Some(near) => problem.next(format!("Use `{connection}.{near}` instead")),
            None => problem.next(naming.otherwise.clone()),
        };
        self.out.push(problem);
        None
    }
}

/// How [`Body::operation_named`] words a name that isn't an operation.
struct Naming<'a> {
    rule: &'static jadpo_diag::Rule,
    /// `` `fakes:` scripts ``.
    doing: &'a str,
    /// What to do when no name is near.
    otherwise: String,
}

impl Naming<'_> {
    fn scripting(written: &str) -> Naming<'static> {
        Naming {
            rule: &rule::SEMANTIC_FAKE_INVALID,
            doing: "`fakes:` scripts",
            otherwise: format!("Remove `{written}:`"),
        }
    }

    fn reading(written: &str) -> Naming<'static> {
        Naming {
            rule: &rule::SEMANTIC_UNKNOWN_NAME,
            doing: "`.requests` lists what was sent to",
            otherwise: format!("Name one of the operations `{written}`'s connection has"),
        }
    }

    fn problem(&self, headline: String, span: jadpo_diag::Span, label: &str) -> Diagnostic {
        Diagnostic::new(self.rule, headline).at(span, label.to_string())
    }
}

impl Body<'_> {
    /// A test's `grants: { <connection>: [<fixture>, ...] }` (area 13,
    /// "OAuth grants"; chunk K12b): the grant connections, and the
    /// fixtures whose records own a fake grant on each, made as the test
    /// calls each fixture. A fixture's value names its owner: a record of
    /// the owner's entity, a caller whose entity it is, or its `id`.
    pub(super) fn fake_grants(&mut self, member: &ast::Member) {
        let key_span = member
            .member_key()
            .map_or_else(|| self.span(member), |key| self.span(&key));
        let Some(list) = member.block() else {
            self.out.push(
                invalid(
                    "`grants:` lists each grant connection's fixtures in a block".to_string(),
                    key_span,
                    "not a block",
                )
                .reason("A test gives fake OAuth grants to the records its fixtures make, each connection written `<connection>: [<fixture>, ...]`.")
                .next("Write `grants: { <connection>: [<fixture>] }`"),
            );
            return;
        };
        let grants = crate::grants::grants(self.db, self.project).clone();
        let identity = crate::identity::identity(self.db, self.project);
        for item in list.member_items() {
            let ast::MemberItem::Member(entry) = item else {
                continue;
            };
            let Some(key) = entry.member_key() else {
                continue;
            };
            let written = tree_written(key.syntax());
            let span = self.span(&key);
            let Some(connection) = grants.connection(&written).cloned() else {
                let names: Vec<String> = grants
                    .connections
                    .iter()
                    .map(|connection| connection.name.clone())
                    .collect();
                let near = nearest(&written, names.iter().map(String::as_str));
                let mut problem = invalid(
                    format!("`{written}` isn't a connection whose credential is an OAuth grant"),
                    span.clone(),
                    "no grants",
                )
                .reason(format!(
                    "`grants:` names the connections whose `credential:` is `OAuthGrant {{ ... }}`, which hold a grant for each owner; {}.",
                    if names.is_empty() {
                        "this application has none".to_string()
                    } else {
                        format!(
                            "this application's are {}",
                            crate::and_list(&names.iter().map(|name| format!("`{name}`")).collect::<Vec<_>>())
                        )
                    }
                ));
                problem = match near {
                    Some(near) => problem
                        .next(format!("Use `{near}` instead of `{written}`"))
                        .edit(span, near),
                    None => problem.next(format!("Remove `{written}:`")),
                };
                self.out.push(problem);
                continue;
            };
            let Some(Expr::ListExpr(fixtures)) = entry.value() else {
                let at = entry
                    .value()
                    .map_or_else(|| span.clone(), |value| self.span(&value));
                self.out.push(
                    invalid(
                        format!("`{written}`'s fixtures aren't a list"),
                        at,
                        "not a list",
                    )
                    .reason("A test names the fixtures whose records own a grant in a list.")
                    .next(format!("Write `{written}: [<fixture>]`")),
                );
                continue;
            };
            for owner in fixtures.exprs() {
                let name = match &owner {
                    Expr::NameRef(name) => super::text(name),
                    other => tree_written(other.syntax()),
                };
                let at = self.span(&owner);
                let fixture = matches!(owner, Expr::NameRef(_))
                    && self.callable_kind(&name) == Some(jadpo_db::ItemKind::Fixture);
                let result = fixture
                    .then(|| self.calls.signature(&name).map(|sig| sig.result.clone()))
                    .flatten();
                let Some(result) = result else {
                    self.out.push(
                        invalid(format!("`{name}` isn't a fixture"), at, "not a fixture")
                            .reason(format!(
                                "`grants:` names the fixtures whose records own a grant on `{written}`: each time the test calls one, the record it gives gets a fake grant."
                            ))
                            .next(format!(
                                "Name a fixture that gives a `{}`, or its `id`",
                                connection.owner
                            )),
                    );
                    continue;
                };
                let owned = match result.strip_nullable() {
                    Ty::Named(entity) => *entity == connection.owner,
                    Ty::Field(entity, path) => {
                        *entity == connection.owner && path.as_slice() == ["id"]
                    }
                    other => super::identity::caller_kind(other)
                        .and_then(|kind| identity.variant(kind))
                        .is_some_and(|variant| variant.entity == connection.owner),
                };
                if !owned {
                    self.out.push(
                        invalid(
                            format!("`{name}` gives a `{result}`, which names no `{}`", connection.owner),
                            at,
                            "not an owner",
                        )
                        .reason(format!(
                            "`{written}`'s grants are owned by `{}` records, so the fixture's value says whose grant it is: a `{}`, a caller whose entity it is, or its `id`.",
                            connection.owner, connection.owner
                        ))
                        .next(format!(
                            "Name a fixture that gives a `{}`, or its `id`",
                            connection.owner
                        )),
                    );
                    continue;
                }
                let listed = self.facts.fake_grants.entry(name).or_default();
                if !listed.contains(&connection.name) {
                    listed.push(connection.name.clone());
                }
            }
        }
    }
}

fn tree_written(node: &jadpo_syntax::SyntaxNode) -> String {
    crate::tree::written(node)
}

fn invalid(headline: String, span: jadpo_diag::Span, label: &str) -> Diagnostic {
    Diagnostic::new(&rule::SEMANTIC_FAKE_INVALID, headline).at(span, label.to_string())
}

impl Body<'_> {
    /// Resolves the names a test's `fakes:` uses: a model's scripted
    /// answers' `raw(...)` and `recorded(...)` are the script's own words,
    /// so only what they are given is read.
    pub(super) fn walk_fakes(&mut self, member: &ast::Member) {
        for item in member
            .block()
            .iter()
            .flat_map(ast::MemberList::member_items)
        {
            let ast::MemberItem::Member(entry) = item else {
                continue;
            };
            let model = entry.member_key().is_some_and(|key| {
                key.names()
                    .next()
                    .and_then(|name| crate::tree::name_text(&name))
                    .as_deref()
                    == Some(jadpo_std::standard::ai::AI)
            });
            let (true, Some(Expr::ListExpr(answers))) = (model, entry.value()) else {
                self.walk(|walk| walk.member(&entry));
                continue;
            };
            for answer in answers.exprs() {
                let own = match &answer {
                    Expr::CallExpr(call) => matches!(
                        call.expr(),
                        Some(Expr::NameRef(name)) if matches!(super::text(&name).as_str(), "raw" | "recorded" | "partial")
                    ),
                    _ => false,
                };
                if let (true, Expr::CallExpr(call)) = (own, &answer) {
                    // `partial(...)`'s second is a condition's word.
                    for arg in Self::arguments(call).into_iter().take(1) {
                        if let Some(value) = arg.expr() {
                            self.walk(|walk| walk.expr(&value));
                        }
                    }
                } else {
                    self.walk(|walk| walk.expr(&answer));
                }
            }
        }
    }

    /// `fakes: { ai.<prompt>: [answers] }` (area 21, "Tests"; chunk
    /// 5.5v3): each answer one attempt of an `ai.generate` call of the
    /// prompt takes, in order: a value of the type the call's `as:` names,
    /// checked as one; `raw("...")`, text the model answers with, run
    /// through the real decoding and repair; or one of the call's five
    /// failures, `malformed` an answer that doesn't decode.
    fn ai_fakes(
        &mut self,
        entry: &ast::Member,
        prompt: &str,
        written: &str,
        span: jadpo_diag::Span,
    ) {
        // An embedding's failures (chunk 5.5v4).
        if prompt == jadpo_std::embed::OPERATION {
            self.embed_fakes(entry, written, span);
            return;
        }
        if prompt == "embed_all" {
            self.out.push(
                invalid(format!("`{written}` isn't scripted on its own"), span.clone(), "scripted as `ai.embed`")
                    .reason("`ai.embed` and `ai.embed_all` are one operation to the `ai` fake: `fakes: { ai.embed: [...] }` scripts each of their calls in the order made.")
                    .next("Script it as `ai.embed`")
                    .edit(span, "ai.embed"),
            );
            return;
        }
        if self.prompt_type(prompt).is_none() {
            let known: Vec<String> = crate::prompts::analysis(self.db, self.project)
                .prompts
                .iter()
                .map(|found| found.key.clone())
                .collect();
            let near = nearest(prompt, known.iter().map(String::as_str));
            let mut problem = invalid(format!("`{prompt}` isn't a prompt"), span, "no such prompt")
                .reason("`fakes: { ai.<prompt>: [...] }` scripts a model's answers to a prompt, named as its type's name in lower_snake_case.");
            problem = match near {
                Some(near) => problem.next(format!("Use `ai.{near}` instead of `{written}`")),
                None => problem.next(format!("Remove `{written}:`")),
            };
            self.out.push(problem);
            return;
        }
        let Some(Expr::ListExpr(answers)) = entry.value() else {
            let at = entry
                .value()
                .map_or_else(|| span.clone(), |value| self.span(&value));
            self.out.push(
                invalid(format!("`{written}`'s answers aren't a list"), at, "not a list")
                    .reason("A model's answers are a list, taken in order, one by each answer the code asks for.")
                    .next(format!("Write `{written}: [<answer>]`")),
            );
            return;
        };
        let items: Vec<Expr> = answers.exprs().collect();
        if items.is_empty() {
            self.out.push(
                invalid(format!("`{written}` is scripted with no answers"), self.span(&answers), "no answers")
                    .reason("A prompt the test doesn't script is answered with a generated value of its call's type, so an empty list says nothing.")
                    .next(format!("Remove `{written}:`, or list the answers its calls take")),
            );
            return;
        }
        let mut types = crate::ai::answer_types(self.db, self.project)
            .get(prompt)
            .cloned()
            .unwrap_or_default();
        // A streamed prompt's answer is text, and its conditions a
        // stream's (chunk 5.5v6).
        let streamed = crate::ai::streamed_prompts(self.db, self.project).contains(prompt);
        let mut words: Vec<&str> = Vec::new();
        if !streamed || !types.is_empty() {
            words.extend(super::generate::CONDITIONS.iter().map(|c| c.word()));
        }
        if streamed {
            for condition in super::stream::CONDITIONS {
                if !words.contains(&condition.word()) {
                    words.push(condition.word());
                }
            }
            let text = Ty::Prim(Prim::Text);
            if !types.contains(&text) {
                types.push(text);
            }
        }
        let calls = match (streamed, types.len() > 1 || !streamed) {
            (true, false) => "`ai.stream`",
            (true, true) => "`ai.generate` and `ai.stream`",
            _ => "`ai.generate`",
        };
        for answer in items {
            let key = node_key(answer.syntax());
            if let Expr::NameRef(named) = &answer {
                let word = super::text(named);
                if words.contains(&word.as_str()) {
                    self.facts
                        .ai_fakes
                        .insert(key, (prompt.to_string(), AiFakeAnswer::Failed(word)));
                    continue;
                }
                let near = nearest(&word, words.iter().copied());
                let mut problem = invalid(
                    format!("`{word}` isn't an answer `{written}` gives"),
                    self.span(&answer),
                    "not a failure",
                )
                .reason(format!(
                    "A model's scripted answer is a value of the type its call asks for, `raw(\"...\")` with text it answers, or one of {calls}'s failures: {}.",
                    crate::and_list(&words.iter().map(|word| format!("`{word}`")).collect::<Vec<_>>())
                ));
                problem = match near {
                    Some(near) => problem
                        .next(format!("Use `{near}` instead of `{word}`"))
                        .edit(self.span(&answer), near),
                    None => problem.next(format!("Remove `{word}`")),
                };
                self.out.push(problem);
                continue;
            }
            if let Expr::CallExpr(call) = &answer
                && let Some(Expr::NameRef(callee)) = call.expr()
            {
                let called = super::text(&callee);
                if called == "recorded" {
                    if let Some(name) = self.recorded_fake(call, prompt) {
                        self.facts
                            .ai_fakes
                            .insert(key, (prompt.to_string(), AiFakeAnswer::Recorded(name)));
                    }
                    continue;
                }
                if called == "partial" {
                    self.partial_answer(call, prompt, written, streamed, key);
                    continue;
                }
                if called == "raw" {
                    let args = Self::arguments(call);
                    match args.as_slice() {
                        [arg] if arg.name().is_none() => {
                            if let Some(text) = arg.expr() {
                                self.check(&text, &Ty::Prim(Prim::Text));
                            }
                            self.facts
                                .ai_fakes
                                .insert(key, (prompt.to_string(), AiFakeAnswer::Raw));
                        }
                        _ => {
                            let at = self.arg_list_span(call);
                            self.out.push(
                                invalid("`raw` takes the text the model answers with".to_string(), at, "not one text")
                                    .reason("`raw(\"...\")` scripts the text a model answers with, which runs through the call's real decoding and correction, so a test can script an answer that doesn't decode.")
                                    .next("Write `raw(\"{\\\"reply\\\": 1}\")`, with the text the model answers"),
                            );
                        }
                    }
                    continue;
                }
            }
            // A value of the type the prompt's calls ask for.
            match types.as_slice() {
                [ty] => {
                    let ty = ty.clone();
                    self.check(&answer, &ty);
                    self.facts
                        .ai_fakes
                        .insert(key, (prompt.to_string(), AiFakeAnswer::Value));
                }
                [] => {
                    self.infer(&answer);
                    self.out.push(
                        invalid(
                            format!("No call asks `{prompt}` for a value"),
                            self.span(&answer),
                            "a value",
                        )
                        .reason(format!(
                            "A scripted value is checked against the type an `ai.generate` call of `{prompt}` decodes its answer into, and no action makes one."
                        ))
                        .next("Script one of `ai.generate`'s failures, or `raw(\"...\")`"),
                    );
                }
                several => {
                    self.infer(&answer);
                    let listed: Vec<String> = several.iter().map(|ty| format!("`{ty}`")).collect();
                    self.out.push(
                        invalid(
                            format!("`{prompt}` is asked for {}, so a value can't be scripted", crate::and_list(&listed)),
                            self.span(&answer),
                            "which type",
                        )
                        .reason(format!(
                            "Calls of `{prompt}` decode its answer as {}, so a scripted value would fit some of them and not others.",
                            crate::and_list(&listed)
                        ))
                        .next("Script the answer as `raw(\"...\")`, which each call decodes as its own type"),
                    );
                }
            }
        }
    }

    /// `partial("...", <condition>)` (area 21, "Tests"; chunk 5.5v6): a
    /// stream that sends the text's pieces and then stops with the
    /// condition, which reaches the client as an `error` event: only for a
    /// prompt an action streams, and only a condition a stream can stop
    /// with once it has started.
    fn partial_answer(
        &mut self,
        call: &ast::CallExpr,
        prompt: &str,
        written: &str,
        streamed: bool,
        key: NodeKey,
    ) {
        let at = self.span(call);
        if !streamed {
            for arg in Self::arguments(call).into_iter().take(1) {
                if let Some(value) = arg.expr() {
                    self.infer(&value);
                }
            }
            self.out.push(
                invalid(format!("`{prompt}` isn't streamed, so `{written}` can't stop part-way"), at, "a partial stream")
                    .reason("`partial(\"...\", <condition>)` scripts a stream that sends its text and then stops with the condition, and only an `ai.stream` call of the prompt streams; an `ai.generate` call's answer comes whole or not at all.")
                    .next("Script one of `ai.generate`'s failures, or stream the prompt with `ai.stream`"),
            );
            return;
        }
        let words: Vec<&str> = super::stream::AFTER_FIRST
            .iter()
            .map(|c| c.word())
            .collect();
        let listed = crate::and_list(
            &words
                .iter()
                .map(|word| format!("`{word}`"))
                .collect::<Vec<_>>(),
        );
        let args = Self::arguments(call);
        let text = args
            .first()
            .filter(|arg| arg.name().is_none())
            .and_then(ast::Arg::expr);
        let condition = args
            .get(1)
            .filter(|arg| arg.name().is_none())
            .and_then(ast::Arg::expr);
        if let Some(text) = &text {
            self.check(text, &Ty::Prim(Prim::Text));
        }
        let word = match &condition {
            Some(Expr::NameRef(named)) => Some(super::text(named)),
            _ => None,
        };
        match (text, word, args.len()) {
            (Some(_), Some(word), 2) if words.contains(&word.as_str()) => {
                self.facts
                    .ai_fakes
                    .insert(key, (prompt.to_string(), AiFakeAnswer::Partial(word)));
            }
            (Some(_), Some(word), 2) => {
                let span = condition
                    .as_ref()
                    .map_or_else(|| at.clone(), |c| self.span(c));
                let mut problem = invalid(
                    format!("`{word}` isn't how a stream stops part-way"),
                    span.clone(),
                    "not a condition",
                )
                .reason(format!(
                    "Once its first piece has come, a stream stops part-way only when the model declines to go on, its time runs out or its answer reaches `max_output:`: {listed}; `too_long` is found before anything is sent."
                ));
                problem = match nearest(&word, words.iter().copied()) {
                    Some(near) => problem
                        .next(format!("Use `{near}` instead of `{word}`"))
                        .edit(span, near),
                    None => problem.next(format!("Write one of {listed}")),
                };
                self.out.push(problem);
            }
            _ => {
                let at = self.arg_list_span(call);
                self.out.push(
                    invalid("`partial` takes the text sent and how the stream stops".to_string(), at, "not a text and a condition")
                        .reason(format!(
                            "`partial(\"...\", <condition>)` scripts a stream that sends the text's pieces, then stops with the condition, one of {listed}."
                        ))
                        .next("Write `partial(\"Our sourdough is\", timed_out)`"),
                );
            }
        }
    }

    /// `recorded("<name>")`: the prompt's recording of that name, kept
    /// beside it in `recordings/<prompt>/<name>.json` (chunk 5.5v4); its
    /// name when there is one.
    fn recorded_fake(&mut self, call: &ast::CallExpr, prompt: &str) -> Option<String> {
        let args = Self::arguments(call);
        let written = match args.as_slice() {
            [arg] if arg.name().is_none() => {
                arg.expr().map(|value| (Const::from_expr(&value), value))
            }
            _ => None,
        };
        let Some((Const::Str(name), value)) = written else {
            let at = self.arg_list_span(call);
            self.out.push(
                invalid("`recorded` takes a recording's name, written out".to_string(), at, "not one name")
                    .reason("`recorded(\"sesame\")` answers with the prompt's recording of that name, kept beside the prompt in `recordings/<prompt>/sesame.json`.")
                    .next("Write `recorded(\"<name>\")`, naming one of the prompt's recordings"),
            );
            return None;
        };
        let facts = crate::prompts::analysis(self.db, self.project).prompt(prompt)?;
        let names = crate::prompt_recordings::names_of(self.db, self.project, &facts.path, prompt);
        if names.contains(&name) {
            return Some(name);
        }
        let file = crate::prompt_recordings::path(&facts.path, prompt, &name);
        let at = self.span(&value);
        let listed: Vec<String> = names.iter().map(|known| format!("`{known}`")).collect();
        let mut problem = invalid(
            format!("`{prompt}` has no recording `{name}`"),
            at.clone(),
            "no such recording",
        )
        .reason(if listed.is_empty() {
            format!(
                "`recorded(\"{name}\")` answers with the recording kept at `{file}`, and `{prompt}` has none yet."
            )
        } else {
            format!(
                "`recorded(\"{name}\")` answers with the recording kept at `{file}`; `{prompt}`'s are {}.",
                crate::and_list(&listed)
            )
        });
        problem = match nearest(&name, names.iter().map(String::as_str)) {
            Some(near) => problem
                .next(format!("Use `recorded(\"{near}\")`"))
                .edit(at, format!("\"{near}\"")),
            None => problem.next(format!(
                "Keep the answer at `{file}`, with the prompt's `version`, or script it as a value"
            )),
        };
        self.out.push(problem);
        None
    }

    /// `fakes: { ai.embed: [...] }` (chunk 5.5v4): each answer one
    /// `ai.embed` or `ai.embed_all` call, in the order made, and each one
    /// of the call's three failures; every call past them is answered with
    /// the vectors the fake makes from the texts.
    fn embed_fakes(&mut self, entry: &ast::Member, written: &str, span: jadpo_diag::Span) {
        let words: Vec<&str> = super::embed::CONDITIONS
            .iter()
            .map(|condition| condition.word())
            .collect();
        let listed: Vec<String> = words.iter().map(|word| format!("`{word}`")).collect();
        let Some(Expr::ListExpr(answers)) = entry.value() else {
            let at = entry
                .value()
                .map_or_else(|| span.clone(), |value| self.span(&value));
            self.out.push(
                invalid(format!("`{written}`'s answers aren't a list"), at, "not a list")
                    .reason("An embedding's scripted answers are a list, taken in order, one by each call that asks for embeddings.")
                    .next(format!("Write `{written}: [timed_out]`")),
            );
            return;
        };
        let items: Vec<Expr> = answers.exprs().collect();
        if items.is_empty() {
            self.out.push(
                invalid(format!("`{written}` is scripted with no answers"), self.span(&answers), "no answers")
                    .reason("A call the test doesn't script is answered with the vectors the fake makes from its texts, so an empty list says nothing.")
                    .next(format!("Remove `{written}:`, or list the failures its calls end in")),
            );
            return;
        }
        for answer in items {
            let key = node_key(answer.syntax());
            if let Expr::NameRef(named) = &answer
                && words.contains(&super::text(named).as_str())
            {
                let word = super::text(named);
                self.facts.ai_fakes.insert(
                    key,
                    (
                        jadpo_std::embed::OPERATION.to_string(),
                        AiFakeAnswer::Failed(word),
                    ),
                );
                continue;
            }
            if !matches!(answer, Expr::NameRef(_)) {
                self.infer(&answer);
            }
            let shown = crate::tree::written(answer.syntax());
            let mut problem = invalid(
                format!("`{shown}` isn't an answer `{written}` gives"),
                self.span(&answer),
                "not a failure",
            )
            .reason(format!(
                "A test scripts an embedding's failures, {}; every other call is answered with a vector the fake makes from the text's SHA-256 and the test's seed, so the same text always gives the same vector.",
                crate::and_list(&listed)
            ));
            problem = match nearest(&shown, words.iter().copied()) {
                Some(near) => problem
                    .next(format!("Use `{near}` instead of `{shown}`"))
                    .edit(self.span(&answer), near),
                None => problem.next(format!(
                    "Remove `{shown}`, and embed the same text to get the same vector"
                )),
            };
            self.out.push(problem);
        }
    }
}
