//! Personal data sent to a model (area 21, "Personal data sent to a
//! model"; chunk 5.5v5b): what a value holds that is personal data, for
//! the walk that follows each prompt's placeholders and each embedded text
//! back to where they were read ([`crate::policy::flow`]).
//!
//! - **Marked fields.** An entity's or event's field marked `personal:
//!   PersonalData.<category>` (area 15) is that category, and one marked
//!   `to_models: false` is kept from every model whatever `allowed:` lists
//!   ([`marks`]). So is an email's field, and a field of a package's own
//!   type, which carries `personal:` alone (chunk V5). Each is read where
//!   the field is declared ([`mark_problem`]).
//! - **The standard types' own categories** (area 19): a value of a type
//!   that is personal data whatever holds it (an `NhsNumber`, a
//!   `ChatMessage`, an `Email`), or one built on such a type, is its
//!   category, and so is a field of one.
//! - **`ai: { personal_data: { allowed: } }`** lists the categories the
//!   application's model may be sent ([`read_allowed`]); left out, it
//!   allows none.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use jadpo_db::{Db, Project};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_graph::TypeRef;
use jadpo_syntax::ast::{self, AstNode};

use crate::tree::{self, name_text, node_span};
use crate::types::{Const, Def, FieldsBase, Prim, Ty, TypeView};

/// `personal:` on a field: its area 15 category.
pub const PERSONAL: &str = "personal";

/// `to_models: false` on a field: kept from every model.
pub const TO_MODELS: &str = "to_models";

/// What an entity's or event's field says of itself.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Mark {
    /// Its `personal:` category, when that reads.
    pub category: Option<String>,
    /// `to_models: false`.
    pub refused: bool,
    /// `personal: none` on a field a package sends: it never holds
    /// personal data (area 15, "What a package sends").
    pub none: bool,
    /// Whether it says `personal:` at all, read or not: one that names no
    /// category is refused where it is written, and isn't unlabelled too.
    pub written: bool,
}

/// Every marked field of an entity, an event, an email or a package's own
/// type, by its host's name and its own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub fields: BTreeMap<(String, String), Mark>,
    /// Each type a package declares that holds a mark, by the name the
    /// tables know it by, `AcmePay.CustomerRequest`, which is always
    /// through its package: it is never read as an app's type of its bare
    /// name.
    pub packaged: BTreeSet<String>,
}

impl Marks {
    /// What `host`'s field `field` says of itself: `host` as the tables
    /// know it, or an app's entity or event by the name it is declared
    /// with, without the domain a contested name is read with.
    pub fn mark(&self, host: &str, field: &str) -> Option<&Mark> {
        let exact = self.fields.get(&(host.to_string(), field.to_string()));
        if exact.is_some() || self.is_packaged(host) {
            return exact;
        }
        let bare = host.rsplit('.').next().unwrap_or(host);
        self.fields.get(&(bare.to_string(), field.to_string()))
    }

    /// Whether `host` is a package's own type with a marked field.
    pub fn is_packaged(&self, host: &str) -> bool {
        self.packaged.contains(host)
    }
}

/// Whether a field of a type of this base, in a package or not, can carry
/// `personal:`: an entity's, an event's and an email's anywhere, and in a
/// package each type it sends or receives.
pub fn holds_marks(base: FieldsBase, in_package: bool) -> bool {
    matches!(
        base,
        FieldsBase::Entity | FieldsBase::Event | FieldsBase::EmailMessage
    ) || (in_package
        && matches!(
            base,
            FieldsBase::Object | FieldsBase::Input | FieldsBase::Output
        ))
}

