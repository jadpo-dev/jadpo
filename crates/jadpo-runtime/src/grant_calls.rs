//! Calling with a grant (area 11, "Calling with a grant", "Disconnecting"
//! and "In development and tests"; chunk K12b): the access token a call
//! through a connection whose credential is an OAuth grant sends, read
//! from the grant its `on_behalf_of:` names and renewed there, and the
//! grant ended when its provider no longer honours it.
//!
//! - **Reading.** The grant is read from `jadpo_grants` in its owner's
//!   store, outside any transaction of the action's, by its connection and
//!   owner: none is `grant_missing`. Its access token is opened with the
//!   grants' key, bound to its connection, owner and column.
//! - **Renewing.** An access token that expires within [`SKEW_MS`] is
//!   renewed with its refresh token (RFC 6749 §6) before the call is made,
//!   and so is one the provider refused with `401` (RFC 6750 §3.1), once,
//!   the call then sent again. Renewing holds the grant's row with `FOR
//!   UPDATE` in a transaction of its own, so calls that race renew it once:
//!   each waits for the row, and one that finds it already renewed uses
//!   the new token. The new tokens replace the old in that transaction,
//!   sealed as the callback seals them, a rotated refresh token kept and
//!   one the provider doesn't rotate left as it was.
//! - **Ending.** A refresh token the token address refuses as
//!   `invalid_grant` (RFC 6749 §5.2), an expired access token with no
//!   refresh token, and a call refused with `401` once its token is new
//!   end the grant: it is deleted, and revoked at the provider by the tick
//!   where the package gives `revoke:`, in one transaction with a
//!   `GrantRevoked` event, and the call fails `grant_revoked`. Only the
//!   call that deletes the row publishes the event.
//!
//! A token is never logged, put in a trace, an error or an address, and
//! never given to code: it is held unsealed only while the request that
//! sends it is made, and [`Held`] never prints it. A grant's token goes
//! only where its connection's calls go: the request is made from the
//! connection's own address, and no redirect is followed.

use std::fmt;

use jadpo_std::http::{GrantPlan, GrantsPlan};

use crate::http::grants::{
    ANSWER_BYTES, END, END_REVOKING, EXCHANGE_MS, basic, form, owner_text, ring, token_context,
    tokens,
};
use crate::{Ctx, SqlValue};

/// How long before its access token expires a grant is renewed: a
/// minute, so a token doesn't expire between being read and being sent.
pub const SKEW_MS: i64 = 60_000;

/// The text a fake grant's access token holds (area 13, "OAuth grants";
/// area 17, "Fake OAuth grants"): sent only to a provider's fake.
pub const FAKE_TOKEN: &str = "jadpo-fake-grant";

/// A grant's tokens and when its access token expires, by `$1` its
/// connection and `$2` its owner.
pub(crate) const READ: &str = "SELECT \"access_token\", \"refresh_token\", \"expires_at\" FROM \"jadpo_grants\" WHERE \"connection\" = $1 AND \"owner\" = $2";

/// [`READ`], holding the row until the transaction ends.
pub(crate) const HOLD: &str = "SELECT \"access_token\", \"refresh_token\", \"expires_at\" FROM \"jadpo_grants\" WHERE \"connection\" = $1 AND \"owner\" = $2 FOR UPDATE";

/// Replaces the grant's tokens, `$3` its access token, `$4` its refresh
/// token or `NULL` to keep the one it has, `$5` when the access token
/// expires and `$6` the scopes granted or `NULL` to keep them.
pub(crate) const REFRESHED: &str = "UPDATE \"jadpo_grants\" SET \"access_token\" = $3, \"refresh_token\" = COALESCE($4, \"refresh_token\"), \"expires_at\" = $5, \"scopes\" = COALESCE($6, \"scopes\") WHERE \"connection\" = $1 AND \"owner\" = $2";

