//! `jadpo why` for anything but a schedule (area 17, "`jadpo why`: why the
//! language decided something"; chunk E0b): one decision the language made
//! for a request, an event, a delivery or a record, from what the compiler
//! knows, what `jadpo dev` kept (its timelines and its deliveries'
//! attempts, [`crate::trace`]) and the local database, saying so when it
//! doesn't know. Each answer ends with the `.jadpo` place that decided it.
//!
//! - `jadpo why <request id>`: policy concealing or refusing a record, a
//!   lifecycle hiding one, a route that needs signing in, the failures the
//!   app's own code raised, each display read a cache served, and the
//!   events it emitted.
//! - `--query <name>`: whether that query's read in the request came from
//!   a cache, and why or why not (area 6, "Where a read comes from").
//! - `jadpo why <event id>` (`evt_` and the last hex digits of its outbox
//!   id): the request that emitted it, and each subscriber that ran for it
//!   or why another didn't.
//! - `jadpo why <delivery id>` (its id's last 8 hex digits or more): each
//!   attempt and how it ended.
//! - `jadpo why <Entity> <id> --as <user>`: whether normal reads see the
//!   record (its lifecycle), and whether that user's grants let them read
//!   it, which grant lists were checked against which facts.
//!
//! A schedule's name is still [`crate::schedules::why`]'s. An id nothing
//! kept is `cli.why_arguments`, naming the nearest that is.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use jadpo_check::data::EntityModel;
use jadpo_check::events::SubscriberModel;
use jadpo_check::policy::{Access, ActionGrants, ActionWho, Effect, Grant, Membership};
use jadpo_diag::{Diagnostic, rule};
use jadpo_term::{Bit, Block, Screen, Token};
use serde_json::{Value, json};

use crate::run::{Call, Reply};

/// The version of the answer's document.
const SCHEMA_VERSION: u32 = 1;

/// The column a grant's or a lifecycle's facts start at.
const FACTS: usize = 28;

/// The column a subscriber's line says how it went at.
const RUNS: usize = 22;

// --- the answer ---------------------------------------------------------------

/// What `jadpo why` answers: its headline, then each decision under it.
#[derive(Clone, Debug, Default, PartialEq)]
struct Answer {
    headline: String,
    decisions: Vec<Decision>,
    /// The one command to run next, and why.
    hint: Option<(String, String)>,
}

/// One decision the language made, and where.
#[derive(Clone, Debug, Default, PartialEq)]
struct Decision {
    /// `concealment`, `lifecycle`, `policy`, `sign_in`, `failure`,
    /// `missing`, `cache`, `subscribers`, `delivery`, `event` or `nothing`.
    kind: &'static str,
    /// The answer in a sentence.
    said: Option<String>,
    checks: Vec<Check>,
    /// The column the checks' facts start at.
    column: usize,
    /// What follows from them.
    notes: Vec<String>,
    /// The `.jadpo` place that decided it, under its label.
    place: Option<(String, String)>,
}

/// One thing checked, and against which facts.
#[derive(Clone, Debug, Default, PartialEq)]
struct Check {
    label: String,
    facts: String,
    verdict: Option<Verdict>,
    /// Where it is written, at the end of its line.
    place: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    Match,
    NoMatch,
    /// What `jadpo why` can't tell from here.
    Unknown,
}

impl Verdict {
    /// Both holding: no match when either isn't one, else can't tell when
    /// either can't be told.
    fn both(self, other: Verdict) -> Verdict {
        match (self, other) {
            (Verdict::NoMatch, _) | (_, Verdict::NoMatch) => Verdict::NoMatch,
            (Verdict::Unknown, _) | (_, Verdict::Unknown) => Verdict::Unknown,
            _ => Verdict::Match,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Verdict::Match => "match",
            Verdict::NoMatch => "no match",
            Verdict::Unknown => "can't tell",
        }
    }
}

type Line = Vec<Bit>;

fn text(value: impl Into<String>) -> Bit {
    Bit::Text(value.into())
}

fn muted(value: impl Into<String>) -> Bit {
    Bit::Painted(Token::Muted, value.into())
}

impl Answer {
    fn lines(&self) -> Vec<Line> {
        let mut out = vec![vec![Bit::Bold(self.headline.clone())]];
        for decision in &self.decisions {
            if let Some(said) = &decision.said {
                out.push(vec![text("  "), text(said.clone())]);
            }
            for check in &decision.checks {
                let start = 2 + check.label.chars().count();
                let pad = decision.column.saturating_sub(start).max(3);
                let mut line = vec![
                    text("  "),
                    text(check.label.clone()),
                    text(" ".repeat(pad)),
                    text(check.facts.clone()),
                ];
                if let Some(verdict) = check.verdict {
                    let token = match verdict {
                        Verdict::Match => Token::Success,
                        Verdict::NoMatch => Token::Failure,
                        Verdict::Unknown => Token::Decision,
                    };
                    line.push(text("   "));
                    line.push(Bit::Painted(token, verdict.word().to_string()));
                }
                if let Some(place) = &check.place {
                    line.push(muted(format!("   {place}")));
                }
                out.push(line);
            }
            for note in &decision.notes {
                out.push(vec![text("  "), text(note.clone())]);
            }
            if let Some((label, place)) = &decision.place {
                let pad = 9usize.saturating_sub(label.chars().count()).max(2);
                out.push(vec![
                    text("  "),
                    muted(label.clone()),
                    text(" ".repeat(pad)),
                    text(place.clone()),
                ]);
            }
        }
        out
    }

    fn screen(&self) -> Screen {
        let mut screen = Screen::new().with(Block::Lines(self.lines()));
        if let Some((command, why)) = &self.hint {
            screen.push(Block::hint(command.clone(), why.clone()));
        }
        screen
    }

    fn data(&self, subject: &str) -> Value {
        let decisions: Vec<Value> = self
            .decisions
            .iter()
            .map(|decision| {
                json!({
                    "kind": decision.kind,
                    "answer": decision.said,
                    "checks": decision.checks.iter().map(|check| json!({
                        "label": check.label,
                        "facts": check.facts,
                        "verdict": check.verdict.map(Verdict::word),
                        "place": check.place,
                    })).collect::<Vec<_>>(),
                    "notes": decision.notes,
                    "place": decision.place.as_ref().map(|(label, at)| json!({
                        "label": label,
                        "at": at,
                    })),
                })
            })
            .collect();
        json!({
            "schemaVersion": SCHEMA_VERSION,
            "subject": subject,
            "headline": self.headline,
            "decisions": decisions,
        })
    }

    fn reply(&self, subject: &str) -> Reply {
        Reply::screen(
            self.screen(),
            crate::telemetry::to_json(&self.data(subject)),
        )
    }
}

fn arguments(headline: String, reason: String, next: String) -> Diagnostic {
    Diagnostic::new(&rule::CLI_WHY_ARGUMENTS, headline)
        .reason(reason)
        .next(next)
}

// --- what the compiler knows -------------------------------------------------

/// What the answers need of the project as it is now.
struct Known {
    access: std::sync::Arc<Access>,
    entities: Vec<EntityModel>,
    subscribers: Vec<std::sync::Arc<SubscriberModel>>,
    texts: BTreeMap<String, String>,
    /// Where each entity's effect lists are written, `file:line`.
    policy_places: BTreeMap<(String, &'static str), String>,
    /// Where each line under root `policy { actions: }` is written.
    action_places: BTreeMap<String, String>,
    /// The entity people sign in as.
    user: Option<String>,
    /// Each route's `run:` as written, by route.
    runs: BTreeMap<String, String>,
    /// Each setting's value now: the environment's or `.env.local`'s,
    /// else its `default:`, by name.
    settings: BTreeMap<String, String>,
    /// Each query's cache, by query name.
    caches: BTreeMap<String, jadpo_check::caches::QueryCache>,
    /// The entity each query reads, by query name.
    query_entities: BTreeMap<String, String>,
}

/// The line `byte` is on, from 1.
fn line_at(text: &str, byte: usize) -> usize {
    let end = byte.min(text.len());
    text.as_bytes()[..end]
        .iter()
        .filter(|b| **b == b'\n')
        .count()
        + 1
}

/// The first line from line `from` on whose trimmed text starts with
/// `start`: its number and what follows `start` on it.
fn line_from(text: &str, from: usize, start: &str) -> Option<(usize, String)> {
    text.lines()
        .enumerate()
        .skip(from.saturating_sub(1))
        .find_map(|(at, line)| {
            line.trim_start()
                .strip_prefix(start)
                .map(|rest| (at + 1, rest.trim().to_string()))
        })
}

impl Known {
    fn of(call: &Call, loaded: &jadpo_db::Loaded) -> Known {
        let db = &loaded.db;
        let project = loaded.project;
        let access = jadpo_check::policy::access(db, project).clone();
        let entities = jadpo_check::data::data_model(db, project).entities.clone();
        let texts = jadpo_db::source_texts(db, project);
        let mut policy_places = BTreeMap::new();
        for entity in &entities {
            let name = jadpo_check::lookups::Name::new(db, entity.name.clone());
            let Some(read) = jadpo_check::policy::policy_read(db, project, name) else {
                continue;
            };
            for (word, span) in &read.places {
                let Some(effect) = Effect::from_word(word) else {
                    continue;
                };
                let line = texts
                    .get(&span.path)
                    .map_or(1, |text| line_at(text, span.start as usize));
                policy_places.insert(
                    (entity.name.clone(), effect.word()),
                    format!("{}:{line}", span.path),
                );
            }
        }
        let root = jadpo_check::policy::root_read(db, project);
        let action_places = root
            .places
            .iter()
            .map(|(name, span)| {
                let line = texts
                    .get(&span.path)
                    .map_or(1, |text| line_at(text, span.start as usize));
                (name.clone(), format!("{}:{line}", span.path))
            })
            .collect();
        let user = jadpo_check::identity::identity(db, project)
            .variants
            .iter()
            .find(|variant| variant.kind == jadpo_std::http::PrincipalKind::User)
            .map(|variant| variant.entity.clone());
        let config = jadpo_check::config::config(db, project);
        let layered = crate::config::Layered::new(&loaded.root, &call.environment).ok();
        let settings = config
            .settings
            .iter()
            .filter(|setting| !setting.secret)
            .filter_map(|setting| {
                use jadpo_runtime::config::Variables;
                let value = layered
                    .as_ref()
                    .and_then(|layered| layered.variable(&setting.variable))
                    .or_else(|| setting.default.clone())?;
                Some((setting.name.clone(), value))
            })
            .collect();
        let caches = queries(&texts)
            .into_iter()
            .filter_map(|query| {
                let cache = jadpo_check::caches::query_cache(db, project, &query)?;
                Some((query, cache))
            })
            .collect();
        let query_entities = jadpo_check::data::queries::query_models(db, project)
            .queries
            .iter()
            .map(|query| (query.name.clone(), query.entity.clone()))
            .collect();
        Known {
            query_entities,
            access,
            entities,
            subscribers: jadpo_check::events::subscribers(db, project)
                .iter()
                .cloned()
                .collect(),
            runs: crate::trace::Known::of(db, project).runs,
            texts,
            policy_places,
            action_places,
            user,
            settings,
            caches,
        }
    }

    fn entity(&self, name: &str) -> Option<&EntityModel> {
        self.entities.iter().find(|entity| entity.name == name)
    }

    fn by_table(&self, table: &str) -> Option<&EntityModel> {
        self.entities.iter().find(|entity| entity.table == table)
    }

    /// The entity query `name` reads.
    fn query_entity(&self, name: &str) -> Option<&String> {
        self.query_entities.get(name)
    }

    /// Where query `name` is declared: its file and line.
    fn query_place(&self, name: &str) -> Option<(String, usize)> {
        let declared = format!("query {name}(");
        self.texts.iter().find_map(|(path, text)| {
            let (line, _) = line_from(text, 1, &declared)?;
            Some((path.clone(), line))
        })
    }

    /// Where a membership's `requires:` says what `role` needs: the role's
    /// line under it.
    fn requirement_place(&self, membership: &Membership, role: &str) -> Option<String> {
        let entity = self.entity(&membership.entity)?;
        let text = self.texts.get(&entity.path)?;
        let (requires, _) = line_from(text, 1, "requires:")?;
        let line = line_from(text, requires, &format!("{}.{role}:", membership.roles))
            .map_or(requires, |(line, _)| line);
        Some(format!("{}:{line}", entity.path))
    }

    /// Where a subscriber says what it listens for: its `on:` line.
    fn on_place(&self, subscriber: &SubscriberModel) -> String {
        let line = self
            .texts
            .get(&subscriber.path)
            .and_then(|text| line_from(text, subscriber.line as usize, "on:"))
            .map_or(subscriber.line as usize, |(line, _)| line);
        format!("{}:{line}", subscriber.path)
    }
}

/// The names of the queries `texts` declare.
fn queries(texts: &BTreeMap<String, String>) -> Vec<String> {
    let mut out = Vec::new();
    for text in texts.values() {
        for line in text.lines() {
            if let Some(rest) = line.trim_start().strip_prefix("query ") {
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                if !name.is_empty() {
                    out.push(name);
                }
            }
        }
    }
    out
}

// --- what the local database holds ------------------------------------------

/// A record as the local database holds it now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Found {
    id: String,
    /// Each field's value as a line shows it, by field name: an id, a
    /// time as `2026-10-11T08:02:00Z`, `none`.
    fields: BTreeMap<String, Option<String>>,
    /// Whether its lifecycle's `visible:` holds; `None` without one.
    visible: Option<bool>,
}

/// What `jadpo why` reads from the local database.
trait Records {
    /// The records of `entity` whose `id` starts with `id`.
    fn find(&self, entity: &EntityModel, id: &str) -> Result<Vec<Found>, String>;

    /// The roles `member` holds now in `membership`'s entity, each with
    /// the id of what it is held in (`None` across the application).
    fn roles(
        &self,
        membership: &Membership,
        entity: &EntityModel,
        member: &str,
    ) -> Result<Vec<(String, Option<String>)>, String>;

    /// Whether the record of `entity` with `id` meets a grant's `when:`
    /// now (chunk F6); `None` when it can't be told.
    fn holds(
        &self,
        entity: &EntityModel,
        id: &str,
        condition: &jadpo_sql::Condition,
    ) -> Result<Option<bool>, String>;
}

/// The local database: the one `--url` names, else each store's from its
/// connection's setting, else the one a running `jadpo dev` started.
struct Local<'a> {
    call: &'a Call,
    loaded: &'a jadpo_db::Loaded,
    now_ms: i64,
}

/// A statement's parameters, for a lifecycle's `visible:`.
struct Binding {
    params: Vec<jadpo_std::SqlValue>,
    now_ms: i64,
}

impl jadpo_sql::Bind for Binding {
    fn bind(&mut self, value: &jadpo_sql::Value, _ty: jadpo_std::read::SqlType) -> Option<String> {
        match value {
            jadpo_sql::Value::Now => {
                self.params.push(jadpo_std::SqlValue::Timestamp(
                    self.now_ms.saturating_mul(1000),
                ));
                Some(jadpo_sql::placeholder(self.params.len() - 1))
            }
            _ => None,
        }
    }

    fn stored(&mut self, value: jadpo_std::SqlValue) -> Option<String> {
        self.params.push(value);
        Some(jadpo_sql::placeholder(self.params.len() - 1))
    }
}