/// The `personal:` and `to_models:` of every field that can carry them
/// ([`holds_marks`]).
#[salsa::tracked(returns(ref))]
pub fn marks(db: &dyn Db, project: Project) -> Arc<Marks> {
    let mut out = Marks::default();
    for &file in project.files(db) {
        let location = jadpo_db::location(db, project, file);
        let home = location.ownership.package();
        for shape in crate::types::type_shapes(db, file) {
            let crate::types::ShapeKind::Fields { base, lines } = &shape.kind else {
                continue;
            };
            if !holds_marks(*base, home.is_some()) {
                continue;
            }
            // A package's names are always known through it.
            let host = match home {
                Some(home) => format!("{}.{}", home.through, shape.name),
                None => shape.name.clone(),
            };
            for line in lines {
                let crate::types::Line::Field { name, settings, .. } = line else {
                    continue;
                };
                let mut mark = Mark::default();
                for (key, value) in settings {
                    match key.as_str() {
                        PERSONAL => {
                            mark.written = true;
                            if *value == Const::None {
                                mark.none = true;
                            } else {
                                mark.category = category_of(value);
                            }
                        }
                        TO_MODELS => mark.refused = *value == Const::Bool(false),
                        _ => {}
                    }
                }
                if mark != Mark::default() {
                    if home.is_some() {
                        out.packaged.insert(host.clone());
                    }
                    out.fields.insert((host.clone(), name.clone()), mark);
                }
            }
        }
    }
    Arc::new(out)
}

/// The category `PersonalData.<name>` names, when it is one of area 15's.
fn category_of(value: &Const) -> Option<String> {
    match value {
        Const::Path(names) => match names.as_slice() {
            [enum_name, category]
                if enum_name == jadpo_std::ai::PERSONAL_DATA_ENUM && is_category(category) =>
            {
                Some(category.clone())
            }
            _ => None,
        },
        _ => None,
    }
}

fn is_category(name: &str) -> bool {
    jadpo_std::ai::CATEGORIES
        .iter()
        .any(|(known, _)| *known == name)
}

/// Whether area 15 counts `category` as sensitive.
pub fn is_sensitive(category: &str) -> bool {
    jadpo_std::ai::CATEGORIES
        .iter()
        .any(|(known, sensitive)| *known == category && *sensitive)
}

fn category_names() -> Vec<String> {
    jadpo_std::ai::CATEGORIES
        .iter()
        .map(|(name, _)| format!("{}.{name}", jadpo_std::ai::PERSONAL_DATA_ENUM))
        .collect()
}

/// The problem with an entity's or event's `personal:` or `to_models:`,
/// as written (`type.setting_value`): one of area 15's categories, and
/// `true` or `false`.
pub(crate) fn mark_problem(key: &str, value: &Const, span: Span) -> Option<Diagnostic> {
    match key {
        PERSONAL if category_of(value).is_none() => {
            let written = match value {
                Const::Path(names) => names.join("."),
                _ => String::new(),
            };
            let near = match value {
                Const::Path(names) if names.len() == 2 => {
                    nearest(&names[1], jadpo_std::ai::CATEGORIES.iter().map(|(name, _)| *name))
                }
                _ => None,
            };
            let problem = Diagnostic::new(
                &rule::TYPE_SETTING_VALUE,
                "`personal` takes one of the personal-data categories",
            )
            .at(
                span.clone(),
                if written.is_empty() {
                    format!("{} here", value.describe())
                } else {
                    format!("`{written}` is no category")
                },
            )
            .reason(format!(
                "`personal:` marks the field as personal data of one category, `PersonalData.<category>`, which decides how carefully its value is treated: the categories are {}.",
                crate::and_list(
                    &category_names()
                        .iter()
                        .map(|name| format!("`{name}`"))
                        .collect::<Vec<_>>()
                )
            ));
            Some(match near {
                Some(near) => {
                    let fix = format!("{}.{near}", jadpo_std::ai::PERSONAL_DATA_ENUM);
                    problem.next(format!("Write `{fix}`")).edit(span, fix)
                }
                None => problem.next("Give `personal` a category, such as `PersonalData.contact`"),
            })
        }
        TO_MODELS if !matches!(value, Const::Bool(_)) => Some(
            Diagnostic::new(&rule::TYPE_SETTING_VALUE, "`to_models` takes `true` or `false`")
                .at(span.clone(), format!("{} here", value.describe()))
                .reason("`to_models: false` keeps the field out of every prompt and every text sent for an embedding, whatever `ai: { personal_data: { allowed: } }` lists.")
                .next("Write `to_models: false`")
                .edit(span, "false"),
        ),
        _ => None,
    }
}

