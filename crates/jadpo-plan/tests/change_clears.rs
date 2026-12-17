//! What a change clears, in the plan (area 5, "What a change clears";
//! chunk Q15): a cached query's entries of its own entity are kept apart
//! by the fields its `where:` compares with `==` to an argument, or, on a
//! tenant's records, by the tenants its caller belongs to; a line with
//! `in` or `or`, a field held as a decimal, and a read of the entity's
//! table through an include keep nothing apart. Each write of the entity
//! reads the values it replaces in its own statement, locked, and gives
//! them back with those it writes, so its clear reaches only the entries
//! of those values; a delete's cascade clears the entities it reaches
//! whole.

use jadpo_db::{Database, File, Layout, Project};
use jadpo_std::caches::{Apart, By, Clear, ClearApart, RouteCache};
use jadpo_std::policy::CallerPart;
use jadpo_std::read::{Param, Source, SqlType};
use jadpo_std::write::{HeldApart, WriteOp};

const SHOP: &[(&str, &str)] = &[
    (
        "app.jadpo",
        r#"application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        cache: {
            driver: Driver.redis
            url: config.redis_url
        }
    }
}
"#,
    ),
    (
        "config.jadpo",
        r#"config {
    redis_url: RedisUrl
}
"#,
    ),
    (
        "domains/shop/actions/add_product.jadpo",
        r#"use shop/entities { Category, CategoryNotFound, Product }
use shop/types { Label, ShelfPrice, Stock }

action add_product(
    category_id: Category.id,
    name: Label,
    stock: Stock,
    price: ShelfPrice
) fails CategoryNotFound -> Product {
    return attempt Product.create {
        set: {
            category_id: category_id
            name: name
            stock: stock
            price: price
        }
    }
}
"#,
    ),
    (
        "domains/shop/actions/close_category.jadpo",
        r#"use shop/entities { Category, CategoryNotFound }

action close_category(category_id: Category.id) fails CategoryNotFound -> Unit {
    attempt Category.delete(category_id)
}
"#,
    ),
    (
        "domains/shop/actions/drop_product.jadpo",
        r#"use shop/entities { Product, ProductNotFound }

action drop_product(product_id: Product.id) fails ProductNotFound -> Unit {
    attempt Product.delete(product_id)
}
"#,
    ),
    (
        "domains/shop/actions/move_product.jadpo",
        r#"use shop/entities { Category, CategoryNotFound, Product, ProductNotFound }

action move_product(
    product_id: Product.id,
    category_id: Category.id
) fails CategoryNotFound, ProductNotFound -> Product {
    return attempt Product.update(product_id) {
        set: {
            category_id: category_id
        }
    }
}
"#,
    ),
    (
        "domains/shop/entities/category.jadpo",
        r#"use shop/types { Label }

/// A shelf of the shop.
entity Category {
    id: Uuid
    parent_id: Category.id? {
        on_delete: OnDelete.cleared
    }
    name: Label

    policy: {
        create: [Access.public]
        read: [Access.public]
        delete: [Access.public]
    }
}
"#,
    ),
    (
        "domains/shop/entities/product.jadpo",
        r#"use shop/entities { Category }
use shop/types { Label, ShelfPrice, Stock }

/// Something the shop sells.
entity Product {
    id: Uuid
    category_id: Category.id {
        on_delete: OnDelete.cascade
    }
    name: Label
    stock: Stock
    price: ShelfPrice

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
        delete: [Access.public]
    }
}
"#,
    ),
    (
        "domains/shop/queries/featured_in.jadpo",
        r#"use shop/entities { Category, Product }
use shop/types { ProductCard, Stock }

query featured_in(category_id: Category.id, stock: Stock) -> List<ProductCard> {
    from: Product
    where: Product.stock == stock and Product.category_id == category_id
    order: [Product.name asc]
    limit: 50
    cache: {
        store: cache
        keep: 10m
    }
}
"#,
    ),
    (
        "domains/shop/queries/in_any.jadpo",
        r#"use shop/entities { Category, Product }
use shop/types { ProductCard }

query in_any(categories: List<Category.id>) -> List<ProductCard> {
    from: Product
    where: Product.category_id in categories
    order: [Product.name asc]
    limit: 50
    cache: {
        store: cache
        keep: 10m
    }
}
"#,
    ),
    (
        "domains/shop/queries/in_either.jadpo",
        r#"use shop/entities { Category, Product }
use shop/types { ProductCard }

query in_either(first: Category.id, second: Category.id) -> List<ProductCard> {
    from: Product
    where: Product.category_id == first or Product.category_id == second
    order: [Product.name asc]
    limit: 50
    cache: {
        store: cache
        keep: 10m
    }
}
"#,
    ),
    (
        "domains/shop/queries/named.jadpo",
        r#"use shop/entities { Product }
use shop/types { Label, ProductCard }

query named(name: Label) -> List<ProductCard> {
    from: Product
    where: Product.name == name
    order: [Product.name asc]
    limit: 50
    cache: {
        store: cache
        keep: 10m
    }
}
"#,
    ),
    (
        "domains/shop/queries/on_the_shelf.jadpo",
        r#"use shop/entities { Product }
use shop/types { ProductCard }

query on_the_shelf() -> List<ProductCard> {
    from: Product
    order: [Product.name asc]
    limit: 50
    cache: {
        store: cache
        keep: 10m
    }
}
"#,
    ),
    (
        "domains/shop/queries/priced_at.jadpo",
        r#"use shop/entities { Product }
use shop/types { ProductCard, ShelfPrice }

query priced_at(price: ShelfPrice) -> List<ProductCard> {
    from: Product
    where: Product.price == price
    order: [Product.name asc]
    limit: 50
    cache: {
        store: cache
        keep: 10m
    }
}
"#,
    ),
    (
        "domains/shop/queries/products_in.jadpo",
        r#"use shop/entities { Category, Product }
use shop/types { ProductCard }

query products_in(category_id: Category.id) -> List<ProductCard> {
    from: Product
    where: Product.category_id == category_id
    order: [Product.name asc]
    limit: 50
    cache: {
        store: cache
        keep: 10m
    }
}
"#,
    ),
    (
        "domains/shop/queries/subcategories.jadpo",
        r#"use shop/entities { Category }
use shop/types { Subcategory }

query subcategories(parent_id: Category.id) -> List<Subcategory> {
    from: Category
    where: Category.parent_id == parent_id
    order: [Category.name asc]
    limit: 50
    include: {
        parent: Category.parent_id
    }
    cache: {
        store: cache
        keep: 10m
    }
}
"#,
    ),
    (
        "domains/shop/types/category_card.jadpo",
        r#"use shop/entities { Category }

/// A category as a page shows it.
type CategoryCard = Output {
    pick: [Category.id, Category.name]
}
"#,
    ),
    (
        "domains/shop/types/label.jadpo",
        r#"type Label = Text {
    min_length: 1
    max_length: 80
}
"#,
    ),
    (
        "domains/shop/types/product_card.jadpo",
        r#"use shop/entities { Product }

/// A product as a page shows it.
type ProductCard = Output {
    pick: [Product.id, Product.name]
}
"#,
    ),
    (
        "domains/shop/types/shelf_price.jadpo",
        r#"type ShelfPrice = Decimal {
    scale: 2
    min: 0.0
    max: 1000.0
}
"#,
    ),
    (
        "domains/shop/types/stock.jadpo",
        r#"type Stock = Int {
    min: 0
    max: 100000
}
"#,
    ),
    (
        "domains/shop/types/subcategory.jadpo",
        r#"use shop/entities { Category }
use shop/types { CategoryCard }

/// A category with the one it belongs to.
type Subcategory = Output {
    pick: [Category.id, Category.name]
    parent: CategoryCard?
}
"#,
    ),
];