/// Deletes the grant of `$1` the connection and `$2` the owner, giving
/// its `id` when there was one.
pub(crate) const END_GIVING: &str =
    "DELETE FROM \"jadpo_grants\" WHERE \"connection\" = $1 AND \"owner\" = $2 RETURNING \"id\"";

/// Keeps a fake grant for `$1` to `$5`: its `id`, connection, owner,
/// scopes and sealed access token, connected at `$6`, never expiring and
/// with no refresh token, in place of any the owner had.
pub(crate) const FAKE: &str = "INSERT INTO \"jadpo_grants\" (\"id\", \"connection\", \"owner\", \"scopes\", \"access_token\", \"refresh_token\", \"expires_at\", \"connected_at\") VALUES ($1, $2, $3, $4, $5, NULL, NULL, $6) ON CONFLICT (\"connection\", \"owner\") DO UPDATE SET \"scopes\" = EXCLUDED.\"scopes\", \"access_token\" = EXCLUDED.\"access_token\", \"refresh_token\" = NULL, \"expires_at\" = NULL, \"connected_at\" = EXCLUDED.\"connected_at\"";

/// The grant a call uses: its connection, by its place among the grant
/// connections, and its owner.
#[derive(Clone, Copy)]
pub(crate) struct Grant<'a> {
    pub grants: &'a GrantsPlan,
    pub at: u32,
    pub plan: &'a GrantPlan,
    pub owner: [u8; 16],
}

impl fmt::Debug for Grant<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Grant")
            .field("connection", &self.plan.name)
            .finish_non_exhaustive()
    }
}

impl<'a> Grant<'a> {
    /// The grant connection at `at` in `grants`, for `owner`.
    pub(crate) fn of(grants: &'a GrantsPlan, at: u32, owner: [u8; 16]) -> Option<Grant<'a>> {
        Some(Grant {
            grants,
            at,
            plan: grants.connections.get(at as usize)?,
            owner,
        })
    }

    fn keys(&self) -> [SqlValue; 2] {
        [
            SqlValue::Text(self.plan.name.clone()),
            SqlValue::Uuid(self.owner),
        ]
    }

    fn bound(&self) -> String {
        owner_text(&self.plan.name, &self.owner)
    }
}

/// An access token as one call sends it, with what it was read from.
/// `Debug` never prints the token.
pub(crate) struct Held {
    pub(crate) access: String,
    /// The access token as it was sealed: a call it was refused for renews
    /// the grant only while the row still holds it.
    sealed: Vec<u8>,
}

impl fmt::Debug for Held {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Held").finish_non_exhaustive()
    }
}

/// Why a grant gave no token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unready {
    /// The owner has no grant on the connection: `grant_missing`.
    Missing,
    /// The grant can act no longer and was ended: `grant_revoked`.
    Revoked,
    /// Its store or token address couldn't be reached: `unavailable`.
    Unavailable,
    /// The grants' key or the client's settings are missing or wrong.
    Misconfigured,
}

/// One row of `jadpo_grants`, as [`READ`] and [`HOLD`] give it.
struct Row {
    access: Vec<u8>,
    refresh: Option<Vec<u8>>,
    /// Milliseconds.
    expires: Option<i64>,
}

fn row(rows: &[Vec<SqlValue>]) -> Option<Row> {
    let [SqlValue::Bytes(access), refresh, expires] = rows.first()?.as_slice() else {
        return None;
    };
    Some(Row {
        access: access.clone(),
        refresh: match refresh {
            SqlValue::Bytes(refresh) => Some(refresh.clone()),
            _ => None,
        },
        expires: match expires {
            SqlValue::Timestamp(micros) => Some(micros.div_euclid(1000)),
            _ => None,
        },
    })
}

impl Row {
    /// Whether its access token lasts past the next [`SKEW_MS`].
    fn fresh(&self, now: i64) -> bool {
        self.expires
            .is_none_or(|expires| expires > now.saturating_add(SKEW_MS))
    }

    /// Whether its access token has expired.
    fn expired(&self, now: i64) -> bool {
        self.expires.is_some_and(|expires| expires <= now)
    }
}