impl Local<'_> {
    fn rows(
        &self,
        store: &str,
        sql: &str,
        params: &[jadpo_std::SqlValue],
    ) -> Result<Vec<Vec<jadpo_std::SqlValue>>, String> {
        use jadpo_runtime::Database;
        let url = crate::schedules::url_of(self.call, &self.loaded.root, self.loaded, store)
            .map_err(|_| format!("the address of the database `{store}` can't be read"))?
            .ok_or_else(|| {
                format!("no address for the database `{store}`: start `jadpo dev`, or give `--url`")
            })?;
        let runtime = jadpo_host_native::Runtime::new().map_err(|error| error.to_string())?;
        let database = url
            .open()
            .map_err(|error| format!("the database `{store}` can't be reached ({error:?})"))?;
        runtime
            .block_on(database.query_once(sql, params))
            .map_err(|error| format!("the database `{store}` couldn't be read ({error:?})"))
    }

    /// `visible:` of `entity` as SQL, binding into `binding`.
    fn visible_sql(&self, entity: &EntityModel, binding: &mut Binding) -> Option<String> {
        let visible = entity.lifecycle.as_ref()?.visible.as_ref()?;
        jadpo_sql::condition(binding, entity, visible, false)
    }
}

/// A column's value as text, a time's as milliseconds since the epoch.
fn shown_column(field: &jadpo_check::data::FieldModel) -> Option<(String, bool)> {
    if field.compound.is_some() {
        return None;
    }
    let column = jadpo_sql::ident(&field.column);
    match field.sql_type.as_deref()? {
        ty if ty.starts_with("timestamptz") => Some((
            format!("(extract(epoch from {column}) * 1000)::bigint::text"),
            true,
        )),
        _ => Some((format!("{column}::text"), false)),
    }
}

fn sql_text(value: &jadpo_std::SqlValue) -> Option<String> {
    match value {
        jadpo_std::SqlValue::Text(text) => Some(text.clone()),
        jadpo_std::SqlValue::Bool(bool) => Some(bool.to_string()),
        _ => None,
    }
}

impl Records for Local<'_> {
    fn holds(
        &self,
        entity: &EntityModel,
        id: &str,
        condition: &jadpo_sql::Condition,
    ) -> Result<Option<bool>, String> {
        let store = entity
            .store
            .clone()
            .ok_or_else(|| format!("`{}` has no store", entity.name))?;
        let mut binding = Binding {
            params: vec![jadpo_std::SqlValue::Text(id.to_string())],
            now_ms: self.now_ms,
        };
        let Some(test) = jadpo_sql::condition(&mut binding, entity, condition, false) else {
            return Ok(None);
        };
        let sql = format!(
            "SELECT ({test}) FROM {} WHERE \"id\"::text = $1",
            jadpo_sql::ident(&entity.table)
        );
        let rows = self.rows(&store, &sql, &binding.params)?;
        Ok(match rows.first().and_then(|row| row.first()) {
            Some(jadpo_std::SqlValue::Bool(bool)) => Some(*bool),
            _ => None,
        })
    }

    fn find(&self, entity: &EntityModel, id: &str) -> Result<Vec<Found>, String> {
        let store = entity
            .store
            .clone()
            .ok_or_else(|| format!("`{}` has no store", entity.name))?;
        let mut binding = Binding {
            params: vec![jadpo_std::SqlValue::Text(format!(
                "{}%",
                id.to_ascii_lowercase()
            ))],
            now_ms: self.now_ms,
        };
        let visible = self
            .visible_sql(entity, &mut binding)
            .unwrap_or_else(|| "NULL".to_string());
        let shown: Vec<(&str, String, bool)> = entity
            .fields
            .iter()
            .filter_map(|field| {
                let (sql, instant) = shown_column(field)?;
                Some((field.name.as_str(), sql, instant))
            })
            .collect();
        let mut columns = vec!["\"id\"::text".to_string(), format!("({visible})")];
        columns.extend(shown.iter().map(|(_, sql, _)| sql.clone()));
        let sql = format!(
            "SELECT {} FROM {} WHERE \"id\"::text LIKE $1 ORDER BY \"id\" LIMIT 5",
            columns.join(", "),
            jadpo_sql::ident(&entity.table)
        );
        let rows = self.rows(&store, &sql, &binding.params)?;
        Ok(rows
            .iter()
            .map(|row| Found {
                id: row.first().and_then(sql_text).unwrap_or_default(),
                visible: match row.get(1) {
                    Some(jadpo_std::SqlValue::Bool(bool)) => Some(*bool),
                    _ => None,
                },
                fields: shown
                    .iter()
                    .enumerate()
                    .map(|(at, (name, _, instant))| {
                        let value = row.get(at + 2).and_then(sql_text).map(|value| {
                            match (*instant, value.parse::<i64>()) {
                                (true, Ok(ms)) => jadpo_std::format_instant(ms),
                                _ => value,
                            }
                        });
                        (name.to_string(), value)
                    })
                    .collect(),
            })
            .collect())
    }

    fn roles(
        &self,
        membership: &Membership,
        entity: &EntityModel,
        member: &str,
    ) -> Result<Vec<(String, Option<String>)>, String> {
        let store = entity
            .store
            .clone()
            .ok_or_else(|| format!("`{}` has no store", entity.name))?;
        let column = |name: &str| {
            jadpo_check::data::field(entity, name).map(|field| jadpo_sql::ident(&field.column))
        };
        let (Some(member_column), Some(role_column)) =
            (column(&membership.member), column(&membership.role))
        else {
            return Err(format!("`{}` can't be read", entity.name));
        };
        let scope = membership
            .scope
            .as_deref()
            .and_then(column)
            .map_or_else(|| "NULL".to_string(), |scope| format!("{scope}::text"));
        let mut binding = Binding {
            params: vec![jadpo_std::SqlValue::Text(member.to_string())],
            now_ms: self.now_ms,
        };
        let visible = self
            .visible_sql(entity, &mut binding)
            .map_or_else(String::new, |visible| format!(" AND ({visible})"));
        let sql = format!(
            "SELECT {role_column}::text, {scope} FROM {} WHERE {member_column}::text = $1{visible}",
            jadpo_sql::ident(&entity.table)
        );
        let rows = self.rows(&store, &sql, &binding.params)?;
        Ok(rows
            .iter()
            .map(|row| {
                (
                    row.first().and_then(sql_text).unwrap_or_default(),
                    row.get(1).and_then(sql_text),
                )
            })
            .collect())
    }
}

// --- reading ------------------------------------------------------------------

/// An id as a line shows it: `0192…a7` for a UUID.
fn short(id: &str) -> String {
    if id.len() == 36 && id.chars().filter(|c| *c == '-').count() == 4 {
        format!("{}…{}", &id[..4], &id[34..])
    } else {
        id.to_string()
    }
}

/// A record's id as a path shows it: `0192…`.
fn path_short(id: &str) -> String {
    crate::dev::shorten(id)
}

/// A request's id as `jadpo dev`'s line shows it: `req_9a40`.
fn request_short(id: &str) -> String {
    id.chars().take(8).collect()
}

/// An event's id: `evt_` and its outbox id's last 8 hex digits.
fn event_id(outbox: &str) -> String {
    let hex: String = outbox.chars().filter(|c| *c != '-').collect();
    format!("evt_{}", &hex[hex.len().saturating_sub(8)..])
}

/// A delivery's id as `jadpo deliveries` shows it: its last 8 hex digits.
fn delivery_digits(id: &str) -> String {
    let hex: String = id.chars().filter(|c| *c != '-').collect();
    hex[hex.len().saturating_sub(8)..].to_string()
}

/// An event's name: `TodoAdded` for `planning.TodoAdded`.
fn event_name(name: &str) -> &str {
    let name = name.rsplit_once(' ').map_or(name, |(_, name)| name);
    name.rsplit('.').next().unwrap_or(name)
}

/// A key's name, without its kind: `planning.TodoAdded`.
fn bare(key: &str) -> &str {
    key.split_once(' ').map_or(key, |(_, name)| name)
}

/// The domain a key's name is in: `planning` for `subscriber
/// planning.read_added`.
fn domain_of(key: &str) -> &str {
    let name = key.rsplit_once(' ').map_or(key, |(_, name)| name);
    name.split('.').next().unwrap_or(name)
}

/// A span of time as a line says it: `14 s`, `3 min`.
fn duration(ms: i64) -> String {
    match ms {
        ..1_000 => format!("{} ms", ms.max(0)),
        1_000..120_000 => format!("{} s", ms / 1_000),
        120_000..7_200_000 => format!("{} min", ms / 60_000),
        _ => format!("{} h", ms / 3_600_000),
    }
}

/// A `Duration` as a setting's variable writes it, in milliseconds: `30d`,
/// `12h`, `1h30m`.
fn duration_ms(text: &str) -> Option<i64> {
    let mut total: i64 = 0;
    let mut digits = String::new();
    let mut chars = text.trim().chars().peekable();
    let mut any = false;
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        let mut unit = c.to_string();
        if c == 'm' && chars.peek() == Some(&'s') {
            unit.push(chars.next()?);
        }
        let number: i64 = digits.parse().ok()?;
        digits.clear();
        let scale = match unit.as_str() {
            "ms" => 1,
            "s" => 1_000,
            "m" => 60_000,
            "h" => 3_600_000,
            "d" => 86_400_000,
            "w" => 7 * 86_400_000,
            _ => return None,
        };
        total = total.checked_add(number.checked_mul(scale)?)?;
        any = true;
    }
    (any && digits.is_empty()).then_some(total)
}

/// A time as written, `2026-10-11T08:02:00Z`, in milliseconds.
fn instant_ms(text: &str) -> Option<i64> {
    let (date, clock) = text.trim_end_matches('Z').split_once('T')?;
    let mut parts = date.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: i64 = parts.next()?.parse().ok()?;
    let day: i64 = parts.next()?.parse().ok()?;
    let mut clock_parts = clock.split(':');
    let hours: i64 = clock_parts.next()?.parse().ok()?;
    let minutes: i64 = clock_parts.next()?.parse().ok()?;
    let seconds: f64 = clock_parts.next().unwrap_or("0").parse().ok()?;
    // Days from the civil date (Howard Hinnant's algorithm).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400_000 + (hours * 3_600 + minutes * 60) * 1_000 + (seconds * 1_000.0) as i64)
}

/// The kept documents of `file`, oldest first.
fn kept(root: &Path, file: &str) -> Vec<Value> {
    std::fs::read_to_string(root.join(file))
        .map(|text| {
            text.lines()
                .filter_map(|line| serde_json::from_str(line).ok())
                .collect()
        })
        .unwrap_or_default()
}

/// Of `candidates`, the one sharing the longest start with `id`, the
/// newest (last) when several do or none shares more than `prefix`.
fn nearest(id: &str, candidates: &[String], prefix: usize) -> Option<String> {
    let common = |other: &str| {
        id.chars()
            .zip(other.chars())
            .take_while(|(a, b)| a == b)
            .count()
    };
    let best = candidates.iter().map(|c| common(c)).max()?;
    if best <= prefix {
        return candidates.last().cloned();
    }
    candidates.iter().rev().find(|c| common(c) == best).cloned()
}

/// Who a request ran as.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Caller {
    Signed {
        kind: String,
        id: String,
        /// How they signed in, when it was kept: what a role's
        /// `requires:` is judged against (chunk E3).
        how: Option<SignedIn>,
    },
    Nobody,
}

/// How a caller signed in (area 8, "How a session started").
#[derive(Clone, Debug, PartialEq, Eq)]
struct SignedIn {
    /// The `SignInMethod` their session recorded, by name; `None` for one
    /// `sessions.start` or `sessions.issue_token` started.
    method: Option<String>,
    multi_factor: bool,
    /// Taken as `jadpo call --as` and a test's `as:` take it, rather than
    /// kept: `--as` on a record.
    assumed: bool,
}

impl SignedIn {
    /// How `--as` signs a user in: by magic link, with one factor, as
    /// `jadpo call --as` and a test's `as:` do.
    fn assumed() -> SignedIn {
        SignedIn {
            method: Some(jadpo_std::SignInMethod::MagicLink.name().to_string()),
            multi_factor: false,
            assumed: true,
        }
    }

    /// In words: `by magic link`, `through google with a second factor`.
    fn said(&self) -> String {
        let way = match self.method.as_deref() {
            Some("magic_link") => "by magic link".to_string(),
            Some("passkey") => "by passkey".to_string(),
            Some("external_token") => "with an external token".to_string(),
            Some(provider) => format!("through {provider}"),
            None => "in a way their session didn't record".to_string(),
        };
        if self.multi_factor {
            format!("{way} with a second factor")
        } else {
            way
        }
    }

    /// Whether it meets `requirement`, as the runtime judges a role's
    /// requirement on every request (area 9, "Roles that need a way in").
    fn meets(&self, requirement: &jadpo_check::policy::requires::Requirement) -> bool {
        let way = match (&requirement.sign_in, &self.method) {
            (None, _) => true,
            (Some(ways), Some(method)) => ways.iter().any(|way| way == method),
            (Some(_), None) => false,
        };
        way && (!requirement.multi_factor || self.multi_factor)
    }
}

impl Caller {
    fn of(document: &Value) -> Caller {
        match document["caller"].as_str().and_then(|c| c.split_once(' ')) {
            // A caller signed in by a token is keyed by its id quoted.
            Some((kind, id)) => Caller::Signed {
                kind: kind.to_string(),
                id: id.trim_matches('"').to_string(),
                // A timeline kept before chunk E3 says nothing of it.
                how: document["strength"].as_str().map(|strength| SignedIn {
                    method: document["signIn"].as_str().map(str::to_string),
                    multi_factor: strength == "multi_factor",
                    assumed: false,
                }),
            },
            None => Caller::Nobody,
        }
    }

    /// A user `--as` names, signed in as `jadpo call --as` signs them in.
    fn user_as(id: String) -> Caller {
        Caller::Signed {
            kind: "user".to_string(),
            id,
            how: Some(SignedIn::assumed()),
        }
    }

    fn said(&self) -> String {
        match self {
            Caller::Signed { kind, id, .. } => format!("caller is {kind} {}", short(id)),
            Caller::Nobody => "caller isn't signed in".to_string(),
        }
    }

    fn user(&self) -> Option<&str> {
        match self {
            Caller::Signed { kind, id, .. } if kind == "user" => Some(id),
            _ => None,
        }
    }

    fn how(&self) -> Option<&SignedIn> {
        match self {
            Caller::Signed { how, .. } => how.as_ref(),
            Caller::Nobody => None,
        }
    }
}

// --- policy -------------------------------------------------------------------

struct Policy<'a> {
    known: &'a Known,
    records: &'a dyn Records,
}

/// Heads `checks`, one for each entry of a list, with the list as
/// written (`header`): its one entry's label becomes it, or a line of its
/// own says any entry will do. What the list decides: whether any entry
/// lets the caller in.
fn headed(header: String, checks: &mut Vec<Check>) -> Verdict {
    let overall = if checks.iter().any(|c| c.verdict == Some(Verdict::Match)) {
        Verdict::Match
    } else if checks.iter().any(|c| c.verdict == Some(Verdict::Unknown)) {
        Verdict::Unknown
    } else {
        Verdict::NoMatch
    };
    match checks.as_mut_slice() {
        [] => checks.push(Check {
            label: header,
            facts: "the list names nobody".to_string(),
            verdict: Some(Verdict::NoMatch),
            place: None,
        }),
        [one] => one.label = header,
        _ => checks.insert(
            0,
            Check {
                label: header,
                facts: "anyone it names lets the caller in".to_string(),
                verdict: Some(overall),
                place: None,
            },
        ),
    }
    overall
}