/// `personal: none` where it can't be written (`type.setting_value`): on
/// a field of an entity, an event or an email, which is marked only when
/// it holds personal data, or on a package's field whose type is personal
/// data whatever holds it, `standard`. `None` where it can.
pub(crate) fn none_problem(
    span: Span,
    host: &Ty,
    sent: bool,
    standard: Option<&str>,
) -> Option<Diagnostic> {
    let (host, field) = match host {
        Ty::Field(host, path) => (
            host.rsplit('.').next().unwrap_or(host).to_string(),
            path.join("."),
        ),
        other => (other.to_string(), String::new()),
    };
    if !sent {
        return Some(
            Diagnostic::new(
                &rule::TYPE_SETTING_VALUE,
                "`personal: none` labels only a field a package sends",
            )
            .at(span, "not a field a package sends")
            .reason(format!(
                "`personal: none` says a field a provider package sends never holds personal data, so an app can't send any into it. `{host}.{field}` is the app's own: a field it keeps is marked `personal:` with a category when it holds personal data, and left unmarked when it doesn't."
            ))
            .next(format!("Remove `{PERSONAL}: none`")),
        );
    }
    let standard = standard?;
    Some(
        Diagnostic::new(
            &rule::TYPE_SETTING_VALUE,
            format!("`{host}.{field}` can't say `personal: none`"),
        )
        .at(span, format!("{} is personal data", a_type(standard)))
        .reason(format!(
            "`{field}` holds {}, which is personal data whatever holds it, so the field always may, and needs no label of its own.",
            a_type(standard)
        ))
        .next(format!("Remove `{PERSONAL}: none`")),
    )
}

/// `personal:` on a field of a type that can't carry it: an app's own
/// object, input or output, which holds what a marked field gave it.
pub(crate) fn mark_refused(span: Span, field: &Ty) -> Diagnostic {
    let host = match field {
        Ty::Field(host, _) => host.rsplit('.').next().unwrap_or(host).to_string(),
        other => other.to_string(),
    };
    Diagnostic::new(
        &rule::TYPE_UNKNOWN_SETTING,
        format!("`{PERSONAL}` isn't a setting of `{host}`'s fields"),
    )
    .at(span, "unknown setting")
    .reason(format!(
        "`personal:` marks a field of an entity, an event or an email, or of an object, input or output a package declares, where Jadpo keeps or sends its value. `{host}` is none of these: a value in it is followed back to the marked field it came from, so it needs no mark of its own."
    ))
    .next(format!("Remove `{PERSONAL}`, and mark the field its value is read from"))
}

