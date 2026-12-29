//! The SQL each query shape, `get` and write runs on PostgreSQL, held in
//! golden files so every change to it is reviewed (area 6;
//! docs/compiler-runtime.md §2.1). `tests/sql/project.jadpo` declares one
//! query per shape and one action per write shape; each plan is written to
//! `tests/sql/<name>.sql` with its parameters, includes and refusals, and
//! compared byte for byte.
//!
//! `JADPO_BLESS=1 cargo test -p jadpo-plan --test integration sql::` rewrites them.

use std::path::{Path, PathBuf};

use jadpo_db::{Database, File, Layout, Project};
use jadpo_plan::{Decoded, Plan, PurgeKind, PurgePlan, Raises, WriteSitePlan};
use jadpo_std::read::{
    Check, Column, Field, IncludeShape, Operand, ReadPlan, Select, Size, Source,
};
use jadpo_std::write::WriteSource;

fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/sql")
}

fn plan() -> Plan {
    let source = std::fs::read_to_string(folder().join("project.jadpo")).expect("the fixture");
    planned(source)
}

fn planned(source: String) -> Plan {
    let db = Database::default();
    let file = File::new(&db, "main.jadpo".to_string(), source);
    let project = Project::new(
        &db,
        vec![file],
        Vec::new(),
        Layout::Loose,
        Default::default(),
        Vec::new(),
    );
    // A fixture is the part of an app its SQL is about, so a marked field
    // needn't also be read.
    let mut problems = jadpo_check::check(&db, project);
    problems.retain(|problem| problem.rule.id != "data.personal_unread");
    assert!(problems.is_empty(), "the fixture checks: {problems:#?}");
    Plan::build(&db, project)
}

fn source(source: &Source) -> String {
    match source {
        Source::Arg { index, path } if path.is_empty() => format!("argument {index}"),
        Source::Arg { index, path } => format!("argument {index}.{}", path.join(".")),
        Source::Now => "clock.now".to_string(),
        Source::Keys => "keys".to_string(),
        Source::Cursor(i) => format!("cursor {i}"),
        Source::SizePlusOne => "page size + 1".to_string(),
        Source::Caller(part) => format!("caller {part:?}"),
        Source::Stored(value) => format!("literal {value:?}"),
        Source::StoredVariant(value) => format!("variant {value:?}"),
        Source::Fetch => "rows to fetch".to_string(),
        Source::Kept => "the ids the code kept".to_string(),
        Source::SearchIds => "the ids the engine found".to_string(),
        Source::Envelope { index, path, part } => format!(
            "{part:?} of {}",
            self::source(&Source::Arg {
                index: *index,
                path: path.clone()
            })
        ),
        Source::SearchPhrase { index, path } => format!(
            "search phrase of {}",
            self::source(&Source::Arg {
                index: *index,
                path: path.clone()
            })
        ),
        Source::Substring { index, path } => format!(
            "search pattern of {}",
            self::source(&Source::Arg {
                index: *index,
                path: path.clone()
            })
        ),
        Source::DistanceBound {
            index,
            path,
            strict,
        } => format!(
            "distance bound{} of {}",
            if *strict { " (strict)" } else { "" },
            self::source(&Source::Arg {
                index: *index,
                path: path.clone()
            })
        ),
        Source::Constant(constant) => format!("constant {constant:?}"),
        Source::Laid { of, laying } => format!("{laying:?} of {}", self::source(of)),
    }
}

/// A check the runtime holds each row to, as code calls it:
/// `geo.within(column 2, argument 0, argument 1)`.
fn check(check: &Check) -> String {
    let name = jadpo_std::OPERATIONS
        .iter()
        .find(|operation| operation.op == check.op)
        .map_or_else(
            || format!("{:?}", check.op),
            |o| format!("{}.{}", o.namespace, o.name),
        );
    let args: Vec<String> = check
        .args
        .iter()
        .map(|arg| match arg {
            Operand::Column(at) => format!("column {at}"),
            Operand::Value(from) => source(from),
            Operand::Constant(value) => format!("{value:?}"),
            Operand::Absent => "none".to_string(),
        })
        .collect();
    format!("{name}({})", args.join(", "))
}

fn column(column: &Column) -> String {
    match column {
        Column::Enum { ty, .. } => format!("enum {ty}"),
        other => format!("{other:?}").to_lowercase(),
    }
}

fn select(out: &mut String, select: &Select, depth: usize) {
    let indent = "  ".repeat(depth);
    for line in select.sql.lines() {
        out.push_str(&format!("{indent}{line}\n"));
    }
    for (i, param) in select.params.iter().enumerate() {
        out.push_str(&format!(
            "{indent}-- ${}: {} as {:?}\n",
            i + 1,
            source(&param.source),
            param.ty
        ));
    }
    let columns: Vec<String> = select.columns.iter().map(column).collect();
    out.push_str(&format!("{indent}-- columns: {}\n", columns.join(", ")));
    if let Some(at) = select.permitted {
        out.push_str(&format!(
            "{indent}-- the caller may read a row: column {at}\n"
        ));
    }
    fn shown(record: &jadpo_std::read::Record) -> String {
        let fields: Vec<String> = record
            .fields
            .iter()
            .map(|(name, field)| match field {
                Field::Column(at) => format!("{name} = column {at}"),
                Field::Include(at) => format!("{name} = include {at}"),
                Field::Record(inner) => format!("{name} = ({})", shown(inner)),
            })
            .collect();
        if fields.is_empty() {
            return record.ty.clone();
        }
        format!("{}: {}", record.ty, fields.join(", "))
    }
    out.push_str(&format!("{indent}-- record {}\n", shown(&select.record)));
    // What an outside call reads of the rows it loaded before it closes
    // the snapshot (chunk 7.4).
    if let Some(versions) = &select.versions {
        out.push_str(&format!(
            "{indent}-- row versions of {}, by the id in column {}:\n",
            versions.table, versions.id
        ));
        for line in versions.sql.lines() {
            out.push_str(&format!("{indent}--   {line}\n"));
        }
    }
    for (i, include) in select.includes.iter().enumerate() {
        let shape = match include.shape {
            IncludeShape::One => "one",
            IncludeShape::Optional => "optional",
            IncludeShape::List => "list",
        };
        out.push_str(&format!(
            "\n{indent}-- include {i}: {shape}, matching column {}\n",
            include.key
        ));
        self::select(out, &include.select, depth + 1);
        if let Some(recheck) = &include.recheck {
            rechecked(out, recheck, &format!("{indent}  "));
        }
    }
}

/// What a recheck holds each row to, and how many it keeps.
fn rechecked(out: &mut String, recheck: &jadpo_std::read::Recheck, indent: &str) {
    for check in &recheck.checks {
        out.push_str(&format!("{indent}-- recheck: {}\n", self::check(check)));
    }
    if let Some(order) = &recheck.order {
        out.push_str(&format!(
            "{indent}-- recheck order: {}, the database's in column {}, ties by column {}\n",
            self::check(&order.key),
            order.measured,
            order.id
        ));
    }
    if let Some(limit) = &recheck.limit {
        let limit = match limit {
            Size::Fixed(n) => n.to_string(),
            Size::From(from) => source(from),
        };
        out.push_str(&format!("{indent}-- recheck keeps: {limit}\n"));
    }
}

