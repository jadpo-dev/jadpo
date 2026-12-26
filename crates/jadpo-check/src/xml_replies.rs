//! Replies written as XML (area 11, "Replies in XML"; chunk L2d).
//!
//! A provider whose `webhooks:` gives `reply_format: ReplyFormat.xml`
//! takes each reply as an XML document: the reply type is its root
//! element, named by the type's own `wire_name:` or its name, and its
//! fields are attributes, the element's text (`wire: Wire.xml_text`) and
//! child elements, as the runtime's writer lays them out
//! (`jadpo_value::json`'s `write_xml`). [`check`] holds a reply type to
//! what that writer can write: every spelling an XML name, at most one
//! text field per element and never beside child elements, no map, no
//! list of lists, and nothing sent by the package's own functions or as a
//! standard type's parts. [`stray`] refuses a type's own `wire_name:` and
//! `Wire.xml_text` anywhere else, where they would mean nothing.

use std::collections::{BTreeMap, BTreeSet};

use jadpo_db::{Db, Ownership, PackageHome, Project};
use jadpo_diag::{Diagnostic, Span, rule};
use jadpo_std::provider::xml_name;
use jadpo_syntax::ast::{self, AstNode, Decl};

use crate::tree::{self, name_text, node_span};
use crate::types::{Def, FieldsBase, Ty, TypeView, type_table};

/// The encoding that makes a field its element's text.
const XML_TEXT: &str = "xml_text";

/// A package's type declarations by the name the type tables know them
/// by, each with its file's path.
type Decls = BTreeMap<String, (String, ast::TypeDecl)>;

/// What [`check`] found of one reply type.
#[derive(Debug, Default)]
pub struct Checked {
    /// The root element's name.
    pub root: String,
    /// Every type the reply reaches, the reply's own included.
    pub reached: BTreeSet<String>,
    pub problems: Vec<Diagnostic>,
}

/// Where a value of a type goes inside its element.
enum Kind {
    /// One value: an attribute, or a list item's element's text.
    Single,
    /// An object: a child element named by its field's spelling.
    Object(String),
    /// An enum any of whose variants carries fields: a child element named
    /// by its variant's spelling.
    Variants(String),
    /// A list or a set.
    Items(Box<Kind>),
    /// Something XML has no place for, as a problem names it.
    Unplaced(String),
}

/// Every type declared in `home`'s files, by its name in the tables.
fn decls(db: &dyn Db, project: Project, home: &PackageHome) -> Decls {
    let contested = jadpo_db::contested(db, project);
    let mut out = Decls::new();
    for &file in project.files(db) {
        let location = jadpo_db::location(db, project, file);
        if !matches!(&location.ownership, Ownership::Package(owner) if owner.folder == home.folder)
        {
            continue;
        }
        let Some(source) = tree::source(db, file) else {
            continue;
        };
        for decl in source.decls() {
            let Decl::TypeDecl(decl) = decl else {
                continue;
            };
            let Some(name) = decl.name().as_ref().and_then(name_text) else {
                continue;
            };
            out.insert(
                contested.canonical(&name, Some(&home.code)),
                (file.path(db).clone(), decl),
            );
        }
    }
    out
}

/// A type's own `wire_name:`, the text and where it is written.
fn own_wire_name(path: &str, decl: &ast::TypeDecl) -> Option<(Option<String>, Span)> {
    let (key, member) = tree::members(decl.member_list())
        .into_iter()
        .find(|(key, member)| {
            name_text(key).as_deref() == Some(crate::types::WIRE_NAME)
                && crate::types::is_wire_name(member)
        })?;
    let text = match member.value().as_ref().map(crate::types::Const::from_expr) {
        Some(crate::types::Const::Str(text)) => Some(text),
        _ => None,
    };
    Some((text, node_span(path, key.syntax())))
}

/// Holds reply type `reply` of package `home`, whose event's `reply:` is
/// at `at`, to what an XML reply can write.
pub fn check(db: &dyn Db, project: Project, home: &PackageHome, reply: &str, at: Span) -> Checked {
    let table = type_table(db, project);
    let decls = decls(db, project, home);
    let short = reply.rsplit('.').next().unwrap_or(reply).to_string();
    let mut walk = Walk {
        table,
        decls: &decls,
        at: at.clone(),
        out: Checked::default(),
    };
    let (root, root_at) = match decls
        .get(reply)
        .and_then(|(path, decl)| own_wire_name(path, decl))
    {
        Some((Some(text), span)) => (text, span),
        Some((None, span)) => (String::new(), span),
        None => (short.clone(), at),
    };
    if !xml_name(&root) {
        walk.out.problems.push(not_a_name(
            &root,
            &format!("`{short}`'s root element"),
            root_at,
        ));
    }
    walk.out.root = root;
    walk.object(reply);
    walk.out
}