/// The access token a call through `grant` sends: the stored one while it
/// lasts, else one renewed. With `refused`, the token a call was just
/// refused with, the grant is renewed unless another call renewed it
/// since, and ended when it can't be.
pub(crate) async fn token(
    ctx: &mut Ctx<'_>,
    grant: Grant<'_>,
    refused: Option<&Held>,
) -> Result<Held, Unready> {
    let started = ctx.started();
    let ring = ring(&started, grant.grants).ok_or(Unready::Misconfigured)?;
    let now = ctx.now();
    if refused.is_none() {
        let database = ctx
            .host()
            .database(&grant.plan.store)
            .ok_or(Unready::Unavailable)?;
        let rows = database
            .query_once(READ, &grant.keys())
            .await
            .map_err(|_| Unready::Unavailable)?;
        let found = row(&rows).ok_or(Unready::Missing)?;
        if found.fresh(now) {
            return open(&ring, &grant, found.access);
        }
        // About to expire, with nothing to renew it with: sent while it
        // lasts.
        if found.refresh.is_none() && !found.expired(now) {
            return open(&ring, &grant, found.access);
        }
    }
    match refresh_grant(ctx, grant, &ring, refused, now).await {
        // A token address that couldn't be reached leaves a token that
        // hasn't expired yet to be sent while it lasts.
        Err(Unready::Unavailable) if refused.is_none() => {
            let database = ctx
                .host()
                .database(&grant.plan.store)
                .ok_or(Unready::Unavailable)?;
            let rows = database
                .query_once(READ, &grant.keys())
                .await
                .map_err(|_| Unready::Unavailable)?;
            match row(&rows) {
                Some(found) if !found.expired(now) => open(&ring, &grant, found.access),
                _ => Err(Unready::Unavailable),
            }
        }
        other => other,
    }
}

/// The access token `sealed` opened, as `grant`'s.
fn open(
    ring: &jadpo_value::crypto::KeyRing,
    grant: &Grant<'_>,
    sealed: Vec<u8>,
) -> Result<Held, Unready> {
    let access = jadpo_value::crypto::decrypt(
        &sealed,
        ring,
        &token_context("access_token", &grant.bound()),
    )
    .ok()
    .and_then(|bytes| String::from_utf8(bytes).ok())
    // Sealed under a key this run doesn't hold.
    .ok_or(Unready::Misconfigured)?;
    Ok(Held { access, sealed })
}

