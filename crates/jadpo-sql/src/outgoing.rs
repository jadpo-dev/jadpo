//! The statements the addresses customers register for outgoing webhooks
//! are kept and read with (area 16, "Outgoing webhooks"; chunk C1b): each
//! of the generated operations limited to records the caller's grants
//! reach (`held`, which the plan writes from the entity's grants, as for
//! a service's keys), and what a delivery reads as the system.

use crate::ident;

const ADDRESSES: &str = "\"jadpo_webhook_addresses\"";

/// `register_webhook`'s hold on the record `$1`, in `table`, when `held`
/// lets the caller update it: one row, how many addresses it has, the
/// record held until the action commits so two registrations for it count
/// in turn. No row when it may not, or there is no such record.
pub fn lock(table: &str, held: &str) -> String {
    format!(
        "SELECT (SELECT count(*) FROM {ADDRESSES} WHERE \"holder_id\" = $1) FROM {table} WHERE {id} = $1 AND {held} FOR NO KEY UPDATE",
        table = ident(table),
        id = ident("id"),
    )
}

/// A record's addresses, oldest first, never their secrets, when `held`
/// lets the caller read it: `$1` the record.
pub fn list(held: &str) -> String {
    format!(
        "SELECT \"id\", \"url\", \"registered_at\" FROM {ADDRESSES} WHERE \"holder_id\" = $1 AND {held} ORDER BY \"registered_at\", \"id\""
    )
}

/// Deletes one address, when `held` lets the caller update its record:
/// `$1` the address.
pub fn remove(held: &str) -> String {
    format!("DELETE FROM {ADDRESSES} WHERE \"id\" = $1 AND {held}")
}

/// The column of the addresses' table naming the record.
pub fn holder() -> String {
    ident("holder_id")
}

/// The addresses the records of `table` registered, as a condition: the
/// records of several entities may keep theirs in one store's table
/// (chunk C1c), and a statement without policy reaches only its own
/// entity's.
pub fn own(table: &str) -> String {
    format!(
        "{} IN (SELECT {} FROM {})",
        holder(),
        ident("id"),
        ident(table)
    )
}

/// The secrets the records of `table` registered, a batch of those
/// sealed with the key whose identity is `$1`, for the field key's
/// re-seal: [`crate::statement::reseal_select`] over its entity's
/// addresses alone.
pub fn reseal_select(table: &str, batch: u32) -> String {
    format!(
        "SELECT \"id\", \"secret\" FROM {ADDRESSES} WHERE substring(\"secret\" FROM 3 FOR 4) = $1 AND {own} ORDER BY \"id\" LIMIT {batch}",
        own = own(table),
    )
}

/// How the secrets the records of `table` registered stand: as
/// [`crate::statement::reseal_count`] counts a sealed column.
pub fn reseal_count(table: &str) -> String {
    format!(
        "SELECT count(*), count(*) FILTER (WHERE substring(\"secret\" FROM 3 FOR 4) = $1), count(*) FILTER (WHERE substring(\"secret\" FROM 3 FOR 4) = $2) FROM {ADDRESSES} WHERE {own}",
        own = own(table),
    )
}

/// Whether a secret the records of `table` registered is sealed with
/// neither `$1`'s key nor `$2`'s, among its first and last `sample` by
/// `id`: as [`crate::statement::reseal_probe`] samples a sealed column.
pub fn reseal_probe(table: &str, sample: u32) -> String {
    format!(
        "SELECT 1 FROM ((SELECT \"secret\" AS \"sealed\" FROM {ADDRESSES} WHERE {own} ORDER BY \"id\" LIMIT {sample}) UNION ALL (SELECT \"secret\" FROM {ADDRESSES} WHERE {own} ORDER BY \"id\" DESC LIMIT {sample})) AS \"sampled\" WHERE substring(\"sealed\" FROM 3 FOR 4) IS DISTINCT FROM $1 AND substring(\"sealed\" FROM 3 FOR 4) IS DISTINCT FROM $2 LIMIT 1",
        own = own(table),
    )
}

/// What a delivery reads, as the system: `$1` the record, each address's
/// `id`, `url` and sealed secret, oldest first, and none once the record
/// is gone from `table`.
pub fn addresses(table: &str) -> String {
    format!(
        "SELECT a.\"id\", a.\"url\", a.\"secret\" FROM {ADDRESSES} AS a WHERE a.\"holder_id\" = $1 AND EXISTS (SELECT 1 FROM {table} AS h WHERE h.{id} = a.\"holder_id\") ORDER BY a.\"registered_at\", a.\"id\"",
        table = ident(table),
        id = ident("id"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_statement_names_the_addresses_and_the_record() {
        assert_eq!(
            lock("shops", "TRUE"),
            "SELECT (SELECT count(*) FROM \"jadpo_webhook_addresses\" WHERE \"holder_id\" = $1) FROM \"shops\" WHERE \"id\" = $1 AND TRUE FOR NO KEY UPDATE"
        );
        assert!(list("TRUE").ends_with("ORDER BY \"registered_at\", \"id\""));
        assert!(addresses("shops").contains("EXISTS (SELECT 1 FROM \"shops\" AS h"));
    }

    #[test]
    fn a_statement_without_policy_reaches_only_its_own_entitys_addresses() {
        assert_eq!(
            remove(&own("sellers")),
            "DELETE FROM \"jadpo_webhook_addresses\" WHERE \"id\" = $1 AND \"holder_id\" IN (SELECT \"id\" FROM \"sellers\")"
        );
        for statement in [
            reseal_select("sellers", 100),
            reseal_count("sellers"),
            reseal_probe("sellers", 8),
        ] {
            assert!(
                statement.contains("\"holder_id\" IN (SELECT \"id\" FROM \"sellers\")"),
                "{statement}"
            );
        }
    }
}