/// `package.wire_name_invalid`: `spelled` names an element or attribute
/// and isn't an XML name.
fn not_a_name(spelled: &str, what: &str, at: Span) -> Diagnostic {
    Diagnostic::new(
        &rule::PACKAGE_WIRE_NAME_INVALID,
        format!("{what}, `{spelled}`, isn't an XML name"),
    )
    .at(at, "not an XML name")
    .reason("The provider takes its replies as XML, where each field's and variant's spelling names an element or an attribute: a letter or `_`, then letters, digits, `_`, `-` and `.`, with no `:` and not starting with `xml`.")
    .next("Give `wire_name:` the provider's own spelling, which is an XML name")
}

struct Walk<'a> {
    table: &'a dyn TypeView,
    decls: &'a Decls,
    /// The event's `reply:`, where a problem with no place of its own goes.
    at: Span,
    out: Checked,
}

impl Walk<'_> {
    /// Where `host`'s field `path` (`[field]`, or `[variant, field]`) is
    /// written, or the variant `[variant]`.
    fn span(&self, host: &str, path: &[&str]) -> Span {
        let Some((file, decl)) = self.decls.get(host) else {
            return self.at.clone();
        };
        let mut list = decl.member_list();
        let mut found = None;
        for name in path {
            let Some((key, member)) = tree::members(list.clone())
                .into_iter()
                .find(|(key, _)| name_text(key).as_deref() == Some(*name))
            else {
                return found.unwrap_or_else(|| self.at.clone());
            };
            found = Some(node_span(file, key.syntax()));
            list = member.block();
        }
        found.unwrap_or_else(|| self.at.clone())
    }

    fn kind(&self, ty: &Ty, depth: usize) -> Kind {
        if depth > 32 {
            return Kind::Unplaced(ty.to_string());
        }
        match ty.strip_nullable() {
            Ty::List(item) | Ty::Set(item) => Kind::Items(Box::new(self.kind(item, depth + 1))),
            Ty::Map(..) => Kind::Unplaced("a map".into()),
            Ty::Field(host, path) => match self.table.field(host, path) {
                Some(field) => self.kind(&field.declared, depth + 1),
                None => Kind::Single,
            },
            Ty::Prim(prim) => match jadpo_std::standard::of_builtin(*prim) {
                Some(entry) if entry.json != jadpo_std::standard::Json::Text => {
                    Kind::Unplaced(format!("a `{}`", Ty::Prim(*prim)))
                }
                _ => Kind::Single,
            },
            Ty::Named(name) => match self.table.def(name) {
                Some(Def::Fields {
                    base: FieldsBase::Object,
                    ..
                }) => Kind::Object(name.clone()),
                Some(Def::Enum { variants }) if variants.iter().all(|v| v.fields.is_none()) => {
                    Kind::Single
                }
                Some(Def::Enum { .. }) => Kind::Variants(name.clone()),
                Some(Def::Scalar { parent, .. }) => self.kind(parent, depth + 1),
                Some(_) => Kind::Unplaced(format!("a `{name}`")),
                None => match jadpo_std::standard::standard_type(name) {
                    Some(entry) if entry.json == jadpo_std::standard::Json::Text => Kind::Single,
                    _ => Kind::Unplaced(format!("a `{name}`")),
                },
            },
            other => Kind::Unplaced(format!("a `{other}`")),
        }
    }

    fn object(&mut self, name: &str) {
        if !self.out.reached.insert(name.to_string()) {
            return;
        }
        let fields = self.table.fields(name).unwrap_or_default().to_vec();
        let short = name.rsplit('.').next().unwrap_or(name).to_string();
        self.content(name, &short, None, &fields);
    }

    fn variants(&mut self, name: &str) {
        if !self.out.reached.insert(name.to_string()) {
            return;
        }
        let variants = self.table.variants(name).unwrap_or_default().to_vec();
        let short = name.rsplit('.').next().unwrap_or(name).to_string();
        for variant in &variants {
            let spelled = variant
                .wire_name
                .clone()
                .unwrap_or_else(|| variant.name.clone());
            if !xml_name(&spelled) {
                let at = self.span(name, &[&variant.name]);
                self.out.problems.push(not_a_name(
                    &spelled,
                    &format!("`{short}.{}`'s element", variant.name),
                    at,
                ));
            }
            if let Some(fields) = &variant.fields {
                let owner = format!("{short}.{}", variant.name);
                self.content(name, &owner, Some(&variant.name), fields);
            }
        }
    }

    /// The element whose fields are `fields`, of type `host` (in variant
    /// `variant`), shown as `owner`.
    fn content(
        &mut self,
        host: &str,
        owner: &str,
        variant: Option<&str>,
        fields: &[crate::types::FieldDef],
    ) {
        let mut text: Option<String> = None;
        let mut child: Option<String> = None;
        for field in fields {
            let path: Vec<&str> = variant.into_iter().chain([field.name.as_str()]).collect();
            let at = self.span(host, &path);
            let spelled = field
                .wire_name
                .clone()
                .unwrap_or_else(|| field.name.clone());
            let shown = format!("`{owner}.{}`", field.name);
            let kind = self.kind(&field.declared, 0);
            match &field.coding {
                Some(crate::types::WrittenCoding::Encoding { name: encoding, .. })
                    if encoding == XML_TEXT =>
                {
                    if !matches!(kind, Kind::Single) {
                        self.out.problems.push(invalid(
                            format!("{shown} is an element's text but isn't one value"),
                            at,
                            "not one value",
                            "An element's text is one value: text, a number, true or false, or an enum's variant without fields.",
                            "Mark a field holding one value with `wire: Wire.xml_text`, and make this one an element",
                        ));
                        // What it holds is still the reply's, so nothing in
                        // it is told it is outside one.
                        self.reach(&kind);
                    } else if let Some(first) = &text {
                        self.out.problems.push(invalid(
                            format!("{shown} and `{owner}.{first}` are both the element's text"),
                            at,
                            "a second text",
                            "An element has one text, so one field of it is marked `wire: Wire.xml_text`.",
                            "Remove `wire: Wire.xml_text` from one of them",
                        ));
                    } else {
                        text = Some(field.name.clone());
                    }
                    continue;
                }
                Some(crate::types::WrittenCoding::Encoding { .. }) => {
                    self.attribute(&spelled, &shown, at);
                    continue;
                }
                Some(_) => {
                    self.out.problems.push(invalid(
                        format!("{shown} is sent by the package's own functions or as parts"),
                        at,
                        "not in an XML reply",
                        "A reply written as XML lays its fields out by their types alone; `decode:` and `encode:`, and `wire_parts:`, say how a field is sent as JSON.",
                        "Declare the field as the type the provider takes, or use a built-in `wire:` encoding",
                    ));
                    continue;
                }
                None => {}
            }
            match kind {
                Kind::Single => self.attribute(&spelled, &shown, at),
                Kind::Object(name) => {
                    child.get_or_insert(field.name.clone());
                    self.element(&spelled, &shown, at);
                    self.object(&name);
                }
                Kind::Variants(name) => {
                    child.get_or_insert(field.name.clone());
                    self.variants(&name);
                }
                Kind::Items(item) => {
                    child.get_or_insert(field.name.clone());
                    match *item {
                        Kind::Single => self.element(&spelled, &shown, at),
                        Kind::Object(name) => {
                            self.element(&spelled, &shown, at);
                            self.object(&name);
                        }
                        Kind::Variants(name) => self.variants(&name),
                        Kind::Items(_) => self.unplaced(&shown, "a list of lists", at),
                        Kind::Unplaced(what) => {
                            self.unplaced(&shown, &format!("a list of {what}"), at)
                        }
                    }
                }
                Kind::Unplaced(what) => self.unplaced(&shown, &what, at),
            }
        }
        if let (Some(text), Some(child)) = (text, child) {
            let path: Vec<&str> = variant.into_iter().chain([text.as_str()]).collect();
            let at = self.span(host, &path);
            self.out.problems.push(invalid(
                format!("`{owner}` has both text, `{text}`, and elements, `{child}`"),
                at,
                "text beside elements",
                "A reply written as XML gives an element either its text or child elements, never both, so what it holds is never mixed.",
                "Make the text a child element of its own, or move the elements to another type",
            ));
        }
    }

    /// Walks the types `kind` holds, as their own elements.
    fn reach(&mut self, kind: &Kind) {
        match kind {
            Kind::Object(name) => self.object(name),
            Kind::Variants(name) => self.variants(name),
            Kind::Items(item) => self.reach(item),
            Kind::Single | Kind::Unplaced(_) => {}
        }
    }

    fn attribute(&mut self, spelled: &str, shown: &str, at: Span) {
        if !xml_name(spelled) {
            self.out
                .problems
                .push(not_a_name(spelled, &format!("{shown}'s attribute"), at));
        }
    }

    fn element(&mut self, spelled: &str, shown: &str, at: Span) {
        if !xml_name(spelled) {
            self.out
                .problems
                .push(not_a_name(spelled, &format!("{shown}'s element"), at));
        }
    }

    fn unplaced(&mut self, shown: &str, what: &str, at: Span) {
        self.out.problems.push(invalid(
            format!("{shown} is {what}, which a reply written as XML has no place for"),
            at,
            "no place in XML",
            "A reply written as XML holds attributes of one value each, an element's text, objects, enums whose variants carry fields, and lists of those.",
            "Declare the field as one of those, as the provider's documentation lays it out",
        ));
    }
}

