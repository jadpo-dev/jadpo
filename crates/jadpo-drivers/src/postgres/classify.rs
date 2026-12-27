//! PostgreSQL's errors in the runtime's fixed set (docs/compiler-runtime.md
//! §2.6), decided in one place by SQLSTATE, so every target classifies the
//! same failure the same way.

use jadpo_runtime::StoreError;

/// What went wrong talking to PostgreSQL, as far as classifying it needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause<'a> {
    /// The server refused, with its SQLSTATE, the constraint it names (if
    /// any) and its message.
    Server {
        code: &'a str,
        constraint: Option<&'a str>,
        message: &'a str,
    },
    /// The connection closed, its I/O failed, or it could not be opened.
    Lost,
    /// Anything else the client reports.
    Other(&'a str),
}

/// The runtime's reading of `cause`.
pub fn classify(cause: Cause<'_>) -> StoreError {
    match cause {
        Cause::Server {
            code,
            constraint,
            message,
        } => match code {
            // unique_violation, foreign_key_violation, exclusion_violation
            "23505" | "23503" | "23P01" => StoreError::Conflict {
                constraint: constraint.unwrap_or_default().to_string(),
            },
            // The check holding a total's bound (area 5, "Totals the
            // runtime keeps"; chunk Q17): a write to a counted record that
            // would take the total past it, which its `conflict:` maps.
            "23514"
                if constraint.is_some_and(|name| {
                    name.strip_suffix(jadpo_std::write::TOTAL_CHECK_SUFFIX)
                        .is_some_and(|rest| rest.ends_with('_'))
                }) =>
            {
                StoreError::Conflict {
                    constraint: constraint.unwrap_or_default().to_string(),
                }
            }
            // serialization_failure, deadlock_detected, and
            // lock_not_available: a lock not given within `lock_timeout`
            "40001" | "40P01" | "55P03" => StoreError::ConcurrentChange,
            // admin_shutdown, crash_shutdown, cannot_connect_now,
            // too_many_connections, and every connection exception
            "57P01" | "57P02" | "57P03" | "53300" => StoreError::Unavailable,
            _ if code.starts_with("08") => StoreError::Unavailable,
            // A statement Jadpo wrote that the server finds malformed
            // (class 42, but for a missing privilege, table or column,
            // which say the database isn't the one the project expects),
            // a value it can't take (class 22), `NULL` in a required
            // column or a broken check (23502, 23514), or a feature it
            // lacks (class 0A).
            // A value it can't take: PostgreSQL's message for one (class
            // 22) may quote the value, which may be personal or secret, so
            // only its code is kept (chunk 5.5w2).
            _ if code.starts_with("22") => {
                StoreError::Statement(format!("{code}: a value the server can't take"))
            }
            _ if (code.starts_with("42") && !matches!(code, "42501" | "42P01" | "42703"))
                || code.starts_with("0A")
                || matches!(code, "23502" | "23514") =>
            {
                StoreError::Statement(format!("{code}: {message}"))
            }
            // A trigger's `RAISE` says what its author wrote, which may
            // quote a value, and this reaches the log.
            _ if code.starts_with("P0") => {
                StoreError::Fault(format!("PostgreSQL refused ({code})"))
            }
            _ => StoreError::Fault(format!("PostgreSQL refused ({code}): {message}")),
        },
        Cause::Lost => StoreError::Unavailable,
        Cause::Other(message) => StoreError::Fault(format!("PostgreSQL client: {message}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(code: &str, constraint: Option<&str>) -> StoreError {
        classify(Cause::Server {
            code,
            constraint,
            message: "the message",
        })
    }

    #[test]
    fn constraint_violations_are_conflicts_named_by_their_constraint() {
        for code in ["23505", "23503", "23P01"] {
            assert_eq!(
                server(code, Some("tasks_title_key")),
                StoreError::Conflict {
                    constraint: "tasks_title_key".into()
                }
            );
        }
        assert_eq!(
            server("23505", None),
            StoreError::Conflict {
                constraint: String::new()
            }
        );
    }

    #[test]
    fn a_totals_bound_is_a_conflict_named_by_its_check() {
        assert_eq!(
            classify(Cause::Server {
                code: "23514",
                constraint: Some("project_todo_count_total"),
                message: "the message",
            }),
            StoreError::Conflict {
                constraint: "project_todo_count_total".into()
            }
        );
        // Any other check is Jadpo's own to keep to.
        assert_eq!(
            server("23514", Some("project_todo_count_rules")),
            StoreError::Statement("23514: the message".into())
        );
    }

    #[test]
    fn serialisation_failures_and_deadlocks_are_concurrent_changes() {
        assert_eq!(server("40001", None), StoreError::ConcurrentChange);
        assert_eq!(server("40P01", None), StoreError::ConcurrentChange);
        assert_eq!(server("55P03", None), StoreError::ConcurrentChange);
    }

    #[test]
    fn a_server_that_cant_serve_now_is_unavailable() {
        for code in [
            "08000", "08003", "08006", "08001", "08P01", "57P01", "57P02", "57P03", "53300",
        ] {
            assert_eq!(server(code, None), StoreError::Unavailable, "{code}");
        }
        assert_eq!(classify(Cause::Lost), StoreError::Unavailable);
    }

    #[test]
    fn a_statement_jadpo_got_wrong_is_jadpos_mistake() {
        // Other integrity errors are not conflicts: a not-null or check
        // violation is a bug in the plan, not a race; so are a missing
        // operator and a negative `LIMIT`.
        for code in ["23502", "23514", "42883", "42601", "0A000"] {
            assert_eq!(
                server(code, Some("c")),
                StoreError::Statement(format!("{code}: the message"))
            );
        }
        // A value it can't take, whose message may quote the value, is
        // named by its code alone (chunk 5.5w2).
        for code in ["2201W", "22P02", "22001"] {
            assert_eq!(
                classify(Cause::Server {
                    code,
                    constraint: None,
                    message: "invalid input syntax for type uuid: \"hunter2\"",
                }),
                StoreError::Statement(format!("{code}: a value the server can't take"))
            );
        }
    }

    #[test]
    fn anything_else_is_a_fault_with_its_sqlstate_and_message() {
        assert_eq!(
            server("42P01", None),
            StoreError::Fault("PostgreSQL refused (42P01): the message".into())
        );
        assert!(matches!(server("40002", None), StoreError::Fault(_)));
        assert!(matches!(server("42501", None), StoreError::Fault(_)));
        assert_eq!(
            classify(Cause::Other("invalid connection string")),
            StoreError::Fault("PostgreSQL client: invalid connection string".into())
        );
    }
}
