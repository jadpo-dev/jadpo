//! The calls `ai: { keep_content: }` keeps (area 21, "Prompts and answers
//! in logs"; chunks K6 and K14): an `ai.generate` call of a prompt it
//! lists that a model answered, and an `ai.stream` call of one once its
//! stream has ended or been given up on, is kept, once, in
//! `jadpo_ai_content` in the store it names, outside any transaction as
//! every outside call's answer is.
//!
//! Each row holds the prompt's name, the model, when, and the signed-in
//! caller it was made for, `NULL` for one made for no one; the messages
//! the last attempt sent, as a `List<ChatMessage>`'s JSON, and the
//! answer's text, as a `Text?`'s, are each sealed with the field ring and
//! bound to their column and the row's `id`, as an encrypted field is, so
//! a person's export opens them as it opens any sealed field; and
//! `partial`, whether the answer's end never came: a stream the client
//! left, or that ran out of time or broke, before it ended. Erasure and a
//! delete of the caller's record delete their rows with their sessions,
//! and the tick deletes each once `keep:` has passed.

use jadpo_std::ai::{AiKeep, KEPT_ANSWER_BOUND, KEPT_MESSAGES_BOUND};
use jadpo_std::read::sealed_context;

use crate::read::uuid_text;
use crate::{Ctx, SqlType, SqlValue};

/// Keeps one call: `$1` to `$8` its identity, when it was made, its
/// prompt, its model, its caller, its sealed messages, its sealed answer
/// and whether its end never came.
pub const KEEP: &str = "INSERT INTO \"jadpo_ai_content\" (\"id\", \"made_at\", \"prompt\", \"model\", \"principal_id\", \"messages\", \"answer\", \"partial\") VALUES ($1, $2, $3, $4, $5, $6, $7, $8)";

/// Deletes up to `$2` calls made before `$1`, once `keep:` has passed.
pub const OLD_CONTENT: &str = "DELETE FROM \"jadpo_ai_content\" WHERE \"id\" IN (SELECT \"id\" FROM \"jadpo_ai_content\" WHERE \"made_at\" <= $1 LIMIT $2) RETURNING 1";

/// The random bytes sealing an answer takes: one nonce.
const NONCE_BYTES: usize = 24;

/// One call to keep.
pub(crate) struct Call<'c> {
    pub prompt: &'c str,
    /// The model's name as its setting holds it, `openai/gpt-6-luna`.
    pub model: &'c str,
    /// Each message the last attempt sent, its role and text.
    pub messages: &'c [(String, String)],
}

/// Why a call couldn't be kept.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Unkept {
    /// The store couldn't be written: the call is `unavailable`.
    Unavailable,
    /// The run has no field key or randomness to seal it with, which a
    /// checked program always has: a defect naming what, never a value.
    Defect(&'static str),
}

/// A call made, waiting for its answer to be kept: everything but the
/// answer taken from the invocation as the call is made, so a streamed
/// answer, read after its action has ended, is kept with no invocation
/// to hand (chunk K14).
pub(crate) struct Pending {
    store: String,
    id: [u8; 16],
    made_at: SqlValue,
    prompt: String,
    model: String,
    caller: SqlValue,
    messages: SqlValue,
    ring: jadpo_value::crypto::KeyRing,
    /// The randomness the answer's seal takes, drawn as the call is made.
    nonce: [u8; NONCE_BYTES],
}

impl std::fmt::Debug for Pending {
    /// Never what it holds.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pending")
            .field("prompt", &self.prompt)
            .finish_non_exhaustive()
    }
}

/// Keeps `call`, answered with `answer`, where `keep` says. Nothing is
/// kept for a prompt `keep` doesn't list.
pub(crate) async fn keep(
    ctx: &mut Ctx<'_>,
    keep: &AiKeep,
    call: Call<'_>,
    answer: Option<&str>,
) -> Result<(), Unkept> {
    match pending(ctx, keep, call)? {
        Some(pending) => {
            let database = ctx.beside(pending.store());
            let database = database.as_ref().map(|database| database as _);
            pending.write(database, answer, false).await
        }
        None => Ok(()),
    }
}

