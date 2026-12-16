//! The statements area 8's callers are looked up and their credentials
//! kept with (area 8; area 9, question 8): a session's, an API token's or a
//! service key's lookup by its verifier, with its caller's record in the
//! same statement, a passkey's by its credential ID, and the statements
//! listing, issuing and revoking credentials, each limited to holders
//! whose record the caller's policy lets it reach (`held`, which the plan
//! writes from the holder's entity's grants).

use crate::ident;

/// The column of a credential's table naming its holder.
pub fn holder() -> String {
    ident("principal_id")
}

/// The owner a grant's statement is asked about (area 11, "Who may
/// connect"; chunk K12): its first parameter, an `id`.
pub fn grant_owner() -> String {
    format!("{}::uuid", crate::placeholder(0))
}

/// A row when the caller may `update` the owner `held` names, none when
/// it may not or there is no such record (chunk K12).
pub fn may_update(held: &str) -> String {
    format!("SELECT 1 WHERE {held}")
}

/// A row when the caller may `read` the owner `held` names, none when it
/// may not or there is no such record (chunk K12c).
pub fn may_read(held: &str) -> String {
    format!("SELECT 1 WHERE {held}")
}

/// `held`, for a credential that isn't an OAuth client's access token
/// (area 8, "Acting as an OAuth provider"): what an API token's listing
/// and revocation add where the app acts as an OAuth provider, whose
/// sessions have a `client_id`.
pub fn no_client(held: &str) -> String {
    format!("\"client_id\" IS NULL AND {held}")
}

/// A user's API tokens that haven't ended, oldest first, whose user the
/// caller may read: `$1` the user, `$2` the time now.
pub fn tokens(held: &str) -> String {
    format!(
        "SELECT \"id\", \"started_at\", \"ends_at\", \"scopes\" FROM \"jadpo_sessions\" WHERE \"principal_id\" = $1 AND \"csrf_verifier\" IS NULL AND \"ends_at\" > $2 AND {held} ORDER BY \"started_at\", \"id\""
    )
}

/// Ends one API token, never a browser session, whose user the caller may
/// update: `$1` the token.
pub fn revoke_token(held: &str) -> String {
    format!(
        "DELETE FROM \"jadpo_sessions\" WHERE \"id\" = $1 AND \"csrf_verifier\" IS NULL AND {held}"
    )
}

/// A user's browser sessions that haven't ended, oldest first, whose user
/// the caller may read: `$1` the user, `$2` the time now (chunk 10.13).
pub fn browser_sessions(held: &str) -> String {
    format!(
        "SELECT \"id\", \"started_at\", \"ends_at\", \"scopes\" FROM \"jadpo_sessions\" WHERE \"principal_id\" = $1 AND \"csrf_verifier\" IS NOT NULL AND \"ends_at\" > $2 AND {held} ORDER BY \"started_at\", \"id\""
    )
}

/// Ends one browser session, never an API token, whose user the caller
/// may update: `$1` the session.
pub fn revoke_browser_session(held: &str) -> String {
    format!(
        "DELETE FROM \"jadpo_sessions\" WHERE \"id\" = $1 AND \"csrf_verifier\" IS NOT NULL AND {held}"
    )
}

/// Keeps a new service key, for a service the caller may update: `$1` to
/// `$5` its identity, its service, its verifier, when it starts and when
/// it ends.
pub fn issue_key(held: &str) -> String {
    format!(
        "INSERT INTO \"jadpo_service_keys\" (\"id\", \"principal_id\", \"verifier\", \"started_at\", \"ends_at\") SELECT $1, $2, $3, $4, $5 WHERE {held}"
    )
}

/// Keeps a new OAuth client tied to a service the caller may update
/// (area 8, "Client credentials"), as [`issue_key`] keeps a key: `$1` to
/// `$6` its `id`, name, redirect URIs, secret's verifier, when it was
/// registered and the service.
pub fn register_service_client(held: &str) -> String {
    format!(
        "INSERT INTO \"jadpo_oauth_clients\" (\"id\", \"name\", \"redirect_uris\", \"secret_verifier\", \"registered_at\", \"service_id\") SELECT $1, $2, $3, $4, $5, $6 WHERE {held}"
    )
}

