# Keep customers' data apart
<!-- topic: guide-keep-customers-data-apart -->

By the end of this guide you'll have a work tracker that many companies share, where each
company's projects and chores stay its own. You name the entity that is a customer, and
every record then belongs to one. People see a company's records only if they belong to it.
That holds for every query and write in the app, with no filter for you to remember.

You start from an app where people sign in, with an action called `register` that
stores a new `Member`, and with queries and output types for projects and chores.
[Add sign-in](05-add-sign-in.md) and [Query records](03-query-records.md) show how to
write those. Everything else this page uses is shown.

```jadpo check project=guide-tenancy file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "work_session"
    }
}
```

```jadpo check project=guide-tenancy file=domains/work/failures/handle_taken.jadpo hidden
type HandleTaken = Failure {
    kind: FailureKind.conflict
    message: "That handle is taken."
}
```

```jadpo check project=guide-tenancy file=domains/work/actions/register.jadpo hidden
use work/entities { Member }
use work/types { Handle }
use work/failures { HandleTaken }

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
```

```jadpo check project=guide-tenancy file=domains/work/types/project_card.jadpo hidden
use work/entities { Project }

/// A project as members see it.
type ProjectCard = Output {
    pick: [Project.id, Project.name]
}
```

```jadpo check project=guide-tenancy file=domains/work/types/chore_card.jadpo hidden
use work/entities { Chore }

/// A chore on its own.
type ChoreCard = Output {
    pick: [Chore.id, Chore.title]
}
```

```jadpo check project=guide-tenancy file=domains/work/types/chore_view.jadpo hidden
use work/entities { Chore }
use work/types { ProjectCard }

/// A chore with the project it belongs to.
type ChoreView = Output {
    pick: [Chore.id, Chore.title]
    project: ProjectCard
}
```

```jadpo check project=guide-tenancy file=domains/work/actions/start_project.jadpo hidden
use work/entities { Company, CompanyNotFound, Project }
use work/types { Label, ProjectCard }

/// Starts a project in a company.
action start_project(company_id: Company.id, name: Label) fails CompanyNotFound -> ProjectCard {
    var project: Project = attempt Project.create {
        set: {
            company_id: company_id
            name: name
        }
    }
    return ProjectCard {
        id: project.id
        name: project.name
    }
}
```

```jadpo check project=guide-tenancy file=domains/work/queries/company_chores.jadpo hidden
use work/entities { Chore, Company }
use work/types { ChoreView }

/// A company's chores, each with its project.
query company_chores(company_id: Company.id) -> List<ChoreView> {
    from: Chore
    where: Chore.company_id == company_id
    order: [Chore.title asc]
    limit: 100
    include: {
        project: Chore.project_id
    }
}
```

## Name the tenant

A tenant is one customer whose data is kept apart, here a `Company`. The root
`policy.jadpo` says so once.

`policy.jadpo`:

```jadpo check project=guide-tenancy file=policy.jadpo
use work/entities { Company }
use work

policy {
    tenant: Company
    actions: {
        work.found_company: [Access.authenticated]
    }
}
```

- `tenant: Company` names the entity whose records are the tenants.
- `actions:` says who may run an action that no entity's own `policy:` covers. Here anyone
  signed in may start a company.

Naming a tenant adds a rule to every entity: it needs a reference to `Company`. Leave one out
and `jadpo check` refuses it:

```text
error: `Note` doesn't belong to a `Company`
 --> domains/work/entities/note.jadpo:4:8
  |
4 | entity Note {
  |        ^^^^ no reference to `Company`
  reason: Root `policy { }` names `Company` as the tenant, so every entity carries its own reference to it and its grants apply only within the `Company`s where the caller has a membership; an entity every tenant shares says `tenant: Tenancy.shared`.
  next: Add a field typed `Company.id` to `Note`, or `tenant: Tenancy.shared` to its `policy:` (agent)
  rule: policy.scope_missing
  help: https://jadpo.dev/docs/errors/policy.scope_missing
```

`Member` is the other way out. It is who people sign in as, and someone can belong to
several companies, so its records belong to none.

`app.jadpo`:

```jadpo check project=guide-tenancy file=app.jadpo
use work/entities { Member }

application {}

principal {
    user: {
        subject: Member.handle
    }
}
```

`domains/work/types/handle.jadpo`:

```jadpo check project=guide-tenancy file=domains/work/types/handle.jadpo
type Handle = Text {
    min_length: 3
    max_length: 40
}
```

`domains/work/entities/member.jadpo`:

```jadpo check project=guide-tenancy file=domains/work/entities/member.jadpo
use work/types { Handle }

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
```

- `subject: Member.handle`, in `app.jadpo`, says people sign in as a `Member`, found by
  their unique `handle`.
- `read: [id]` lets a member read only their own record.
- `tenant: Tenancy.shared` says members belong to no company. A person reads a note saying
  so when it goes in.

## Say who belongs where

People belong to a company with a role, which decides what they may do there.

`domains/work/types/company_role.jadpo`:

```jadpo check project=guide-tenancy file=domains/work/types/company_role.jadpo
/// What a member may do in a company.
type CompanyRole = Enum {
    owner
    viewer
}
```

`Label` is the short text a company, a project and a chore are each named with.

`domains/work/types/label.jadpo`:

```jadpo check project=guide-tenancy file=domains/work/types/label.jadpo
type Label = Text {
    min_length: 1
    max_length: 80
}
```

`domains/work/entities/company.jadpo`:

```jadpo check project=guide-tenancy file=domains/work/entities/company.jadpo
use work/types { CompanyRole, Label }

/// A customer: the tenant every other record belongs to.
entity Company {
    id: Uuid
    name: Label

    policy: {
        read: [CompanyRole.owner, CompanyRole.viewer]
    }
}
```

`read: [CompanyRole.owner, CompanyRole.viewer]` lets in people who hold either role in this
company. A membership is the stored record that gives them one:

`domains/work/entities/company_membership.jadpo`:

```jadpo check project=guide-tenancy file=domains/work/entities/company_membership.jadpo
use work/entities { Company, Member }
use work/types { CompanyRole }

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
```

| Line | What it does |
|---|---|
| `company_id: Company.id {` | Says which company. `OnDelete.cascade` deletes the membership when the company goes. |
| `member_id: Member.id {` | Says which member. |
| `role: CompanyRole` | Says what they may do there. |
| `membership: {` | Tells Jadpo this entity holds memberships, and the three lines in it say which field is which. |
| `create: [CompanyRole.owner]` | Lets only the company's owners add people. |
| `read: [CompanyRole.owner, member_id]` | Lets owners see every membership, and each member their own. |

## Found a company and add people

A new company has no members, so nobody holds a role that could let them create its first
membership. That first one is allowed in one place only: the action that creates the
company, naming the caller as the member. Every other membership needs someone who belongs
already, or an invitation one of them made
([Invite people to a company](24-invite-people-to-a-company.md)), so nobody can make
themselves a member of someone else's company.

`domains/work/actions/found_company.jadpo`:

```jadpo check project=guide-tenancy file=domains/work/actions/found_company.jadpo
use work/entities { Company, CompanyMembership }
use work/types { CompanyRole, Label }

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
```

`company_id: company.id` is the company just created, and `member_id: founder.id` is the
caller. Those two lines are what let the first membership through. Anyone after that is added
by an owner:

`domains/work/actions/add_member.jadpo`:

```jadpo check project=guide-tenancy file=domains/work/actions/add_member.jadpo
use work/entities { Company, CompanyMembership, CompanyNotFound, Member, MemberNotFound }
use work/types { CompanyRole }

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
```

## Give each record its tenant

Each entity needs its own reference to `Company`, even a chore whose project already has
one.

`domains/work/entities/project.jadpo`:

```jadpo check project=guide-tenancy file=domains/work/entities/project.jadpo
use work/entities { Company }
use work/types { CompanyRole, Label }

/// A piece of work in a company.
entity Project {
    id: Uuid
    company_id: Company.id {
        on_delete: OnDelete.cascade
    }
    name: Label

    policy: {
        create: [CompanyRole.owner]
        read: [CompanyRole.owner, CompanyRole.viewer]
    }
}
```

`domains/work/entities/chore.jadpo`:

```jadpo check project=guide-tenancy file=domains/work/entities/chore.jadpo
use work/entities { Company, Project }
use work/types { CompanyRole, Label }

/// One step of a project.
entity Chore {
    id: Uuid
    company_id: Company.id {
        on_delete: OnDelete.cascade
    }
    project_id: Project.id {
        on_delete: OnDelete.cascade
    }
    title: Label

    policy: {
        create: [CompanyRole.owner]
        read: [CompanyRole.owner, CompanyRole.viewer]
    }
}
```

`company_id: Company.id` is the line that gives each record its tenant. The grants in
`policy:` then apply only to people with that role in that company.

A request has no current company of its own, and neither does the caller. Someone who
belongs to several companies is let in to each by their membership there. So a route says
which company it works in through its input.

`domains/work/actions/add_chore.jadpo`:

```jadpo check project=guide-tenancy file=domains/work/actions/add_chore.jadpo
use work/entities { Chore, Company, CompanyNotFound, Project, ProjectNotFound }
use work/types { ChoreCard, Label }

/// What adding a chore takes.
type AddChore = Input {
    company_id: Company.id
    project_id: Project.id
    title: Label
}

/// Adds a chore to a project.
action add_chore(input: AddChore) fails CompanyNotFound, ProjectNotFound -> ChoreCard {
    var chore: Chore = attempt Chore.create {
        set: {
            company_id: input.company_id
            project_id: input.project_id
            title: input.title
        }
    }
    return ChoreCard {
        id: chore.id
        title: chore.title
    }
}
```

`domains/work/routes/chores.jadpo`:

```jadpo check project=guide-tenancy file=domains/work/routes/chores.jadpo
use work/entities { Company }
use work/types { ChoreCard, ChoreView }
use work/actions { AddChore, add_chore }
use work/queries { company_chores }

/// A company's chores.
routes Chores {
    prefix: /chores

    /// Adds a chore.
    POST / {
        input: AddChore
        output: ChoreCard
        status: SuccessStatus.created
        run: add_chore(input)
    }

    /// A company's chores, each with its project.
    GET /{company_id: Company.id} {
        output: List<ChoreView>
        run: company_chores(company_id)
    }
}
```

Run `jadpo migrate new add_tenants`, then `jadpo records update`.

## Test the walls

Tests make requests as each person, which is what proves one company can't reach another.
`as:` says who is asking.

`domains/work/routes/chores.test.jadpo`:

```jadpo check project=guide-tenancy file=domains/work/routes/chores.test.jadpo
use work/entities { Company, CompanyMembership, Member }
use work/types { ChoreCard, ChoreView, CompanyRole, ProjectCard }
use work/actions { AddChore, add_chore, add_member, found_company, register, start_project }

test "a chore can't name another company's project" {
    var ann: Member = attempt register("ann")
    var northwind: Company = found_company("Northwind", Principal.user(ann))
    var contoso: Company = found_company("Contoso", Principal.user(ann))
    var rival: ProjectCard = attempt start_project(contoso.id, "Rival")
    var response: Response = request {
        method: HttpMethod.post
        path: "/chores"
        as: Principal.user(ann)
        input: AddChore {
            company_id: northwind.id
            project_id: rival.id
            title: "Borrow"
        }
    }
    assert response.status == 403
    assert response.code == "not_permitted"
}

test "a viewer sees each chore with its project" {
    var ann: Member = attempt register("ann")
    var bob: Member = attempt register("bob")
    var northwind: Company = found_company("Northwind", Principal.user(ann))
    var viewer: CompanyMembership = attempt add_member(northwind.id, bob.id, CompanyRole.viewer)
    assert viewer.role == CompanyRole.viewer
    var launch: ProjectCard = attempt start_project(northwind.id, "Launch")
    var kickoff: ChoreCard = attempt add_chore(
        AddChore {
            company_id: northwind.id
            project_id: launch.id
            title: "Plan"
        }
    )
    var seen: Response = request {
        method: HttpMethod.get
        path: "/chores/{company_id}"
        params: {
            company_id: northwind.id
        }
        as: Principal.user(bob)
    }
    assert seen.status == 200
    assert seen.output == [
        ChoreView {
            id: kickoff.id
            title: "Plan"
            project: launch
        }
    ]
}

test "someone from another company sees none of its chores" {
    var ann: Member = attempt register("ann")
    var eve: Member = attempt register("eve")
    var northwind: Company = found_company("Northwind", Principal.user(ann))
    var launch: ProjectCard = attempt start_project(northwind.id, "Launch")
    var kickoff: ChoreCard = attempt add_chore(
        AddChore {
            company_id: northwind.id
            project_id: launch.id
            title: "Plan"
        }
    )
    assert kickoff.title == "Plan"
    var seen: Response = request {
        method: HttpMethod.get
        path: "/chores/{company_id}"
        params: {
            company_id: northwind.id
        }
        as: Principal.user(eve)
    }
    assert seen.status == 200
    assert seen.output == []
}
```

```sh
jadpo test
```

```text
tested: 8 passed, 3 route tests, 5 generated tests
```

These three tests show the three things to know:

- **A reference can't cross companies.** Every write that sets a reference checks it points at
  the same tenant, whatever the caller's grants say. Ann belongs to both companies and still gets
  `403 not_permitted`, because a chore of Northwind's can't name Contoso's project.
- **A member reads what their role lets them.** Bob is a viewer, so he sees each chore along with
  its project, which is always in the same company.
- **An outsider finds nothing.** Eve's request answers `200` with an empty list, not `403`, as if
  the chores weren't there, so she can't even tell that they exist. Policy filters in the query's own
  statement.

## See who can do what

`access.jadpo_record` (written by `jadpo records update`) lists who can do what. It is committed,
so a change that widens access shows as a diff, and needs a person's acceptance:

```text
tenant Company

entity work.Chore
    create CompanyRole.owner
    read CompanyRole.owner
    read CompanyRole.viewer
    tenant company_id
```

`jadpo check` also writes `build/report/permissions.md`, for reading the whole app at once.

## Work with no caller

Schedules and subscribers have no caller, so they run as the system, and a grant must name
`Access.system` to let them in:

- A schedule's run reaches every tenant's records, since no tenant's event starts it.
- A subscriber's delivery reaches the tenant named by its event's field of the tenant's `id`
  type, so an event about a company carries a `company_id`.
- A batch's run reaches the tenant its saved values name.

Work whose value names no tenant reaches only what every tenant shares.

## Read more

[Tenancy](../language/09-policy.md#tenancy),
[A membership role](../language/09-policy.md#a-membership-role),
[Grants](../language/09-policy.md#grants),
[The permissions report](../language/09-policy.md#the-permissions-report) and
[Background work and tenants](../language/12-jobs-and-events.md#background-work-and-tenants).