/// Renews `grant` holding its row, once however many calls race: a call
/// that waited for the row and finds it renewed uses what it holds.
async fn refresh_grant(
    ctx: &mut Ctx<'_>,
    grant: Grant<'_>,
    ring: &jadpo_value::crypto::KeyRing,
    refused: Option<&Held>,
    now: i64,
) -> Result<Held, Unready> {
    let database = ctx
        .host()
        .database(&grant.plan.store)
        .ok_or(Unready::Unavailable)?;
    let mut transaction = database.begin().await.map_err(|_| Unready::Unavailable)?;
    let held = transaction.query(HOLD, &grant.keys()).await;
    let found = match held {
        Ok(rows) => row(&rows),
        Err(_) => {
            let _ = transaction.rollback().await;
            return Err(Unready::Unavailable);
        }
    };
    let Some(found) = found else {
        let _ = transaction.rollback().await;
        return Err(Unready::Missing);
    };
    // Renewed by another call while this one waited for the row.
    let newer = match refused {
        Some(sent) => found.access != sent.sealed,
        None => found.fresh(now),
    };
    if newer {
        let _ = transaction.commit().await;
        return open(ring, &grant, found.access);
    }
    let Some(refresh) = found.refresh else {
        // Nothing renews it, and it can act no longer.
        end(ctx, grant, transaction).await?;
        return Err(Unready::Revoked);
    };
    let bound = grant.bound();
    let Some(refresh) =
        jadpo_value::crypto::decrypt(&refresh, ring, &token_context("refresh_token", &bound))
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
    else {
        let _ = transaction.rollback().await;
        return Err(Unready::Misconfigured);
    };
    let started = ctx.started();
    let Some(client) = started.auth().grant(grant.at) else {
        let _ = transaction.rollback().await;
        return Err(Unready::Misconfigured);
    };
    let body = form(&[
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh.as_str()),
    ]);
    drop(refresh);
    let headers = [("authorization", basic(client))];
    let answered = match ctx.host().outbound() {
        Some(outbound) => outbound
            .post_form_with(
                &grant.plan.token,
                &body,
                &headers,
                ANSWER_BYTES,
                EXCHANGE_MS,
            )
            .await
            .ok(),
        None => None,
    };
    drop(body);
    let given = match answered {
        Some((200, bytes)) => tokens(&bytes),
        Some((400 | 401, bytes)) => {
            let error = refusal(&bytes);
            return match error.as_deref() {
                // The refresh token is revoked, expired or unknown (RFC
                // 6749 §5.2): the owner must connect again.
                Some("invalid_grant") => {
                    end(ctx, grant, transaction).await?;
                    Err(Unready::Revoked)
                }
                Some("invalid_client" | "unauthorized_client") => {
                    let _ = transaction.rollback().await;
                    Err(Unready::Misconfigured)
                }
                _ => {
                    let _ = transaction.rollback().await;
                    Err(Unready::Unavailable)
                }
            };
        }
        _ => None,
    };
    let Some(given) = given else {
        let _ = transaction.rollback().await;
        return Err(Unready::Unavailable);
    };
    let mut seal = |column: &str, token: &str| {
        jadpo_value::crypto::encrypt(
            token.as_bytes(),
            ring,
            &token_context(column, &bound),
            &mut |bytes: &mut [u8]| ctx.secret_random_bytes(bytes),
        )
        .ok()
    };
    let (Some(access), refresh) = (
        seal("access_token", &given.access),
        given
            .refresh
            .as_deref()
            .map(|refresh| seal("refresh_token", refresh)),
    ) else {
        let _ = transaction.rollback().await;
        return Err(Unready::Misconfigured);
    };
    let refresh = match refresh {
        Some(Some(sealed)) => SqlValue::Bytes(sealed),
        Some(None) => {
            let _ = transaction.rollback().await;
            return Err(Unready::Misconfigured);
        }
        // A provider that doesn't rotate it leaves the one it gave.
        None => SqlValue::Null(jadpo_std::SqlType::Bytes),
    };
    let expires = match given.expires_in {
        Some(seconds) => SqlValue::Timestamp(
            now.saturating_add(seconds.saturating_mul(1000))
                .saturating_mul(1000),
        ),
        None => SqlValue::Null(jadpo_std::SqlType::Timestamp),
    };
    let scopes = match &given.scope {
        Some(scopes) => SqlValue::Text(scopes.clone()),
        None => SqlValue::Null(jadpo_std::SqlType::Text),
    };
    let [connection, owner] = grant.keys();
    let kept = transaction
        .execute(
            REFRESHED,
            &[
                connection,
                owner,
                SqlValue::Bytes(access.clone()),
                refresh,
                expires,
                scopes,
            ],
        )
        .await;
    if kept.is_err() || transaction.commit().await.is_err() {
        return Err(Unready::Unavailable);
    }
    Ok(Held {
        access: given.access.clone(),
        sealed: access,
    })
}

/// Ends `grant` once a call was refused again with `renewed`, the token
/// just renewed for it: the provider honours the grant no longer. A grant
/// another call renewed since is left to that call.
pub(crate) async fn end_refused(ctx: &mut Ctx<'_>, grant: Grant<'_>, newer: &Held) -> Unready {
    let Some(database) = ctx.host().database(&grant.plan.store) else {
        return Unready::Unavailable;
    };
    let Ok(mut transaction) = database.begin().await else {
        return Unready::Unavailable;
    };
    let found = match transaction.query(HOLD, &grant.keys()).await {
        Ok(rows) => row(&rows),
        Err(_) => {
            let _ = transaction.rollback().await;
            return Unready::Unavailable;
        }
    };
    match found {
        Some(found) if found.access == newer.sealed => match end(ctx, grant, transaction).await {
            Ok(()) => Unready::Revoked,
            Err(unready) => unready,
        },
        Some(_) => {
            let _ = transaction.commit().await;
            Unready::Unavailable
        }
        None => {
            let _ = transaction.commit().await;
            Unready::Revoked
        }
    }
}