/// Reads `personal_data: { allowed: [PersonalData.<category>, ...] }`
/// from `entry`, the member under `ai:` in `path`: the categories it
/// lists, in order. Anything else in it is `ai.settings_invalid`.
pub(crate) fn read_allowed(
    path: &str,
    entry: &ast::Member,
    out: &mut Vec<Diagnostic>,
) -> Vec<String> {
    let reason = "`personal_data: { allowed: [...] }` lists each personal-data category the application's prompts and embedded texts may send its model, each `PersonalData.<category>` (Personal data), so what the provider is given is decided in `app.jadpo`, where a reviewer sees it.";
    let invalid = |title: String, span: Span, label: &str| {
        Diagnostic::new(&rule::AI_SETTINGS_INVALID, title)
            .at(span, label.to_string())
            .reason(reason)
    };
    let Some(block) = entry.block() else {
        out.push(
            invalid(
                "`personal_data:` holds no block".to_string(),
                node_span(path, entry.syntax()),
                "not a block",
            )
            .next("Write `personal_data: { allowed: [PersonalData.contact] }`"),
        );
        return Vec::new();
    };
    let mut allowed: Vec<String> = Vec::new();
    let mut given = false;
    for (key, member) in tree::members(Some(block)) {
        let word = name_text(&key).unwrap_or_default();
        let key_span = node_span(path, key.syntax());
        if word != jadpo_std::ai::ALLOWED {
            out.push(
                invalid(
                    format!("`{word}` isn't a setting of `personal_data:`"),
                    key_span.clone(),
                    "not a setting",
                )
                .next(format!("Use `allowed:` instead of `{word}:`"))
                .edit(key_span, jadpo_std::ai::ALLOWED),
            );
            continue;
        }
        if given {
            out.push(
                invalid(
                    "`personal_data:` gives `allowed:` twice".to_string(),
                    key_span,
                    "given again",
                )
                .next("Remove the second `allowed:`"),
            );
            continue;
        }
        given = true;
        let span = member.value().map_or_else(
            || node_span(path, member.syntax()),
            |value| node_span(path, value.syntax()),
        );
        let Some(Const::List(items)) = member.value().map(|value| Const::from_expr(&value)) else {
            out.push(
                invalid(
                    "`allowed:` must be a list of categories".to_string(),
                    span,
                    "not a list",
                )
                .next("Write `allowed: [PersonalData.contact]`, or `allowed: []` for none"),
            );
            continue;
        };
        for item in &items {
            match category_of(item) {
                Some(category) if allowed.contains(&category) => out.push(
                    invalid(
                        format!("`allowed:` lists `PersonalData.{category}` twice"),
                        span.clone(),
                        "listed again",
                    )
                    .next(format!("Remove the second `PersonalData.{category}`")),
                ),
                Some(category) => allowed.push(category),
                None => {
                    let written = match item {
                        Const::Path(names) => format!("`{}`", names.join(".")),
                        other => other.describe().to_string(),
                    };
                    out.push(
                        invalid(
                            format!("{written} isn't a personal-data category"),
                            span.clone(),
                            "not a category",
                        )
                        .next(format!(
                            "List personal-data categories, such as `PersonalData.contact`; they are {}",
                            category_names().join(", ")
                        )),
                    );
                }
            }
        }
    }
    if !given {
        out.push(
            invalid(
                "`personal_data:` has no `allowed:`".to_string(),
                node_span(path, entry.syntax()),
                "no `allowed:`",
            )
            .next("Add `allowed: [...]`, the categories the model may be sent, or `allowed: []` for none"),
        );
    }
    allowed
}

/// What a value holds that is personal data: a marked field, or a type
/// that is personal data whatever holds it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Holder {
    Field { host: String, field: String },
    Type(String),
}

impl Holder {
    /// As a problem names it, without the domain an event's name is
    /// read with: `` `Patient.notes` ``, `` a `NhsNumber` ``.
    pub fn named(&self) -> String {
        match self {
            Holder::Field { host, field } => {
                format!("`{}.{field}`", host.rsplit('.').next().unwrap_or(host))
            }
            Holder::Type(ty) => a_type(ty),
        }
    }

    /// The key a problem is reported once for.
    pub fn key(&self) -> String {
        match self {
            Holder::Field { host, field } => format!("{host}.{field}"),
            Holder::Type(ty) => ty.clone(),
        }
    }
}

/// A type as a sentence names one: `` a `NhsNumber` ``, `` an `Email` ``.
pub fn a_type(ty: &str) -> String {
    let word = if ty.starts_with(['A', 'E', 'I', 'O', 'U']) {
        "an"
    } else {
        "a"
    };
    format!("{word} `{ty}`")
}

/// What one holder is: its categories, and whether it is kept from
/// every model.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Holding {
    /// Each category, with the standard type it comes from, or `None`
    /// for the field's own `personal:`.
    pub categories: BTreeMap<String, Option<String>>,
    pub refused: bool,
    /// The standard types that are personal data a field's type is or holds,
    /// though its own `personal:` gave the category they would: what a report
    /// names with the field rather than beside it.
    pub of_types: BTreeSet<String>,
}

impl Holding {
    fn join(&mut self, other: &Holding) {
        for (category, from) in &other.categories {
            self.categories
                .entry(category.clone())
                .or_insert_with(|| from.clone());
        }
        self.refused |= other.refused;
        self.of_types.extend(other.of_types.iter().cloned());
    }