fn read(name: &str, read: &ReadPlan) -> String {
    let cardinality = read.cardinality.word();
    let mut out = format!("-- {name}: {cardinality}, store {}\n", read.store);
    for setting in &read.settings {
        out.push_str(&format!("{setting};\n"));
    }
    if let Some(page) = &read.page {
        let size = match &page.size {
            Size::Fixed(n) => n.to_string(),
            Size::From(from) => source(from),
        };
        let cursor: Vec<String> = page
            .cursor
            .iter()
            .map(|(at, ty)| format!("column {at} as {ty:?}"))
            .collect();
        out.push_str(&format!(
            "-- page: size {size}, after {}, cursor {}\n",
            source(&page.after),
            cursor.join(", ")
        ));
    }
    // An aggregate's records, decided in code before its totals (chunk
    // Q4).
    if let Some(decided) = &read.decided {
        out.push_str(&format!(
            "-- first, the records, each id in column {}:\n",
            decided.id
        ));
        select(&mut out, &decided.select, 0);
        rechecked(&mut out, &decided.recheck, "");
        out.push_str("-- then, the totals of those kept:\n");
    }
    select(&mut out, &read.select, 0);
    if let Some(recheck) = &read.recheck {
        rechecked(&mut out, recheck, "");
    }
    out
}

fn write(name: &str, write: &WriteSitePlan) -> String {
    let plan = &write.plan;
    let mut out = format!(
        "-- {name}: {}{}, store {}\n{}\n",
        plan.op.word(),
        if plan.by_id { " by id" } else { "" },
        plan.store,
        plan.sql
    );
    for (i, param) in plan.params.iter().enumerate() {
        let source = match &param.source {
            WriteSource::Input(at) => format!("input {at}"),
            WriteSource::Field { input, field } => format!("input {input}.{field}"),
            WriteSource::Supplied { input, field } => {
                format!("whether input {input} supplied {field}")
            }
            WriteSource::AnySupplied { input, fields } => {
                format!(
                    "whether input {input} supplied any of {}",
                    fields.join(", ")
                )
            }
            WriteSource::NewId => "a new identity".to_string(),
            WriteSource::Now => "clock.now".to_string(),
            WriteSource::Caller(part) => format!("caller {part:?}"),
            WriteSource::Part { of, index } => format!("part {index} of {of:?}"),
            WriteSource::Json { of, codec } => format!("JSON {codec} of {of:?}"),
            WriteSource::Stored(value) => format!("literal {value:?}"),
            WriteSource::StoredVariant(value) => format!("variant {value:?}"),
            WriteSource::Sealed { of, .. } => format!("sealed {of:?}"),
            WriteSource::Variant { of, stored } => format!("{of:?} stored as {stored:?}"),
        };
        out.push_str(&format!("-- ${}: {source} as {:?}\n", i + 1, param.ty));
    }
    if let Some(returned) = &plan.returns {
        let columns: Vec<String> = returned.columns.iter().map(column).collect();
        out.push_str(&format!("-- returns: {}\n", columns.join(", ")));
    }
    for refusal in &plan.refusals {
        let raises = match &refusal.raises {
            Raises::Arm(at) => format!("conflict arm {at}"),
            Raises::NotFound(missing) => format!("not found, failure {}", missing.failure.0),
            Raises::Gone(what) => format!("fault: {what}"),
        };
        out.push_str(&format!("-- refused by {}: {raises}\n", refusal.constraint));
    }
    if let Some(guard) = &plan.guard {
        out.push_str(&format!(
            "-- no row: asks, refused by {} when the record is there\n",
            plan.refusals[guard.refusal as usize].constraint
        ));
        for line in guard.sql.lines() {
            out.push_str(&format!("--   {line}\n"));
        }
        for (i, param) in guard.params.iter().enumerate() {
            out.push_str(&format!(
                "--   ${}: {:?} as {:?}\n",
                i + 1,
                param.source,
                param.ty
            ));
        }
    }
    if let Some(jadpo_std::write::PolicyRefusal::Probe {
        fields: Some(probe),
        ..
    }) = &plan.policy
    {
        out.push_str(
            "-- no row: asks, refused by a field's own policy when the record's grants let the caller in\n",
        );
        for line in probe.sql.lines() {
            out.push_str(&format!("--   {line}\n"));
        }
        for (i, param) in probe.params.iter().enumerate() {
            out.push_str(&format!(
                "--   ${}: {:?} as {:?}\n",
                i + 1,
                param.source,
                param.ty
            ));
        }
    }
    if plan.missing.is_some() {
        out.push_str("-- no row: the entity's not-found failure\n");
    }
    // Successful writes compare the version in their own WHERE. A write
    // changing no row probes the version before classifying its refusal.
    if let Some(row) = &plan.row {
        let id = match &row.id {
            WriteSource::Input(at) => format!("input {at}"),
            WriteSource::Field { input, field } => format!("input {input}.{field}"),
            other => format!("{other:?}"),
        };
        out.push_str(&format!(
            "-- loaded before a call: {} row {id}, expected version in ${}; no row probes version first\n",
            row.table, row.version + 1
        ));
        for line in row.sql.lines() {
            out.push_str(&format!("--   {line}\n"));
        }
    }
    out
}

fn purge(plan: &PurgePlan) -> String {
    let period = match plan.after_setting {
        Some(setting) => format!("after setting {setting}"),
        None => format!("after {}ms", plan.after),
    };
    let mut out = format!(
        "-- {}: {period}, store {}\n{}\n",
        plan.what(),
        plan.store,
        plan.sql
    );
    for (i, param) in plan.params.iter().enumerate() {
        out.push_str(&format!(
            "-- ${}: {:?} as {:?}\n",
            i + 1,
            param.source,
            param.ty
        ));
    }
    out
}

#[test]
fn every_query_shape_matches_its_golden_sql() {
    let plan = plan();
    let bless = std::env::var_os("JADPO_BLESS").is_some();
    let mut written: Vec<(String, String)> = Vec::new();
    for query in plan.queries() {
        written.push((
            query.name.clone(),
            read(&format!("query {}", query.name), &query.read),
        ));
    }
    for entity in plan.entities() {
        let name = entity.name.to_lowercase();
        written.push((
            format!("{name}_get"),
            read(&format!("{}.get", entity.name), &entity.get),
        ));
    }
    for callable in plan.callables() {
        for site in &callable.sites {
            if let Decoded::Write { plan: Some(id), .. } = &site.decoded
                && let Some(found) = plan.write(*id)
            {
                let name = callable.key.name().to_string();
                written.push((name.clone(), write(&format!("action {name}"), found)));
            }
        }
    }
    for plan in plan.purges() {
        let entity = plan.entity.to_lowercase();
        let name = match &plan.kind {
            PurgeKind::Hidden => format!("{entity}_purge"),
            PurgeKind::Retention => format!("{entity}_retention"),
            PurgeKind::Partitions => format!("{entity}_partitions_retention"),
            PurgeKind::FieldRetention(field) => format!("{entity}_{field}_retention"),
            PurgeKind::Audit => format!("{entity}_audit_retention"),
            PurgeKind::AuditField(field) => format!("{entity}_{field}_audit_retention"),
            PurgeKind::EventField(field) => format!("{entity}_{field}_outbox_retention"),
            PurgeKind::ParkedField(field) => format!("{entity}_{field}_parked_retention"),
        };
        written.push((name, purge(plan)));
    }
    assert!(
        written.len() >= 6 + 5 + 7,
        "every query, entity and write is planned"
    );
    let mut different = Vec::new();
    for (name, text) in &written {
        let path = folder().join(format!("{name}.sql"));
        if bless {
            std::fs::write(&path, text).expect("writes the golden file");
            continue;
        }
        let saved = std::fs::read_to_string(&path).unwrap_or_default();
        if saved != *text {
            different.push(format!("{name}.sql:\n{text}"));
        }
    }
    assert!(
        different.is_empty(),
        "the SQL changed; review it and run with JADPO_BLESS=1:\n\n{}",
        different.join("\n")
    );
}