/// The `error` a token address refused with (RFC 6749 §5.2).
fn refusal(bytes: &[u8]) -> Option<String> {
    jadpo_value::jwt::strict_document(bytes)?
        .get("error")?
        .as_str()
        .map(str::to_string)
}

/// Ends `grant` in `transaction`, which holds its row: deleted, kept to be
/// revoked by the tick where its package gives `revoke:`, and published
/// as `GrantRevoked` when it was there to delete.
async fn end(
    ctx: &mut Ctx<'_>,
    grant: Grant<'_>,
    mut transaction: Box<dyn crate::Transaction>,
) -> Result<(), Unready> {
    let [connection, owner] = grant.keys();
    let ended = if grant.plan.revoke.is_some() {
        transaction
            .query(
                END_REVOKING,
                &[
                    connection,
                    owner,
                    SqlValue::Timestamp(ctx.now().saturating_mul(1000)),
                ],
            )
            .await
    } else {
        transaction.query(END_GIVING, &[connection, owner]).await
    };
    let ended = match ended {
        Ok(rows) => !rows.is_empty(),
        Err(_) => {
            let _ = transaction.rollback().await;
            return Err(Unready::Unavailable);
        }
    };
    if !ended {
        let _ = transaction.commit().await;
        return Ok(());
    }
    let event = crate::http::sign_in_events::SignInEvent::GrantRevoked {
        connection: grant.plan.name.clone(),
        owner: grant.owner,
    };
    match ctx.executor() {
        Some(executor) => {
            crate::http::sign_in_events::commit_with(
                ctx,
                executor,
                &grant.plan.store,
                transaction,
                &[event],
            )
            .await
        }
        None => transaction.commit().await,
    }
    .map_err(|_| Unready::Unavailable)?;
    log(ctx.host(), "grant.revoked", &grant.plan.name);
    Ok(())
}

/// A grant's event for the log: its connection, never a token or whose
/// grant it was.
fn log(host: &dyn crate::Host, event: &str, connection: &str) {
    let mut fields = serde_json::Map::new();
    fields.insert("connection".into(), connection.into());
    host.log(event, fields);
}

/// `connection.disconnect(on_behalf_of: id)` (area 11, "Disconnecting";
/// chunk K12b): `grant` ended in the action's transaction, as the
/// generated disconnection ends it, kept to be revoked where its package
/// gives `revoke:`, which the tick sends once the action commits.
pub(crate) async fn disconnect(
    ctx: &mut Ctx<'_>,
    grant: Grant<'_>,
) -> Result<(), crate::StoreError> {
    let now = ctx.now();
    let [connection, owner] = grant.keys();
    let revoking = grant.plan.revoke.is_some();
    let transaction = ctx.transaction(&grant.plan.store).await?;
    if revoking {
        transaction
            .query(
                END_REVOKING,
                &[
                    connection,
                    owner,
                    SqlValue::Timestamp(now.saturating_mul(1000)),
                ],
            )
            .await?;
    } else {
        transaction.execute(END, &[connection, owner]).await?;
    }
    Ok(())
}