    fn is_empty(&self) -> bool {
        self.categories.is_empty() && !self.refused
    }
}

/// What `host`'s field `field` holds: its own marks, and the categories
/// of the standard types its type is or holds.
pub fn field_holding(
    lookup: &dyn TypeView,
    marks: &Marks,
    host: &str,
    field: &str,
) -> Option<Holding> {
    let mut holding = Holding::default();
    if let Some(mark) = marks.mark(host, field) {
        if let Some(category) = &mark.category {
            holding.categories.insert(category.clone(), None);
        }
        holding.refused = mark.refused;
    }
    if let Some(def) = lookup.field(host, &[field.to_string()]) {
        let mut found = BTreeMap::new();
        deep(
            lookup,
            marks,
            &def.declared,
            &mut found,
            &mut BTreeSet::new(),
        );
        for (holder, inner) in &found {
            for (category, from) in &inner.categories {
                holding
                    .categories
                    .entry(category.clone())
                    .or_insert_with(|| from.clone());
            }
            holding.refused |= inner.refused;
            if let Holder::Type(ty) = holder {
                holding.of_types.insert(ty.clone());
            }
        }
    }
    (!holding.is_empty()).then_some(holding)
}

/// The holders anywhere inside a value of `ty`: each standard type that
/// is personal data, and each marked field of an entity or event it
/// holds, however deep.
pub fn deep(
    lookup: &dyn TypeView,
    marks: &Marks,
    ty: &Ty,
    out: &mut BTreeMap<Holder, Holding>,
    seen: &mut BTreeSet<String>,
) {
    match ty {
        Ty::List(inner) | Ty::Set(inner) | Ty::Nullable(inner) => {
            deep(lookup, marks, inner, out, seen)
        }
        Ty::Map(key, value) => {
            deep(lookup, marks, key, out, seen);
            deep(lookup, marks, value, out, seen);
        }
        Ty::Named(name) | Ty::Opaque(name, _) => {
            if let Ty::Opaque(_, args) = ty {
                for arg in args {
                    deep(lookup, marks, arg, out, seen);
                }
            }
            if let Some(category) = standard_category(name) {
                standard(out, name, category);
            }
            if !seen.insert(name.clone()) {
                return;
            }
            match lookup.def(name) {
                Some(Def::Scalar { parent, .. }) => deep(lookup, marks, parent, out, seen),
                Some(Def::Fields { base, fields, .. }) => {
                    for field in fields {
                        if (matches!(
                            base,
                            FieldsBase::Entity | FieldsBase::Event | FieldsBase::EmailMessage
                        ) || marks.is_packaged(name))
                            && let Some(holding) = own_mark(marks, name, &field.name)
                        {
                            out.entry(Holder::Field {
                                host: name.clone(),
                                field: field.name.clone(),
                            })
                            .or_default()
                            .join(&holding);
                        }
                        deep(lookup, marks, &field.declared, out, seen);
                    }
                }
                Some(Def::Enum { variants }) => {
                    for variant in variants {
                        for field in variant.fields.iter().flatten() {
                            deep(lookup, marks, &field.declared, out, seen);
                        }
                    }
                }
                _ => {}
            }
        }
        Ty::Field(host, path) => {
            if let [field] = path.as_slice()
                && let Some(holding) = own_mark(marks, host, field)
            {
                out.entry(Holder::Field {
                    host: host.clone(),
                    field: field.clone(),
                })
                .or_default()
                .join(&holding);
            }
            if let Some(def) = lookup.field(host, path) {
                deep(lookup, marks, &def.declared, out, seen);
            }
        }
        Ty::Prim(prim) => {
            if let Some((name, category)) = builtin_category(*prim) {
                standard(out, name, category);
            }
        }
        Ty::Variant(name, variant) => {
            for field in lookup
                .variants(name)
                .into_iter()
                .flatten()
                .filter(|known| known.name == *variant)
                .flat_map(|known| known.fields.iter().flatten())
            {
                deep(lookup, marks, &field.declared, out, seen);
            }
        }
        _ => {}
    }
}