const WORK: &[(&str, &str)] = &[
    (
        "app.jadpo",
        r#"use work/entities { Member }

application {
    connections: {
        cache: {
            driver: Driver.redis
            url: config.redis_url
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
    browser_session: {
        cookie: "work_session"
    }
}
"#,
    ),
    (
        "config.jadpo",
        r#"config {
    redis_url: RedisUrl
}
"#,
    ),
    (
        "domains/work/actions/add_chore.jadpo",
        r#"use work/entities { Chore, Company, CompanyNotFound }
use work/types { ChoreCard, Label }

/// Adds a chore to a company's list.
action add_chore(company_id: Company.id, title: Label) fails CompanyNotFound -> ChoreCard {
    var chore: Chore = attempt Chore.create {
        set: {
            company_id: company_id
            title: title
        }
    }
    return ChoreCard {
        id: chore.id
        title: chore.title
    }
}
"#,
    ),
    (
        "domains/work/actions/add_member.jadpo",
        r#"use work/entities { Company, CompanyMembership, CompanyNotFound, Member, MemberNotFound }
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
"#,
    ),
    (
        "domains/work/actions/found_company.jadpo",
        r#"use work/entities { Company, CompanyMembership }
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
"#,
    ),
    (
        "domains/work/actions/register.jadpo",
        r#"use work/entities { Member }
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
"#,
    ),
    (
        "domains/work/entities/chore.jadpo",
        r#"use work/entities { Company }
use work/types { CompanyRole, Label }

/// Something a company has to do.
entity Chore {
    id: Uuid
    company_id: Company.id {
        on_delete: OnDelete.cascade
    }
    title: Label

    policy: {
        create: [CompanyRole.owner]
        read: [CompanyRole.owner, CompanyRole.viewer]
    }
}
"#,
    ),
    (
        "domains/work/entities/company.jadpo",
        r#"use work/types { CompanyRole, Label }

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
        "domains/work/entities/company_membership.jadpo",
        r#"use work/entities { Company, Member }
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
"#,
    ),
    (
        "domains/work/entities/member.jadpo",
        r#"use work/types { Handle }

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
        "domains/work/failures/handle_taken.jadpo",
        r#"type HandleTaken = Failure {
    kind: FailureKind.conflict
    message: "That handle is taken."
}
"#,
    ),
    (
        "domains/work/queries/company_chores.jadpo",
        r#"use work/entities { Chore, Company }
use work/types { ChoreCard }

/// A company's chores, by title.
query company_chores(company_id: Company.id) -> List<ChoreCard> {
    from: Chore
    where: Chore.company_id == company_id
    order: [Chore.title asc]
    limit: 100
    cache: {
        store: cache
        keep: 10m
    }
}
"#,
    ),
    (
        "domains/work/queries/my_chores.jadpo",
        r#"use work/entities { Chore }
use work/types { ChoreCard }

/// The chores of every company the caller belongs to, by title.
query my_chores() -> List<ChoreCard> {
    from: Chore
    order: [Chore.title asc]
    limit: 100
    cache: {
        store: cache
        keep: 10m
    }
}
"#,
    ),
    (
        "domains/work/routes/chores.jadpo",
        r#"use work/types { ChoreCard }
use work/queries { my_chores }

/// The caller's chores.
routes Chores {
    prefix: /chores

    /// The chores of every company the caller belongs to.
    GET / {
        output: List<ChoreCard>
        run: my_chores()
    }
}
"#,
    ),
    (
        "domains/work/types/chore_card.jadpo",
        r#"use work/entities { Chore }

/// A chore as a list shows it.
type ChoreCard = Output {
    pick: [Chore.id, Chore.title]
}
"#,
    ),
    (
        "domains/work/types/company_role.jadpo",
        r#"/// What a member may do in a company.
type CompanyRole = Enum {
    owner
    viewer
}
"#,
    ),
    (
        "domains/work/types/handle.jadpo",
        r#"type Handle = Text {
    min_length: 3
    max_length: 40
}
"#,
    ),
    (
        "domains/work/types/label.jadpo",
        r#"type Label = Text {
    min_length: 1
    max_length: 80
}
"#,
    ),
    (
        "policy.jadpo",
        r#"use work/entities { Company }
use work

policy {
    tenant: Company
    actions: {
        work.found_company: [Access.authenticated]
    }
}
"#,
    ),
];

