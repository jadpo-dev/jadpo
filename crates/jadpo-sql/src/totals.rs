//! Totals the database keeps (area 5, "Totals the runtime keeps"; chunk
//! Q17): the function and triggers that move each total by the records a
//! statement adds to, removes from or changes in what it counts, and the
//! statements a migration works a total out with from the records there.
//!
//! Each counted table has one function, run once per statement by three
//! triggers, one for each of `INSERT`, `UPDATE` and `DELETE`, after it,
//! with the rows it added as `"jadpo new"` and those it removed or changed
//! as they were as `"jadpo old"`: a cascade's delete, a purge's batch and
//! an erasure's statement are statements too, so every change to a counted
//! record moves its totals, whoever makes it. From those rows the function
//! works out, for each row of each table the totals are kept on, how much
//! each total moves, a record added counting its part and one removed its
//! part taken off, an update both, and moves each row's totals by that in
//! one `UPDATE`, rows in key order, so two statements wait for each other
//! rather than deadlocking. A total's bound is the check holding its
//! column's rules, so a statement that would take it past refuses whole.

use crate::ident;

/// One total, as the function counting its records keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kept<'a> {
    /// The table it is kept on, and its column there.
    pub table: &'a str,
    pub column: &'a str,
    /// The counted table's column naming the row it is kept on.
    pub reference: &'a str,
    /// The counted table's column a sum adds up; none for a count.
    pub part: Option<&'a str>,
    /// The condition a counted row meets, as SQL over its own columns.
    pub condition: Option<&'a str>,
}

impl Kept<'_> {
    /// What one counted row adds, as SQL over its columns, `sign` `-` for
    /// a row taken away.
    fn adds(&self, sign: &str) -> String {
        let part = match self.part {
            Some(part) => format!("{sign}{}", ident(part)),
            None => format!("{sign}1"),
        };
        match self.condition {
            Some(condition) => format!("CASE WHEN ({condition}) THEN {part} ELSE 0 END"),
            None => part,
        }
    }
}

/// The transition table holding the rows a statement added.
pub const NEW_ROWS: &str = "jadpo new";
/// The transition table holding the rows a statement removed or changed,
/// as they were.
pub const OLD_ROWS: &str = "jadpo old";
/// Each trigger's name on a counted table, with the event it runs after.
pub const TRIGGERS: [(&str, &str); 3] = [
    ("jadpo_totals_insert", "INSERT"),
    ("jadpo_totals_update", "UPDATE"),
    ("jadpo_totals_delete", "DELETE"),
];