impl Policy<'_> {
    /// Each grant of `effect` on `entity`, checked against `row` and
    /// `caller`: the checks, and whether any let the caller in.
    fn checks(
        &self,
        entity: &EntityModel,
        effect: Effect,
        row: Option<&Found>,
        caller: &Caller,
    ) -> (Vec<Check>, Verdict) {
        let Some(policy) = self.known.access.entity(&entity.name) else {
            return (Vec::new(), Verdict::NoMatch);
        };
        let list = policy.lists.get(&effect).cloned().unwrap_or_default();
        let header = format!("{}: [{}]", effect.word(), list.written.join(", "));
        let mut checks: Vec<Check> = list
            .grants
            .iter()
            .zip(&list.written)
            .map(|(grant, written)| {
                let (facts, verdict, place) = self.grant(entity, grant, row, caller);
                Check {
                    label: written.clone(),
                    facts,
                    verdict: Some(verdict),
                    place,
                }
            })
            .collect();
        let overall = headed(header, &mut checks);
        // Grants are limited to the caller's tenants (area 9, "Tenancy").
        let mut overall = overall;
        if let (Some(tenancy), Some(row)) = (&policy.tenancy, row) {
            let check = self.tenancy(tenancy, row, caller);
            if check.verdict != Some(Verdict::Match) && overall == Verdict::Match {
                overall = check.verdict.unwrap_or(Verdict::Unknown);
            }
            checks.push(check);
        }
        (checks, overall)
    }

    /// One grant checked against `row` and `caller`: the facts, the
    /// verdict, and the place that decided it when it isn't the list's own
    /// (a role's `requires:`).
    fn grant(
        &self,
        entity: &EntityModel,
        grant: &Grant,
        row: Option<&Found>,
        caller: &Caller,
    ) -> (String, Verdict, Option<String>) {
        match grant {
            Grant::When {
                grant,
                condition,
                test,
                ..
            } => {
                let (facts, verdict, place) = self.grant(entity, grant, row, caller);
                let Some(row) = row else {
                    return (
                        format!("{facts}; the record isn't kept, so `{test}` can't be tested"),
                        verdict.both(Verdict::Unknown),
                        place,
                    );
                };
                let (said, held) = match self.records.holds(entity, &row.id, condition) {
                    Ok(Some(true)) => (format!("`{test}` holds"), Verdict::Match),
                    Ok(Some(false)) => (format!("`{test}` doesn't hold"), Verdict::NoMatch),
                    _ => (format!("`{test}` can't be tested"), Verdict::Unknown),
                };
                (format!("{facts}; {said}"), verdict.both(held), place)
            }
            Grant::Through {
                entity: far,
                effect,
                hop,
            } => self.through(far, *effect, hop, row, caller),
            Grant::Public => ("anyone, signed in or not".to_string(), Verdict::Match, None),
            Grant::Signed => {
                let verdict = match caller {
                    Caller::Signed { .. } => Verdict::Match,
                    Caller::Nobody => Verdict::NoMatch,
                };
                (caller.said(), verdict, None)
            }
            Grant::System => (
                format!("background work only; {}", caller.said()),
                Verdict::NoMatch,
                None,
            ),
            Grant::Caller { field, kind } => {
                let Some(row) = row else {
                    return (
                        format!("the record isn't kept, so its {field} can't be read"),
                        Verdict::Unknown,
                        None,
                    );
                };
                let value = row.fields.get(field).cloned().flatten();
                let kind = kind.name();
                let held = match &value {
                    Some(value) => format!("{field} is {kind} {}", short(value)),
                    None => format!("{field} is none"),
                };
                let verdict = match (caller, &value) {
                    (Caller::Signed { kind: of, id, .. }, Some(value))
                        if of == kind && id == value =>
                    {
                        Verdict::Match
                    }
                    _ => Verdict::NoMatch,
                };
                (format!("{held}; {}", caller.said()), verdict, None)
            }
            Grant::Role {
                membership,
                role,
                via,
            } => self.role(membership, role, via.as_deref(), row, caller),
        }
    }

    /// Another record's grant (chunk F6): through a reference, that
    /// record's own list checked in turn; through a link entity, which
    /// records it joins isn't read here.
    fn through(
        &self,
        far: &str,
        effect: Effect,
        hop: &jadpo_check::policy::Hop,
        row: Option<&Found>,
        caller: &Caller,
    ) -> (String, Verdict, Option<String>) {
        let word = effect.word();
        let jadpo_check::policy::Hop::Reference(via) = hop else {
            return (
                format!(
                    "whoever may {word} a {far} it is joined to; `jadpo why` doesn't follow links, so ask it about that {far}"
                ),
                Verdict::Unknown,
                None,
            );
        };
        let Some(row) = row else {
            return (
                format!("the record isn't kept, so its {via} can't be read"),
                Verdict::Unknown,
                None,
            );
        };
        let Some(id) = row.fields.get(via).cloned().flatten() else {
            return (format!("{via} is none"), Verdict::NoMatch, None);
        };
        let Some(model) = self.known.entity(far) else {
            return (
                format!("{via} is {far} {}", short(&id)),
                Verdict::Unknown,
                None,
            );
        };
        let found = match self.records.find(model, &id) {
            Ok(found) => found,
            Err(_) => {
                return (
                    format!("{via} is {far} {}, which can't be read", short(&id)),
                    Verdict::Unknown,
                    None,
                );
            }
        };
        let Some(record) = found.into_iter().find(|record| record.id == id) else {
            return (
                format!("{via} is {far} {}, which isn't there", short(&id)),
                Verdict::NoMatch,
                None,
            );
        };
        let (_, verdict) = self.checks(model, effect, Some(&record), caller);
        let said = match verdict {
            Verdict::Match => format!("the caller may {word} it"),
            Verdict::NoMatch => format!("the caller may not {word} it"),
            Verdict::Unknown => format!("whether the caller may {word} it can't be told"),
        };
        (
            format!("{via} is {far} {}; {said}", short(&id)),
            verdict,
            None,
        )
    }

    fn role(
        &self,
        membership: &str,
        role: &str,
        via: Option<&str>,
        row: Option<&Found>,
        caller: &Caller,
    ) -> (String, Verdict, Option<String>) {
        let (Some(model), Some(held_in)) = (
            self.known.access.membership(membership),
            self.known.entity(membership),
        ) else {
            return (
                format!("`{membership}` can't be read"),
                Verdict::Unknown,
                None,
            );
        };
        let Some(member) = caller.user() else {
            return (
                format!("{}, so holds no role", caller.said()),
                Verdict::NoMatch,
                None,
            );
        };
        let scope = match (via, row) {
            (None, _) => None,
            (Some(via), Some(row)) => match row.fields.get(via).cloned().flatten() {
                Some(scope) => Some(scope),
                None if via == "id" => Some(row.id.clone()),
                None => {
                    return (
                        format!("{via} is none, so no role applies"),
                        Verdict::NoMatch,
                        None,
                    );
                }
            },
            (Some(_), None) => {
                return (
                    "the record isn't kept, so where the role is held can't be read".to_string(),
                    Verdict::Unknown,
                    None,
                );
            }
        };
        let held = match self.records.roles(model, held_in, member) {
            Ok(held) => held,
            Err(why) => {
                return (
                    format!("jadpo why couldn't read roles: {why}"),
                    Verdict::Unknown,
                    None,
                );
            }
        };
        let place = match (&scope, &model.scope_entity) {
            (Some(scope), Some(entity)) => {
                format!(" in {} {}", entity.to_lowercase(), short(scope))
            }
            _ => String::new(),
        };
        let here: Vec<&str> = held
            .iter()
            .filter(|(_, at)| scope.is_none() || at.as_deref() == scope.as_deref())
            .map(|(role, _)| role.as_str())
            .collect();
        let holds = if here.is_empty() {
            format!("caller holds no {} role{place}", model.roles)
        } else {
            format!("caller holds {}{place}", here.join(", "))
        };
        if !here.contains(&role) {
            return (holds, Verdict::NoMatch, None);
        }
        // A role that needs a way in counts only for a caller who signed
        // in that way (area 9, "Roles that need a way in"; chunk E3).
        let Some(requirement) = model.requirement(role) else {
            return (holds, Verdict::Match, None);
        };
        let decided = self.known.requirement_place(model, role);
        let needs = requirement.describe();
        match caller.how() {
            None => (
                format!(
                    "{holds}; {role} counts only {needs}, and how the caller signed in wasn't kept"
                ),
                Verdict::Unknown,
                decided,
            ),
            Some(how) => {
                let signed = match how.assumed {
                    true => format!("--as signs in {}", how.said()),
                    false => format!("signed in {}", how.said()),
                };
                if how.meets(requirement) {
                    (format!("{holds}, {signed}"), Verdict::Match, decided)
                } else {
                    (
                        format!("{holds}, {signed}; {role} counts only {needs}"),
                        Verdict::NoMatch,
                        decided,
                    )
                }
            }
        }
    }

    fn tenancy(
        &self,
        tenancy: &jadpo_check::policy::Tenancy,
        row: &Found,
        caller: &Caller,
    ) -> Check {
        let tenant = if tenancy.via == "id" {
            Some(row.id.clone())
        } else {
            row.fields.get(&tenancy.via).cloned().flatten()
        };
        let label = "tenant".to_string();
        let Some(tenant) = tenant else {
            return Check {
                label,
                facts: format!("{} is none", tenancy.via),
                verdict: Some(Verdict::NoMatch),
                place: None,
            };
        };
        let said = format!(
            "{} is {} {}",
            tenancy.via,
            tenancy.entity.to_lowercase(),
            short(&tenant)
        );
        let Some(member) = caller.user() else {
            return Check {
                label,
                facts: format!("{said}; {}", caller.said()),
                verdict: Some(Verdict::NoMatch),
                place: None,
            };
        };
        let memberships: Vec<&Membership> = self
            .known
            .access
            .memberships
            .iter()
            .filter(|m| m.scope_entity.as_deref() == Some(tenancy.entity.as_str()))
            .collect();
        let mut verdict = Verdict::NoMatch;
        for membership in memberships {
            let Some(entity) = self.known.entity(&membership.entity) else {
                continue;
            };
            match self.records.roles(membership, entity, member) {
                Ok(held) if held.iter().any(|(_, at)| at.as_deref() == Some(&tenant)) => {
                    verdict = Verdict::Match;
                }
                Ok(_) => {}
                Err(_) => verdict = Verdict::Unknown,
            }
        }
        let holds = match verdict {
            Verdict::Match => "caller holds a membership there",
            Verdict::NoMatch => "caller holds no membership there",
            Verdict::Unknown => "jadpo why couldn't read the caller's memberships",
        };
        Check {
            label,
            facts: format!("{said}; {holds}"),
            verdict: Some(verdict),
            place: None,
        }
    }

    /// The line under root `policy { actions: }` of the action whose own
    /// body wrote `entity`'s record `row`, each entry checked on it (area
    /// 9, "Permissions on actions"): the listed people replace the
    /// entity's grants there. Tenancy still applies.
    fn line_on(
        &self,
        line: &ActionGrants,
        entity: &EntityModel,
        row: Option<&Found>,
        caller: &Caller,
    ) -> (Vec<Check>, Verdict) {
        let memberships = &self.known.access.memberships;
        let mut checks: Vec<Check> = line
            .who
            .iter()
            .zip(&line.written_who)
            .map(|(who, written)| {
                let one = ActionGrants {
                    who: vec![who.clone()],
                    ..line.clone()
                };
                let (facts, verdict, place) = match one.on(entity, memberships).first() {
                    Some(grant) => self.grant(entity, grant, row, caller),
                    None => (
                        match who {
                            ActionWho::Field {
                                entity: holder,
                                field,
                                ..
                            } => format!(
                                "a {holder}'s {field}, which lets nobody in on a {}",
                                entity.name
                            ),
                            ActionWho::Role { membership, .. } => format!(
                                "held in a {}, which a {} doesn't refer to once",
                                self.known
                                    .access
                                    .membership(membership)
                                    .and_then(|m| m.scope_entity.clone())
                                    .unwrap_or_default(),
                                entity.name
                            ),
                            _ => "it lets nobody in here".to_string(),
                        },
                        Verdict::NoMatch,
                        None,
                    ),
                };
                Check {
                    label: written.clone(),
                    facts,
                    verdict: Some(verdict),
                    place,
                }
            })
            .collect();
        let header = format!("{}: [{}]", line.written, line.written_who.join(", "));
        let mut overall = headed(header, &mut checks);
        let tenancy = self
            .known
            .access
            .entity(&entity.name)
            .and_then(|policy| policy.tenancy.as_ref());
        if let (Some(tenancy), Some(row)) = (tenancy, row) {
            let check = self.tenancy(tenancy, row, caller);
            if check.verdict != Some(Verdict::Match) && overall == Verdict::Match {
                overall = check.verdict.unwrap_or(Verdict::Unknown);
            }
            checks.push(check);
        }
        (checks, overall)
    }

    /// The line under root `policy { actions: }` of an action or a query,
    /// each entry checked as it starts (area 9, "Lines that depend on a
    /// record"): a user field or a role held in a record lets nobody in
    /// there, since only a record the action itself changes could name
    /// them, so only anyone, anyone signed in and a role held across the
    /// whole application are left.
    fn line_at_start(
        &self,
        line: &ActionGrants,
        caller: &Caller,
        query: bool,
    ) -> (Vec<Check>, Verdict) {
        let what = match query {
            true => "a query".to_string(),
            false => format!("`{}`", line.action),
        };
        let mut checks: Vec<Check> = line
            .who
            .iter()
            .zip(&line.written_who)
            .map(|(who, written)| {
                let (facts, verdict, place) = match who {
                    ActionWho::Public => self.grant_free(&Grant::Public, caller),
                    ActionWho::Signed => self.grant_free(&Grant::Signed, caller),
                    ActionWho::System => self.grant_free(&Grant::System, caller),
                    ActionWho::Field { entity, field, .. } => (
                        format!(
                            "a {entity}'s {field}, and {what} changes no {entity} itself, so it lets nobody in as it starts"
                        ),
                        Verdict::NoMatch,
                        None,
                    ),
                    ActionWho::Role { membership, role } => {
                        match self
                            .known
                            .access
                            .membership(membership)
                            .and_then(|m| m.scope_entity.clone())
                        {
                            // A role held across the whole application.
                            None => self.role(membership, role, None, None, caller),
                            Some(scope) => (
                                format!(
                                    "held in a {scope}, and {what} changes no record held in one, so it lets nobody in as it starts"
                                ),
                                Verdict::NoMatch,
                                None,
                            ),
                        }
                    }
                };
                Check {
                    label: written.clone(),
                    facts,
                    verdict: Some(verdict),
                    place,
                }
            })
            .collect();
        let header = format!("{}: [{}]", line.written, line.written_who.join(", "));
        let overall = headed(header, &mut checks);
        (checks, overall)
    }

    /// A grant that reads no record: anyone, anyone signed in, or the
    /// system.
    fn grant_free(&self, grant: &Grant, caller: &Caller) -> (String, Verdict, Option<String>) {
        match grant {
            Grant::Public => ("anyone, signed in or not".to_string(), Verdict::Match, None),
            Grant::Signed => (
                caller.said(),
                match caller {
                    Caller::Signed { .. } => Verdict::Match,
                    Caller::Nobody => Verdict::NoMatch,
                },
                None,
            ),
            _ => (
                format!("background work only; {}", caller.said()),
                Verdict::NoMatch,
                None,
            ),
        }
    }

    fn place(&self, entity: &EntityModel, effect: Effect) -> Option<(String, String)> {
        let at = self
            .known
            .policy_places
            .get(&(entity.name.clone(), effect.word()))
            .cloned()
            .unwrap_or_else(|| entity.path.clone());
        Some(("policy".to_string(), at))
    }
}