/// A service's keys that haven't expired, oldest first, whose service the
/// caller may read: `$1` the service, `$2` the time now.
pub fn keys(held: &str) -> String {
    format!(
        "SELECT \"id\", \"started_at\", \"ends_at\" FROM \"jadpo_service_keys\" WHERE \"principal_id\" = $1 AND \"ends_at\" > $2 AND {held} ORDER BY \"started_at\", \"id\""
    )
}

/// Deletes one service key, whose service the caller may update: `$1` the
/// key.
pub fn revoke_key(held: &str) -> String {
    format!("DELETE FROM \"jadpo_service_keys\" WHERE \"id\" = $1 AND {held}")
}

/// Whether a caller's record is active: its `active:` condition, written
/// for the record's own columns, holding, or `TRUE` when it has none.
pub fn active(condition: Option<&str>) -> String {
    match condition {
        Some(condition) => format!("({condition}) IS TRUE"),
        None => "TRUE".to_string(),
    }
}

/// The holder's record a credential `s` names.
pub fn held_by_credential() -> String {
    format!("{} = s.{}", ident("id"), ident("principal_id"))
}

/// A caller's subject as a statement gives it (area 8, "`subject:`";
/// chunk N1b): each of the subject field's columns, one for a value kept in
/// one column or whole as its JSON and several for a standard type kept in
/// several, named `subject`, `subject_1` and on, always after the
/// statement's other columns, so a caller's row is its fixed columns and
/// then its subject's.
pub fn subject_columns(columns: &[String]) -> String {
    columns
        .iter()
        .enumerate()
        .map(|(at, column)| format!("{} AS {}", ident(column), ident(&subject_name(at))))
        .collect::<Vec<_>>()
        .join(", ")
}

/// [`subject_columns`]' names, read from `from`: `u."subject", u."subject_1"`.
fn subject_names(from: &str, count: usize) -> String {
    (0..count)
        .map(|at| format!("{from}.{}", ident(&subject_name(at))))
        .collect::<Vec<_>>()
        .join(", ")
}

fn subject_name(at: usize) -> String {
    match at {
        0 => "subject".to_string(),
        at => format!("subject_{at}"),
    }
}

/// Whether a record's subject, kept in `columns`, is the one a statement is
/// given (chunk N1b): its first column `$1`, as a subject in one column
/// always was, and each other the parameter after the statement's `fixed`
/// ones, in order. A part that is `NULL` matches nothing, so a subject is
/// found only when every part of it is there and equal.
pub fn subject_is(columns: &[String], fixed: usize) -> String {
    columns
        .iter()
        .enumerate()
        .map(|(at, column)| {
            let position = if at == 0 { 0 } else { fixed + at - 1 };
            format!("{} = {}", ident(column), crate::placeholder(position))
        })
        .collect::<Vec<_>>()
        .join(" AND ")
}

/// How a passkey is found by its credential ID with its user's record
/// (area 8, "Passkeys"): `$1` the credential ID, `$2` the time now, read
/// from `table` beside `entity_table`'s record where `wheres` hold, its
/// `active` worked out as given.
pub fn passkey_lookup(table: &str, entity_table: &str, active: &str, wheres: &[String]) -> String {
    format!(
        "SELECT s.{id}, s.{credential}, s.{encoding}, s.{handle}, u.{id}, u.{active_name} FROM {table} AS s CROSS JOIN LATERAL (SELECT {id}, {active} AS {active_name} FROM {entity_table} WHERE {wheres}) AS u WHERE s.{credential_id} = $1 AND $2::timestamptz IS NOT NULL",
        id = ident("id"),
        credential = ident("credential"),
        encoding = ident("encoding"),
        handle = ident("user_handle"),
        active_name = ident("active"),
        table = ident(table),
        entity_table = ident(entity_table),
        wheres = wheres.join(" AND "),
        credential_id = ident("credential_id"),
    )
}

