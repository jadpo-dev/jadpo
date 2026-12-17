//! Fake OAuth grants in `jadpo dev` (area 17, "Fake OAuth grants"; area
//! 11, "In development and tests"; chunk K12b): `jadpo dev grants add
//! <connection> --owner <id>` keeps a fake grant for that record on a
//! connection whose credential is an OAuth grant, in the database a running
//! `jadpo dev` serves, so code calling the connection on its behalf runs
//! without connecting at the provider. Its access token is
//! `jadpo-fake-grant`, sealed with the grants' key as a real one is; it
//! never expires and has nothing to renew it, so it acts only with faked
//! calls: one let through to the provider is refused there, which ends it
//! as a revoked grant.
//!
//! ```text
//! ✓ Added a fake grant on calendar
//!   owner     00000000-0000-4000-8000-0000000000a1, a Member
//!   scopes    calendar.events calendar.readonly
//!   calls     faked only; one let through to the provider ends it
//!
//! ✓ grant added  calendar · 1 owner
//!
//! → jadpo calls  lists the calls made with it
//! ```

use jadpo_diag::{Diagnostic, nearest, rule};
use jadpo_interp::{Prepared, Program};
use jadpo_runtime::config::Variables;
use jadpo_term::{Block, Fact, Json, Outcome, Screen};

use crate::run::{Call, Reply};

const NEXT: &str = "Run `jadpo dev grants add <connection> --owner <id>`";

fn refused(headline: String, reason: &str, next: &str) -> Reply {
    Reply::failed(
        Diagnostic::new(&rule::CLI_DEV_ARGUMENTS, headline)
            .reason(reason)
            .next(next),
    )
}