// --- lifecycle ----------------------------------------------------------------

/// Why normal reads don't see `row`: its lifecycle's `visible:` against
/// its fields, and when it is purged.
fn lifecycle(known: &Known, entity: &EntityModel, row: &Found) -> Decision {
    let text = known.texts.get(&entity.path);
    let visible = text.and_then(|text| line_from(text, 1, "visible:"));
    let written = visible.as_ref().map_or_else(
        || "its condition".to_string(),
        |(_, written)| strip_comment(written),
    );
    let mut fields = Vec::new();
    if let Some(condition) = entity.lifecycle.as_ref().and_then(|l| l.visible.as_ref()) {
        fields_of(condition, &mut fields);
    }
    let facts: Vec<String> = fields
        .iter()
        .map(|field| match row.fields.get(field).cloned().flatten() {
            Some(value) => format!("{field} is {value}"),
            None => format!("{field} is none"),
        })
        .collect();
    let mut notes = Vec::new();
    if let Some(purge) = entity.lifecycle.as_ref().and_then(|l| l.purge.as_ref()) {
        let (written, after) = match &purge.setting {
            Some(setting) => match known.settings.get(setting) {
                Some(value) => (format!("config.{setting} ({value})"), duration_ms(value)),
                None => (format!("config.{setting}"), None),
            },
            None => (purge.after_written.clone(), i64::try_from(purge.after).ok()),
        };
        let since = row
            .fields
            .get(&purge.since)
            .cloned()
            .flatten()
            .and_then(|since| instant_ms(&since));
        let on = match (since, after) {
            (Some(since), Some(after)) => {
                let day = (since + after).div_euclid(86_400_000);
                format!(
                    ", on {}",
                    jadpo_std::format_date(i32::try_from(day).unwrap_or(0))
                )
            }
            _ => String::new(),
        };
        notes.push(format!("purged after {written}{on}"));
    }
    let line = visible.map_or(1, |(line, _)| line);
    Decision {
        kind: "lifecycle",
        said: None,
        checks: vec![Check {
            label: format!("lifecycle visible: {written}"),
            facts: facts.join("; "),
            verdict: None,
            place: None,
        }],
        column: FACTS,
        notes,
        place: Some(("lifecycle".to_string(), format!("{}:{line}", entity.path))),
    }
}

fn strip_comment(text: &str) -> String {
    text.split("//").next().unwrap_or(text).trim().to_string()
}

/// The fields `condition` reads, in order, once each.
fn fields_of(condition: &jadpo_sql::Condition, out: &mut Vec<String>) {
    use jadpo_sql::Condition;
    let mut push = |field: &str| {
        if !out.iter().any(|seen| seen == field) {
            out.push(field.to_string());
        }
    };
    match condition {
        Condition::Compare { field, .. }
        | Condition::IsNone { field, .. }
        | Condition::In { field, .. } => push(field),
        Condition::Call { call, .. } => push(&call.field),
        Condition::And(all) | Condition::Or(all) => {
            for one in all {
                fields_of(one, out);
            }
        }
        Condition::Not(inner) => fields_of(inner, out),
        Condition::Present { condition, .. } => fields_of(condition, out),
        Condition::Matches(_) | Condition::Related(_) => {}
    }
}

// --- the forms ----------------------------------------------------------------

/// What every form reads.
struct Kept<'a> {
    known: &'a Known,
    records: &'a dyn Records,
    requests: &'a [Value],
    deliveries: &'a [Value],
}

/// The table a statement reads or changes.
fn table_in(sql: &str) -> Option<String> {
    for word in ["FROM \"", "UPDATE \"", "INTO \""] {
        if let Some((_, rest)) = sql.split_once(word) {
            return rest.split('"').next().map(str::to_string);
        }
    }
    None
}

fn spans(document: &Value) -> &[Value] {
    document["spans"].as_array().map_or(&[], Vec::as_slice)
}

/// Whether a request's writes committed.
fn committed(document: &Value) -> &'static str {
    let transactions = document["transactions"].as_array();
    let wrote = |committed: bool| {
        transactions
            .into_iter()
            .flatten()
            .any(|end| end["wrote"] == true && end["committed"] == committed)
    };
    if wrote(true) {
        "committed"
    } else if wrote(false) {
        "rolled back"
    } else {
        "wrote nothing"
    }
}

/// The action a request's route ran.
fn action_of(document: &Value) -> Option<&str> {
    spans(document)
        .iter()
        .find(|span| span["kind"] == "action" && span["parent"].is_null())
        .and_then(|span| span["name"].as_str())
}

/// A cache's query as the timeline keeps it: `todos_for_owner` from
/// `query planning.todos_for_owner`; a record cache's by the route's
/// `run:`.
fn cache_query(known: &Known, document: &Value, key: &str) -> String {
    if let Some(name) = key.strip_prefix("query ") {
        return name.rsplit('.').next().unwrap_or(name).to_string();
    }
    document["route"]
        .as_str()
        .and_then(|route| known.runs.get(route))
        .map(|run| {
            run.chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '.')
                .collect()
        })
        .unwrap_or_else(|| key.to_string())
}

/// What decided a write's or a read's grants, and where.
struct Decided {
    checks: Vec<Check>,
    notes: Vec<String>,
    place: Option<(String, String)>,
    /// The listed action whose line decided it.
    action: Option<String>,
}

/// `a` or `an`, for an entity's name.
fn article(name: &str) -> &'static str {
    match name.chars().next() {
        Some('A' | 'E' | 'I' | 'O' | 'U') => "an",
        _ => "a",
    }
}

/// The action whose own body ran `span`: the innermost action it ran
/// inside.
fn owning_action<'d>(document: &'d Value, span: &Value) -> Option<&'d str> {
    let all = spans(document);
    let mut at = span["parent"].as_u64();
    // A span's parent started before it, so this ends; the bound is for a
    // document that says otherwise.
    for _ in 0..all.len() {
        let parent = all.get(usize::try_from(at?).ok()?)?;
        if parent["kind"] == "action" {
            return parent["name"].as_str();
        }
        at = parent["parent"].as_u64();
    }
    None
}