fn planned(files: &[(&str, &str)]) -> (Database, Project, jadpo_plan::Plan) {
    let db = Database::default();
    let inputs = files
        .iter()
        .map(|(path, text)| File::new(&db, (*path).to_string(), (*text).to_string()))
        .collect();
    let project = Project::new(
        &db,
        inputs,
        Vec::new(),
        Layout::Project,
        Default::default(),
        Vec::new(),
    );
    let mut problems = jadpo_check::check(&db, project);
    // A fixture is the part of an app its plan is about, with no records
    // or migrations kept.
    problems.retain(|problem| {
        problem.rule.id != "migration.out_of_date" && !problem.rule.id.starts_with("record.")
    });
    assert!(problems.is_empty(), "the fixture checks: {problems:#?}");
    let plan = jadpo_plan::Plan::build(&db, project);
    (db, project, plan)
}

/// Each cached query's cache, by the query's name.
fn caches(files: &[(&str, &str)]) -> Vec<(String, RouteCache)> {
    let (db, project, plan) = planned(files);
    jadpo_plan::query_caches(&db, project, &plan)
}

fn cache<'c>(caches: &'c [(String, RouteCache)], query: &str) -> &'c RouteCache {
    caches
        .iter()
        .find(|(name, _)| name == query)
        .map(|(_, cache)| cache)
        .unwrap_or_else(|| panic!("no cache for `{query}`"))
}