/// `jadpo dev grants add <connection> --owner <id>`.
pub(crate) fn grants(call: &Call) -> Reply {
    match call.arguments.get(1).map(String::as_str) {
        Some("add") => {}
        Some(other) => {
            return refused(
                format!("`jadpo dev grants` has no `{other}`"),
                "`jadpo dev grants add` gives a record a fake OAuth grant in the database `jadpo dev` serves.",
                NEXT,
            );
        }
        None => {
            return refused(
                "`jadpo dev grants` needs `add`".to_string(),
                "`jadpo dev grants add` gives a record a fake OAuth grant in the database `jadpo dev` serves.",
                NEXT,
            );
        }
    }
    let Some(written) = call.arguments.get(2) else {
        return refused(
            "`jadpo dev grants add` needs a connection".to_string(),
            "A fake grant is for one connection whose credential is an OAuth grant, named as `app.jadpo` names it.",
            NEXT,
        );
    };
    if let Some(extra) = call.arguments.get(3) {
        return refused(
            format!("`jadpo dev grants add` takes one connection, not `{extra}` too"),
            "It adds one fake grant, on one connection.",
            NEXT,
        );
    }
    let Some(owner_written) = call.value("--owner") else {
        return refused(
            "`jadpo dev grants add` needs `--owner`".to_string(),
            "A grant belongs to one record of the connection's owner entity, named by its `id`.",
            &format!("Run `jadpo dev grants add {written} --owner <id>`"),
        );
    };
    let Some(owner) = jadpo_std::standard::storage::uuid_bytes(owner_written) else {
        return refused(
            format!("`{owner_written}` isn't an `id`"),
            "A grant's owner is named by its record's `id`, a UUID.",
            &format!("Run `jadpo dev grants add {written} --owner <id>`"),
        );
    };
    let cwd = call
        .cwd
        .clone()
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    let Some(root) = jadpo_db::find_root(&cwd) else {
        return crate::fmt::project_needed("dev grants add");
    };
    let loaded = jadpo_db::load(&root);
    if jadpo_check::check(&loaded.db, loaded.project)
        .iter()
        .any(jadpo_check::blocks_running)
    {
        return refused(
            "The project has errors".to_string(),
            "A grant is for a connection this version of the project declares, and it doesn't check.",
            "Run `jadpo check`, fix what it finds, then run this again",
        );
    }
    let program = Program::new(Prepared::checked(&loaded.db, loaded.project));
    let plan = program.runtime_plan();
    let grants = plan
        .routes
        .and_then(|routes| routes.identity.as_ref())
        .and_then(|identity| identity.grants.as_ref());
    let Some(grant) = grants.and_then(|grants| grants.connection(written)) else {
        let names: Vec<String> = grants
            .map(|grants| {
                grants
                    .connections
                    .iter()
                    .map(|grant| grant.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        let next = match nearest(written, names.iter().map(String::as_str)) {
            Some(near) => format!("Run `jadpo dev grants add {near} --owner {owner_written}`"),
            None if names.is_empty() => {
                "Give a connection `credential: OAuthGrant { ... }` in `app.jadpo`".to_string()
            }
            None => NEXT.to_string(),
        };
        return refused(
            format!("`{written}` isn't a connection whose credential is an OAuth grant"),
            &if names.is_empty() {
                "A fake grant is for a connection whose `credential:` is `OAuthGrant { ... }`, and this app has none.".to_string()
            } else {
                format!(
                    "A fake grant is for a connection whose `credential:` is `OAuthGrant {{ ... }}`: {}.",
                    crate::package::and_list(
                        &names
                            .iter()
                            .map(|name| format!("`{name}`"))
                            .collect::<Vec<_>>()
                    )
                )
            },
            &next,
        );
    };
    // The grants' key, read as `jadpo dev` reads it: the environment over
    // `.env.local`.
    let layered = match crate::config::Layered::new(&root, &call.environment) {
        Ok(layered) => layered,
        Err(problem) => return Reply::failed(*problem),
    };
    let variable = grants
        .and_then(|grants| grants.encryption_key)
        .and_then(|at| plan.config?.fields.get(at as usize))
        .map(|field| field.variable.clone());
    let Some(key) = variable.as_deref().and_then(|name| layered.variable(name)) else {
        return refused(
            "The grants' key has no value".to_string(),
            "A grant's tokens are sealed with `application { grants: { encryption_key: } }`'s setting, as `jadpo dev` reads it, and nothing sets it.",
            &format!(
                "Set {} in `.env.local`, as `jadpo dev` needs it too (human)",
                variable
                    .as_deref()
                    .map_or_else(|| "it".to_string(), |name| format!("`{name}`"))
            ),
        );
    };
    let address = match crate::schedules::url_of(call, &root, &loaded, &grant.store) {
        Ok(Some(address)) => address,
        Ok(None) => {
            return refused(
                format!("The database `{}` can't be found", grant.store),
                "The grant is kept in the database `jadpo dev` serves, and no variable, `--url` or running session gives its address.",
                "Run this beside `jadpo dev`, or add `--url postgresql://…`",
            );
        }
        Err(reply) => return reply,
    };
    let unreadable = |why: String| {
        refused(
            format!("The database `{}` couldn't be written", grant.store),
            &format!("Keeping the grant failed: {why}."),
            "Check `jadpo dev` is still running, then run this again",
        )
    };
    let now = crate::schedules::now(call);
    let host = jadpo_host_native::NativeHost::new();
    let mut random = |bytes: &mut [u8]| jadpo_runtime::Host::random(&host, bytes);
    let mut id = [0u8; 16];
    if !random(&mut id) {
        return unreadable("no randomness".to_string());
    }
    // A version 4 UUID.
    id[6] = (id[6] & 0x0f) | 0x40;
    id[8] = (id[8] & 0x3f) | 0x80;
    let Some((statement, params)) = jadpo_runtime::grant_calls::fake_row(
        &key,
        &grant.name,
        &grant.scopes,
        owner,
        id,
        now,
        &mut random,
    ) else {
        return unreadable("the token couldn't be sealed".to_string());
    };
    let runtime = match jadpo_host_native::Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => return unreadable(error.to_string()),
    };
    let database = match address.open() {
        Ok(database) => database,
        Err(error) => return unreadable(crate::schedules::store_error(&error)),
    };
    let kept = runtime.block_on(async {
        let mut transaction = jadpo_runtime::Database::begin(&database).await?;
        transaction.execute(statement, &params).await?;
        transaction.commit().await
    });
    if let Err(error) = kept {
        return unreadable(crate::schedules::store_error(&error));
    }
    let owner_text = jadpo_runtime::uuid_text(&owner);
    let scopes = grant.scopes.join(" ");
    let mut screen = Screen::new().with(Block::Status {
        outcome: Outcome::Success,
        text: format!("Added a fake grant on {}", grant.name),
        rows: vec![
            (
                "owner".to_string(),
                format!("{owner_text}, a {}", grant.owner),
            ),
            ("scopes".to_string(), scopes.clone()),
            (
                "calls".to_string(),
                "faked only; one let through to the provider ends it".to_string(),
            ),
        ],
    });
    screen.push(Block::summary(
        Outcome::Success,
        "grant added",
        vec![Fact::plain(grant.name.clone()), Fact::plain("1 owner")],
    ));
    screen.push(Block::hint("jadpo calls", "lists the calls made with it"));
    Reply::screen(
        screen,
        Json::object([
            ("connection", Json::from(grant.name.as_str())),
            ("owner", Json::from(owner_text.as_str())),
            ("entity", Json::from(grant.owner.as_str())),
            (
                "scopes",
                Json::array(grant.scopes.iter().map(|scope| Json::from(scope.as_str()))),
            ),
            ("fake", true.into()),
        ]),
    )
}