/// How a caller is looked up by a credential's verifier (area 8, question
/// 12): `$1` the verifier, `$2` the time now, read from `table` beside
/// `entity_table`'s record where `wheres` hold, its `active` worked out as
/// given; for a session or an API token (`session`), its `csrf_verifier`
/// too, and after those how it was started, its `sign_in_method` and
/// `strength` (chunk A10), and the scopes an API token was issued
/// narrowed to (chunk 10.13b); and last its subject, each of `subject`'s
/// columns ([`subject_columns`]).
pub fn caller_lookup(
    table: &str,
    session: bool,
    entity_table: &str,
    subject: &[String],
    active: &str,
    wheres: &[String],
) -> String {
    let (csrf, started) = if session {
        (
            format!("s.{}, ", ident("csrf_verifier")),
            format!(
                ", s.{}, s.{}, s.{}",
                ident("sign_in_method"),
                ident("strength"),
                ident("scopes")
            ),
        )
    } else {
        (String::new(), String::new())
    };
    format!(
        "SELECT s.{id}, {csrf}u.{id}, u.{active_name}, s.{ends}{started}, {subject_names} FROM {table} AS s CROSS JOIN LATERAL (SELECT {id}, {active} AS {active_name}, {subject} FROM {entity_table} WHERE {wheres}) AS u WHERE s.{verifier} = $1 AND s.{ends} > $2",
        id = ident("id"),
        subject_names = subject_names("u", subject.len()),
        active_name = ident("active"),
        table = ident(table),
        subject = subject_columns(subject),
        entity_table = ident(entity_table),
        wheres = wheres.join(" AND "),
        verifier = ident("verifier"),
        ends = ident("ends_at"),
    )
}

/// How a `client_credentials` token finds the service it acts as (area
/// 8, "Client credentials"): `$1` its verifier, `$2` the time now, read
/// from `jadpo_oauth_service_tokens` beside `entity_table`'s record where
/// `wheres` hold: the token's `id`, the service's `id`, its `active`
/// worked out as given, when the token ends, its scope-tokens, and last
/// the subject's columns ([`subject_columns`]).
pub fn service_token_lookup(
    entity_table: &str,
    subject: &[String],
    active: &str,
    wheres: &[String],
) -> String {
    format!(
        "SELECT s.{id}, u.{id}, u.{active_name}, s.{ends}, s.{scopes}, {subject_names} FROM {table} AS s CROSS JOIN LATERAL (SELECT {id}, {active} AS {active_name}, {subject} FROM {entity_table} WHERE {wheres}) AS u WHERE s.{verifier} = $1 AND s.{ends} > $2",
        id = ident("id"),
        subject_names = subject_names("u", subject.len()),
        active_name = ident("active"),
        table = ident(jadpo_std::system::OAUTH_SERVICE_TOKENS.table),
        scopes = ident("scopes"),
        subject = subject_columns(subject),
        entity_table = ident(entity_table),
        wheres = wheres.join(" AND "),
        verifier = ident("verifier"),
        ends = ident("ends_at"),
    )
}

/// How a magic link finds its user (area 8, "Magic links"): `$1` the
/// address it was sent to, exactly as the field holds it, or the user's
/// `id`, `$2` the time now, read from `entity_table` where `column` is
/// `$1` and `wheres` hold: the user's `id`, and its `active` worked out as
/// given.
pub fn user_by(entity_table: &str, column: &str, active: &str, wheres: &[String]) -> String {
    let mut conditions = vec![format!("{} = $1", ident(column))];
    conditions.extend(wheres.iter().cloned());
    conditions.push("$2::timestamptz IS NOT NULL".to_string());
    format!(
        "SELECT {id}, {active} AS {active_name} FROM {entity_table} WHERE {conditions} LIMIT 1",
        id = ident("id"),
        active_name = ident("active"),
        entity_table = ident(entity_table),
        conditions = conditions.join(" AND "),
    )
}

/// How an external token finds its user by its subject (area 8,
/// "`external_token`"; chunk N1b): [`user_by`], the subject kept in
/// `subject`'s columns, its first `$1` and any other from `$3` on
/// ([`subject_is`]).
pub fn user_by_subject(
    entity_table: &str,
    subject: &[String],
    active: &str,
    wheres: &[String],
) -> String {
    let mut conditions = vec![subject_is(subject, 2)];
    conditions.extend(wheres.iter().cloned());
    conditions.push("$2::timestamptz IS NOT NULL".to_string());
    format!(
        "SELECT {id}, {active} AS {active_name} FROM {entity_table} WHERE {conditions} LIMIT 1",
        id = ident("id"),
        active_name = ident("active"),
        entity_table = ident(entity_table),
        conditions = conditions.join(" AND "),
    )
}