/// The caller a test's, fixture's or seed's call runs as is the argument
/// the callee's signature types as a `Principal`, wherever it comes, which
/// the plan names (chunk 4.10), never a value's type name.
#[test]
fn the_plan_names_each_callables_caller_parameter() {
    let mut source = std::fs::read_to_string(folder().join("project.jadpo")).expect("the fixture");
    source.push_str(
        r#"
query own_projects(name: Project.name, owner: Principal.user?) -> List<Project> {
    from: Project
    where: Project.name == name
    order: [Project.name asc]
    limit: 10
}
"#,
    );
    let plan = planned(source);
    let caller = |name: &str| {
        let id = plan.find(name).unwrap_or_else(|| panic!("`{name}`"));
        plan.callable(id).expect("a callable").caller
    };
    assert_eq!(caller("open_ledger"), Some(0));
    assert_eq!(caller("add_todo"), Some(0));
    assert_eq!(
        caller("set_balance"),
        None,
        "no caller: runs without policy"
    );
    let query = |name: &str| plan.query_named(name).expect("a query").caller;
    assert_eq!(query("own_projects"), Some(1), "an optional caller, second");
    assert_eq!(query("project_by_id"), None);
}

/// Every compiler-generated mutation, including its policy-free form,
/// compares the pre-call row version in the mutation's own WHERE.
#[test]
fn every_mutation_holds_its_row_version_in_its_own_where() {
    let plan = plan();
    let mut checked = 0;
    for callable in plan.callables() {
        for site in &callable.sites {
            if let Decoded::Write { plan: Some(id), .. } = &site.decoded
                && let Some(found) = plan.write(*id)
                && found.plan.row.is_some()
            {
                for sql in std::iter::once(&found.plan.sql).chain(found.plan.unpoliced.iter()) {
                    assert!(
                        sql.contains("\"xmin\"::text = $"),
                        "{}: {sql}",
                        callable.key.name()
                    );
                    assert!(sql.contains("::text IS NULL OR"), "{sql}");
                }
                checked += 1;
            }
        }
    }
    assert!(checked >= 3);
}

/// A tenant's first membership founds it, only in the action that
/// creates the tenant, and the system founds none (area 9, "Founding a
/// tenant" and "Background work"): the system may add a membership only
/// to a tenant someone belongs to already.
#[test]
fn the_system_adds_a_membership_only_where_someone_belongs_already() {
    let plan = planned(
        r#"principal {
    user: {
        subject: Person.handle
    }
}

authentication {
    api_token: {}
}

policy {
    tenant: Company
}

type Handle = Text {
    max_length: 40
}

entity Person {
    id: Uuid
    handle: Handle {
        unique: true
    }

    policy: {
        read: [id]
        tenant: Tenancy.shared
    }
}

type Role = Enum {
    owner
    member
}

entity Company {
    id: Uuid
    name: Handle

    policy: {
        read: [Role.owner, Role.member]
    }
}

entity Membership {
    id: Uuid
    company_id: Company.id {
        on_delete: OnDelete.cascade
    }
    person_id: Person.id {
        on_delete: OnDelete.cascade
    }
    role: Role

    membership: {
        scope: company_id
        member: person_id
        role: role
    }

    policy: {
        create: [Role.owner, Access.system]
        read: [Role.owner, person_id]
    }
}

action seat(company_id: Company.id, person_id: Person.id) fails CompanyNotFound, PersonNotFound -> Membership {
    return attempt Membership.create {
        set: {
            company_id: company_id
            person_id: person_id
            role: Role.owner
        }
    }
}

action found(name: Handle, founder: Principal.user) -> Membership {
    var company: Company = Company.create {
        set: {
            name: name
        }
    }
    return Membership.create {
        set: {
            company_id: company.id
            person_id: founder.id
            role: Role.owner
        }
    }
}
"#
        .to_string(),
    );
    let create = |name: &str| {
        let callable = plan
            .callables()
            .iter()
            .find(|callable| callable.key.name() == name)
            .expect("the action");
        callable
            .sites
            .iter()
            .filter_map(|site| match &site.decoded {
                Decoded::Write { plan: Some(id), .. } => plan.write(*id),
                _ => None,
            })
            .map(|found| found.plan.sql.clone())
            .find(|sql| sql.contains("INSERT INTO \"membership\""))
            .expect("the membership's create")
    };
    let founding = "NOT EXISTS (SELECT 1 FROM \"membership\" AS \"jadpo_f0\"";
    // Founding is the caller's own first membership where nobody belongs
    // (`NOT EXISTS`), in the action that created the tenant (area 9,
    // "Founding a tenant"); the system's way in needs a membership there.
    let found = create("found");
    assert!(found.contains(founding), "{found}");
    let seat = create("seat");
    assert!(!seat.contains(founding), "{seat}");
    assert!(
        seat.contains(" AND EXISTS (SELECT 1 FROM \"membership\" AS \"jadpo_s0\""),
        "{seat}"
    );
}

/// A role that needs a way in counts only when the caller's sign-in meets
/// it (area 9, "Roles that need a way in"; chunk A10), in a grant and in
/// its tenant: a membership whose role doesn't count makes no one a
/// member of the tenant for the request, so tenancy fails closed.
#[test]
fn a_role_that_needs_a_way_in_counts_in_its_tenant_only_with_it() {
    let plan = planned(
        r#"application {
    connections: {
        google: {
            driver: Driver.oidc
            issuer: config.google_issuer
            client_id: config.google_client_id
            credential: config.google_client_secret
        }
    }
}

config {
    site: Url
    google_issuer: Url
    google_client_id: Text
    google_client_secret: Text {
        secret: true
    }
}

principal {
    user: {
        subject: Person.handle
    }
}

authentication {
    browser_session: {
        cookie: "work_session"
        origin: config.site
    }
    sign_in: {
        providers: [google]
    }
    on_first_sign_in: meet
}

policy {
    tenant: Company
}

type Handle = Text {
    max_length: 40
}

type Unknown = Failure {
    kind: FailureKind.not_found
}

action meet(first: FirstSignIn) fails Unknown -> Person.id {
    reject Unknown {}
}

entity Person {
    id: Uuid
    handle: Handle {
        unique: true
    }

    policy: {
        create: [Access.system]
        read: [id]
        tenant: Tenancy.shared
    }
}

type Role = Enum {
    owner
    member
}

entity Company {
    id: Uuid
    name: Handle

    policy: {
        read: [Role.owner]
    }
}

entity Membership {
    id: Uuid
    company_id: Company.id {
        on_delete: OnDelete.cascade
    }
    person_id: Person.id {
        on_delete: OnDelete.cascade
    }
    role: Role

    membership: {
        scope: company_id
        member: person_id
        role: role
        requires: {
            Role.owner: { sign_in: [SignInMethod.google] }
            Role.member: {}
        }
    }

    policy: {
        read: [person_id]
    }
}

entity Note {
    id: Uuid
    company_id: Company.id {
        on_delete: OnDelete.cascade
    }
    text: Handle

    policy: {
        read: [Access.authenticated]
    }
}

type NoteCard = Output {
    pick: [Note.id, Note.text]
}

type CompanyCard = Output {
    pick: [Company.id, Company.name]
}

query notes() -> List<NoteCard> {
    from: Note
    order: [Note.text asc]
    limit: 100
}

query companies() -> List<CompanyCard> {
    from: Company
    order: [Company.name asc]
    limit: 100
}
"#
        .to_string(),
    );
    let sql = |name: &str| {
        plan.queries()
            .iter()
            .find(|query| query.name == name)
            .map(|query| query.read.select.sql.clone())
            .expect("the query")
    };
    // Anyone signed in reads a note, but only in a company they belong
    // to, and an owner's membership counts only through Google.
    let notes = sql("notes");
    assert!(
        notes.contains("EXISTS (SELECT 1 FROM \"membership\" AS \"jadpo_t0\"")
            && notes.contains("(\"jadpo_t0\".\"role\" IN (")
            && notes.contains(" OR (\"jadpo_t0\".\"role\" = "),
        "{notes}"
    );
    assert!(
        plan.queries()
            .iter()
            .find(|query| query.name == "notes")
            .expect("notes")
            .read
            .select
            .params
            .iter()
            .any(|param| param.source
                == jadpo_std::read::Source::Caller(jadpo_std::policy::CallerPart::SignInMethod)),
        "{notes}"
    );
    // The owner's grant on a company counts only with Google too.
    let companies = sql("companies");
    assert!(
        companies.contains("(\"jadpo_m0\".\"role\" = "),
        "{companies}"
    );
}