fn argument(index: u32, ty: SqlType) -> Param {
    Param {
        source: Source::Arg {
            index,
            path: Vec::new(),
        },
        ty,
    }
}

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| name.to_string()).collect()
}

/// A `where:` line comparing a field with `==` to an argument keeps a
/// query's entries apart by it, and two such lines, joined with `and`, by
/// both together: by its id, its text and its whole number as each is
/// bound. A line with `in` or `or`, a decimal, no line at all, and a read
/// of its own entity's table through an include keep nothing apart.
#[test]
fn a_query_keeps_its_entries_apart_by_what_its_where_compares_with_an_argument() {
    let caches = caches(SHOP);
    let apart = |query: &str| cache(&caches, query).apart.as_deref().cloned();
    assert_eq!(
        apart("products_in"),
        Some(Apart {
            entity: "Product".into(),
            fields: names(&["category_id"]),
            by: By::Arguments(vec![argument(0, SqlType::Uuid)]),
        })
    );
    assert!(
        cache(&caches, "products_in").tags.is_empty(),
        "nothing read whole"
    );
    assert_eq!(
        apart("featured_in"),
        Some(Apart {
            entity: "Product".into(),
            fields: names(&["category_id", "stock"]),
            by: By::Arguments(vec![argument(0, SqlType::Uuid), argument(1, SqlType::Int8)]),
        }),
        "both fields, in their columns' order"
    );
    assert_eq!(
        apart("named"),
        Some(Apart {
            entity: "Product".into(),
            fields: names(&["name"]),
            by: By::Arguments(vec![argument(0, SqlType::Text)]),
        })
    );
    for query in ["on_the_shelf", "in_any", "in_either", "priced_at"] {
        assert_eq!(apart(query), None, "{query}");
        assert_eq!(cache(&caches, query).tags, ["Product"], "{query}");
    }
    assert_eq!(apart("subcategories"), None, "it reads categories again");
    assert_eq!(cache(&caches, "subcategories").tags, ["Category"]);
}

/// An update reads, in its own statement and locked as it is read, the
/// values it replaces of every field a cache keeps its entity's entries
/// apart by, and gives them back after the record; a create gives back
/// the record, a delete what it removed. Each clears its entity's entries
/// read whole and, for each set of fields entries are kept apart by, those
/// of the values it held and holds.
#[test]
fn a_write_gives_back_the_values_it_replaced_and_clears_by_them() {
    let (_db, _project, plan) = planned(SHOP);
    // Each action writes its entity once, the only write of its kind.
    let write = |action: &str| {
        let statement = match action {
            "move_product" => "UPDATE \"product\"",
            "add_product" => "INSERT INTO \"product\"",
            "drop_product" => "DELETE FROM \"product\"",
            _ => "DELETE FROM \"category\"",
        };
        plan.writes()
            .iter()
            .find(|write| write.plan.sql.contains(statement))
            .map(|write| write.plan.clone())
            .unwrap_or_else(|| panic!("{action}'s write"))
    };
    let kept_apart = vec![
        ClearApart {
            entity: "Product".into(),
            fields: names(&["category_id"]),
        },
        ClearApart {
            entity: "Product".into(),
            fields: names(&["category_id", "stock"]),
        },
        ClearApart {
            entity: "Product".into(),
            fields: names(&["name"]),
        },
    ];
    let held = |field: &str, before: Option<u32>, after: Option<u32>| HeldApart {
        field: field.into(),
        before,
        after,
    };

    let moved = write("move_product");
    assert_eq!(moved.op, WriteOp::Update);
    assert_eq!(moved.entity, "Product");
    assert!(
        moved.sql.contains(
            "\nFROM (SELECT \"category_id\" AS \"jadpo before category_id\", \"name\" AS \"jadpo before name\", \"stock\" AS \"jadpo before stock\" FROM \"product\" WHERE \"id\" = $"
        ) && moved.sql.contains(" FOR NO KEY UPDATE) AS \"jadpo before\"\nWHERE "),
        "{}",
        moved.sql
    );
    assert!(
        moved.sql.ends_with(
            "\nRETURNING \"id\", \"category_id\", \"name\", \"stock\", \"price\", \"jadpo before\".\"jadpo before category_id\", \"jadpo before\".\"jadpo before name\", \"jadpo before\".\"jadpo before stock\""
        ),
        "{}",
        moved.sql
    );
    assert_eq!(
        moved.apart,
        [
            held("category_id", Some(5), Some(1)),
            held("name", Some(6), Some(2)),
            held("stock", Some(7), Some(3)),
        ]
    );
    let product = Clear {
        store: "cache".into(),
        tags: names(&["Product"]),
        apart: kept_apart.clone(),
    };
    assert_eq!(moved.clears, std::slice::from_ref(&product));

    let added = write("add_product");
    assert!(
        added.sql.starts_with("INSERT INTO \"product\""),
        "{}",
        added.sql
    );
    assert!(!added.sql.contains("jadpo before"), "{}", added.sql);
    assert_eq!(
        added.apart,
        [
            held("category_id", None, Some(1)),
            held("name", None, Some(2)),
            held("stock", None, Some(3)),
        ]
    );
    assert_eq!(added.clears, std::slice::from_ref(&product));

    let dropped = write("drop_product");
    assert!(
        dropped
            .sql
            .ends_with("\nRETURNING \"category_id\", \"name\", \"stock\""),
        "{}",
        dropped.sql
    );
    assert_eq!(
        dropped.apart,
        [
            held("category_id", Some(0), None),
            held("name", Some(1), None),
            held("stock", Some(2), None),
        ]
    );
    assert_eq!(dropped.clears, [product]);

    // Closing a category deletes its products through the cascade, which
    // the database makes: every entry of products is cleared, the whole.
    let closed = write("close_category");
    assert_eq!(
        closed.clears,
        [Clear {
            store: "cache".into(),
            tags: names(&["Category", "Product", "Product:*"]),
            apart: Vec::new(),
        }]
    );
}