/// A field's own `personal:` and `to_models:`, as a holding.
fn own_mark(marks: &Marks, host: &str, field: &str) -> Option<Holding> {
    let mark = marks.mark(host, field)?;
    let mut holding = Holding {
        refused: mark.refused,
        ..Holding::default()
    };
    if let Some(category) = &mark.category {
        holding.categories.insert(category.clone(), None);
    }
    (!holding.is_empty()).then_some(holding)
}

fn standard(out: &mut BTreeMap<Holder, Holding>, name: &str, category: &str) {
    out.entry(Holder::Type(name.to_string()))
        .or_default()
        .categories
        .insert(category.to_string(), Some(name.to_string()));
}

/// The category of the standard type `name`, when it is personal data
/// whatever holds it (area 19).
pub fn standard_category(name: &str) -> Option<&'static str> {
    jadpo_std::standard::standard_type(name).and_then(|entry| entry.personal())
}

/// The built-in type's name and category, when it is personal data whatever
/// holds it: an `Email` is the one among them (area 15).
fn builtin_category(prim: Prim) -> Option<(&'static str, &'static str)> {
    let entry = jadpo_std::standard::of_builtin(prim)?;
    Some((entry.name, entry.personal()?))
}

/// The standard types erasure clears with no `personal:`, and what each is in
/// a refusal (area 15, "Contact details and names need no mark"). The other
/// standard types that are personal data are hashed and followed as marked
/// ones are, and are cleared only when marked.
const CLEARED_WITH_NO_MARK: &[(&str, &str)] = &[
    ("Email", "an email address"),
    ("EmailWithName", "an email address"),
    ("FamilyName", "a person's name"),
    ("GivenName", "a person's name"),
    ("PersonName", "a person's name"),
    ("PhoneNumber", "a phone number"),
    ("PostalAddress", "a postal address"),
];

/// What a field of `ty` holds that makes it count as marked `personal:`
/// without saying so, for what erasure clears: `is a phone number, which
/// counts as `PersonalData.contact``.
pub fn counted_as_marked(lookup: &dyn TypeView, ty: &Ty) -> Option<String> {
    standard_personal(lookup, ty)
        .iter()
        .find_map(|(name, category)| {
            let (_, what) = CLEARED_WITH_NO_MARK.iter().find(|(held, _)| held == name)?;
            Some(format!(
                "is {what}, which counts as `{}.{category}`",
                jadpo_std::ai::PERSONAL_DATA_ENUM
            ))
        })
}

/// Whether a field of `ty` counts as marked `personal:` without saying so,
/// for what erasure clears ([`counted_as_marked`]).
pub fn counts_as_marked(lookup: &dyn TypeView, ty: &Ty) -> bool {
    counted_as_marked(lookup, ty).is_some()
}

/// The standard types a value of `ty` is that are personal data whatever
/// holds them, each with its category: `ty` itself, a type built on one,
/// or a list, set, map or option of one. A field of an object is its
/// own value, so an object's are not looked into.
pub fn shallow(lookup: &dyn TypeView, ty: &TypeRef) -> Vec<(String, String)> {
    let mut out = Vec::new();
    shallow_ref(lookup, ty, &mut out, 0);
    out
}

/// Whether `host`'s field `field`, of type `declared`, holds personal
/// data (area 15, "Marking personal fields"): marked `personal:`, of a
/// standard type that is, or a field of another type's that is, as
/// `pick` and a field reference copy one. A reference to a record names
/// the record, not a person's data. What a captured test gives generated
/// values (chunk E0c) and a recording of a failing request replaces
/// (area 17, "Replaying a production request"; chunk E1b).
pub fn holds_personal(
    table: &dyn TypeView,
    marks: &Marks,
    host: &str,
    field: &str,
    declared: &Ty,
) -> bool {
    if marks.mark(host, field).is_some() {
        return true;
    }
    if let Ty::Field(_, path) = declared.strip_nullable()
        && path.as_slice() == ["id"]
    {
        return false;
    }
    if !standard_personal(table, declared).is_empty() {
        return true;
    }
    match declared.strip_nullable() {
        Ty::Field(owner, path) => match path.as_slice() {
            [name] => {
                let inner = table
                    .field(owner, std::slice::from_ref(name))
                    .map(|def| def.declared.clone());
                marks.mark(owner, name).is_some()
                    || inner.is_some_and(|inner| !standard_personal(table, &inner).is_empty())
            }
            _ => false,
        },
        _ => false,
    }
}