/// The notebook a scope narrows (area 9, "Scopes"; chunk N2): `declared`
/// is external tokens' `scopes:`, and `Note` reads with `notes_read`.
fn notebook(declared: &str) -> Plan {
    planned(format!(
        r#"config {{
    issuer: Url
    audience: Text
}}

principal {{
    user: {{
        subject: Writer.handle
    }}
}}

authentication {{
    browser_session: {{
        cookie: "notebook_session"
    }}
    external_token: {{
        issuer: config.issuer
        audience: config.audience
{declared}
    }}
}}

type Handle = Text {{
    max_length: 40
}}

entity Writer {{
    id: Uuid
    handle: Handle {{
        unique: true
    }}

    policy: {{
        read: [id]
    }}
}}

entity Note {{
    id: Uuid
    writer_id: Writer.id {{
        on_delete: OnDelete.cascade
    }}
    text: Handle

    policy: {{
        read: [Access.public]
        delete: [writer_id]
{needs}
    }}
}}

type NoteCard = Output {{
    pick: [Note.id, Note.text]
}}

query notes() -> List<NoteCard> {{
    from: Note
    order: [Note.text asc]
    limit: 100
}}

query writers() -> List<Writer> {{
    from: Writer
    order: [Writer.handle asc]
    limit: 100
}}
"#,
        needs = if declared.is_empty() {
            ""
        } else {
            "        scopes: {\n            read: OAuthScope.notes_read\n        }"
        }
    ))
}

#[test]
fn a_narrowed_token_needs_its_effects_scope_in_every_statement() {
    let scoped = notebook("        scopes: {\n            notes_read: \"notes:read\"\n        }");
    let read = |plan: &Plan, name: &str| {
        plan.queries()
            .iter()
            .find(|query| query.name == name)
            .map(|query| query.read.select.clone())
            .expect("the query")
    };
    let scopes = |select: &jadpo_std::read::Select| {
        select
            .params
            .iter()
            .any(|param| param.source == Source::Caller(jadpo_std::policy::CallerPart::Scopes))
    };
    // `Access.public` is a grant like any other: a narrowed token also
    // needs `notes:read`, compared whole, and anyone else binds `NULL`.
    let notes = read(&scoped, "notes");
    assert!(
        notes.sql.contains("::text IS NULL OR ")
            && notes.sql.contains("::text = ANY(string_to_array(")
            && notes.params.iter().any(|param| {
                param.source == Source::Stored(jadpo_std::SqlValue::Text("notes:read".into()))
            })
            && scopes(&notes),
        "{}",
        notes.sql
    );
    // An entity whose `scopes:` names no read refuses every narrowed token.
    let writers = read(&scoped, "writers");
    assert!(
        writers.sql.contains("::text IS NULL") && !writers.sql.contains("string_to_array"),
        "{}",
        writers.sql
    );
    // No way in narrows: the statements are as they always were.
    let plain = notebook("");
    for name in ["notes", "writers"] {
        let select = read(&plain, name);
        assert!(
            !select.sql.contains("string_to_array") && !scopes(&select),
            "{}",
            select.sql
        );
    }
    assert!(
        !read(&plain, "notes").sql.contains("WHERE"),
        "anyone reads a note, with nothing to test: {}",
        read(&plain, "notes").sql
    );
}

/// A gate checked as an action starts, with what it asks of a narrowed
/// token (chunk N2): `declared` is external tokens' `scopes:`. An upload
/// slot's is the notebook's route test (`jadpo-cli`'s `scopes`).
fn gated(declared: &str) -> Plan {
    planned(format!(
        r#"config {{
    issuer: Url
    audience: Text
}}

principal {{
    user: {{
        subject: Writer.handle
    }}
}}

authentication {{
    browser_session: {{
        cookie: "notebook_session"
    }}
    external_token: {{
        issuer: config.issuer
        audience: config.audience
{declared}
    }}
}}

policy {{
    actions: {{
        ping: [Access.public]
        pong: [Access.authenticated]
    }}
}}

type Handle = Text {{
    max_length: 40
}}

entity Writer {{
    id: Uuid
    handle: Handle {{
        unique: true
    }}

    policy: {{
        read: [id]
    }}
}}

action ping() -> Unit {{
}}

action pong() -> Unit {{
}}
"#
    ))
}

#[test]
fn a_gate_asks_a_narrowed_token_for_its_scope_or_refuses_it() {
    use jadpo_std::policy::Callers;
    let gate_of = |plan: &Plan, name: &str| {
        plan.callables()
            .iter()
            .find(|callable| callable.key.name() == name)
            .and_then(|callable| callable.gate.clone())
    };
    let scoped = gated("        scopes: {\n            notes_read: \"notes:read\"\n        }");
    // A listed action no entity's scope names refuses every narrowed
    // token, the one anyone at all may call included.
    let ping = gate_of(&scoped, "ping").expect("a gate");
    assert_eq!(
        (ping.callers, ping.scopes),
        (Callers::Anyone, Some(Vec::new()))
    );
    let pong = gate_of(&scoped, "pong").expect("a gate");
    assert_eq!(
        (pong.callers, pong.scopes),
        (Callers::Signed, Some(Vec::new()))
    );
    // No way in narrows: the gates are as they always were.
    let plain = gated("");
    assert_eq!(gate_of(&plain, "ping"), None);
    assert_eq!(gate_of(&plain, "pong").and_then(|gate| gate.scopes), None);
}

/// Someone who signs in goes, when their retention ends, with the sign-in
/// state their store keeps: here their API tokens' sessions (area 15,
/// "Retention"; chunk P2), in the statement that deletes them.
#[test]
fn a_retention_deletes_someone_who_signs_in_with_their_sign_in_state() {
    let plan = planned(
        r#"type Handle = Text {
    max_length: 40
}

config {
    member_retention: Duration {
        default: 730d
    }
}

principal {
    user: {
        subject: Member.handle
    }
}

authentication {
    api_token: {}
}

entity Member {
    id: Uuid
    handle: Handle {
        unique: true
    }
    last_seen_at: Instant

    retention: {
        after: config.member_retention
        since: last_seen_at
    }
}
"#
        .to_string(),
    );
    let retention = plan.retention("Member", None).expect("Member's retention");
    assert_eq!(
        retention.sql,
        r#"WITH "expired" AS (
  WITH "jadpo_due" AS (
    SELECT "id"
    FROM "member"
    WHERE "last_seen_at" < $1
    ORDER BY "last_seen_at" ASC, "id" ASC
    LIMIT 500
    FOR UPDATE SKIP LOCKED
  )
  DELETE FROM "member"
  WHERE "id" IN (SELECT "id" FROM "jadpo_due")
  RETURNING "id"
), "removed1" AS (
  DELETE FROM "jadpo_sessions"
  WHERE "principal_id" IN (SELECT "id" FROM "expired")
)
SELECT "id" FROM "expired""#
    );
    assert_eq!(retention.after_setting, Some(0));
    assert!(plan.purge("Member").is_none(), "no lifecycle, no purge");
}