/// How much each row's totals on `table` move, from the counted rows a
/// statement added (`added`) and removed (`removed`): a row each, its key
/// first as `"parent"`, then each total's move as `"d1"`, `"d2"` in the
/// order of `kept`, leaving out rows none of whose totals move, in key
/// order.
fn moves(kept: &[&Kept<'_>], added: bool, removed: bool) -> String {
    let references: Vec<&str> = {
        let mut out: Vec<&str> = Vec::new();
        for total in kept {
            if !out.contains(&total.reference) {
                out.push(total.reference);
            }
        }
        out
    };
    let mut parts = Vec::new();
    for reference in &references {
        for (rows, sign) in [
            (added.then_some(NEW_ROWS), ""),
            (removed.then_some(OLD_ROWS), "-"),
        ] {
            let Some(rows) = rows else { continue };
            let each: Vec<String> = kept
                .iter()
                .enumerate()
                .map(|(at, total)| {
                    let adds = if total.reference == *reference {
                        total.adds(sign)
                    } else {
                        "0".to_string()
                    };
                    format!("{adds} AS \"d{}\"", at + 1)
                })
                .collect();
            parts.push(format!(
                "SELECT {} AS \"parent\", {} FROM {} WHERE {} IS NOT NULL",
                ident(reference),
                each.join(", "),
                ident(rows),
                ident(reference)
            ));
        }
    }
    let sums: Vec<String> = (1..=kept.len())
        .map(|at| format!("sum(\"d{at}\") AS \"d{at}\""))
        .collect();
    let any: Vec<String> = (1..=kept.len())
        .map(|at| format!("sum(\"d{at}\") <> 0"))
        .collect();
    format!(
        "SELECT \"parent\", {} FROM ({}) AS \"each\" GROUP BY \"parent\" HAVING {} ORDER BY \"parent\"",
        sums.join(", "),
        parts.join(" UNION ALL "),
        any.join(" OR ")
    )
}

/// The loop moving each row of the table `kept` are kept on by what
/// `moves` gives.
fn moving(kept: &[&Kept<'_>], added: bool, removed: bool) -> String {
    let Some(first) = kept.first() else {
        return String::new();
    };
    let sets: Vec<String> = kept
        .iter()
        .enumerate()
        .map(|(at, total)| {
            format!(
                "{column} = {column} + jadpo_change.\"d{}\"",
                at + 1,
                column = ident(total.column)
            )
        })
        .collect();
    format!(
        "        FOR jadpo_change IN {} LOOP\n            UPDATE {} SET {} WHERE \"id\" = jadpo_change.\"parent\";\n        END LOOP;\n",
        moves(kept, added, removed),
        ident(first.table),
        sets.join(", ")
    )
}

/// Creates the function `name` the triggers on a counted table run, moving
/// every total in `kept` (all of them counting that table): for each table
/// they are kept on, in name order, one loop for each event.
pub fn create_function(name: &str, kept: &[Kept<'_>]) -> String {
    let mut tables: Vec<&str> = kept.iter().map(|total| total.table).collect();
    tables.sort_unstable();
    tables.dedup();
    let mut events = String::new();
    for (event, added, removed) in [
        ("INSERT", true, false),
        ("UPDATE", true, true),
        ("DELETE", false, true),
    ] {
        let mut loops = String::new();
        for table in &tables {
            let on: Vec<&Kept<'_>> = kept.iter().filter(|total| total.table == *table).collect();
            loops.push_str(&moving(&on, added, removed));
        }
        let word = if events.is_empty() { "IF" } else { "ELSIF" };
        events.push_str(&format!("    {word} TG_OP = '{event}' THEN\n{loops}"));
    }
    format!(
        "CREATE OR REPLACE FUNCTION {}() RETURNS trigger LANGUAGE plpgsql AS $jadpo$\nDECLARE\n    jadpo_change record;\nBEGIN\n{events}    END IF;\n    RETURN NULL;\nEND\n$jadpo$",
        ident(name)
    )
}

/// The triggers on `counted` that run `function` after each statement
/// adding, changing or removing its rows, with those rows.
pub fn create_triggers(counted: &str, function: &str) -> Vec<String> {
    TRIGGERS
        .iter()
        .map(|(trigger, event)| {
            let rows = match *event {
                "INSERT" => format!("NEW TABLE AS {}", ident(NEW_ROWS)),
                "UPDATE" => format!(
                    "OLD TABLE AS {} NEW TABLE AS {}",
                    ident(OLD_ROWS),
                    ident(NEW_ROWS)
                ),
                _ => format!("OLD TABLE AS {}", ident(OLD_ROWS)),
            };
            format!(
                "CREATE TRIGGER {} AFTER {event} ON {} REFERENCING {rows} FOR EACH STATEMENT EXECUTE FUNCTION {}()",
                ident(trigger),
                ident(counted),
                ident(function)
            )
        })
        .collect()
}

/// Drops the triggers on `counted`, so ones running another function can
/// take their place.
pub fn drop_triggers(counted: &str) -> Vec<String> {
    TRIGGERS
        .iter()
        .map(|(trigger, _)| {
            format!(
                "DROP TRIGGER IF EXISTS {} ON {}",
                ident(trigger),
                ident(counted)
            )
        })
        .collect()
}

/// Drops the function `name`, with the triggers that run it.
pub fn drop_function(name: &str) -> String {
    format!("DROP FUNCTION IF EXISTS {}() CASCADE", ident(name))
}

/// What `total` works out to for the row of its table aliased `"jadpo
/// total"`, from the rows of `counted` there now.
pub fn worked_out(counted: &str, total: &Kept<'_>) -> String {
    let adds = match total.part {
        Some(part) => format!("sum({})", ident(part)),
        None => "count(*)".to_string(),
    };
    let condition = total
        .condition
        .map(|condition| format!(" AND ({condition})"))
        .unwrap_or_default();
    format!(
        "coalesce((SELECT {adds} FROM {} WHERE {}.{} = \"jadpo total\".\"id\"{condition}), 0)",
        ident(counted),
        ident(counted),
        ident(total.reference)
    )
}

/// Works `total` out again for every row of its table, from the rows of
/// `counted` there, changing only rows whose total it changes.
pub fn work_out(counted: &str, total: &Kept<'_>) -> String {
    let value = worked_out(counted, total);
    format!(
        "UPDATE {} AS \"jadpo total\" SET {column} = {value} WHERE {column} IS DISTINCT FROM {value}",
        ident(total.table),
        column = ident(total.column),
    )
}

/// How many rows of `total`'s table would hold a total outside what
/// `keeps` (a condition on `"total"`) allows, once worked out from the rows
/// of `counted` there.
pub fn count_breaking(counted: &str, total: &Kept<'_>, keeps: &str) -> String {
    format!(
        "SELECT count(*) FROM {} AS \"jadpo total\" WHERE NOT ({})",
        ident(total.table),
        keeps.replace("\"total\"", &worked_out(counted, total))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cheers() -> Kept<'static> {
        Kept {
            table: "story",
            column: "cheers",
            reference: "story_id",
            part: None,
            condition: None,
        }
    }

    #[test]
    fn a_count_moves_by_one_for_each_record_added_and_taken_off() {
        let function = create_function("jadpo_totals_cheer", &[cheers()]);
        assert!(function.contains(
            "IF TG_OP = 'INSERT' THEN\n        FOR jadpo_change IN SELECT \"parent\", sum(\"d1\") AS \"d1\" FROM (SELECT \"story_id\" AS \"parent\", 1 AS \"d1\" FROM \"jadpo new\" WHERE \"story_id\" IS NOT NULL) AS \"each\" GROUP BY \"parent\" HAVING sum(\"d1\") <> 0 ORDER BY \"parent\" LOOP\n            UPDATE \"story\" SET \"cheers\" = \"cheers\" + jadpo_change.\"d1\" WHERE \"id\" = jadpo_change.\"parent\";"
        ), "{function}");
        assert!(function.contains(
            "ELSIF TG_OP = 'UPDATE' THEN\n        FOR jadpo_change IN SELECT \"parent\", sum(\"d1\") AS \"d1\" FROM (SELECT \"story_id\" AS \"parent\", 1 AS \"d1\" FROM \"jadpo new\" WHERE \"story_id\" IS NOT NULL UNION ALL SELECT \"story_id\" AS \"parent\", -1 AS \"d1\" FROM \"jadpo old\" WHERE \"story_id\" IS NOT NULL)"
        ), "{function}");
        assert!(function.contains(
            "ELSIF TG_OP = 'DELETE' THEN\n        FOR jadpo_change IN SELECT \"parent\", sum(\"d1\") AS \"d1\" FROM (SELECT \"story_id\" AS \"parent\", -1 AS \"d1\" FROM \"jadpo old\""
        ), "{function}");
        assert!(
            function.ends_with("    END IF;\n    RETURN NULL;\nEND\n$jadpo$"),
            "{function}"
        );
    }

    #[test]
    fn a_sum_with_a_condition_adds_its_part_where_the_condition_holds() {
        let pledged = Kept {
            table: "fund",
            column: "raised_amount",
            reference: "fund_id",
            part: Some("amount_amount"),
            condition: Some("\"withdrawn\" = false"),
        };
        let function = create_function("jadpo_totals_pledge", &[pledged]);
        assert!(function.contains(
            "CASE WHEN (\"withdrawn\" = false) THEN \"amount_amount\" ELSE 0 END AS \"d1\" FROM \"jadpo new\""
        ), "{function}");
        assert!(function.contains(
            "CASE WHEN (\"withdrawn\" = false) THEN -\"amount_amount\" ELSE 0 END AS \"d1\" FROM \"jadpo old\""
        ), "{function}");
        assert_eq!(
            work_out("pledge", &pledged),
            "UPDATE \"fund\" AS \"jadpo total\" SET \"raised_amount\" = coalesce((SELECT sum(\"amount_amount\") FROM \"pledge\" WHERE \"pledge\".\"fund_id\" = \"jadpo total\".\"id\" AND (\"withdrawn\" = false)), 0) WHERE \"raised_amount\" IS DISTINCT FROM coalesce((SELECT sum(\"amount_amount\") FROM \"pledge\" WHERE \"pledge\".\"fund_id\" = \"jadpo total\".\"id\" AND (\"withdrawn\" = false)), 0)"
        );
    }

    #[test]
    fn two_totals_on_one_table_move_in_one_update() {
        let loud = Kept {
            condition: Some("\"loud\" = true"),
            column: "loud_cheers",
            ..cheers()
        };
        let function = create_function("jadpo_totals_cheer", &[cheers(), loud]);
        assert!(function.contains(
            "UPDATE \"story\" SET \"cheers\" = \"cheers\" + jadpo_change.\"d1\", \"loud_cheers\" = \"loud_cheers\" + jadpo_change.\"d2\" WHERE \"id\" = jadpo_change.\"parent\";"
        ), "{function}");
        assert!(
            function.contains("HAVING sum(\"d1\") <> 0 OR sum(\"d2\") <> 0"),
            "{function}"
        );
    }

    #[test]
    fn each_trigger_runs_once_a_statement_with_its_rows() {
        assert_eq!(
            create_triggers("cheer", "jadpo_totals_cheer"),
            vec![
                "CREATE TRIGGER \"jadpo_totals_insert\" AFTER INSERT ON \"cheer\" REFERENCING NEW TABLE AS \"jadpo new\" FOR EACH STATEMENT EXECUTE FUNCTION \"jadpo_totals_cheer\"()",
                "CREATE TRIGGER \"jadpo_totals_update\" AFTER UPDATE ON \"cheer\" REFERENCING OLD TABLE AS \"jadpo old\" NEW TABLE AS \"jadpo new\" FOR EACH STATEMENT EXECUTE FUNCTION \"jadpo_totals_cheer\"()",
                "CREATE TRIGGER \"jadpo_totals_delete\" AFTER DELETE ON \"cheer\" REFERENCING OLD TABLE AS \"jadpo old\" FOR EACH STATEMENT EXECUTE FUNCTION \"jadpo_totals_cheer\"()",
            ]
        );
    }
}
