//! Flags decided by tenant against live PostgreSQL (area 16, "A flag for
//! each tenant"; chunk B17): a billing app shared by customer companies,
//! whose invoices are laid out by the new template once a company has
//! `new_invoices`. An operator turns it on for Northwind alone with
//! `jadpo flags set new_invoices --tenants <id>`; then every Northwind
//! member's invoice comes out in it, in the route that raises and shows
//! one and in the subscriber that prints it with no caller, and Contoso's
//! stay classic. `GET /flags?tenant=<id>` answers a company's flag to its
//! members, and to anyone else, a member of another company or nobody's,
//! answers exactly what it answers for a company that doesn't exist or
//! for none: a caller learns neither the value nor whether the company is
//! there.
//!
//! The same requests run here through `jadpo dev`, interpreted, and
//! compiled through a native deployable (`deployable.rs`, "flags decided
//! by tenant").
//!
//! The server is the one `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips them.

use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::http::{Dev, jadpo, tempdir, write};

/// The project's files, by path.
pub(crate) fn files() -> Vec<(String, String)> {
    FILES
        .iter()
        .map(|(path, text)| (path.to_string(), text.to_string()))
        .collect()
}

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        r#"use billing/entities { Member }

application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
    }
}

principal {
    user: {
        subject: Member.handle
    }
}
"#,
    ),
    (
        "authentication.jadpo",
        r#"authentication {
    api_token: {}
}
"#,
    ),
    (
        "config.jadpo",
        r#"config {
    database_url: PostgresUrl
}
"#,
    ),
    (
        "domains/billing/actions/add_member.jadpo",
        r#"use billing/entities { Company, CompanyMembership, CompanyNotFound, Member, MemberNotFound }
use billing/types { CompanyRole }

/// Gives a member a role in a company; only its owners may.
action add_member(
    company_id: Company.id,
    member_id: Member.id,
    role: CompanyRole
) fails CompanyNotFound, MemberNotFound -> CompanyMembership {
    return attempt CompanyMembership.create {
        set: {
            company_id: company_id
            member_id: member_id
            role: role
        }
    }
}
"#,
    ),
    (
        "domains/billing/actions/admit.jadpo",
        r#"use billing/entities { Company, CompanyMembership, CompanyNotFound, Member, MemberNotFound }
use billing/types { CompanyRole, MembershipCard }
use billing/actions { add_member }

/// Who joins a company, in what role.
type Admit = Input {
    member_id: Member.id
    role: CompanyRole
}

/// Gives a member a role in a company; only its owners may.
action admit(
    company_id: Company.id,
    input: Admit
) fails CompanyNotFound, MemberNotFound -> MembershipCard {
    var membership: CompanyMembership = attempt add_member(company_id, input.member_id, input.role)
    return MembershipCard {
        id: membership.id
        role: membership.role
    }
}
"#,
    ),
    (
        "domains/billing/actions/choose_layout.jadpo",
        r#"use billing/entities { Invoice }
use billing/types { InvoiceLayout }

/// The layout an invoice is printed with, chosen for its company.
action choose_layout(invoice: Invoice) -> InvoiceLayout {
    if (flags.new_invoices(invoice.company_id)) {
        return InvoiceLayout.banded
    }
    return InvoiceLayout.classic
}
"#,
    ),
    (
        "domains/billing/actions/choose_layout.test.jadpo",
        r#"use billing/entities { Company, Member }
use billing/types { InvoiceLayout, InvoiceView }
use billing/actions { RaiseInvoice, found_company, raise_invoice, register }

test "an invoice is in the classic appears_in by default" {
    var ann: Member = attempt register("ann")
    var northwind: Company = found_company("Northwind", Principal.user(ann))
    var first_bill: InvoiceView = attempt raise_invoice(
        RaiseInvoice {
            company_id: northwind.id
            title: "March"
        }
    )
    assert first_bill.appears_in == InvoiceLayout.classic
}

test "a company given the new invoices has them" {
    flags: {
        new_invoices: true
    }
    var ann: Member = attempt register("ann")
    var northwind: Company = found_company("Northwind", Principal.user(ann))
    var first_bill: InvoiceView = attempt raise_invoice(
        RaiseInvoice {
            company_id: northwind.id
            title: "March"
        }
    )
    assert first_bill.appears_in == InvoiceLayout.banded
}
"#,
    ),
    (
        "domains/billing/actions/found_company.jadpo",
        r#"use billing/entities { Company, CompanyMembership }
use billing/types { CompanyRole, Label }

/// Starts a company with its founder as its owner.
action found_company(name: Label, founder: Principal.user) -> Company {
    var company: Company = Company.create {
        set: {
            name: name
        }
    }
    var owner: CompanyMembership = CompanyMembership.create {
        set: {
            company_id: company.id
            member_id: founder.id
            role: CompanyRole.owner
        }
    }
    assert owner.role == CompanyRole.owner
    return company
}
"#,
    ),
    (
        "domains/billing/actions/join.jadpo",
        r#"use billing/entities { Member }
use billing/types { Handle, Joined }
use billing/failures { HandleTaken }
use billing/actions { register }

/// Joins as a new member, signed in.
action join(handle: Handle) fails HandleTaken -> Joined {
    var member: Member = attempt register(handle)
    return Joined {
        id: member.id
        token: sessions.issue_token(member.id)
    }
}
"#,
    ),
    (
        "domains/billing/actions/print_invoice.jadpo",
        r#"use billing/entities { Invoice, InvoiceNotFound }
use billing/types { InvoiceLayout }
use billing/actions { choose_layout }

/// Prints an invoice in its company's layout.
action print_invoice(invoice_id: Invoice.id) fails InvoiceNotFound -> Unit {
    var invoice: Invoice = attempt Invoice.get(invoice_id)
    var print_as: InvoiceLayout = choose_layout(invoice)
    Invoice.update(invoice) {
        set: {
            printed_as: print_as
        }
    }
}
"#,
    ),
    (
        "domains/billing/actions/raise_invoice.jadpo",
        r#"use billing/entities { Company, CompanyNotFound, Invoice }
use billing/types { InvoiceView, Label }
use billing/actions { choose_layout }
use billing/events { InvoiceRaised }

/// What raising an invoice takes.
type RaiseInvoice = Input {
    company_id: Company.id
    title: Label
}

/// Raises an invoice; it is printed in a subscriber.
action raise_invoice(input: RaiseInvoice) fails CompanyNotFound -> InvoiceView {
    var invoice: Invoice = attempt Invoice.create {
        set: {
            company_id: input.company_id
            title: input.title
            printed_as: none
        }
    }
    emit InvoiceRaised {
        invoice_id: invoice.id
        company_id: invoice.company_id
    }
    return InvoiceView {
        id: invoice.id
        title: invoice.title
        printed_as: invoice.printed_as
        appears_in: choose_layout(invoice)
    }
}
"#,
    ),
    (
        "domains/billing/actions/register.jadpo",
        r#"use billing/entities { Member }
use billing/types { Handle }
use billing/failures { HandleTaken }

/// Signs a new member up; anyone may.
action register(handle: Handle) fails HandleTaken -> Member {
    return attempt Member.create {
        set: {
            handle: handle
        }
        conflict: {
            Member.handle: HandleTaken
        }
    }
}
"#,
    ),
    (
        "domains/billing/actions/show_invoice.jadpo",
        r#"use billing/entities { Invoice, InvoiceNotFound }
use billing/types { InvoiceView }
use billing/actions { choose_layout }

/// An invoice, with the layout it is shown in now.
action show_invoice(invoice_id: Invoice.id) fails InvoiceNotFound -> InvoiceView {
    var invoice: Invoice = attempt Invoice.get(invoice_id)
    return InvoiceView {
        id: invoice.id
        title: invoice.title
        printed_as: invoice.printed_as
        appears_in: choose_layout(invoice)
    }
}
"#,
    ),
    (
        "domains/billing/actions/start_company.jadpo",
        r#"use billing/entities { Company }
use billing/types { CompanyCard, Label }
use billing/actions { found_company }

/// What starting a company takes.
type StartCompany = Input {
    name: Label
}

/// Starts a company with its founder as its owner.
action start_company(input: StartCompany, founder: Principal.user) -> CompanyCard {
    var company: Company = found_company(input.name, founder)
    return CompanyCard {
        id: company.id
        name: company.name
    }
}
"#,
    ),
    (
        "domains/billing/entities/company.jadpo",
        r#"use billing/types { CompanyRole, Label }

/// A customer: the tenant every other record belongs to.
entity Company {
    id: Uuid
    name: Label

    policy: {
        read: [CompanyRole.owner, CompanyRole.viewer]
    }
}
"#,
    ),
    (
        "domains/billing/entities/company_membership.jadpo",
        r#"use billing/entities { Company, Member }
use billing/types { CompanyRole }

/// A member's role in a company.
entity CompanyMembership {
    id: Uuid
    company_id: Company.id {
        on_delete: OnDelete.cascade
    }
    member_id: Member.id {
        on_delete: OnDelete.cascade
    }
    role: CompanyRole

    membership: {
        scope: company_id
        member: member_id
        role: role
    }

    policy: {
        create: [CompanyRole.owner]
        read: [CompanyRole.owner, member_id]
    }
}
"#,
    ),
    (
        "domains/billing/entities/invoice.jadpo",
        r#"use billing/entities { Company }
use billing/types { CompanyRole, InvoiceLayout, Label }

/// A bill sent to a customer of a company.
entity Invoice {
    id: Uuid
    company_id: Company.id {
        on_delete: OnDelete.cascade
    }
    title: Label
    printed_as: InvoiceLayout?

    policy: {
        create: [CompanyRole.owner]
        read: [CompanyRole.owner, CompanyRole.viewer, Access.system]
        update: [Access.system]
    }
}
"#,
    ),
    (
        "domains/billing/entities/member.jadpo",
        r#"use billing/types { Handle }

/// Someone who signs in.
entity Member {
    id: Uuid
    handle: Handle {
        unique: true
    }

    policy: {
        create: [Access.public]
        read: [id]
        tenant: Tenancy.shared
    }
}
"#,
    ),
    (
        "domains/billing/events/invoice_raised.jadpo",
        r#"use billing/entities { Company, Invoice }

/// An invoice was raised.
type InvoiceRaised = Event {
    invoice_id: Invoice.id
    company_id: Company.id
}
"#,
    ),
    (
        "domains/billing/failures/handle_taken.jadpo",
        r#"type HandleTaken = Failure {
    kind: FailureKind.conflict
    message: "That handle is taken."
}
"#,
    ),
    (
        "domains/billing/routes/companies.jadpo",
        r#"use billing/entities { Company }
use billing/types { CompanyCard, MembershipCard }
use billing/actions { Admit, StartCompany, admit, start_company }

/// Companies and who belongs to them.
routes Companies {
    prefix: /companies

    /// Starts a company, its caller its owner.
    POST / {
        input: StartCompany
        output: CompanyCard
        status: SuccessStatus.created
        run: start_company(input, current_principal.user)
    }

    /// Gives a member a role in a company.
    POST /{company_id: Company.id}/members {
        input: Admit
        output: MembershipCard
        status: SuccessStatus.created
        run: admit(company_id, input)
    }
}
"#,
    ),
    (
        "domains/billing/routes/invoices.jadpo",
        r#"use billing/entities { Invoice }
use billing/types { InvoiceView }
use billing/actions { RaiseInvoice, raise_invoice, show_invoice }

/// A company's invoices.
routes Invoices {
    prefix: /invoices

    /// Raises an invoice.
    POST / {
        input: RaiseInvoice
        output: InvoiceView
        status: SuccessStatus.created
        run: raise_invoice(input)
    }

    /// An invoice, with the layout it is shown in.
    GET /{invoice_id: Invoice.id} {
        output: InvoiceView
        run: show_invoice(invoice_id)
    }
}
"#,
    ),
    (
        "domains/billing/routes/members.jadpo",
        r#"use billing/types { Handle, Joined }
use billing/actions { join }

/// Members.
routes Members {
    prefix: /members

    /// Joins, signed in.
    POST /{handle: Handle} {
        authentication: RouteAuthentication.none
        output: Joined
        status: SuccessStatus.created
        run: join(handle)
    }
}
"#,
    ),
    (
        "domains/billing/subscribers/print_raised.jadpo",
        r#"use billing/actions { print_invoice }
use billing/events { InvoiceRaised }

/// Prints each invoice raised.
subscriber print_raised {
    on: InvoiceRaised
    run: print_invoice(event.invoice_id)
}
"#,
    ),
    (
        "domains/billing/types/company_card.jadpo",
        r#"use billing/entities { Company }

/// A company as its members see it.
type CompanyCard = Output {
    pick: [Company.id, Company.name]
}
"#,
    ),
    (
        "domains/billing/types/company_role.jadpo",
        r#"/// What a member may do in a company.
type CompanyRole = Enum {
    owner
    viewer
}
"#,
    ),
    (
        "domains/billing/types/handle.jadpo",
        r#"type Handle = Text {
    min_length: 3
    max_length: 40
}
"#,
    ),
    (
        "domains/billing/types/invoice_layout.jadpo",
        r#"/// How an invoice is laid out.
type InvoiceLayout = Enum {
    classic
    banded
}
"#,
    ),
    (
        "domains/billing/types/invoice_view.jadpo",
        r#"use billing/entities { Invoice }
use billing/types { InvoiceLayout }

/// An invoice as its company's members see it.
type InvoiceView = Output {
    pick: [Invoice.id, Invoice.title]
    printed_as: InvoiceLayout?
    appears_in: InvoiceLayout
}
"#,
    ),
    (
        "domains/billing/types/joined.jadpo",
        r#"use billing/entities { Member }

/// A member who has just joined, and the token they sign in with.
type Joined = Output {
    id: Member.id
    token: ApiToken
}
"#,
    ),
    (
        "domains/billing/types/label.jadpo",
        r#"type Label = Text {
    min_length: 1
    max_length: 80
}
"#,
    ),
    (
        "domains/billing/types/membership_card.jadpo",
        r#"use billing/entities { CompanyMembership }

/// A member's role in a company.
type MembershipCard = Output {
    pick: [CompanyMembership.id, CompanyMembership.role]
}
"#,
    ),
    (
        "flags.jadpo",
        r#"flags {
    /// Invoices laid out by the new template.
    new_invoices: Bool {
        default: false
        owner: "billing"
        expires: "2099-01-31"
        by: FlagKey.tenant
        client: true
    }
}
"#,
    ),
    (
        "policy.jadpo",
        r#"use billing/entities { Company }
use billing

policy {
    tenant: Company
    actions: {
        billing.found_company: [Access.authenticated]
    }
}
"#,
    ),
];