/// Someone who signs in, reached through a cascade from a record whose
/// retention ends, goes with the sign-in state their store keeps (area
/// 15, "Retention"; chunk P4): the statement follows the cascades from
/// the records it deletes, as its snapshot shows them, to find whose
/// sessions go.
#[test]
fn a_retention_cascading_to_someone_who_signs_in_deletes_their_sign_in_state() {
    let plan = planned(
        r#"type Handle = Text {
    max_length: 40
}

config {
    club_retention: Duration {
        default: 730d
    }
}

principal {
    user: {
        subject: Member.handle
    }
}

authentication {
    api_token: {}
}

entity Club {
    id: Uuid
    opened_at: Instant

    retention: {
        after: config.club_retention
        since: opened_at
    }
}

entity Team {
    id: Uuid
    club_id: Club.id {
        on_delete: OnDelete.cascade
    }
}

entity Member {
    id: Uuid
    handle: Handle {
        unique: true
    }
    team_id: Team.id {
        on_delete: OnDelete.cascade
    }
}
"#
        .to_string(),
    );
    let retention = plan.retention("Club", None).expect("Club's retention");
    assert_eq!(
        retention.sql,
        r#"WITH RECURSIVE "expired" AS (
  WITH "jadpo_due" AS (
    SELECT "id"
    FROM "club"
    WHERE "opened_at" < $1
    ORDER BY "opened_at" ASC, "id" ASC
    LIMIT 500
    FOR UPDATE SKIP LOCKED
  )
  DELETE FROM "club"
  WHERE "id" IN (SELECT "id" FROM "jadpo_due")
  RETURNING "id"
), "reached" ("entity", "id") AS (
  SELECT 0, "expired"."id" FROM "expired"
  UNION
  SELECT "edge"."entity", "edge"."id"
  FROM "reached"
  JOIN (
    SELECT 0 AS "parent", "edge1"."club_id" AS "parent_id", 1 AS "entity", "edge1"."id" AS "id" FROM "team" AS "edge1"
    UNION ALL
    SELECT 1 AS "parent", "edge2"."team_id" AS "parent_id", 2 AS "entity", "edge2"."id" AS "id" FROM "member" AS "edge2"
  ) AS "edge" ON "edge"."parent" = "reached"."entity" AND "edge"."parent_id" = "reached"."id"
), "removed1" AS (
  DELETE FROM "jadpo_sessions"
  WHERE "principal_id" IN (SELECT "id" FROM "reached" WHERE "entity" = 2)
)
SELECT "id" FROM "expired""#
    );
}

/// A record that belongs to several people keeps its marked fields while
/// another of them remains (area 15, "Records that belong to several
/// people"; chunks P4 and P4b): erasing one clears only their reference,
/// and the marked fields of the records whose last person it was, found by
/// asking each record's own references to a person. A pin on a board
/// belongs to its author alone, not to the board's owner, and another
/// person's own record loses only the reference.
#[test]
fn an_erasure_clears_a_shared_records_marked_fields_only_for_its_last_person() {
    let plan = planned(
        r#"type Line = Text {
    max_length: 80
}

entity Member {
    id: Uuid
    invited_by_id: Member.id? {
        on_delete: OnDelete.cleared
    }
    handle: Line {
        personal: PersonalData.identifying
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
        delete: [Access.public]
    }

    person: true
}

entity Board {
    id: Uuid
    owner_id: Member.id {
        on_delete: OnDelete.cascade
    }
}

entity Note {
    id: Uuid
    from_id: Member.id? {
        on_delete: OnDelete.cleared
    }
    to_id: Member.id? {
        on_delete: OnDelete.cleared
    }
    signed_as: Line? {
        personal: PersonalData.identifying
    }
}

entity Pin {
    id: Uuid
    board_id: Board.id? {
        on_delete: OnDelete.cleared
    }
    author_id: Member.id? {
        on_delete: OnDelete.cleared
    }
    caption: Line? {
        personal: PersonalData.identifying
    }
}

action forget(member_id: Member.id) fails MemberNotFound -> Unit {
    attempt Member.erase(member_id)
}
"#
        .to_string(),
    );
    let mut found = None;
    for callable in plan.callables() {
        for site in &callable.sites {
            if let Decoded::Write { plan: Some(id), .. } = &site.decoded {
                found = plan.write(*id).cloned();
            }
        }
    }
    let erase = found.expect("the erasure's plan").plan;
    assert_eq!(
        erase.sql,
        r#"WITH RECURSIVE "erased" ("entity", "id") AS (
  SELECT 0, "member"."id"
  FROM "member"
  WHERE "id" = $1
  UNION
  SELECT "edge"."entity", "edge"."id"
  FROM "erased"
  JOIN (
    SELECT 0 AS "parent", "edge1"."owner_id" AS "parent_id", 1 AS "entity", "edge1"."id" AS "id" FROM "board" AS "edge1"
  ) AS "edge" ON "edge"."parent" = "erased"."entity" AND "edge"."parent_id" = "erased"."id"
), "kept1" AS (
  UPDATE "member"
  SET "invited_by_id" = NULL
  WHERE "invited_by_id" IN (SELECT "id" FROM "erased" WHERE "entity" = 0)
    AND "id" NOT IN (SELECT "id" FROM "erased" WHERE "entity" = 0)
), "last2" ("id") AS (
  SELECT "note"."id"
  FROM "note"
  WHERE ("from_id" IN (SELECT "id" FROM "erased" WHERE "entity" = 0) OR "to_id" IN (SELECT "id" FROM "erased" WHERE "entity" = 0))
    AND ("note"."from_id" IS NULL OR "note"."from_id" IN (SELECT "id" FROM "erased" WHERE "entity" = 0))
    AND ("note"."to_id" IS NULL OR "note"."to_id" IN (SELECT "id" FROM "erased" WHERE "entity" = 0))
), "kept2" AS (
  UPDATE "note"
  SET "from_id" = CASE WHEN "from_id" IN (SELECT "id" FROM "erased" WHERE "entity" = 0) THEN NULL ELSE "from_id" END,
    "to_id" = CASE WHEN "to_id" IN (SELECT "id" FROM "erased" WHERE "entity" = 0) THEN NULL ELSE "to_id" END,
    "signed_as" = CASE WHEN "id" IN (SELECT "id" FROM "last2") THEN NULL ELSE "signed_as" END
  WHERE ("from_id" IN (SELECT "id" FROM "erased" WHERE "entity" = 0) OR "to_id" IN (SELECT "id" FROM "erased" WHERE "entity" = 0))
), "last3" ("id") AS (
  SELECT "pin"."id"
  FROM "pin"
  WHERE ("author_id" IN (SELECT "id" FROM "erased" WHERE "entity" = 0) OR "board_id" IN (SELECT "id" FROM "erased" WHERE "entity" = 1))
    AND ("pin"."author_id" IS NULL OR "pin"."author_id" IN (SELECT "id" FROM "erased" WHERE "entity" = 0))
), "kept3" AS (
  UPDATE "pin"
  SET "author_id" = CASE WHEN "author_id" IN (SELECT "id" FROM "erased" WHERE "entity" = 0) THEN NULL ELSE "author_id" END,
    "board_id" = CASE WHEN "board_id" IN (SELECT "id" FROM "erased" WHERE "entity" = 1) THEN NULL ELSE "board_id" END,
    "caption" = CASE WHEN "id" IN (SELECT "id" FROM "last3") THEN NULL ELSE "caption" END
  WHERE ("author_id" IN (SELECT "id" FROM "erased" WHERE "entity" = 0) OR "board_id" IN (SELECT "id" FROM "erased" WHERE "entity" = 1))
), "deleted1" AS (
  DELETE FROM "board"
  WHERE "id" IN (SELECT "id" FROM "erased" WHERE "entity" = 1)
), "deleted0" AS (
  DELETE FROM "member"
  WHERE "id" IN (SELECT "id" FROM "erased" WHERE "entity" = 0)
  RETURNING "id"
)
SELECT 0, "id" FROM "deleted0""#
    );
}