/// [`shallow`] for a type as the checker holds it: what an audited
/// entity's field is checked by (area 16; chunk B11).
pub fn standard_personal(lookup: &dyn TypeView, ty: &Ty) -> Vec<(String, String)> {
    let mut out = Vec::new();
    shallow_ty(lookup, ty, &mut out, 0);
    out
}

fn shallow_ref(lookup: &dyn TypeView, ty: &TypeRef, out: &mut Vec<(String, String)>, depth: usize) {
    if depth > 16 {
        return;
    }
    match ty {
        TypeRef::List(inner) | TypeRef::Set(inner) | TypeRef::Nullable(inner) => {
            shallow_ref(lookup, inner, out, depth + 1)
        }
        TypeRef::Map(key, value) => {
            shallow_ref(lookup, key, out, depth + 1);
            shallow_ref(lookup, value, out, depth + 1);
        }
        TypeRef::Builtin(prim) => {
            if let Some((name, category)) = builtin_category(*prim) {
                push(out, name, category);
            }
        }
        TypeRef::Std(name, args) => {
            if let Some(category) = standard_category(name) {
                push(out, name, category);
            }
            for arg in args {
                shallow_ref(lookup, arg, out, depth + 1);
            }
        }
        TypeRef::Node(key) => {
            shallow_ty(lookup, &Ty::Named(key.name().to_string()), out, depth + 1)
        }
        TypeRef::Field(key) => {
            if let Some((host, field)) = key.name().rsplit_once('.')
                && let Some(def) = lookup.field(host, &[field.to_string()])
            {
                shallow_ty(lookup, &def.declared, out, depth + 1);
            }
        }
        _ => {}
    }
}

fn shallow_ty(lookup: &dyn TypeView, ty: &Ty, out: &mut Vec<(String, String)>, depth: usize) {
    if depth > 16 {
        return;
    }
    match ty {
        Ty::List(inner) | Ty::Set(inner) | Ty::Nullable(inner) => {
            shallow_ty(lookup, inner, out, depth + 1)
        }
        Ty::Map(key, value) => {
            shallow_ty(lookup, key, out, depth + 1);
            shallow_ty(lookup, value, out, depth + 1);
        }
        Ty::Prim(prim) => {
            if let Some((name, category)) = builtin_category(*prim) {
                push(out, name, category);
            }
        }
        Ty::Named(name) | Ty::Opaque(name, _) => {
            if let Some(category) = standard_category(name) {
                push(out, name, category);
                return;
            }
            if let Ty::Opaque(_, args) = ty {
                for arg in args {
                    shallow_ty(lookup, arg, out, depth + 1);
                }
            }
            if let Some(Def::Scalar { parent, .. }) = lookup.def(name) {
                shallow_ty(lookup, parent, out, depth + 1);
            }
        }
        Ty::Field(host, path) => {
            if let Some(def) = lookup.field(host, path) {
                shallow_ty(lookup, &def.declared, out, depth + 1);
            }
        }
        _ => {}
    }
}

fn push(out: &mut Vec<(String, String)>, name: &str, category: &str) {
    let entry = (name.to_string(), category.to_string());
    if !out.contains(&entry) {
        out.push(entry);
    }
}

/// The label a field a package sends carries (area 15, "What a package
/// sends"; chunk K8).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Label {
    /// `personal: PersonalData.<category>`: it holds personal data, or may.
    Category(String),
    /// A standard type that is personal data whatever holds it, `Email`.
    Standard(String),
    /// `personal: none`: it never holds personal data.
    None,
    /// No label: `package.personal_unlabelled` in a package an app can
    /// change, and one that may hold personal data in one it installed.
    Unlabelled,
}