/// What a request is answered: `send(method, path, token, body)` gives
/// the status and the body.
pub(crate) type Send<'a> = dyn Fn(&str, &str, Option<&str>, &str) -> (u16, String) + 'a;

fn parsed(body: &str) -> Value {
    serde_json::from_str(body).unwrap_or_else(|_| panic!("not JSON: {body}"))
}

/// Waits up to 30 seconds for `ready`.
fn eventually(what: &str, ready: impl Fn() -> bool) {
    let started = Instant::now();
    while !ready() {
        assert!(started.elapsed() < Duration::from_secs(30), "{what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Every host answers these the same way: the project at `root` served
/// against the database at `url`, reached through `send`.
pub(crate) fn one_company_gets_its_flag(root: &Path, url: &str, send: &Send<'_>) {
    let joined = |handle: &str| {
        let (status, body) = send("POST", &format!("/members/{handle}"), None, "");
        assert_eq!(status, 201, "{body}");
        let joined = parsed(&body);
        (
            joined["id"].as_str().expect("an id").to_string(),
            joined["token"].as_str().expect("a token").to_string(),
        )
    };
    let (_, ann) = joined("ann");
    let (bob_id, bob) = joined("bob");
    let (_, carol) = joined("carol");
    let (_, dave) = joined("dave");
    let company = |token: &str, name: &str| {
        let (status, body) = send(
            "POST",
            "/companies",
            Some(token),
            &json!({ "name": name }).to_string(),
        );
        assert_eq!(status, 201, "{body}");
        parsed(&body)["id"].as_str().expect("an id").to_string()
    };
    let northwind = company(&ann, "Northwind");
    let contoso = company(&carol, "Contoso");
    let (status, body) = send(
        "POST",
        &format!("/companies/{northwind}/members"),
        Some(&ann),
        &json!({ "member_id": bob_id, "role": "viewer" }).to_string(),
    );
    assert_eq!(status, 201, "{body}");
    let flags = |token: &str, tenant: Option<&str>| {
        let path = match tenant {
            Some(tenant) => format!("/flags?tenant={tenant}"),
            None => "/flags".to_string(),
        };
        send("GET", &path, Some(token), "")
    };
    // Before any change, Northwind's members get the default.
    assert_eq!(
        flags(&ann, Some(&northwind)),
        (200, r#"{"new_invoices":false}"#.to_string())
    );

    // The operator turns it on for Northwind alone.
    let set = jadpo(
        root,
        &[
            "flags",
            "set",
            "new_invoices",
            "--tenants",
            &northwind,
            "--url",
            url,
        ],
    );
    assert_eq!(set.code, 0, "{}{}", set.stdout, set.stderr);
    assert!(
        set.stdout
            .contains("true for 1 named tenant; false (the default) for everyone else"),
        "{}",
        set.stdout
    );
    let listed = jadpo(root, &["flags", "list", "--url", url]);
    assert_eq!(listed.code, 0, "{}{}", listed.stdout, listed.stderr);
    assert!(listed.stdout.contains("1 tenant"), "{}", listed.stdout);
    // Each server, a deployable's every worker, reads the state again
    // once it is due: all of them have it a refresh after the change.
    std::thread::sleep(Duration::from_millis(
        u64::try_from(jadpo_runtime::flags::REFRESH_MS).unwrap_or(5_000) + 500,
    ));
    eventually("every server has it within ten seconds", || {
        flags(&ann, Some(&northwind)) == (200, r#"{"new_invoices":true}"#.to_string())
    });

    // Every member of Northwind gets it, in the route and in the
    // subscriber that prints with no caller; Contoso doesn't.
    let raise = |token: &str, company: &str| {
        let (status, body) = send(
            "POST",
            "/invoices",
            Some(token),
            &json!({ "company_id": company, "title": "March" }).to_string(),
        );
        assert_eq!(status, 201, "{body}");
        parsed(&body)
    };
    let shown = |token: &str, invoice: &str| {
        let (status, body) = send("GET", &format!("/invoices/{invoice}"), Some(token), "");
        assert_eq!(status, 200, "{body}");
        parsed(&body)
    };
    let northwinds = raise(&ann, &northwind);
    assert_eq!(northwinds["appears_in"], "banded", "{northwinds}");
    let northwinds = northwinds["id"].as_str().expect("an id").to_string();
    let contosos = raise(&carol, &contoso);
    assert_eq!(contosos["appears_in"], "classic", "{contosos}");
    let contosos = contosos["id"].as_str().expect("an id").to_string();
    eventually("the subscriber prints both", || {
        shown(&ann, &northwinds)["printed_as"] != Value::Null
            && shown(&carol, &contosos)["printed_as"] != Value::Null
    });
    for token in [&ann, &bob] {
        let seen = shown(token, &northwinds);
        assert_eq!(seen["appears_in"], "banded", "{seen}");
        assert_eq!(seen["printed_as"], "banded", "{seen}");
    }
    let seen = shown(&carol, &contosos);
    assert_eq!(seen["appears_in"], "classic", "{seen}");
    assert_eq!(seen["printed_as"], "classic", "{seen}");

    // `GET /flags` answers a company's flag to its members alone.
    assert_eq!(
        flags(&bob, Some(&northwind)),
        (200, r#"{"new_invoices":true}"#.to_string())
    );
    assert_eq!(
        flags(&carol, Some(&contoso)),
        (200, r#"{"new_invoices":false}"#.to_string())
    );
    let nobody = "00000000-0000-4000-8000-000000000000";
    for token in [&carol, &dave] {
        let none = flags(token, None);
        assert_eq!(none, (200, "{}".to_string()));
        assert_eq!(flags(token, Some(&northwind)), none, "not a member");
        assert_eq!(flags(token, Some(nobody)), none, "no such company");
    }
    assert_eq!(flags(&ann, None), (200, "{}".to_string()));
    let (status, body) = flags(&ann, Some("northwind"));
    assert_eq!(status, 422, "{body}");
    assert!(body.contains(r#""field":"tenant""#), "{body}");
}

/// The project written into a folder of its own, migrated and recorded.
fn project() -> tempdir::Dir {
    let dir = tempdir::Dir::new("tenant-flags");
    for (path, text) in FILES {
        write(dir.path(), path, text);
    }
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        let done = jadpo(dir.path(), args);
        assert_eq!(done.code, 0, "{args:?}: {}{}", done.stdout, done.stderr);
    }
    dir
}

#[test]
fn one_companys_members_all_get_its_flag_on_jadpo_dev() {
    if !jadpo_test::live() {
        return;
    }
    let dir = project();
    let checked = jadpo(dir.path(), &["check"]);
    assert_eq!(checked.code, 0, "{}{}", checked.stdout, checked.stderr);
    let tested = jadpo(dir.path(), &["test"]);
    assert_eq!(tested.code, 0, "{}{}", tested.stdout, tested.stderr);
    let dev = Dev::start(dir.path());
    one_company_gets_its_flag(dir.path(), dev.url(), &|method, path, token, body| {
        let bearer = token.map(|token| format!("Bearer {token}"));
        let headers: Vec<(&str, &str)> = bearer
            .as_deref()
            .map(|bearer| vec![("authorization", bearer)])
            .unwrap_or_default();
        let reply = dev.send(method, path, &headers, body);
        (reply.status, reply.body().to_string())
    });
}

/// The other option is refused before the database is read: nothing reads
/// a named user of a flag decided by tenant.
#[test]
fn a_flag_decided_by_tenant_names_no_users() {
    let dir = project();
    let refused = jadpo(
        dir.path(),
        &[
            "flags",
            "set",
            "new_invoices",
            "--users",
            "0192f1c4-7a3e-7c1d-9b2a-5e6f7a8b9c0d",
        ],
    );
    assert_eq!(refused.code, 2, "{}{}", refused.stdout, refused.stderr);
    assert!(
        refused
            .stderr
            .contains("`new_invoices` is decided by tenant, so it names no users"),
        "{}",
        refused.stderr
    );
    assert!(
        refused.stderr.contains("cli.flags_arguments"),
        "{}",
        refused.stderr
    );
}