/// A person's own field that says `Erasure.retained` keeps their record
/// field by field (area 15, "The person's own record"; chunk P4b): the
/// statement clears every other marked field and notes when they were
/// erased, the first time, rather than deleting the record; deletes their
/// sign-in state and everything else as ever; and takes each generated
/// field the operation's time. Their record is hidden from then on: from
/// a query, a `get`, a parent or child include, every write and every
/// sign-in lookup, unless a query says `include_erased: true`.
#[test]
fn an_erasure_keeps_a_persons_retained_fields_and_hides_their_record() {
    let plan = planned(
        r#"type Line = Text {
    max_length: 80
}

principal {
    user: {
        subject: Holder.login
    }
}

authentication {
    api_token: {}
}

entity Holder {
    id: Uuid
    login: Line {
        unique: true
    }
    handle: Line? {
        personal: PersonalData.identifying
    }
    policy_number: Line {
        personal: PersonalData.identifying
        erase: Erasure.retained
    }
    plan: Line
    ended_at: Instant?
    invited_by_id: Holder.id? {
        on_delete: OnDelete.cleared
    }
    household_id: Household.id? {
        on_delete: OnDelete.cleared
    }
    changed_at: Instant {
        generated: Generated.on_change
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
        delete: [Access.public]
    }

    retention: {
        after: config.holder_retention
        since: ended_at
    }

    person: true
}

entity Claim {
    id: Uuid
    holder_id: Holder.id {
        on_delete: OnDelete.cascade
    }

    policy: {
        read: [Access.public]
    }
}

entity Household {
    id: Uuid
    owner_id: Holder.id {
        on_delete: OnDelete.cascade
    }

    policy: {
        read: [Access.public]
    }
}

config {
    holder_retention: Duration {
        default: 1825d
    }
}

type HolderLine = Output {
    pick: [Holder.id, Holder.plan]
}

type KeptPolicy = Output {
    pick: [Holder.id, Holder.policy_number]
}

type ClaimWithHolder = Output {
    pick: [Claim.id]
    holder: HolderLine
}

query holders() -> List<HolderLine> {
    from: Holder
    order: [Holder.id asc]
    limit: 10
}

query kept_policies(number: Holder.policy_number) -> List<KeptPolicy> {
    from: Holder
    where: Holder.policy_number == number
    order: [Holder.id asc]
    limit: 10
    include_erased: true
}

query claim_with_holder(claim_id: Claim.id) -> ClaimWithHolder? {
    from: Claim
    where: Claim.id == claim_id
    include: {
        holder: {
            via: Claim.holder_id
        }
    }
}

action forget(holder_id: Holder.id) fails HolderNotFound -> Unit {
    attempt Holder.erase(holder_id)
}
"#
        .to_string(),
    );
    let mut found = None;
    for callable in plan.callables() {
        for site in &callable.sites {
            if let Decoded::Write { plan: Some(id), .. } = &site.decoded {
                found = plan.write(*id).cloned();
            }
        }
    }
    let erase = found.expect("the erasure's plan").plan;
    assert_eq!(
        erase.sql,
        r#"WITH RECURSIVE "erased" ("entity", "id") AS (
  SELECT 0, "holder"."id"
  FROM "holder"
  WHERE "id" = $1
  UNION
  SELECT "edge"."entity", "edge"."id"
  FROM "erased"
  JOIN (
    SELECT 0 AS "parent", "edge1"."holder_id" AS "parent_id", 1 AS "entity", "edge1"."id" AS "id" FROM "claim" AS "edge1"
    UNION ALL
    SELECT 0 AS "parent", "edge2"."owner_id" AS "parent_id", 2 AS "entity", "edge2"."id" AS "id" FROM "household" AS "edge2"
  ) AS "edge" ON "edge"."parent" = "erased"."entity" AND "edge"."parent_id" = "erased"."id"
), "kept1" AS (
  UPDATE "holder"
  SET "invited_by_id" = CASE WHEN "invited_by_id" IN (SELECT "id" FROM "erased" WHERE "entity" = 0) THEN NULL ELSE "invited_by_id" END,
    "household_id" = CASE WHEN "household_id" IN (SELECT "id" FROM "erased" WHERE "entity" = 2) THEN NULL ELSE "household_id" END,
    "changed_at" = $2
  WHERE ("invited_by_id" IN (SELECT "id" FROM "erased" WHERE "entity" = 0) OR "household_id" IN (SELECT "id" FROM "erased" WHERE "entity" = 2))
    AND "id" NOT IN (SELECT "id" FROM "erased" WHERE "entity" = 0)
), "signed_out1" AS (
  DELETE FROM "jadpo_sessions"
  WHERE "principal_id" IN (SELECT "id" FROM "erased" WHERE "entity" = 0)
), "deleted1" AS (
  DELETE FROM "claim"
  WHERE "id" IN (SELECT "id" FROM "erased" WHERE "entity" = 1)
), "deleted2" AS (
  DELETE FROM "household"
  WHERE "id" IN (SELECT "id" FROM "erased" WHERE "entity" = 2)
), "own0" AS (
  UPDATE "holder"
  SET "handle" = NULL,
    "invited_by_id" = CASE WHEN "invited_by_id" IN (SELECT "id" FROM "erased" WHERE "entity" = 0) THEN NULL ELSE "invited_by_id" END,
    "household_id" = CASE WHEN "household_id" IN (SELECT "id" FROM "erased" WHERE "entity" = 2) THEN NULL ELSE "household_id" END,
    "jadpo_erased_at" = COALESCE("jadpo_erased_at", $2),
    "changed_at" = $2
  WHERE "id" IN (SELECT "id" FROM "erased" WHERE "entity" = 0)
  RETURNING "id"
)
SELECT 0, "id" FROM "own0""#
    );
    // Their record is hidden wherever it is reached...
    let erased = "\"jadpo_erased_at\" IS NULL";
    let select = |name: &str| {
        plan.query_named(name)
            .expect("the query")
            .read
            .select
            .sql
            .clone()
    };
    assert!(select("holders").contains(erased), "{}", select("holders"));
    let get = &plan
        .entities()
        .iter()
        .find(|entity| entity.name == "Holder")
        .expect("Holder")
        .get
        .select
        .sql;
    assert!(get.contains(erased), "{get}");
    let parent = &plan
        .query_named("claim_with_holder")
        .expect("the query")
        .read
        .select
        .includes[0]
        .select
        .sql;
    assert!(parent.contains(erased), "{parent}");
    let lookup = plan
        .routes()
        .identity
        .as_ref()
        .and_then(|identity| identity.user.as_ref())
        .and_then(|user| user.lookup.clone())
        .expect("how a token finds its holder");
    assert!(lookup.contains(erased), "{lookup}");
    // ...except by a query that says so.
    assert!(
        !select("kept_policies").contains(erased),
        "{}",
        select("kept_policies")
    );
}