/// On a tenant's records, a query that names its company by an argument
/// keeps its entries apart by it; one that reads every company its caller
/// belongs to keeps them apart by those, which it finds from the caller's
/// memberships, as the caller's user. A change to a chore clears by the
/// company it was in and is in; a change to a membership, which policy
/// reads, clears every entry reading it.
#[test]
fn a_tenants_records_are_kept_apart_by_tenant() {
    let caches = caches(WORK);
    let by_company = cache(&caches, "company_chores");
    assert_eq!(
        by_company.apart.as_deref().map(|apart| &apart.by),
        Some(&By::Arguments(vec![argument(0, SqlType::Uuid)]))
    );
    let mine = cache(&caches, "my_chores");
    assert_eq!(mine.tags, ["CompanyMembership"], "policy reads memberships");
    let apart = mine.apart.as_deref().expect("kept apart");
    assert_eq!(apart.entity, "Chore");
    assert_eq!(apart.fields, ["company_id"]);
    let By::Tenants(read) = &apart.by else {
        panic!("by tenant: {:?}", apart.by)
    };
    assert_eq!(
        read.select.sql,
        "SELECT \"company_id\" FROM \"company_membership\" WHERE \"member_id\" = $1"
    );
    assert_eq!(
        read.select.params,
        [Param {
            source: Source::Caller(CallerPart::User),
            ty: SqlType::Uuid,
        }]
    );
    assert_eq!(read.select.record.ty, "Company");

    let (_db, _project, plan) = planned(WORK);
    let added = plan
        .writes()
        .iter()
        .find(|write| write.plan.sql.contains("INTO \"chore\""))
        .expect("a chore's create");
    assert_eq!(
        added.plan.clears,
        [Clear {
            store: "cache".into(),
            tags: names(&["Chore"]),
            apart: vec![ClearApart {
                entity: "Chore".into(),
                fields: names(&["company_id"]),
            }],
        }],
        "its statement reads memberships, and changes none"
    );
    // A membership's change clears what reads memberships whole: a
    // caller's companies may have changed.
    let seated = plan
        .writes()
        .iter()
        .find(|write| write.plan.sql.contains("INTO \"company_membership\""))
        .expect("a membership's create");
    assert_eq!(
        seated.plan.clears,
        [Clear {
            store: "cache".into(),
            tags: names(&["CompanyMembership"]),
            apart: Vec::new(),
        }]
    );
}