/// `package.wire_invalid` at `at`.
fn invalid(headline: String, at: Span, label: &str, reason: &str, next: &str) -> Diagnostic {
    Diagnostic::new(&rule::PACKAGE_WIRE_INVALID, headline)
        .at(at, label.to_string())
        .reason(reason.to_string())
        .next(next.to_string())
}

/// A type's own `wire_name:` that names no XML reply's root element, and
/// `Wire.xml_text` on a field of a type no XML reply reaches, in any
/// package: `roots` are the XML reply types and `reached` every type they
/// reach.
pub fn stray(
    db: &dyn Db,
    project: Project,
    roots: &BTreeSet<String>,
    reached: &BTreeSet<String>,
) -> Vec<Diagnostic> {
    let table = type_table(db, project);
    let mut homes: BTreeMap<String, PackageHome> = BTreeMap::new();
    for &file in project.files(db) {
        if let Ownership::Package(home) = &jadpo_db::location(db, project, file).ownership {
            homes
                .entry(home.folder.clone())
                .or_insert_with(|| home.clone());
        }
    }
    let mut out = Vec::new();
    for home in homes.values() {
        for (canonical, (path, decl)) in decls(db, project, home) {
            let short = canonical
                .rsplit('.')
                .next()
                .unwrap_or(&canonical)
                .to_string();
            if table.base(&canonical) == Some(FieldsBase::Object)
                && !roots.contains(&canonical)
                && let Some((_, at)) = own_wire_name(&path, &decl)
            {
                out.push(
                    Diagnostic::new(
                        &rule::PACKAGE_WIRE_NAME_INVALID,
                        format!("`{short}`'s own `wire_name:` names no reply's root element"),
                    )
                    .at(at, "not a reply written as XML")
                    .reason("An object type gives a `wire_name:` of its own only as the root element of a reply its provider takes as XML (`reply_format: ReplyFormat.xml`); anywhere else an object has no name of its own on the wire.")
                    .next("Remove `wire_name:`, or name this type in an event's `reply:` whose provider takes XML"),
                );
            }
            if reached.contains(&canonical) {
                continue;
            }
            let mut texts: Vec<Vec<String>> = Vec::new();
            match table.def(&canonical) {
                Some(Def::Fields { fields, .. }) => texts.extend(
                    fields
                        .iter()
                        .filter(|field| is_text(field))
                        .map(|field| vec![field.name.clone()]),
                ),
                Some(Def::Enum { variants }) => {
                    for variant in variants {
                        for field in variant.fields.iter().flatten().filter(|f| is_text(f)) {
                            texts.push(vec![variant.name.clone(), field.name.clone()]);
                        }
                    }
                }
                _ => {}
            }
            for place in texts {
                let mut list = decl.member_list();
                let mut at = None;
                for name in &place {
                    let Some((_, member)) = tree::members(list.clone())
                        .into_iter()
                        .find(|(key, _)| name_text(key).as_deref() == Some(name.as_str()))
                    else {
                        break;
                    };
                    at = Some(match member.value() {
                        Some(ast::Expr::RecordExpr(record)) => tree::members(record.member_list())
                            .into_iter()
                            .find(|(key, _)| name_text(key).as_deref() == Some("wire"))
                            .and_then(|(_, setting)| setting.value())
                            .map_or_else(
                                || node_span(&path, member.syntax()),
                                |value| node_span(&path, value.syntax()),
                            ),
                        _ => node_span(&path, member.syntax()),
                    });
                    list = member.block();
                }
                let Some(at) = at else {
                    continue;
                };
                out.push(
                    Diagnostic::new(
                        &rule::PACKAGE_WIRE_INVALID,
                        format!("`{short}.{}` is an element's text outside a reply written as XML", place.join(".")),
                    )
                    .at(at, "no XML here")
                    .reason("`wire: Wire.xml_text` makes a field its element's text in a reply its provider takes as XML (`reply_format: ReplyFormat.xml`); no such reply reaches this type, so it would mean nothing.")
                    .next("Remove `wire: Wire.xml_text`"),
                );
            }
        }
    }
    out
}

fn is_text(field: &crate::types::FieldDef) -> bool {
    matches!(&field.coding, Some(crate::types::WrittenCoding::Encoding { name: encoding, .. }) if encoding == XML_TEXT)
}