/// A fake grant for `grant`'s owner (area 13, "OAuth grants"; area 17,
/// "Fake OAuth grants"): an access token of [`FAKE_TOKEN`] that never
/// expires and has nothing to renew it, in place of any the owner had,
/// which only a provider's fake answers to.
pub(crate) async fn fake(ctx: &mut Ctx<'_>, grant: Grant<'_>) -> Result<(), crate::StoreError> {
    let unavailable = || crate::StoreError::Fault("the grants' key has no value".into());
    let started = ctx.started();
    let ring = ring(&started, grant.grants).ok_or_else(unavailable)?;
    let sealed = jadpo_value::crypto::encrypt(
        FAKE_TOKEN.as_bytes(),
        &ring,
        &token_context("access_token", &grant.bound()),
        &mut |bytes: &mut [u8]| ctx.secret_random_bytes(bytes),
    )
    .map_err(|_| unavailable())?;
    let id = ctx.new_id().ok_or(crate::StoreError::Unavailable)?;
    let now = ctx.now();
    let [connection, owner] = grant.keys();
    let database = ctx
        .host()
        .database(&grant.plan.store)
        .ok_or(crate::StoreError::Unavailable)?;
    database
        .query_once(
            FAKE,
            &[
                SqlValue::Uuid(id),
                connection,
                owner,
                SqlValue::Text(grant.plan.scopes.join(" ")),
                SqlValue::Bytes(sealed),
                SqlValue::Timestamp(now.saturating_mul(1000)),
            ],
        )
        .await?;
    Ok(())
}

/// The owner a value names: an `id`, or a record or caller holding one.
pub(crate) fn owner_of(value: &jadpo_value::Value) -> Option<[u8; 16]> {
    match value {
        jadpo_value::Value::Uuid(text) => jadpo_std::standard::storage::uuid_bytes(text),
        jadpo_value::Value::Record(record) => owner_of(record.get("id")?),
        _ => None,
    }
}

/// A fake grant for the owner `id` of connection `connection` with the
/// grants' key `key` (its text, as the setting holds it), as `jadpo dev
/// grants add` keeps it in a running `jadpo dev`'s database: what
/// [`FAKE`] keeps, sealed, its parameters in order.
pub fn fake_row(
    key: &str,
    connection: &str,
    scopes: &[String],
    owner: [u8; 16],
    id: [u8; 16],
    now: i64,
    random: &mut dyn FnMut(&mut [u8]) -> bool,
) -> Option<(&'static str, Vec<SqlValue>)> {
    let ring = jadpo_value::crypto::KeyRing::from_signing_text(key, None)
        .derived(crate::http::grants::GRANT_KEY)
        .ok()?;
    let sealed = jadpo_value::crypto::encrypt(
        FAKE_TOKEN.as_bytes(),
        &ring,
        &token_context("access_token", &owner_text(connection, &owner)),
        random,
    )
    .ok()?;
    Some((
        FAKE,
        vec![
            SqlValue::Uuid(id),
            SqlValue::Text(connection.to_string()),
            SqlValue::Uuid(owner),
            SqlValue::Text(scopes.join(" ")),
            SqlValue::Bytes(sealed),
            SqlValue::Timestamp(now.saturating_mul(1000)),
        ],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grant_is_renewed_a_minute_before_it_expires() {
        let row = |expires: Option<i64>| Row {
            access: Vec::new(),
            refresh: None,
            expires,
        };
        let now = 1_000_000;
        assert!(row(None).fresh(now));
        assert!(row(Some(now + SKEW_MS + 1)).fresh(now));
        assert!(!row(Some(now + SKEW_MS)).fresh(now));
        assert!(!row(Some(now + 1)).expired(now));
        assert!(row(Some(now)).expired(now));
    }

    #[test]
    fn a_held_token_never_prints() {
        let held = Held {
            access: "ya29.secret".into(),
            sealed: vec![1, 2, 3],
        };
        assert!(!format!("{held:?}").contains("ya29"));
    }

    #[test]
    fn an_owner_is_an_id_or_what_holds_one() {
        let id = "00000000-0000-4000-8000-0000000000a1";
        let uuid = jadpo_value::Value::Uuid(id.into());
        assert_eq!(
            owner_of(&uuid),
            jadpo_std::standard::storage::uuid_bytes(id)
        );
        assert_eq!(owner_of(&jadpo_value::Value::Int(1)), None);
    }
}