/// One field of a value a package sends, and its label.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SentField {
    /// The type it is a field of, as the tables know it:
    /// `Tidepay.ChargeRequest`.
    pub host: String,
    pub field: String,
    /// Where it is in the value sent, each field's name in turn from the
    /// top: `["customer", "email"]`.
    pub path: Vec<String>,
    pub label: Label,
}

/// Every field of a value of `ty` that a package sends, however deep:
/// through lists, sets, options and maps' values, and into each object,
/// input or output it holds, whose own fields carry the labels. A field
/// holding one needs no label of its own; any other field does.
pub fn sent_fields(lookup: &dyn TypeView, marks: &Marks, ty: &Ty) -> Vec<SentField> {
    let mut out = Vec::new();
    sent_into(
        lookup,
        marks,
        ty,
        &mut Vec::new(),
        &mut BTreeSet::new(),
        &mut out,
    );
    out
}

fn sent_into(
    lookup: &dyn TypeView,
    marks: &Marks,
    ty: &Ty,
    path: &mut Vec<String>,
    seen: &mut BTreeSet<String>,
    out: &mut Vec<SentField>,
) {
    let Some((host, fields)) = structured(lookup, ty) else {
        return;
    };
    if !seen.insert(host.clone()) {
        return;
    }
    for field in fields {
        let mark = label_mark(lookup, marks, &host, &field);
        let label = match mark {
            Some(Mark {
                category: Some(category),
                ..
            }) => Some(Label::Category(category.clone())),
            // A standard type that is personal data is that whatever its
            // label says, and `none` on one is refused where it is written.
            _ => match standard_personal(lookup, &field.declared).first() {
                Some((standard, _)) => Some(Label::Standard(standard.clone())),
                None if mark.is_some_and(|mark| mark.none) => Some(Label::None),
                // A `personal:` that names no category is refused as written.
                None if mark.is_some_and(|mark| mark.written) => None,
                None if structured(lookup, &field.declared).is_some() => None,
                None => Some(Label::Unlabelled),
            },
        };
        path.push(field.name.clone());
        if let Some(label) = label {
            out.push(SentField {
                host: host.clone(),
                field: field.name.clone(),
                path: path.clone(),
                label,
            });
        }
        sent_into(lookup, marks, &field.declared, path, seen, out);
        path.pop();
    }
    seen.remove(&host);
}

/// The mark `host`'s `field` carries: its own, or, for a field copied from
/// another type (`include:`, `pick:`), the one it was copied from.
fn label_mark<'m>(
    lookup: &dyn TypeView,
    marks: &'m Marks,
    host: &str,
    field: &crate::types::FieldDef,
) -> Option<&'m Mark> {
    let mut at = (host.to_string(), field.name.clone());
    let mut declared = field.declared.clone();
    for _ in 0..8 {
        if let Some(mark) = marks.fields.get(&at) {
            return Some(mark);
        }
        let mut ty = &declared;
        while let Ty::Nullable(inner) = ty {
            ty = inner;
        }
        let Ty::Field(next, path) = ty else {
            return None;
        };
        let [only] = path.as_slice() else {
            return None;
        };
        at = (next.clone(), only.clone());
        declared = lookup.field(next, path)?.declared.clone();
    }
    None
}

/// The object, input or output a value of `ty` is, or each item of it is,
/// with its fields.
fn structured(lookup: &dyn TypeView, ty: &Ty) -> Option<(String, Vec<crate::types::FieldDef>)> {
    let mut ty = ty;
    for _ in 0..16 {
        match ty {
            Ty::List(inner) | Ty::Set(inner) | Ty::Nullable(inner) | Ty::Map(_, inner) => {
                ty = inner;
            }
            Ty::Named(name) => match lookup.def(name)? {
                Def::Fields {
                    base: FieldsBase::Object | FieldsBase::Input | FieldsBase::Output,
                    fields,
                    ..
                } => {
                    return Some((name.clone(), fields.clone()));
                }
                Def::Scalar { parent, .. } => ty = parent,
                _ => return None,
            },
            _ => return None,
        }
    }
    None
}