/// A person who signs in is erased with the sign-in state their store
/// keeps, in the statement that erases them (area 15, "Erasure"; chunk
/// P3), whose record is found under the policy letting the caller delete
/// it, hidden or not; and with no policy refusing, writing no row is the
/// person's not-found failure.
#[test]
fn an_erasure_deletes_someone_who_signs_in_with_their_sign_in_state() {
    let plan = planned(
        r#"type Handle = Text {
    max_length: 40
}

principal {
    user: {
        subject: Member.handle
    }
}

authentication {
    api_token: {}
}

entity Member {
    id: Uuid
    handle: Handle {
        unique: true
        personal: PersonalData.identifying
    }

    policy: {
        create: [Access.public]
        read: [id]
        delete: [id]
    }

    person: true
}

action close_account(member: Principal.user) fails MemberNotFound -> Unit {
    attempt Member.erase(member.id)
}
"#
        .to_string(),
    );
    let mut found = None;
    for callable in plan.callables() {
        for site in &callable.sites {
            if let Decoded::Write { plan: Some(id), .. } = &site.decoded {
                found = plan.write(*id).cloned();
            }
        }
    }
    let erase = found.expect("the erasure's plan").plan;
    assert_eq!(
        erase.sql,
        r#"WITH "erased" ("entity", "id") AS (
  SELECT 0, "member"."id"
  FROM "member"
  WHERE "id" = $1
    AND "member"."id" = $2
), "signed_out1" AS (
  DELETE FROM "jadpo_sessions"
  WHERE "principal_id" IN (SELECT "id" FROM "erased" WHERE "entity" = 0)
), "deleted0" AS (
  DELETE FROM "member"
  WHERE "id" IN (SELECT "id" FROM "erased" WHERE "entity" = 0)
  RETURNING "id"
)
SELECT 0, "id" FROM "deleted0""#
    );
    assert!(erase.unpoliced.is_some(), "policy limits it");
    assert!(
        erase.missing.is_some(),
        "no row: the member's not-found failure"
    );
    assert!(erase.refusals.is_empty(), "nothing refuses an erasure");
}

/// An audited entity's statements (area 16, "Audit trail"; chunk B11):
/// each update and delete reads and locks its record first, as the write
/// will; `history` asks whether the caller may read the record, with a
/// column for the field whose own `policy:` narrows reading; and the
/// audit retention deletes the oldest entries by the entity's born name.
#[test]
fn an_audited_entitys_writes_read_their_record_first_and_its_history_asks_its_grants() {
    let plan = planned(
        r#"type Note = Text {
    max_length: 80
}

config {
    audit_retention: Duration {
        default: 2557d
    }
}

principal {
    user: {
        subject: Clerk.handle
    }
}

authentication {
    api_token: {}
}

entity Clerk {
    id: Uuid
    handle: Note {
        unique: true
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}

entity Invoice {
    id: Uuid
    clerk_id: Clerk.id {
        on_delete: OnDelete.restricted
    }
    note: Note?
    discount: Int {
        policy: {
            read: [clerk_id]
            update: [clerk_id]
        }
    }

    policy: {
        create: [Access.public]
        read: [Access.authenticated]
        update: [Access.public]
        delete: [Access.public]
    }

    audit: {
        retention: {
            after: config.audit_retention
        }
    }
}

action annotate(invoice_id: Invoice.id, note: Note) fails InvoiceNotFound -> Invoice {
    return attempt Invoice.update(invoice_id) {
        set: {
            note: note
        }
    }
}

action cancel(invoice_id: Invoice.id) fails InvoiceNotFound -> Unit {
    attempt Invoice.delete(invoice_id)
}
"#
        .to_string(),
    );
    let audits: Vec<&jadpo_std::audit::AuditPlan> = plan
        .writes()
        .iter()
        .filter_map(|write| write.plan.audit.as_ref())
        .collect();
    assert_eq!(audits.len(), 2, "the update and the delete");
    let befores: Vec<&str> = audits
        .iter()
        .map(|audit| {
            audit
                .before
                .as_ref()
                .expect("its record first")
                .sql
                .as_str()
        })
        .collect();
    assert_eq!(
        befores,
        [
            "SELECT \"id\", \"clerk_id\", \"note\", \"discount\"\nFROM \"invoice\"\nWHERE \"id\" = $1\nFOR NO KEY UPDATE",
            "SELECT \"id\", \"clerk_id\", \"note\", \"discount\"\nFROM \"invoice\"\nWHERE \"id\" = $1\nFOR UPDATE",
        ]
    );
    let fields: Vec<&str> = audits[0].fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(fields, ["clerk_id", "note", "discount"]);
    let history = plan.history_of("Invoice").expect("its history");
    assert_eq!(history.restricted, ["discount"]);
    assert_eq!(
        history.access,
        "SELECT TRUE, (\"invoice\".\"clerk_id\" = $3) IS TRUE\nFROM \"invoice\"\nWHERE \"id\" = $1\n  AND $2"
    );
    let retention = plan.audit_retention("Invoice").expect("its retention");
    assert_eq!(
        retention.sql,
        "WITH \"jadpo_due\" AS (\n  SELECT \"entity\", \"record_id\", \"seq\"\n  FROM \"jadpo_audit\"\n  WHERE \"entity\" = $1 AND \"at\" < $2\n  ORDER BY \"at\", \"record_id\", \"seq\"\n  LIMIT 500\n  FOR UPDATE SKIP LOCKED\n)\nDELETE FROM \"jadpo_audit\"\nWHERE (\"entity\", \"record_id\", \"seq\") IN (SELECT \"entity\", \"record_id\", \"seq\" FROM \"jadpo_due\")\nRETURNING \"seq\""
    );
    assert!(
        plan.history_of("Clerk").is_none(),
        "an unaudited entity has none"
    );
}

/// What a history keeps (area 16; chunk B16): a delete whose cascade
/// deletes or clears audited records reads each first, a password's hash
/// is kept as changed only, and a field's own retention blanks the
/// history's copies of it in the statement that clears the value and in
/// one of their own.
#[test]
fn a_delete_reads_what_its_cascade_reaches_and_a_fields_retention_reaches_its_history() {
    let plan = planned(
        r#"type Note = Text {
    max_length: 80
}

config {
    note_retention: Duration {
        default: 30d
    }
}

entity Shelf {
    id: Uuid

    policy: {
        create: [Access.public]
        delete: [Access.public]
    }
}

entity Box {
    id: Uuid
    shelf_id: Shelf.id {
        on_delete: OnDelete.cascade
    }
    note: Note? {
        retention: {
            after: config.note_retention
            since: packed_at
        }
    }
    packed_at: Instant {
        generated: Generated.on_create
    }
    lock: PasswordHash?

    policy: {
        create: [Access.public]
    }

    audit: {}
}

entity Label {
    id: Uuid
    shelf_id: Shelf.id? {
        on_delete: OnDelete.cleared
    }

    policy: {
        create: [Access.public]
    }

    audit: {}
}

action clear_shelf(shelf_id: Shelf.id) fails ShelfNotFound -> Unit {
    attempt Shelf.delete(shelf_id)
}
"#
        .to_string(),
    );
    let cascades: Vec<&jadpo_std::audit::CascadePlan> = plan
        .writes()
        .iter()
        .filter_map(|write| write.plan.cascades.as_ref())
        .collect();
    assert_eq!(cascades.len(), 1, "the delete of a shelf");
    assert_eq!(cascades[0].entity, "Shelf");
    let reached: Vec<(&str, bool)> = cascades[0]
        .reached
        .iter()
        .map(|reached| (reached.plan.entity.as_str(), reached.after.is_some()))
        .collect();
    assert_eq!(reached, [("Box", false), ("Label", true)]);
    assert!(
        cascades[0].reached[0].sql.ends_with("FOR UPDATE")
            && cascades[0].reached[1].sql.ends_with("FOR NO KEY UPDATE"),
        "{cascades:?}"
    );
    let fields = &cascades[0].reached[0].plan.fields;
    let field = |name: &str| fields.iter().find(|field| field.name == name).expect(name);
    assert_eq!(field("note").since.as_deref(), Some("packed_at"));
    assert!(
        field("lock").sealed,
        "a password's hash is kept as changed only"
    );
    let kinds: Vec<String> = plan
        .purges()
        .iter()
        .filter(|purge| purge.entity == "Box")
        .map(|purge| purge.what())
        .collect();
    assert_eq!(
        kinds,
        [
            "the retention of `Box.note`",
            "the retention of `Box.note` in its history"
        ]
    );
    let cleared = plan
        .purges()
        .iter()
        .find(|purge| purge.kind == PurgeKind::FieldRetention("note".into()))
        .expect("the note's retention");
    assert!(
        cleared.sql.starts_with("WITH \"cleared\" AS (")
            && cleared
                .sql
                .contains("\"copies\" AS (\n  UPDATE \"jadpo_audit\""),
        "{}",
        cleared.sql
    );
}