/// `call`, sealed and ready to be kept once its answer is known: `None`
/// for a prompt `keep` doesn't list.
pub(crate) fn pending(
    ctx: &mut Ctx<'_>,
    keep: &AiKeep,
    call: Call<'_>,
) -> Result<Option<Pending>, Unkept> {
    if !keep.keeps(call.prompt) {
        return Ok(None);
    }
    let Some(id) = ctx.new_id() else {
        return Err(Unkept::Defect(
            "a kept call with no randomness for its identity",
        ));
    };
    let started = ctx.started();
    let Some(ring) = started.field_ring() else {
        return Err(Unkept::Defect(
            "a call is kept sealed, and `field_encryption_key:` has no value in this run",
        ));
    };
    let messages: Vec<serde_json::Value> = call
        .messages
        .iter()
        .map(|(role, content)| serde_json::json!({ "role": role, "content": content }))
        .collect();
    let messages = serde_json::Value::Array(messages).to_string();
    let identity = uuid_text(&id);
    let messages = jadpo_value::crypto::encrypt(
        messages.as_bytes(),
        ring,
        &sealed_context(KEPT_MESSAGES_BOUND, &identity),
        &mut |out: &mut [u8]| ctx.secret_random_bytes(out),
    )
    .map(SqlValue::Bytes)
    .map_err(|_| Unkept::Defect("a kept call couldn't be sealed: the host gave no randomness"))?;
    let mut nonce = [0u8; NONCE_BYTES];
    if !ctx.secret_random_bytes(&mut nonce) {
        return Err(Unkept::Defect(
            "a kept call couldn't be sealed: the host gave no randomness",
        ));
    }
    let caller = principal_of(ctx).map_or(SqlValue::Null(SqlType::Uuid), SqlValue::Uuid);
    Ok(Some(Pending {
        store: keep.store.clone(),
        id,
        made_at: crate::outbox::micros(ctx.now()),
        prompt: call.prompt.to_string(),
        model: call.model.to_string(),
        caller,
        messages,
        ring: ring.clone(),
        nonce,
    }))
}

impl Pending {
    /// The prompt's name, which a log may give.
    pub(crate) fn prompt(&self) -> &str {
        &self.prompt
    }

    /// The store it is kept in.
    pub(crate) fn store(&self) -> &str {
        &self.store
    }

    /// Keeps the call in `database`, its store, its answer's text `answer`, if it had any;
    /// `partial` when the answer's end never came, a stream given up on
    /// part-way (chunk K14).
    pub(crate) async fn write(
        self,
        database: Option<&dyn crate::Database>,
        answer: Option<&str>,
        partial: bool,
    ) -> Result<(), Unkept> {
        let identity = uuid_text(&self.id);
        let mut drawn = self.nonce.iter().copied();
        let answer = match answer {
            Some(text) => jadpo_value::crypto::encrypt(
                serde_json::Value::String(text.to_string())
                    .to_string()
                    .as_bytes(),
                &self.ring,
                &sealed_context(KEPT_ANSWER_BOUND, &identity),
                &mut |out: &mut [u8]| {
                    out.iter_mut()
                        .all(|byte| drawn.next().map(|drawn| *byte = drawn).is_some())
                },
            )
            .map(SqlValue::Bytes)
            .map_err(|_| {
                Unkept::Defect("a kept call couldn't be sealed: the host gave no randomness")
            })?,
            None => SqlValue::Null(SqlType::Bytes),
        };
        let Some(database) = database else {
            return Err(Unkept::Unavailable);
        };
        let params = [
            SqlValue::Uuid(self.id),
            self.made_at,
            SqlValue::Text(self.prompt),
            SqlValue::Text(self.model),
            self.caller,
            self.messages,
            answer,
            SqlValue::Bool(partial),
        ];
        database
            .query_once(KEEP, &params)
            .await
            .map(|_| ())
            .map_err(|_| Unkept::Unavailable)
    }
}

/// The record of the signed-in caller a call is made for: a user's or a
/// service's, by the `id` its principal holds.
fn principal_of(ctx: &Ctx<'_>) -> Option<[u8; 16]> {
    let jadpo_value::Value::Record(principal) = &ctx.caller()?.value else {
        return None;
    };
    match crate::read::to_sql(principal.get("id")?, SqlType::Uuid) {
        Ok(SqlValue::Uuid(id)) => Some(id),
        _ => None,
    }
}