/// A user's subject by its `id` `$1`, `$2` the time now, read from
/// `entity_table` where `wheres` hold: each of its columns
/// ([`subject_columns`]), which `jadpo dev token` and a route test's
/// local issuer sign a token for (chunk N1b).
pub fn subject_of(entity_table: &str, subject: &[String], wheres: &[String]) -> String {
    let mut conditions = vec![format!("{} = $1", ident("id"))];
    conditions.extend(wheres.iter().cloned());
    conditions.push("$2::timestamptz IS NOT NULL".to_string());
    format!(
        "SELECT {subject} FROM {entity_table} WHERE {conditions} LIMIT 1",
        subject = subject_columns(subject),
        entity_table = ident(entity_table),
        conditions = conditions.join(" AND "),
    )
}

/// A person's address by their `id` `$1` (area 15, "Data requests"), read
/// when an email needs it: active or not, since someone disabled still gets
/// the data they asked for.
pub fn address_by_id(entity_table: &str, column: &str) -> String {
    format!(
        "SELECT {column} FROM {entity_table} WHERE {id} = $1 LIMIT 1",
        column = ident(column),
        entity_table = ident(entity_table),
        id = ident("id"),
    )
}

/// How an external token finds its user once `on_first_sign_in:` may
/// have linked one (area 8, "A person the app has not seen"; chunk A7), in
/// one read: the user whose `subject` column is `$1`, else the one
/// `links` links way in `$3` and subject `$4` to; `$2` the time now. Each
/// read from `entity_table` where `wheres` hold, giving its `id`, its
/// `active` worked out as given and its subject's columns. A subject in
/// several columns is given its other parts from `$5` on ([`subject_is`]).
pub fn linked_user(
    links: &str,
    entity_table: &str,
    subject: &[String],
    active: &str,
    wheres: &[String],
) -> String {
    let user = |extra: &str| {
        let mut conditions = vec![extra.to_string()];
        conditions.extend(wheres.iter().cloned());
        format!(
            "SELECT {id}, {active} AS {active_name}, {subject} FROM {entity_table} WHERE {conditions}",
            id = ident("id"),
            active_name = ident("active"),
            subject = subject_columns(subject),
            entity_table = ident(entity_table),
            conditions = conditions.join(" AND "),
        )
    };
    format!(
        "SELECT u.{id}, u.{active_name}, {subject_names} FROM (SELECT 0 AS {found}, f.* FROM ({direct}) AS f UNION ALL SELECT 1, l.* FROM {links} AS s CROSS JOIN LATERAL ({linked}) AS l WHERE s.{method} = $3 AND s.{link_subject} = $4) AS u WHERE $2::timestamptz IS NOT NULL ORDER BY u.{found} LIMIT 1",
        id = ident("id"),
        active_name = ident("active"),
        subject_names = subject_names("u", subject.len()),
        found = ident("found"),
        direct = user(&subject_is(subject, 4)),
        linked = user(&format!("{} = s.{}", ident("id"), ident("user_id"))),
        links = ident(links),
        method = ident("method"),
        link_subject = ident("subject"),
    )
}

/// A user by `$1` its `id`, `$2` the time now, read from `entity_table`
/// where `wheres` hold: its `id`, its `active` worked out as given and its
/// subject's columns. The user `on_first_sign_in:`'s action gave (chunk A7).
pub fn user_with_subject(
    entity_table: &str,
    subject: &[String],
    active: &str,
    wheres: &[String],
) -> String {
    let mut conditions = vec![format!("{} = $1", ident("id"))];
    conditions.extend(wheres.iter().cloned());
    conditions.push("$2::timestamptz IS NOT NULL".to_string());
    format!(
        "SELECT {id}, {active} AS {active_name}, {subject} FROM {entity_table} WHERE {conditions} LIMIT 1",
        id = ident("id"),
        active_name = ident("active"),
        subject = subject_columns(subject),
        entity_table = ident(entity_table),
        conditions = conditions.join(" AND "),
    )
}

/// A user's address by its `id` (area 8, "Passkeys"; chunk 5.5z2): `$1`
/// the user's `id`, `$2` the time now, read from `entity_table`'s
/// `column` where `wheres` hold. What a person's device lists a new
/// passkey under.
pub fn address_of(entity_table: &str, column: &str, wheres: &[String]) -> String {
    let mut conditions = vec![format!("{} = $1", ident("id"))];
    conditions.extend(wheres.iter().cloned());
    conditions.push("$2::timestamptz IS NOT NULL".to_string());
    format!(
        "SELECT {column} FROM {entity_table} WHERE {conditions} LIMIT 1",
        column = ident(column),
        entity_table = ident(entity_table),
        conditions = conditions.join(" AND "),
    )
}