/// A person's erasure in a store whose records refer to them (area 15,
/// "Records in another store"; chunk P4c): it starts from the `id` it is
/// given, with no person's table, and deletes and keeps as it would in their
/// own, asking which of many people it holds anything of through the
/// references to them. Each person it deletes there it returns, so they are
/// erased in their own right. No foreign key holds any of it.
#[test]
fn an_erasure_in_another_store_starts_from_the_id_it_is_given() {
    let db = Database::default();
    let project = project_of(
        &db,
        &[
            (
                "app.jadpo",
                "application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        archive: {
            driver: Driver.postgres
        }
        erasures: {
            driver: Driver.postgres
        }
    }
    privacy: {
        erasure_log: {
            store: erasures
        }
    }
}
",
            ),
            (
                "domains/club/entities/member.jadpo",
                "entity Member {
    id: Uuid
    handle: Email {
        personal: PersonalData.identifying
    }

    person: true
}
",
            ),
            (
                "domains/club/entities/old_todo.jadpo",
                "use club/entities { Member }

entity OldTodo {
    id: Uuid
    owner_id: Member.id {
        erase: Erasure.deleted
    }

    store: archive
}
",
            ),
            (
                "domains/club/entities/old_review.jadpo",
                "use club/entities { Member }

entity OldReview {
    id: Uuid
    author_id: Member.id? {
        erase: Erasure.anonymised
    }
    signed_as: Email? {
        personal: PersonalData.identifying
    }

    store: archive
}
",
            ),
            (
                "domains/club/entities/patient.jadpo",
                "use club/entities { Member }

entity Patient {
    id: Uuid
    guardian_id: Member.id {
        erase: Erasure.deleted
    }

    person: true

    store: archive
}
",
            ),
        ],
    );
    let plan = Plan::build(&db, project);
    let erasure = &plan.events().erasure;
    assert_eq!(
        erasure.log,
        Some(jadpo_std::erasure::ErasureLog::Database {
            store: "erasures".to_string()
        })
    );
    let member = erasure.person("Member").expect("a member's erasure");
    assert_eq!(
        member.subscribers,
        ["erasure in archive", "erasure log"],
        "{member:?}"
    );
    assert_eq!(member.own.store, "main");
    assert_eq!(
        member.own.present,
        r#"SELECT "id" FROM "member" WHERE "id" = ANY($1::uuid[])"#
    );
    assert_eq!(member.own.people, [(0, "Member".to_string())]);
    let [archive] = member.elsewhere.as_slice() else {
        panic!("one other store: {member:?}");
    };
    assert_eq!(archive.store, "archive");
    assert_eq!(
        archive.sql,
        r#"WITH RECURSIVE "erased" ("entity", "id") AS (
  SELECT 0, $1::uuid
  UNION
  SELECT "edge"."entity", "edge"."id"
  FROM "erased"
  JOIN (
    SELECT 0 AS "parent", "edge1"."owner_id" AS "parent_id", 1 AS "entity", "edge1"."id" AS "id" FROM "old_todo" AS "edge1"
    UNION ALL
    SELECT 0 AS "parent", "edge2"."guardian_id" AS "parent_id", 2 AS "entity", "edge2"."id" AS "id" FROM "patient" AS "edge2"
  ) AS "edge" ON "edge"."parent" = "erased"."entity" AND "edge"."parent_id" = "erased"."id"
), "kept1" AS (
  UPDATE "old_review"
  SET "author_id" = NULL,
    "signed_as" = NULL
  WHERE "author_id" IN (SELECT "id" FROM "erased" WHERE "entity" = 0)
), "deleted1" AS (
  DELETE FROM "old_todo"
  WHERE "id" IN (SELECT "id" FROM "erased" WHERE "entity" = 1)
), "deleted2" AS (
  DELETE FROM "patient"
  WHERE "id" IN (SELECT "id" FROM "erased" WHERE "entity" = 2)
  RETURNING "id"
)
SELECT 2, "id" FROM "deleted2""#
    );
    assert_eq!(archive.people, [(2, "Patient".to_string())]);
    assert!(
        archive.present.contains(r#"FROM "old_todo""#)
            && archive.present.contains(r#"FROM "patient""#)
            && archive.present.contains(r#"FROM "old_review""#),
        "{}",
        archive.present
    );
    let patient = erasure.person("Patient").expect("a patient's erasure");
    assert_eq!(patient.own.store, "archive");
    assert!(patient.elsewhere.is_empty());
    assert_eq!(patient.subscribers, ["erasure log"]);
    // Nothing else asked, and no statement in the plan names a person's
    // table in the wrong store.
    assert!(!archive.sql.contains(r#""member""#), "{}", archive.sql);
}

/// A project in the layout of an application, of these files.
fn project_of(db: &Database, files: &[(&str, &str)]) -> Project {
    let inputs = files
        .iter()
        .map(|(path, text)| File::new(db, (*path).to_string(), (*text).to_string()))
        .collect();
    Project::new(
        db,
        inputs,
        Vec::new(),
        Layout::Project,
        Default::default(),
        Vec::new(),
    )
}

/// A related record's condition (area 6, "Filtering by a related record";
/// chunk 10.11c) is an `EXISTS` under its entity's policy in the statement
/// a caller runs, and without it in the one a call with no caller runs.
#[test]
fn a_related_record_is_under_its_policy_only_with_a_caller() {
    let plan = plan();
    let read = &plan
        .query_named("projects_with_open_todos")
        .expect("planned")
        .read;
    assert!(
        read.select.sql.contains(r#"EXISTS (SELECT 1 FROM "todo" WHERE "todo"."project_id" = "project"."id" AND "status" = $1 AND "todo"."owner_id" = $2)"#),
        "{}",
        read.select.sql
    );
    let unpoliced = read
        .select
        .unpoliced
        .as_deref()
        .expect("a statement without policy");
    assert!(
        unpoliced.contains(r#"EXISTS (SELECT 1 FROM "todo" WHERE "todo"."project_id" = "project"."id" AND "status" = $1)"#),
        "{unpoliced}"
    );
    assert!(!unpoliced.contains("owner_id"), "{unpoliced}");
}