impl Kept<'_> {
    fn policy(&self) -> Policy<'_> {
        Policy {
            known: self.known,
            records: self.records,
        }
    }

    /// The request `id` starts.
    fn request(&self, id: &str) -> Result<&Value, Box<Diagnostic>> {
        let matching: Vec<&Value> = self
            .requests
            .iter()
            .filter(|document| {
                document["requestId"]
                    .as_str()
                    .is_some_and(|request| request.starts_with(id))
            })
            .collect();
        let ids: BTreeSet<&str> = matching
            .iter()
            .filter_map(|document| document["requestId"].as_str())
            .collect();
        match matching.as_slice() {
            [] => {
                let all: Vec<String> = self
                    .requests
                    .iter()
                    .filter_map(|document| document["requestId"].as_str().map(str::to_string))
                    .collect();
                Err(Box::new(match nearest(id, &all, 4) {
                    Some(near) => arguments(
                        format!("No request `{id}` is kept"),
                        format!(
                            "`jadpo dev` keeps the last {} requests' timelines, and none has this id. The nearest is `{}`.",
                            crate::trace::KEPT,
                            request_short(&near)
                        ),
                        format!("Run `jadpo why {}`", request_short(&near)),
                    ),
                    None => arguments(
                        format!("No request `{id}` is kept"),
                        "`jadpo dev` keeps the last 500 requests' timelines, and holds none yet."
                            .to_string(),
                        "Run `jadpo dev`, send it a request, and use the id its line shows"
                            .to_string(),
                    ),
                }))
            }
            [.., last] if ids.len() == 1 => Ok(last),
            _ => Err(Box::new(arguments(
                format!("`{id}` starts {} requests' ids", ids.len()),
                format!(
                    "It could be {}.",
                    crate::run::either(&crate::run::quoted(ids.iter()))
                ),
                "Give more of the id".to_string(),
            ))),
        }
    }

    fn headline(document: &Value) -> String {
        // A call `jadpo call` ran (chunk E0d), by what it ran.
        let what = match document["call"]["name"].as_str() {
            Some(name) => format!("call {name}"),
            None => format!(
                "{} {}",
                document["method"].as_str().unwrap_or_default(),
                crate::dev::shorten(document["path"].as_str().unwrap_or_default())
            ),
        };
        let mut line = format!(
            "{what} answered {}",
            document["status"].as_u64().unwrap_or_default()
        );
        if let Some(code) = document["code"].as_str() {
            line.push(' ');
            line.push_str(code);
        }
        line
    }

    /// `jadpo why <request id>`.
    fn explain_request(&self, document: &Value) -> Answer {
        let mut answer = Answer {
            headline: Kept::headline(document),
            ..Answer::default()
        };
        let caller = Caller::of(document);
        let request = document["requestId"].as_str().unwrap_or_default();
        if let Some(failure) = document["failure"].as_object() {
            answer
                .decisions
                .push(self.failure(document, failure, &caller));
        } else if document["code"] == "unauthenticated" {
            answer.decisions.push(Decision {
                kind: "sign_in",
                said: Some(
                    "The route needs a signed-in caller, and the request carried no sign-in"
                        .to_string(),
                ),
                place: document["routePlace"]
                    .as_str()
                    .map(|place| ("route".to_string(), place.to_string())),
                ..Decision::default()
            });
        }
        for cached in document["caches"].as_array().into_iter().flatten() {
            let query = cache_query(
                self.known,
                document,
                cached["key"].as_str().unwrap_or_default(),
            );
            let store = cached["store"].as_str().unwrap_or_default();
            let said = match cached["how"].as_str() {
                Some("served") => format!(
                    "{query} was served from cache `{store}` (age {})",
                    duration(cached["ageMs"].as_i64().unwrap_or_default())
                ),
                _ => format!("{query} read the store, not cache `{store}`"),
            };
            answer.decisions.push(Decision {
                kind: "cache",
                said: Some(said),
                ..Decision::default()
            });
            answer.hint.get_or_insert_with(|| {
                (
                    format!("jadpo why {} --query {query}", request_short(request)),
                    "says why".to_string(),
                )
            });
        }
        for event in document["events"].as_array().into_iter().flatten() {
            let (Some(id), Some(name)) = (event["id"].as_str(), event["event"].as_str()) else {
                continue;
            };
            let id = event_id(id);
            answer.decisions.push(Decision {
                kind: "event",
                said: Some(format!("emitted {} {id}", event_name(name))),
                ..Decision::default()
            });
            answer.hint.get_or_insert_with(|| {
                (
                    format!("jadpo why {id}"),
                    "says which subscribers ran for it".to_string(),
                )
            });
        }
        if answer.decisions.is_empty() {
            answer.decisions.push(Decision {
                kind: "nothing",
                said: Some(
                    "Nothing in it was hidden, refused or served from a cache: it ran as its code says"
                        .to_string(),
                ),
                place: document["routePlace"]
                    .as_str()
                    .map(|place| ("route".to_string(), place.to_string())),
                ..Decision::default()
            });
        }
        answer
    }

    /// Why the request failed as it did.
    fn failure(
        &self,
        document: &Value,
        failure: &serde_json::Map<String, Value>,
        caller: &Caller,
    ) -> Decision {
        let code = failure["code"].as_str().unwrap_or_default();
        let name = failure["name"].as_str().unwrap_or_default();
        let raised = failure["place"].as_str().map(str::to_string);
        let concealed = failure.get("concealed") == Some(&Value::Bool(true));
        // The read or write that ended it: the last to fail with its code.
        let failed = spans(document)
            .iter()
            .rev()
            .find(|span| span["ended"] == "failed" && span["code"] == code);
        if code == "not_permitted" {
            return self.refused(document, failed, caller);
        }
        let statement = failed.and_then(|span| {
            span["statements"]
                .as_array()
                .and_then(|statements| statements.last())
        });
        let looked_up = failed
            .is_some_and(|span| span["kind"] == "read" || span["kind"] == "write")
            && statement.is_some_and(|statement| {
                let sql = statement["sql"].as_str().unwrap_or_default().trim_start();
                concealed
                    || statement["rows"] == 0
                        && ["SELECT", "UPDATE", "DELETE", "WITH"]
                            .iter()
                            .any(|word| sql.starts_with(word))
            });
        let entity = statement
            .and_then(|statement| table_in(statement["sql"].as_str().unwrap_or_default()))
            .and_then(|table| self.known.by_table(&table));
        let (true, Some(entity), Some(span)) = (looked_up, entity, failed) else {
            return Decision {
                kind: "failure",
                said: Some(format!(
                    "`{name}` was raised by the app's own code, not decided by the language"
                )),
                place: raised.map(|place| ("raised".to_string(), place)),
                ..Decision::default()
            };
        };
        let effect = match span["name"].as_str().unwrap_or_default().rsplit('.').next() {
            _ if span["kind"] == "read" => Effect::Read,
            Some("delete") => Effect::Delete,
            _ => Effect::Update,
        };
        // The record it looked for: the first id among its parameters that
        // the entity holds.
        let ids: Vec<String> = span["statements"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|statement| statement["params"].as_array().into_iter().flatten())
            .filter_map(Value::as_str)
            .filter(|param| param.len() == 36 && param.chars().filter(|c| *c == '-').count() == 4)
            .map(str::to_string)
            .collect();
        let mut found = None;
        let mut unreadable = None;
        for id in &ids {
            match self.records.find(entity, id) {
                Ok(rows) => {
                    if let Some(row) = rows.into_iter().find(|row| row.id == *id) {
                        found = Some(row);
                        break;
                    }
                }
                Err(why) => {
                    unreadable = Some(why);
                    break;
                }
            }
        }
        let shown = ids
            .first()
            .map_or_else(String::new, |id| format!(" {}", path_short(id)));
        if let Some(why) = unreadable {
            return Decision {
                kind: if concealed { "concealment" } else { "missing" },
                said: Some(match concealed {
                    true => format!(
                        "Policy concealed {}{shown} (Failures: concealing records); jadpo why couldn't read the local database to say which grant it failed: {why}",
                        entity.name
                    ),
                    false => format!(
                        "No {}{shown} was found; jadpo why couldn't read the local database to say why: {why}",
                        entity.name
                    ),
                }),
                place: raised.map(|place| ("raised".to_string(), place)),
                ..Decision::default()
            };
        }
        match (found, concealed) {
            (Some(row), true) => {
                let decided =
                    self.decided_by(document, Some(span), entity, effect, Some(&row), caller);
                Decision {
                    kind: "concealment",
                    said: Some(format!(
                        "{} {} exists, but policy concealed it (Failures: concealing records)",
                        entity.name,
                        path_short(&row.id)
                    )),
                    checks: decided.checks,
                    column: FACTS,
                    notes: decided.notes,
                    place: decided.place,
                }
            }
            (None, true) => Decision {
                kind: "concealment",
                said: Some(format!(
                    "Policy concealed {}{shown} (Failures: concealing records); it isn't in the local database now, so jadpo why can't say which grant it failed",
                    entity.name
                )),
                place: self
                    .decided_by(document, Some(span), entity, effect, None, caller)
                    .place,
                ..Decision::default()
            },
            (Some(row), false) if row.visible == Some(false) => {
                let mut decision = lifecycle(self.known, entity, &row);
                decision.said = Some(format!(
                    "{} {} exists, but its lifecycle hides it from normal reads",
                    entity.name,
                    path_short(&row.id)
                ));
                decision
            }
            (Some(row), false) => Decision {
                kind: "missing",
                said: Some(format!(
                    "{} {} is in the local database now, and normal reads see it: it was added or brought back after this request",
                    entity.name,
                    path_short(&row.id)
                )),
                place: raised.map(|place| ("raised".to_string(), place)),
                ..Decision::default()
            },
            (None, false) => Decision {
                kind: "missing",
                said: Some(format!(
                    "No {}{shown} is in the local database: it was never added here, or was removed since",
                    entity.name
                )),
                place: raised.map(|place| ("raised".to_string(), place)),
                ..Decision::default()
            },
        }
    }

    /// A call policy refused: a create, update or delete its entity's
    /// list refused, or the line under root `policy { actions: }` of the
    /// action whose own body made it; or an action or a query its line
    /// refused as it started.
    fn refused(&self, document: &Value, failed: Option<&Value>, caller: &Caller) -> Decision {
        let name = failed
            .and_then(|span| span["name"].as_str())
            .unwrap_or_default();
        let root = &self.known.access.root;
        if failed.is_some_and(|span| span["kind"] == "write")
            && let Some((entity, effect)) = name.split_once('.')
            && let (Some(entity), Some(effect)) =
                (self.known.entity(entity), Effect::from_word(effect))
        {
            // A create's record isn't kept; an update's or a delete's is
            // read back by the id it was given.
            let row = (effect != Effect::Create)
                .then(|| {
                    failed?["statements"]
                        .as_array()?
                        .iter()
                        .flat_map(|s| s["params"].as_array().into_iter().flatten())
                        .filter_map(Value::as_str)
                        .find_map(|id| {
                            self.records
                                .find(entity, id)
                                .ok()?
                                .into_iter()
                                .find(|row| row.id == id)
                        })
                })
                .flatten();
            let changing = match effect {
                Effect::Create => "creating",
                Effect::Read => "reading",
                Effect::Update => "changing",
                Effect::Delete => "deleting",
            };
            let decided = self.decided_by(document, failed, entity, effect, row.as_ref(), caller);
            let within = decided
                .action
                .as_ref()
                .map_or_else(String::new, |action| format!(" in `{action}`"));
            return Decision {
                kind: "policy",
                said: Some(format!(
                    "Policy refused {changing} {} {}{within}",
                    article(&entity.name),
                    entity.name
                )),
                checks: decided.checks,
                column: FACTS,
                notes: decided.notes,
                place: decided.place,
            };
        }
        // An action's or a listed query's line, checked as it starts.
        let query = failed.is_some_and(|span| span["kind"] == "read");
        let line = match query {
            true => root.query(name),
            false => root.action(name),
        };
        let checks = line.map_or_else(Vec::new, |line| {
            self.policy().line_at_start(line, caller, query).0
        });
        Decision {
            kind: "policy",
            said: Some(match query {
                true => format!("Policy refused the query `{name}` as it started"),
                false => format!("Policy refused the call to `{name}` as it started"),
            }),
            checks,
            column: FACTS,
            place: line.and_then(|line| self.line_place(&line.action)),
            ..Decision::default()
        }
    }

    /// What decided `effect` on `entity`'s record `row` in `span`: the
    /// line under root `policy { actions: }` of the action whose own body
    /// wrote it, which replaces the entity's grants there (area 9,
    /// "Permissions on actions"), or else the entity's own list. A read
    /// keeps its entity's grants in a listed action too.
    fn decided_by(
        &self,
        document: &Value,
        span: Option<&Value>,
        entity: &EntityModel,
        effect: Effect,
        row: Option<&Found>,
        caller: &Caller,
    ) -> Decided {
        let policy = self.policy();
        let listed = span
            .filter(|span| span["kind"] == "write")
            .and_then(|span| owning_action(document, span))
            .and_then(|action| self.known.access.root.action(action));
        match listed {
            Some(line) => Decided {
                checks: policy.line_on(line, entity, row, caller).0,
                notes: vec![format!(
                    "its line under actions: replaces {}'s {}: list in its own body",
                    entity.name,
                    effect.word()
                )],
                place: self.line_place(&line.action),
                action: Some(line.action.clone()),
            },
            None => Decided {
                checks: policy.checks(entity, effect, row, caller).0,
                notes: Vec::new(),
                place: policy.place(entity, effect),
                action: None,
            },
        }
    }

    /// Where the line under root `policy { actions: }` for `action` is
    /// written.
    fn line_place(&self, action: &str) -> Option<(String, String)> {
        self.known
            .action_places
            .get(action)
            .map(|place| ("policy".to_string(), place.clone()))
    }

    /// `jadpo why <request id> --query <name>`.
    fn explain_query(&self, document: &Value, query: &str) -> Result<Answer, Box<Diagnostic>> {
        let request = document["requestId"].as_str().unwrap_or_default();
        let route = document["route"].as_str().unwrap_or_default();
        let cached = document["caches"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|cached| {
                cache_query(
                    self.known,
                    document,
                    cached["key"].as_str().unwrap_or_default(),
                ) == query
            });
        let cache_place = || -> Option<(String, String)> {
            let (path, line) = self.known.query_place(query)?;
            let at = self
                .known
                .texts
                .get(&path)
                .and_then(|text| line_from(text, line, "cache:"))
                .map_or(line, |(line, _)| line);
            Some(("cache".to_string(), format!("{path}:{at}")))
        };
        if let Some(cached) = cached {
            let store = cached["store"].as_str().unwrap_or_default();
            let keep = duration(cached["keepMs"].as_i64().unwrap_or_default());
            let age = duration(cached["ageMs"].as_i64().unwrap_or_default());
            let revision = !cached["revision"].is_null();
            let display = format!("display read on {route}");
            let (headline, note) = match cached["how"].as_str().unwrap_or_default() {
                "served" => (
                    format!("{query} served from cache `{store}` (age {age}, keep: {keep})"),
                    if revision {
                        format!(
                            "{display}; your own write was older than the copy (Reads and writes)"
                        )
                    } else {
                        format!(
                            "{display}; it carried no write revision, so a copy younger than keep: serves it (Reads and writes)"
                        )
                    },
                ),
                "newer_revision" => (
                    format!("{query} read the store, not cache `{store}`"),
                    format!(
                        "{display}; your own write was newer than the copy (age {age}), so it skipped it (Reads and writes)"
                    ),
                ),
                "no_copy" => (
                    format!("{query} read the store: cache `{store}` held no copy for it"),
                    format!(
                        "{display}; what it read is kept for {keep}, for this caller and these arguments"
                    ),
                ),
                "cleared" => (
                    format!("{query} read the store: a change cleared the copy in cache `{store}`"),
                    format!(
                        "{display}; a committed change to what it reads clears it (Entities, stores and migrations)"
                    ),
                ),
                "secret_argument" => (
                    format!("{query} read the store, not cache `{store}`"),
                    format!(
                        "{display}; an argument holds a secret, which is never kept in a cache"
                    ),
                ),
                _ => (
                    format!("{query} read the store: cache `{store}` couldn't be asked"),
                    format!(
                        "{display}; a cache that can't answer never fails a request (Entities, stores and migrations)"
                    ),
                ),
            };
            return Ok(Answer {
                headline,
                decisions: vec![Decision {
                    kind: "cache",
                    notes: vec![note],
                    place: cache_place(),
                    ..Decision::default()
                }],
                hint: None,
            });
        }
        let read = spans(document)
            .iter()
            .find(|span| span["kind"] == "read" && span["name"] == query);
        let Some(read) = read else {
            let ran: Vec<String> = spans(document)
                .iter()
                .filter(|span| span["kind"] == "read")
                .filter_map(|span| span["name"].as_str().map(str::to_string))
                .chain(
                    document["caches"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|cached| {
                            cache_query(
                                self.known,
                                document,
                                cached["key"].as_str().unwrap_or_default(),
                            )
                        }),
                )
                .collect();
            let near = jadpo_diag::nearest(query, ran.iter().map(String::as_str))
                .map(str::to_string)
                .or_else(|| ran.first().cloned());
            return Err(Box::new(match near {
                Some(near) => arguments(
                    format!("`{}` didn't run `{query}`", request_short(request)),
                    format!(
                        "It ran {}. Did you mean `{near}`?",
                        crate::run::both(&crate::run::quoted(ran.iter()))
                    ),
                    format!("Run `jadpo why {} --query {near}`", request_short(request)),
                ),
                None => arguments(
                    format!("`{}` didn't run `{query}`", request_short(request)),
                    "It ran no query.".to_string(),
                    format!("Run `jadpo why {}`", request_short(request)),
                ),
            }));
        };
        let inside = !read["parent"].is_null();
        let (headline, note) = if inside {
            (
                format!("{query} read the store"),
                "it ran inside an action, which always reads the store, in its transaction (Reads and writes)"
                    .to_string(),
            )
        } else if self.known.caches.contains_key(query) {
            (
                format!("{query} read the store"),
                format!(
                    "display read on {route}; its answer isn't one a cache keeps (Entities, stores and migrations)"
                ),
            )
        } else {
            (
                format!("{query} read the store"),
                format!(
                    "display read on {route}; its query declares no `cache:` (Entities, stores and migrations)"
                ),
            )
        };
        let place = read["place"]
            .as_str()
            .map(|place| ("read".to_string(), place.to_string()))
            .or_else(|| {
                self.known
                    .query_place(query)
                    .map(|(path, line)| ("query".to_string(), format!("{path}:{line}")))
            });
        Ok(Answer {
            headline,
            decisions: vec![Decision {
                kind: "cache",
                notes: vec![note],
                place,
                ..Decision::default()
            }],
            hint: None,
        })
    }

    /// The kept events, newest last: each with the request that emitted
    /// it.
    fn events(&self) -> Vec<(&Value, &Value)> {
        self.requests
            .iter()
            .flat_map(|document| {
                document["events"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(move |event| (document, event))
            })
            .collect()
    }

    /// The attempts kept for a delivery of the event with outbox id
    /// `outbox`, by subscriber name.
    fn attempts(
        &self,
        outbox: &str,
        document: &Value,
        event: &str,
    ) -> BTreeMap<String, Vec<&Value>> {
        let mut out: BTreeMap<String, Vec<&Value>> = BTreeMap::new();
        for attempt in self.deliveries {
            let ours = match attempt["outbox"].as_str() {
                Some(id) => id == outbox,
                None => {
                    attempt["traceId"] == document["traceId"]
                        && attempt["event"].as_str().map(event_name) == Some(event_name(event))
                }
            };
            if ours {
                out.entry(
                    attempt["subscriber"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string(),
                )
                .or_default()
                .push(attempt);
            }
        }
        out
    }

    /// How a subscriber's attempts went: `succeeded, 1 attempt, 12 ms`.
    fn ran(attempts: &[&Value]) -> (String, Option<Verdict>) {
        let Some(last) = attempts.last() else {
            return (
                "not run yet: its delivery waits in the outbox".to_string(),
                None,
            );
        };
        let count = match attempts.len() {
            1 => "1 attempt".to_string(),
            n => format!("{n} attempts"),
        };
        let ms = last["ms"]
            .as_i64()
            .map_or_else(String::new, |ms| format!(", {}", duration(ms)));
        let code = last["code"]
            .as_str()
            .map_or_else(String::new, |code| format!(" {code}"));
        let said = match last["state"].as_str().unwrap_or_default() {
            "succeeded" => format!("succeeded, {count}{ms}"),
            "failed" => format!("failed{code}, {count}; it waits in jadpo deliveries"),
            "pending" => format!("failed{code}, {count} so far; it is tried again"),
            "outcome_unknown" => {
                format!("outcome unknown, {count}; it waits for an operator in jadpo deliveries")
            }
            "diverged" => {
                format!("diverged, {count}; it waits for an operator in jadpo deliveries")
            }
            other => format!("{other}, {count}"),
        };
        (said, None)
    }

    /// `jadpo why <event id>`.
    fn explain_event(&self, id: &str) -> Result<Answer, Box<Diagnostic>> {
        let digits: String = id
            .trim_start_matches("evt_")
            .chars()
            .filter(|c| *c != '-')
            .collect::<String>()
            .to_ascii_lowercase();
        let events = self.events();
        let matching: Vec<&(&Value, &Value)> = events
            .iter()
            .filter(|(_, event)| {
                let outbox = event["id"].as_str().unwrap_or_default();
                let hex: String = outbox.chars().filter(|c| *c != '-').collect();
                !digits.is_empty() && (hex == digits || event_id(outbox)[4..].starts_with(&digits))
            })
            .collect();
        let ids: BTreeSet<&str> = matching
            .iter()
            .filter_map(|(_, event)| event["id"].as_str())
            .collect();
        let (document, event) = match matching.as_slice() {
            [one] => **one,
            [] => {
                let all: Vec<String> = events
                    .iter()
                    .filter_map(|(_, event)| event["id"].as_str().map(event_id))
                    .collect();
                return Err(Box::new(match nearest(id, &all, 4) {
                    Some(near) => arguments(
                        format!("No event `{id}` is kept"),
                        format!(
                            "`jadpo dev` keeps the events its last {} requests emitted, and none has this id. The nearest is `{near}`.",
                            crate::trace::KEPT
                        ),
                        format!("Run `jadpo why {near}`"),
                    ),
                    None => arguments(
                        format!("No event `{id}` is kept"),
                        "`jadpo dev` keeps the events its requests emitted, and holds none yet."
                            .to_string(),
                        "Run `jadpo why <request id>` for a request that emitted one".to_string(),
                    ),
                }));
            }
            _ => {
                return Err(Box::new(arguments(
                    format!("`{id}` starts {} events' ids", ids.len()),
                    format!(
                        "It could be {}.",
                        crate::run::either(&crate::run::quoted(ids.iter().map(|id| event_id(id))))
                    ),
                    "Give more of the id".to_string(),
                )));
            }
        };
        let outbox = event["id"].as_str().unwrap_or_default();
        let name = event["event"].as_str().unwrap_or_default();
        let key = name.to_string();
        let request = document["requestId"].as_str().unwrap_or_default();
        let action = action_of(document).map_or_else(String::new, |action| format!("{action}, "));
        let headline = format!(
            "{} from {} ({action}{})",
            event_name(name),
            request_short(request),
            committed(document)
        );
        let attempts = self.attempts(outbox, document, name);
        let mut checks = Vec::new();
        let mut shown = BTreeSet::new();
        // Each subscriber that listens for it, then the others of its
        // domain, which don't.
        let mut listening: Vec<&SubscriberModel> = self
            .known
            .subscribers
            .iter()
            .map(AsRef::as_ref)
            .filter(|s| bare(s.event.as_str()) == key)
            .collect();
        listening.sort_by(|a, b| a.name.cmp(&b.name));
        for subscriber in listening {
            let (said, verdict) = Kept::ran(
                attempts
                    .get(&subscriber.name)
                    .map_or(&[][..], Vec::as_slice),
            );
            shown.insert(subscriber.name.clone());
            checks.push(Check {
                label: subscriber.name.clone(),
                facts: said,
                verdict,
                place: Some(self.known.on_place(subscriber)),
            });
        }
        for (name, attempts) in &attempts {
            if shown.insert(name.clone()) {
                let (said, verdict) = Kept::ran(attempts);
                checks.push(Check {
                    label: name.clone(),
                    facts: format!("{said}; the project no longer declares it"),
                    verdict,
                    place: None,
                });
            }
        }
        let domain = domain_of(&key);
        let mut others: Vec<&SubscriberModel> = self
            .known
            .subscribers
            .iter()
            .map(AsRef::as_ref)
            .filter(|s| {
                bare(s.event.as_str()) != key
                    && s.path
                        .strip_prefix("domains/")
                        .and_then(|rest| rest.split('/').next())
                        == Some(domain)
            })
            .filter(|s| !shown.contains(&s.name))
            .collect();
        others.sort_by(|a, b| a.name.cmp(&b.name));
        for subscriber in others {
            checks.push(Check {
                label: subscriber.name.clone(),
                facts: format!(
                    "not subscribed: listens for {}",
                    event_name(subscriber.event.as_str())
                ),
                verdict: None,
                place: Some(self.known.on_place(subscriber)),
            });
        }
        let said = checks.is_empty().then(|| {
            format!(
                "No subscriber listens for {}, so nothing ran for it",
                event_name(name)
            )
        });
        let column = checks
            .iter()
            .map(|check| 2 + check.label.chars().count() + 3)
            .max()
            .unwrap_or(RUNS)
            .max(RUNS);
        Ok(Answer {
            headline,
            decisions: vec![Decision {
                kind: "subscribers",
                said,
                checks,
                column,
                ..Decision::default()
            }],
            hint: None,
        })
    }

    /// `jadpo why <delivery id>`, by its last hex digits: `None` when no
    /// attempt kept is of a delivery with that id.
    fn explain_delivery(&self, digits: &str) -> Option<Answer> {
        let ours: Vec<&Value> = self
            .deliveries
            .iter()
            .filter(|attempt| {
                let hex: String = attempt["delivery"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .filter(|c| *c != '-')
                    .collect();
                hex.ends_with(digits)
            })
            .collect();
        let last = ours.last()?;
        let subscriber = last["subscriber"].as_str().unwrap_or_default();
        let event = last["event"].as_str().unwrap_or_default();
        let from =
            self.requests.iter().rev().find(|document| {
                !last["traceId"].is_null() && document["traceId"] == last["traceId"]
            });
        let event_shown = last["outbox"]
            .as_str()
            .map_or_else(String::new, |outbox| format!(" {}", event_id(outbox)));
        let request = from
            .and_then(|document| document["requestId"].as_str())
            .map_or_else(String::new, |id| format!(" from {}", request_short(id)));
        let (said, _) = Kept::ran(&ours);
        let checks = ours
            .iter()
            .enumerate()
            .map(|(at, attempt)| {
                let (_, _, word) =
                    crate::dev::attempt_state(attempt["state"].as_str().unwrap_or_default());
                let mut facts = word.to_string();
                if let Some(code) = attempt["code"].as_str() {
                    facts.push(' ');
                    facts.push_str(code);
                }
                if let Some(ms) = attempt["ms"].as_i64() {
                    facts.push_str(&format!("  {}", duration(ms)));
                }
                Check {
                    label: format!("attempt {}", at + 1),
                    facts,
                    verdict: None,
                    place: None,
                }
            })
            .collect();
        let place = self
            .known
            .subscribers
            .iter()
            .find(|s| s.name == subscriber)
            .map(|s| ("on".to_string(), self.known.on_place(s)));
        Some(Answer {
            headline: format!(
                "{subscriber} for {}{event_shown}{request}: {said}",
                event_name(event)
            ),
            decisions: vec![Decision {
                kind: "delivery",
                checks,
                column: RUNS,
                place,
                ..Decision::default()
            }],
            hint: None,
        })
    }

    /// `jadpo why <Entity> <id> --as <user>`.
    fn explain_record(
        &self,
        entity: &EntityModel,
        id: &str,
        caller: Option<Caller>,
    ) -> Result<Answer, Box<Diagnostic>> {
        let rows = self.records.find(entity, id).map_err(|why| {
            Box::new(
                Diagnostic::new(
                    &rule::CLI_WHY_ARGUMENTS,
                    format!("`jadpo why` couldn't read `{}` records", entity.name),
                )
                .reason(format!("It reads them from the local database, and {why}."))
                .next("Start `jadpo dev`, or give `--url postgresql://…`"),
            )
        })?;
        let row = match rows.as_slice() {
            [] => {
                return Ok(Answer {
                    headline: format!("No {} {id} is in the local database", entity.name),
                    decisions: vec![Decision {
                        kind: "missing",
                        said: Some(
                            "It was never added here, or was removed since: jadpo why can't tell which"
                                .to_string(),
                        ),
                        ..Decision::default()
                    }],
                    hint: None,
                });
            }
            [one] => one,
            many => {
                let ids: Vec<String> = many.iter().map(|row| row.id.clone()).collect();
                return Err(Box::new(arguments(
                    format!("`{id}` starts {} `{}` records' ids", ids.len(), entity.name),
                    format!(
                        "It could be {}.",
                        crate::run::either(&crate::run::quoted(&ids))
                    ),
                    "Give more of the id".to_string(),
                )));
            }
        };
        if row.visible == Some(false) {
            return Ok(Answer {
                headline: format!(
                    "{} {} is not visible to normal reads",
                    entity.name,
                    short(&row.id)
                ),
                decisions: vec![lifecycle(self.known, entity, row)],
                hint: None,
            });
        }
        let Some(caller) = caller else {
            return Ok(Answer {
                headline: format!(
                    "{} {} is visible to normal reads",
                    entity.name,
                    short(&row.id)
                ),
                decisions: Vec::new(),
                hint: Some((
                    format!("jadpo why {} {} --as <user>", entity.name, row.id),
                    "says whether policy lets them read it".to_string(),
                )),
            });
        };
        let policy = self.policy();
        let (checks, verdict) = policy.checks(entity, Effect::Read, Some(row), &caller);
        let who = match &caller {
            Caller::Signed { kind, id, .. } => format!("{kind} {}", short(id)),
            Caller::Nobody => "a caller who isn't signed in".to_string(),
        };
        let headline = match verdict {
            Verdict::Match => format!("{} {} is visible to {who}", entity.name, short(&row.id)),
            Verdict::NoMatch => format!(
                "{} {} is hidden from {who} by policy (Failures: concealing records)",
                entity.name,
                short(&row.id)
            ),
            Verdict::Unknown => format!(
                "jadpo why can't tell whether {who} may read {} {}",
                entity.name,
                short(&row.id)
            ),
        };
        Ok(Answer {
            headline,
            decisions: vec![Decision {
                kind: "policy",
                checks,
                column: FACTS,
                place: policy.place(entity, Effect::Read),
                ..Decision::default()
            }],
            hint: None,
        })
    }
}

// --- the command ----------------------------------------------------------------

/// Whether `subject` is written as hex digits, with dashes or without, at
/// least a delivery id's eight.
fn hex_id(subject: &str) -> Option<String> {
    let digits: String = subject
        .chars()
        .filter(|c| *c != '-')
        .collect::<String>()
        .to_ascii_lowercase();
    (digits.len() >= 8 && digits.len() <= 32 && digits.chars().all(|c| c.is_ascii_hexdigit()))
        .then_some(digits)
}

/// `jadpo why`.
pub fn why(call: &Call) -> Reply {
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let Some(root) = jadpo_db::find_root(&cwd) else {
        return crate::fmt::project_needed("why");
    };
    let Some(subject) = call.arguments.first().cloned() else {
        return Reply::failed(arguments(
            "`jadpo why` needs something to explain".to_string(),
            "It explains a request (`req_…`), an event (`evt_…`), a delivery (its id's last 8 hex digits), a record (`<Entity> <id> --as <user>`) or a schedule, by its name.".to_string(),
            "Run `jadpo why <request id>` with an id `jadpo dev` printed".to_string(),
        ));
    };
    let record = call.arguments.get(1).cloned();
    let query = call.value("--query").map(str::to_string);
    let as_user = call.value("--as").map(str::to_string);
    let starts_upper = subject.chars().next().is_some_and(char::is_uppercase);
    if query.is_some() && !subject.starts_with("req_") {
        return Reply::failed(arguments(
            "`--query` goes with a request's id".to_string(),
            "It says where that query's read in one request came from.".to_string(),
            "Run `jadpo why <request id> --query <name>`".to_string(),
        ));
    }
    if as_user.is_some() && !starts_upper {
        return Reply::failed(arguments(
            "`--as` goes with a record".to_string(),
            "It names the user whose grants are checked on the record.".to_string(),
            "Run `jadpo why <Entity> <id> --as <user>`".to_string(),
        ));
    }
    if record.is_some() && !starts_upper {
        return Reply::failed(arguments(
            format!("`jadpo why` explains one thing, not `{}` too", record.unwrap_or_default()),
            "A record is named by its entity and its id, as `jadpo why <Entity> <id> --as <user>`; everything else by one id or name.".to_string(),
            format!("Run `jadpo why {subject}`"),
        ));
    }
    // A request production logged, read from the log text it is in
    // (chunk E3).
    if let Some(log) = call.value("--log").map(str::to_string) {
        if !subject.starts_with("req_") || record.is_some() || query.is_some() || as_user.is_some()
        {
            return Reply::failed(arguments(
                "`--log` goes with a request's id alone".to_string(),
                "It explains one request production logged, from the log text it is in."
                    .to_string(),
                "Run `jadpo why <request id> --log <file>`".to_string(),
            ));
        }
        let text = match logged_text(&cwd, &log) {
            Ok(text) => text,
            Err(diagnostic) => return Reply::failed(*diagnostic),
        };
        let loaded = jadpo_db::load(&root);
        let known = Known::of(call, &loaded);
        return match production(&known, &text, &subject, &log) {
            Ok(answer) => answer.reply(&subject),
            Err(diagnostic) => Reply::failed(*diagnostic),
        };
    }
    // A schedule's name, as its declaration or a generated one
    // (`Member.purge`) names it, before anything an id could be.
    let schedule = (record.is_none()
        && as_user.is_none()
        && !subject.starts_with("req_")
        && !subject.starts_with("evt_")
        && crate::schedules::declares(call, &subject))
        || (!starts_upper
            && !subject.starts_with("req_")
            && !subject.starts_with("evt_")
            && hex_id(&subject).is_none());
    if schedule {
        return crate::schedules::why(call);
    }
    let loaded = jadpo_db::load(&root);
    let known = Known::of(call, &loaded);
    let local = Local {
        call,
        loaded: &loaded,
        now_ms: crate::schedules::now(call),
    };
    let requests = kept(&root, crate::trace::REQUESTS);
    let deliveries = kept(&root, crate::trace::DELIVERIES);
    let kept = Kept {
        known: &known,
        records: &local,
        requests: &requests,
        deliveries: &deliveries,
    };
    let answered = answer(
        &kept,
        &subject,
        record.as_deref(),
        query.as_deref(),
        as_user.as_deref(),
    );
    match answered {
        Ok(answer) => answer.reply(&subject),
        Err(diagnostic) => Reply::failed(*diagnostic),
    }
}

/// The answer for `subject`, read from `kept`.
fn answer(
    kept: &Kept<'_>,
    subject: &str,
    record: Option<&str>,
    query: Option<&str>,
    as_user: Option<&str>,
) -> Result<Answer, Box<Diagnostic>> {
    if subject.starts_with("req_") {
        let document = kept.request(subject)?;
        return match query {
            Some(query) => kept.explain_query(document, query),
            None => Ok(kept.explain_request(document)),
        };
    }
    if subject.starts_with("evt_") {
        return kept.explain_event(subject);
    }
    if subject.chars().next().is_some_and(char::is_uppercase) {
        let names: Vec<&str> = kept
            .known
            .entities
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        let Some(entity) = kept.known.entity(subject) else {
            let near = jadpo_diag::nearest(subject, names.iter().copied());
            return Err(Box::new(arguments(
                format!("`{subject}` isn't an entity"),
                match near {
                    Some(near) => format!("The project declares no entity by this name. Did you mean `{near}`?"),
                    None => "The project declares no entity by this name.".to_string(),
                },
                match near {
                    Some(near) => format!("Use `{near}` instead of `{subject}`"),
                    None => "Run `jadpo why <Entity> <id> --as <user>` with an entity the project declares".to_string(),
                },
            )));
        };
        let Some(id) = record else {
            return Err(Box::new(arguments(
                format!("`jadpo why {subject}` needs a record's id"),
                "It explains one record, by its entity and its id.".to_string(),
                format!("Run `jadpo why {subject} <id> --as <user>`"),
            )));
        };
        let caller = match as_user {
            None => None,
            Some(user) => Some(user_caller(kept, user)?),
        };
        return kept.explain_record(entity, id, caller);
    }
    let digits = hex_id(subject).unwrap_or_default();
    kept.explain_delivery(&digits).ok_or_else(|| {
        let all: Vec<String> = kept
            .deliveries
            .iter()
            .filter_map(|attempt| attempt["delivery"].as_str().map(delivery_digits))
            .collect();
        Box::new(match all.last() {
            Some(newest) => arguments(
                format!("No delivery `{subject}` is kept"),
                format!(
                    "`jadpo dev` keeps each attempt at a delivery its requests set off, and none has this id. The nearest is `{}`.",
                    nearest_suffix(&digits, &all).unwrap_or_else(|| newest.clone())
                ),
                format!(
                    "Run `jadpo why {}`",
                    nearest_suffix(&digits, &all).unwrap_or_else(|| newest.clone())
                ),
            ),
            None => arguments(
                format!("No delivery `{subject}` is kept"),
                "`jadpo dev` keeps each attempt at a delivery its requests set off, and holds none yet.".to_string(),
                "Run `jadpo deliveries` to see the deliveries that need an operator".to_string(),
            ),
        })
    })
}

// --- production -------------------------------------------------------------

/// The log text `log` names: a file, or `-` for standard input, at most
/// as much as `jadpo incident` reads.
fn logged_text(cwd: &Path, log: &str) -> Result<String, Box<Diagnostic>> {
    use std::io::Read as _;
    let limit = crate::incident::events::MAX_INPUT as u64;
    let mut bytes = Vec::new();
    let read = if log == "-" {
        std::io::stdin()
            .take(limit)
            .read_to_end(&mut bytes)
            .map(|_| ())
    } else {
        std::fs::File::open(cwd.join(log))
            .and_then(|file| file.take(limit).read_to_end(&mut bytes).map(|_| ()))
    };
    read.map_err(|error| {
        let what = match log {
            "-" => "Standard input".to_string(),
            file => format!("`{}`", crate::incident::clean(file)),
        };
        Box::new(arguments(
            format!("{what} can't be read"),
            format!("Reading it failed: {error}."),
            "Give the file the production log was saved to, such as `--log export.txt`".to_string(),
        ))
    })?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// `jadpo why <request id> --log <file>`: the request's event in the
/// log text, found as `jadpo incident` finds one, explained from what it
/// recorded, which keeps no caller and no record (area 17, "`jadpo why`").
fn production(known: &Known, text: &str, id: &str, log: &str) -> Result<Answer, Box<Diagnostic>> {
    use crate::incident::events::{self, Kind};
    let found = events::find(text);
    let from = match log {
        "-" => "Standard input".to_string(),
        file => format!("`{}`", crate::incident::clean(file)),
    };
    if found.is_empty() {
        return Err(Box::new(arguments(
            format!("{from} holds no event `jadpo why` explains"),
            "It explains a request from the `failure.rejected` or `operation.failed` event a deployable logged for it.".to_string(),
            "Save the log lines around the request's event and give that file to `--log`".to_string(),
        )));
    }
    // One event a request: a fault before a failure, as `jadpo incident`
    // keeps them.
    let mut requests: BTreeMap<String, &events::Event> = BTreeMap::new();
    for event in &found {
        let Some(request) = &event.request else {
            continue;
        };
        let kept = requests.entry(request.clone()).or_insert(event);
        if kept.kind == Kind::Failure && event.kind == Kind::Fault {
            *kept = event;
        }
    }
    let matching: Vec<(&String, &&events::Event)> = requests
        .iter()
        .filter(|(request, _)| request.starts_with(id))
        .collect();
    let event = match matching.as_slice() {
        [(_, event)] => **event,
        [] => {
            let all: Vec<String> = requests.keys().cloned().collect();
            return Err(Box::new(match nearest(id, &all, 4) {
                Some(near) => arguments(
                    format!("{from} holds no event of request `{id}`"),
                    format!(
                        "It holds events of {}, and none has this id. The nearest is `{near}`.",
                        match all.len() {
                            1 => "1 request".to_string(),
                            n => format!("{n} requests"),
                        }
                    ),
                    format!(
                        "Run `jadpo why {near} --log {}`",
                        crate::incident::clean(log)
                    ),
                ),
                None => arguments(
                    format!("{from} holds no event of request `{id}`"),
                    "Its events name no request.".to_string(),
                    "Save the log lines around the request's event, with its `request_id`"
                        .to_string(),
                ),
            }));
        }
        many => {
            let ids: Vec<&String> = many.iter().map(|(request, _)| *request).collect();
            return Err(Box::new(arguments(
                format!("`{id}` starts {} requests' ids in {from}", ids.len()),
                format!(
                    "It could be {}.",
                    crate::run::either(&crate::run::quoted(ids.iter()))
                ),
                "Give more of the id".to_string(),
            )));
        }
    };
    Ok(explain_logged(known, event, log))
}

/// What production's event of one request says the language decided.
fn explain_logged(known: &Known, event: &crate::incident::events::Event, log: &str) -> Answer {
    use crate::incident::events::Kind;
    let what = event
        .route
        .clone()
        .or_else(|| event.trace.last().cloned())
        .unwrap_or_else(|| "The request".to_string());
    let innermost = event
        .trace
        .first()
        .cloned()
        .or_else(|| event.place().map(|place| place.label.clone()));
    let site = event
        .place()
        .map(|place| format!("{}:{}", place.file, place.line));
    let inside = innermost
        .as_deref()
        .map_or_else(String::new, |label| format!(" in {label}"));
    let unseen = "the log keeps no caller and no record, so which grant it failed can't be told";
    let decision = match event.kind {
        Kind::Fault => Decision {
            kind: "fault",
            said: Some(format!(
                "A fault{inside}: no rule of the language decided it"
            )),
            place: match (event.runtime(), &site) {
                (Some(component), _) => {
                    Some(("fault".to_string(), format!("runtime: {component}")))
                }
                (None, Some(site)) => Some(("fault".to_string(), site.clone())),
                (None, None) => None,
            },
            ..Decision::default()
        },
        Kind::Failure if event.concealed => {
            // The read list of the entity the raising query reads, as the
            // code is now.
            let entity = innermost
                .as_deref()
                .and_then(|label| label.strip_prefix("query "))
                .and_then(|query| known.query_entity(query));
            let place = entity
                .and_then(|entity| {
                    known
                        .policy_places
                        .get(&(entity.clone(), Effect::Read.word()))
                })
                .map(|place| ("policy".to_string(), place.clone()))
                .or_else(|| site.clone().map(|site| ("raised".to_string(), site)));
            let mut notes = vec![unseen.to_string()];
            if let (Some(site), Some(_)) = (&site, &entity) {
                notes.push(format!("raised at {site}"));
            }
            Decision {
                kind: "concealment",
                said: Some(format!(
                    "Policy concealed the {} it looked for (Failures: concealing records)",
                    entity.map_or_else(|| "record".to_string(), |entity| entity.clone())
                )),
                notes,
                place,
                ..Decision::default()
            }
        }
        Kind::Failure if event.code == "not_permitted" => {
            // A listed action's line, as the code is now; else where it
            // was refused.
            let place = innermost
                .as_deref()
                .and_then(|label| label.strip_prefix("action "))
                .and_then(|action| {
                    let line = known.access.root.action(action)?;
                    known.action_places.get(&line.action)
                })
                .map(|place| ("policy".to_string(), place.clone()))
                .or_else(|| site.clone().map(|site| ("refused".to_string(), site)));
            Decision {
                kind: "policy",
                said: Some(format!("Policy refused it{inside}")),
                notes: vec![unseen.to_string()],
                place,
                ..Decision::default()
            }
        }
        Kind::Failure => Decision {
            kind: "failure",
            said: Some(format!(
                "`{}` was raised by the app's own code, not decided by the language",
                event.code
            )),
            place: site.clone().map(|site| ("raised".to_string(), site)),
            ..Decision::default()
        },
    };
    let mut decision = decision;
    if let Some(commit) = &event.commit {
        decision.notes.push(format!(
            "logged by the build from {}",
            crate::incident::follow::short(commit)
        ));
    }
    let answered = match event.kind {
        Kind::Fault => format!("faulted with {}", event.code),
        Kind::Failure => format!("answered {}", event.code),
    };
    Answer {
        headline: format!("{what} {answered}, in production"),
        decisions: vec![decision],
        hint: Some((
            format!("jadpo incident {}", crate::incident::clean(log)),
            "shows its lines then and now".to_string(),
        )),
    }
}

/// Of delivery ids, the one ending most like `digits`.
fn nearest_suffix(digits: &str, all: &[String]) -> Option<String> {
    let reversed: String = digits.chars().rev().collect();
    let candidates: Vec<String> = all.iter().map(|id| id.chars().rev().collect()).collect();
    nearest(&reversed, &candidates, 0).map(|id| id.chars().rev().collect())
}

/// The caller `--as` names: a user by their id, or any start of it.
fn user_caller(kept: &Kept<'_>, user: &str) -> Result<Caller, Box<Diagnostic>> {
    let full = user.len() == 36 && user.chars().filter(|c| *c == '-').count() == 4;
    let Some(entity) = kept
        .known
        .user
        .as_deref()
        .and_then(|name| kept.known.entity(name))
    else {
        return Ok(Caller::user_as(user.to_string()));
    };
    match kept.records.find(entity, user) {
        Ok(rows) => match rows.as_slice() {
            [one] => Ok(Caller::user_as(one.id.clone())),
            [] if full => Ok(Caller::user_as(user.to_string())),
            [] => Err(Box::new(arguments(
                format!("No user's id starts `{user}`"),
                format!("`--as` names a `{}` by its id.", entity.name),
                "Give the user's whole id".to_string(),
            ))),
            many => Err(Box::new(arguments(
                format!("`{user}` starts {} users' ids", many.len()),
                format!(
                    "It could be {}.",
                    crate::run::either(&crate::run::quoted(many.iter().map(|row| row.id.clone())))
                ),
                "Give more of the id".to_string(),
            ))),
        },
        // The database can't be read: the id as given.
        Err(_) => Ok(Caller::user_as(user.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODO: &str = "0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1df1";
    const OWNER: &str = "0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1da7";
    const OTHER: &str = "0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1dc3";
    const OUTBOX: &str = "0192f0c4-3b5e-7c1a-9d2e-4f6a7c21e5b0";

    /// The local database, as these tests have it.
    #[derive(Default)]
    struct Fake {
        rows: Vec<(&'static str, Found)>,
        /// Each role held: its membership entity, member, role and where.
        roles: Vec<(
            &'static str,
            &'static str,
            &'static str,
            Option<&'static str>,
        )>,
    }

    impl Records for Fake {
        fn find(&self, entity: &EntityModel, id: &str) -> Result<Vec<Found>, String> {
            Ok(self
                .rows
                .iter()
                .filter(|(of, row)| *of == entity.name && row.id.starts_with(id))
                .map(|(_, row)| row.clone())
                .collect())
        }

        fn roles(
            &self,
            membership: &Membership,
            _entity: &EntityModel,
            member: &str,
        ) -> Result<Vec<(String, Option<String>)>, String> {
            Ok(self
                .roles
                .iter()
                .filter(|(of, who, _, _)| *of == membership.entity && *who == member)
                .map(|(_, _, role, at)| (role.to_string(), at.map(str::to_string)))
                .collect())
        }

        fn holds(
            &self,
            _entity: &EntityModel,
            _id: &str,
            _condition: &jadpo_sql::Condition,
        ) -> Result<Option<bool>, String> {
            Ok(None)
        }
    }

    fn todo(deleted_at: Option<&str>) -> Found {
        Found {
            id: TODO.to_string(),
            fields: [
                ("id".to_string(), Some(TODO.to_string())),
                ("owner_id".to_string(), Some(OWNER.to_string())),
                ("title".to_string(), Some("Buy milk".to_string())),
                ("deleted_at".to_string(), deleted_at.map(str::to_string)),
            ]
            .into(),
            visible: Some(deleted_at.is_none()),
        }
    }

    /// The project the examples are answered against: `tests/fixtures/why`.
    fn known() -> Known {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/why");
        let loaded = jadpo_db::load(&fixture);
        let call = Call {
            arguments: Vec::new(),
            flags: Vec::new(),
            values: Vec::new(),
            cwd: Some(fixture.clone()),
            environment: jadpo_term::Environment::empty(),
            json: false,
        };
        Known::of(&call, &loaded)
    }

    fn plain(answer: &Answer) -> String {
        answer
            .screen()
            .render(&jadpo_term::Style::new(jadpo_term::Mode::Plain))
    }

    fn concealed_request() -> Value {
        json!({
            "schemaVersion": 1,
            "requestId": "req_0b1e5f0a9c3d2e1f",
            "traceId": "0af7651916cd43dd8448eb211c80319c",
            "method": "GET",
            "path": format!("/todos/{TODO}"),
            "route": "GET /todos/{todo_id}",
            "routePlace": "domains/planning/routes/todos.jadpo:23",
            "status": 404,
            "code": "todo_not_found",
            "caller": format!("user {OTHER}"),
            "spans": [
                { "kind": "read", "name": "find_todo", "place": null, "parent": null,
                  "ended": "failed", "code": "todo_not_found",
                  "statements": [{ "sql": "SELECT \"id\", \"title\" FROM \"todo\" WHERE \"id\" = $1", "params": [TODO, OTHER], "rows": 1 }] }
            ],
            "transactions": [{ "committed": false, "wrote": false }],
            "emitted": [], "events": [], "caches": [],
            "failure": { "name": "TodoNotFound", "code": "todo_not_found",
                         "place": "domains/planning/queries/find_todo.jadpo:6", "concealed": true }
        })
    }

    /// The page's first example: policy concealed a record, which grant
    /// list was checked against which facts, and where it is written.
    #[test]
    fn a_request_policy_concealed_a_record_from_says_which_grant_failed() {
        let known = known();
        let fake = Fake {
            rows: vec![("Todo", todo(None))],
            ..Fake::default()
        };
        let requests = [concealed_request()];
        let kept = Kept {
            known: &known,
            records: &fake,
            requests: &requests,
            deliveries: &[],
        };
        let answer = answer(&kept, "req_0b1e", None, None, None).expect("an answer");
        assert_eq!(
            plain(&answer),
            "\
GET /todos/0192… answered 404 todo_not_found
  Todo 0192… exists, but policy concealed it (Failures: concealing records)
  read: [owner_id]          owner_id is user 0192…a7; caller is user 0192…c3   no match
  policy   domains/planning/entities/todo.jadpo:31
"
        );
        let data = answer.data("req_0b1e");
        assert_eq!(data["decisions"][0]["kind"], "concealment");
        assert_eq!(data["decisions"][0]["checks"][0]["verdict"], "no match");
    }

    /// A grant's `when:` is tested on the record as the database holds it,
    /// and another record's grant through a link isn't followed (chunk F6).
    #[test]
    fn a_grants_condition_and_another_records_grant_say_what_they_test() {
        let known = known();
        let fake = Fake {
            rows: vec![("Todo", todo(None))],
            ..Fake::default()
        };
        let policy = Policy {
            known: &known,
            records: &fake,
        };
        let entity = known.entity("Todo").expect("a todo");
        let row = todo(None);
        let owner = Caller::user_as(OWNER.to_string());
        let when = Grant::When {
            grant: Box::new(Grant::Caller {
                field: "owner_id".to_string(),
                kind: jadpo_std::http::PrincipalKind::User,
            }),
            condition: jadpo_sql::Condition::IsNone {
                field: "deleted_at".to_string(),
                negated: false,
            },
            written: "owner_id(when: deleted_at == none)".to_string(),
            test: "deleted_at == none".to_string(),
        };
        let (facts, verdict, _) = policy.grant(entity, &when, Some(&row), &owner);
        assert_eq!(verdict, Verdict::Unknown);
        assert!(
            facts.ends_with("; `deleted_at == none` can't be tested"),
            "{facts}"
        );
        let other = Caller::user_as(OTHER.to_string());
        let (_, verdict, _) = policy.grant(entity, &when, Some(&row), &other);
        assert_eq!(verdict, Verdict::NoMatch);
        let linked = Grant::Through {
            entity: "Todo".to_string(),
            effect: Effect::Read,
            hop: jadpo_check::policy::Hop::Link {
                entity: "TodoLink".to_string(),
                this: "todo_id".to_string(),
                far: "other_id".to_string(),
            },
        };
        let (facts, verdict, _) = policy.grant(entity, &linked, Some(&row), &owner);
        assert_eq!(verdict, Verdict::Unknown);
        assert!(facts.contains("doesn't follow links"), "{facts}");
    }

    /// The page's second example: a record its lifecycle hides, when it is
    /// purged, and where `visible:` is written.
    #[test]
    fn a_record_its_lifecycle_hides_says_why_and_when_it_goes() {
        let known = known();
        let fake = Fake {
            rows: vec![("Todo", todo(Some("2026-10-11T08:02:00Z")))],
            ..Fake::default()
        };
        let kept = Kept {
            known: &known,
            records: &fake,
            requests: &[],
            deliveries: &[],
        };
        let answer = answer(&kept, "Todo", Some(TODO), None, Some(OWNER)).expect("an answer");
        assert_eq!(
            plain(&answer),
            "\
Todo 0192…f1 is not visible to normal reads
  lifecycle visible: deleted_at == none   deleted_at is 2026-10-11T08:02:00Z
  purged after config.soft_delete_retention (30d), on 2026-11-10
  lifecycle  domains/planning/entities/todo.jadpo:15
"
        );
        // Visible, it is the caller's grants that decide.
        let fake = Fake {
            rows: vec![("Todo", todo(None))],
            ..Fake::default()
        };
        let kept = Kept {
            known: &known,
            records: &fake,
            requests: &[],
            deliveries: &[],
        };
        let hidden =
            super::answer(&kept, "Todo", Some(TODO), None, Some(OTHER)).expect("an answer");
        assert_eq!(
            plain(&hidden),
            "\
Todo 0192…f1 is hidden from user 0192…c3 by policy (Failures: concealing records)
  read: [owner_id]          owner_id is user 0192…a7; caller is user 0192…c3   no match
  policy   domains/planning/entities/todo.jadpo:31
"
        );
        let own = super::answer(&kept, "Todo", Some(TODO), None, Some(OWNER)).expect("an answer");
        assert!(plain(&own).starts_with("Todo 0192…f1 is visible to user 0192…a7\n"));
        assert!(plain(&own).contains("   match\n"), "{}", plain(&own));
    }

    /// The page's third example: which subscribers ran for an event, and
    /// why another didn't.
    #[test]
    fn an_event_says_which_subscribers_ran_and_why_others_didnt() {
        let known = known();
        let request = json!({
            "requestId": "req_9a40c2d1e0f3b4a5",
            "traceId": "1af7651916cd43dd8448eb211c80319c",
            "method": "POST", "path": format!("/todos/{TODO}/done"), "status": 200,
            "spans": [{ "kind": "action", "name": "complete_todo", "parent": null, "ended": "value", "statements": [] }],
            "transactions": [{ "committed": true, "wrote": true }],
            "events": [{ "id": OUTBOX, "event": "planning.TodoCompleted" }],
        });
        let delivery = json!({
            "delivery": "0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c41d7",
            "traceId": "1af7651916cd43dd8448eb211c80319c",
            "event": "TodoCompleted", "subscriber": "update_statistics",
            "state": "succeeded", "ms": 12, "outbox": OUTBOX, "code": null,
        });
        let requests = [request];
        let deliveries = [delivery];
        let fake = Fake::default();
        let kept = Kept {
            known: &known,
            records: &fake,
            requests: &requests,
            deliveries: &deliveries,
        };
        let answer = answer(&kept, "evt_7c21", None, None, None).expect("an answer");
        assert_eq!(
            plain(&answer),
            "\
TodoCompleted from req_9a40 (complete_todo, committed)
  update_statistics   succeeded, 1 attempt, 12 ms   domains/planning/subscribers/update_statistics.jadpo:6
  send_reminder       not subscribed: listens for ReminderDue   domains/planning/subscribers/send_reminder.jadpo:6
"
        );
        // The delivery itself, by its id's last digits.
        let delivered = super::answer(&kept, "8b0c41d7", None, None, None).expect("an answer");
        assert!(
            plain(&delivered).starts_with(
                "update_statistics for TodoCompleted evt_7c21e5b0 from req_9a40: succeeded, 1 attempt, 12 ms\n"
            ),
            "{}",
            plain(&delivered)
        );
    }

    /// The page's fourth example: a display read served from a cache.
    #[test]
    fn a_query_served_from_a_cache_says_so_and_why() {
        let known = known();
        let request = json!({
            "requestId": "req_5d3e7a1b2c3d4e5f",
            "method": "GET", "path": "/todos", "route": "GET /todos", "status": 200,
            "caller": format!("user {OWNER}"),
            "spans": [],
            "caches": [{ "key": "query planning.todos_for_owner", "store": "cache",
                         "keepMs": 60000, "revision": 1792504800000i64, "how": "served", "ageMs": 14200 }],
        });
        let requests = [request];
        let fake = Fake::default();
        let kept = Kept {
            known: &known,
            records: &fake,
            requests: &requests,
            deliveries: &[],
        };
        let answer =
            answer(&kept, "req_5d3e", None, Some("todos_for_owner"), None).expect("an answer");
        assert_eq!(
            plain(&answer),
            "\
todos_for_owner served from cache `cache` (age 14 s, keep: 60 s)
  display read on GET /todos; your own write was older than the copy (Reads and writes)
  cache    domains/planning/queries/todos_for_owner.jadpo:10
"
        );
        // A query the request didn't run names the nearest it did.
        let missing = super::answer(&kept, "req_5d3e", None, Some("todos_for_ownr"), None)
            .expect_err("refused");
        assert_eq!(missing.rule.id, "cli.why_arguments");
        assert!(
            missing
                .reason
                .as_deref()
                .unwrap_or_default()
                .contains("`todos_for_owner`")
        );
    }

    /// An id nothing kept is `cli.why_arguments`, naming the nearest that
    /// is.
    #[test]
    fn an_id_nothing_kept_names_the_nearest() {
        let known = known();
        let requests = [concealed_request()];
        let fake = Fake::default();
        let kept = Kept {
            known: &known,
            records: &fake,
            requests: &requests,
            deliveries: &[],
        };
        let missing = answer(&kept, "req_0b1f", None, None, None).expect_err("refused");
        assert_eq!(missing.rule.id, "cli.why_arguments");
        assert!(
            missing
                .next
                .as_ref()
                .map_or("", |next| next.text.as_str())
                .contains("jadpo why req_0b1e"),
            "{missing:?}"
        );
        let event = answer(&kept, "evt_ffff", None, None, None).expect_err("refused");
        assert_eq!(event.rule.id, "cli.why_arguments");
        let delivery = answer(&kept, "ffffffff", None, None, None).expect_err("refused");
        assert_eq!(delivery.rule.id, "cli.why_arguments");
        let entity = answer(&kept, "Tod", Some(TODO), None, None).expect_err("refused");
        assert!(
            entity
                .next
                .as_ref()
                .map_or("", |next| next.text.as_str())
                .contains("`Todo`"),
            "{entity:?}"
        );
    }

    /// A request for the staff note, refused as it started, with how its
    /// caller signed in as `jadpo dev` keeps it.
    fn staff_note_request(strength: Option<&str>) -> Value {
        let mut document = json!({
            "requestId": "req_5aff0c1d2e3f4a5b",
            "method": "POST", "path": "/staff/note", "route": "POST /staff/note",
            "routePlace": "domains/planning/routes/staff.jadpo:8",
            "status": 403, "code": "not_permitted",
            "caller": format!("user {OTHER}"),
            "spans": [{ "kind": "action", "name": "staff_note", "parent": null,
                        "ended": "failed", "code": "not_permitted", "statements": [] }],
            "failure": { "name": "NotPermitted", "code": "not_permitted",
                         "place": null, "concealed": false },
        });
        if let Some(strength) = strength {
            document["signIn"] = json!("external_token");
            document["strength"] = json!(strength);
        }
        document
    }

    /// A role on a line under root `policy { actions: }` is explained,
    /// with how its holder signed in against the `requires:` it needs, and
    /// where that is written (chunk E3).
    #[test]
    fn a_role_on_an_action_line_says_how_its_holder_signed_in() {
        let known = known();
        let fake = Fake {
            roles: vec![("StaffMember", OTHER, "admin", None)],
            ..Fake::default()
        };
        let requests = [staff_note_request(Some("primary"))];
        let kept = Kept {
            known: &known,
            records: &fake,
            requests: &requests,
            deliveries: &[],
        };
        let answer = answer(&kept, "req_5aff", None, None, None).expect("an answer");
        assert_eq!(
            plain(&answer),
            "\
POST /staff/note answered 403 not_permitted
  Policy refused the call to `staff_note` as it started
  planning.staff_note: [StaffRole.admin]   caller holds admin, signed in with an external token; admin counts only signed in through `external_token` with a second factor   no match   domains/planning/entities/staff_member.jadpo:18
  policy   policy.jadpo:9
"
        );
        // With a second factor it counts.
        let requests = [staff_note_request(Some("multi_factor"))];
        let kept = Kept {
            requests: &requests,
            ..kept
        };
        let counted = super::answer(&kept, "req_5aff", None, None, None).expect("an answer");
        assert!(
            plain(&counted).contains(
                "caller holds admin, signed in with an external token with a second factor   match"
            ),
            "{}",
            plain(&counted)
        );
        // A timeline kept before how the caller signed in was kept.
        let requests = [staff_note_request(None)];
        let kept = Kept {
            requests: &requests,
            ..kept
        };
        let unkept = super::answer(&kept, "req_5aff", None, None, None).expect("an answer");
        assert!(
            plain(&unkept).contains("and how the caller signed in wasn't kept   can't tell"),
            "{}",
            plain(&unkept)
        );
        // `--as` signs in as `jadpo call --as` does: by magic link.
        let policy = Policy {
            known: &known,
            records: &fake,
        };
        let (facts, verdict, place) = policy.role(
            "StaffMember",
            "admin",
            None,
            None,
            &Caller::user_as(OTHER.to_string()),
        );
        assert_eq!(
            facts,
            "caller holds admin, --as signs in by magic link; admin counts only signed in through `external_token` with a second factor"
        );
        assert_eq!(verdict, Verdict::NoMatch);
        assert_eq!(
            place.as_deref(),
            Some("domains/planning/entities/staff_member.jadpo:18")
        );
        // A role that needs nothing counts however its holder signed in.
        let fake = Fake {
            roles: vec![("StaffMember", OTHER, "support", None)],
            ..Fake::default()
        };
        let policy = Policy {
            known: &known,
            records: &fake,
        };
        let (facts, verdict, _) = policy.role(
            "StaffMember",
            "support",
            None,
            None,
            &Caller::user_as(OTHER.to_string()),
        );
        assert_eq!(
            (facts.as_str(), verdict),
            ("caller holds support", Verdict::Match)
        );
    }

    /// A user field on a line under root `policy { actions: }` decides the
    /// writes in its action's own body, in place of the entity's list
    /// (chunk E3).
    #[test]
    fn a_field_on_an_action_line_decides_its_own_writes() {
        let known = known();
        let fake = Fake {
            rows: vec![("Todo", todo(None))],
            ..Fake::default()
        };
        let request = json!({
            "requestId": "req_71d3a0b1c2d3e4f5",
            "method": "POST", "path": format!("/todos/{TODO}/tidy"),
            "route": "POST /todos/{todo_id}/tidy",
            "status": 404, "code": "todo_not_found",
            "caller": format!("user {OTHER}"), "signIn": "external_token", "strength": "primary",
            "spans": [
                { "kind": "action", "name": "tidy_title", "parent": null,
                  "ended": "failed", "code": "todo_not_found", "statements": [] },
                { "kind": "write", "name": "Todo.update", "parent": 0,
                  "ended": "failed", "code": "todo_not_found",
                  "statements": [{ "sql": "UPDATE \"todo\" SET \"title\" = $2 WHERE \"id\" = $1", "params": [TODO, "t_9c2e"], "rows": 0 }] }
            ],
            "failure": { "name": "TodoNotFound", "code": "todo_not_found",
                         "place": "domains/planning/actions/tidy_title.jadpo:7", "concealed": true }
        });
        let requests = [request];
        let kept = Kept {
            known: &known,
            records: &fake,
            requests: &requests,
            deliveries: &[],
        };
        let answer = answer(&kept, "req_71d3", None, None, None).expect("an answer");
        assert_eq!(
            plain(&answer),
            "\
POST /todos/0192…/tidy answered 404 todo_not_found
  Todo 0192… exists, but policy concealed it (Failures: concealing records)
  planning.tidy_title: [Todo.owner_id, StaffRole.support]   anyone it names lets the caller in   no match
  Todo.owner_id             owner_id is user 0192…a7; caller is user 0192…c3   no match
  StaffRole.support         caller holds no StaffRole role   no match
  its line under actions: replaces Todo's update: list in its own body
  policy   policy.jadpo:10
"
        );
        let data = answer.data("req_71d3");
        assert_eq!(data["decisions"][0]["place"]["at"], "policy.jadpo:10");
        // Support staff are let in by the line.
        let fake = Fake {
            rows: vec![("Todo", todo(None))],
            roles: vec![("StaffMember", OTHER, "support", None)],
        };
        let kept = Kept {
            records: &fake,
            ..kept
        };
        let support = super::answer(&kept, "req_71d3", None, None, None).expect("an answer");
        assert!(
            plain(&support).contains("  StaffRole.support         caller holds support   match\n"),
            "{}",
            plain(&support)
        );
    }

    /// A user field on an action's line lets nobody in as the action
    /// starts: only a record the action changes could name them.
    #[test]
    fn a_field_on_a_line_lets_nobody_in_as_its_action_starts() {
        let known = known();
        let fake = Fake::default();
        let policy = Policy {
            known: &known,
            records: &fake,
        };
        let line = known.access.root.action("tidy_title").expect("listed");
        let (checks, verdict) =
            policy.line_at_start(line, &Caller::user_as(OTHER.to_string()), false);
        assert_eq!(verdict, Verdict::NoMatch);
        assert_eq!(
            checks[1].facts,
            "a Todo's owner_id, and `tidy_title` changes no Todo itself, so it lets nobody in as it starts"
        );
    }

    const LOG: &str = r#"2026-12-01T09:14:02Z stdout F {"event":"failure.rejected","code":"todo_not_found","kind":"not_found","site":"domains/planning/queries/find_todo.jadpo:9","trace":["query find_todo","route GET /todos/{todo_id}"],"request_id":"req_0b1e5f0a9c3d2e1f","internal":{"todo_id":"0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1df1","concealed_by":"policy"},"build":"b_9a1f03c6d2e4","commit":"8d113e6f00c1a2b3c4d5e6f708192a3b4c5d6e7f"}
2026-12-01T09:14:05Z stdout F {"event":"failure.rejected","code":"not_permitted","kind":"not_permitted","site":"domains/planning/actions/staff_note.jadpo:4","trace":["action staff_note","route POST /staff/note"],"request_id":"req_5aff0c1d2e3f4a5b","internal":{}}
2026-12-01T09:14:09Z stdout F {"event":"failure.rejected","code":"todo_not_found","kind":"not_found","site":"domains/planning/queries/find_todo.jadpo:9","trace":["query find_todo","route GET /todos/{todo_id}"],"request_id":"req_9e40aa01b2c3d4e5","internal":{"todo_id":"0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1dff"}}
"#;

    /// A production log event, read from exported log text as `jadpo
    /// incident` reads one, explains what the log recorded (chunk E3).
    #[test]
    fn a_production_log_event_explains_what_the_log_recorded() {
        let known = known();
        let concealed = production(&known, LOG, "req_0b1e", "export.txt").expect("an answer");
        assert_eq!(
            plain(&concealed),
            "\
GET /todos/{todo_id} answered todo_not_found, in production
  Policy concealed the Todo it looked for (Failures: concealing records)
  the log keeps no caller and no record, so which grant it failed can't be told
  raised at domains/planning/queries/find_todo.jadpo:9
  logged by the build from 8d113e6
  policy   domains/planning/entities/todo.jadpo:31

next: jadpo incident export.txt  shows its lines then and now
"
        );
        let refused = production(&known, LOG, "req_5aff", "export.txt").expect("an answer");
        assert!(
            plain(&refused).starts_with(
                "POST /staff/note answered not_permitted, in production\n  Policy refused it in action staff_note\n"
            ),
            "{}",
            plain(&refused)
        );
        assert!(
            plain(&refused).contains("  policy   policy.jadpo:9\n"),
            "{}",
            plain(&refused)
        );
        let missing = production(&known, LOG, "req_9e40", "export.txt").expect("an answer");
        assert!(
            plain(&missing).contains(
                "  `todo_not_found` was raised by the app's own code, not decided by the language\n  raised   domains/planning/queries/find_todo.jadpo:9\n"
            ),
            "{}",
            plain(&missing)
        );
        // A request the log doesn't hold names the nearest it does.
        let absent = production(&known, LOG, "req_0b1f", "export.txt").expect_err("refused");
        assert_eq!(absent.rule.id, "cli.why_arguments");
        assert!(
            absent
                .next
                .as_ref()
                .map_or("", |next| next.text.as_str())
                .contains("jadpo why req_0b1e5f0a9c3d2e1f --log export.txt"),
            "{absent:?}"
        );
        let empty =
            production(&known, "nothing here\n", "req_0b1e", "export.txt").expect_err("refused");
        assert_eq!(empty.rule.id, "cli.why_arguments");
    }

    #[test]
    fn durations_and_times_read() {
        assert_eq!(duration_ms("30d"), Some(30 * 86_400_000));
        assert_eq!(duration_ms("1h30m"), Some(5_400_000));
        assert_eq!(duration_ms("500ms"), Some(500));
        assert_eq!(duration_ms("soon"), None);
        assert_eq!(instant_ms("1970-01-02T00:00:00Z"), Some(86_400_000));
        assert_eq!(
            jadpo_std::format_instant(instant_ms("2026-10-11T08:02:00Z").expect("a time")),
            "2026-10-11T08:02:00Z"
        );
        assert_eq!(duration(14_200), "14 s");
        assert_eq!(duration(60_000), "60 s");
        assert_eq!(event_id(OUTBOX), "evt_7c21e5b0");
    }
}
