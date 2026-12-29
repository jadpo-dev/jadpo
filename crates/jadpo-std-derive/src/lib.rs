//! `Decode` and `Blank` for the runtime plan's types (roadmap chunk 9.4c):
//! how a value is read from its canonical bytes
//! (`jadpo_std::canonical`), written out for each type by
//! `#[derive(jadpo_std_derive::Decode)]`.
//!
//! Most of a Worker's start that the plan took was V8 compiling the code
//! that reads it, not running it, so what these write is chosen to be
//! little code, and little of it compiled for a plan that uses few parts:
//!
//! - the reader keeps the first refusal itself, so a field is one call
//!   with no branch after it and nothing to drop when it fails;
//! - a struct of more than [`INLINE_FIELDS`] fields, an enum that holds
//!   anything and each of its variants of more than one field are functions
//!   of their own, which V8 compiles only once a plan holds one.
//!
//! They read a type's tokens themselves, so they know only the shapes the
//! plan has: a struct or an enum with no generics. The `serde` attributes
//! they know are `with`, whose module's `decode` reads the field, `skip`,
//! which leaves the field at its default, and `default`, which says
//! nothing here, since every field is written. Anything else is a compile
//! error, never passed over.
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing,
        clippy::unreachable,
        clippy::unimplemented
    )
)]

use proc_macro::{Delimiter, Group, Ident, Literal, Punct, Spacing, Span, TokenStream, TokenTree};

/// The most fields a struct has whose reading may be inlined into what
/// holds it: a longer one is a function of its own.
const INLINE_FIELDS: usize = 3;

/// Reads a value of the type from its canonical bytes. An enum is
/// `Blank` too.
#[proc_macro_derive(Decode, attributes(serde))]
pub fn decode(input: TokenStream) -> TokenStream {
    Item::parse(input)
        .and_then(|item| item.decode())
        .unwrap_or_else(Refused::into_error)
}

/// The value of a struct that stands in for one the bytes didn't give, for
/// a struct held by the variant its enum is blank as.
#[proc_macro_derive(Blank, attributes(serde))]
pub fn blank(input: TokenStream) -> TokenStream {
    Item::parse(input)
        .and_then(|item| item.blank())
        .unwrap_or_else(Refused::into_error)
}

/// What a derive can't read, and where it is.
struct Refused {
    at: Span,
    why: String,
}

impl Refused {
    fn new(at: Span, why: impl Into<String>) -> Refused {
        Refused {
            at,
            why: why.into(),
        }
    }

    /// `compile_error!("…");`, shown where the tokens are.
    fn into_error(self) -> TokenStream {
        let mut message = Group::new(
            Delimiter::Parenthesis,
            TokenTree::from(Literal::string(&self.why)).into(),
        );
        message.set_span(self.at);
        let mut bang = Punct::new('!', Spacing::Alone);
        bang.set_span(self.at);
        let mut end = Punct::new(';', Spacing::Alone);
        end.set_span(self.at);
        [
            TokenTree::from(Ident::new("compile_error", self.at)),
            bang.into(),
            message.into(),
            end.into(),
        ]
        .into_iter()
        .collect()
    }
}

/// How a field is read.
enum How {
    /// By its type's `Decode`.
    Decode,
    /// By `decode` of the module `serde(with = "…")` names.
    With(String),
    /// Not at all: `serde(skip)`.
    Skip,
}

struct Field {
    /// `None` in a tuple.
    name: Option<String>,
    ty: String,
    how: How,
}

/// The fields of a struct or a variant.
enum Fields {
    Unit,
    Tuple(Vec<Field>),
    Named(Vec<Field>),
}

struct Variant {
    name: String,
    fields: Fields,
}

enum Body {
    Struct(Fields),
    Enum(Vec<Variant>),
}

struct Item {
    name: String,
    at: Span,
    body: Body,
}

/// What an item's, a variant's or a field's attributes say.
struct Attributes {
    how: How,
    /// The first `serde` attribute, which only a field may have.
    serde: Option<Span>,
}

impl Item {
    fn parse(input: TokenStream) -> Result<Item, Refused> {
        let mut tokens = Tokens::of(input);
        tokens.no_serde("a type")?;
        tokens.visibility();
        let kind = tokens.ident("`struct` or `enum`")?;
        let name = tokens.ident("the type's name")?;
        let at = name.span();
        if tokens.is_punct('<') || tokens.is_ident("where") {
            return Err(Refused::new(
                at,
                "a plan's type has no generics, which `Decode` and `Blank` don't read",
            ));
        }
        let body = match kind.to_string().as_str() {
            "struct" => Body::Struct(match tokens.next() {
                Some(TokenTree::Group(group)) => Fields::parse(&group)?,
                Some(TokenTree::Punct(end)) if end.as_char() == ';' => Fields::Unit,
                _ => return Err(Refused::new(at, "expected the struct's fields")),
            }),
            "enum" => match tokens.next() {
                Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Brace => {
                    Body::Enum(
                        split(group.stream())
                            .into_iter()
                            .map(Variant::parse)
                            .collect::<Result<_, _>>()?,
                    )
                }
                _ => return Err(Refused::new(at, "expected the enum's variants")),
            },
            _ => {
                return Err(Refused::new(
                    kind.span(),
                    "`Decode` and `Blank` read a struct or an enum",
                ));
            }
        };
        Ok(Item {
            name: name.to_string(),
            at,
            body,
        })
    }

    fn decode(&self) -> Result<TokenStream, Refused> {
        let name = &self.name;
        let written = match &self.body {
            Body::Struct(fields) => {
                let read = fields.build("Self", Field::decode);
                let inline = if fields.len() > INLINE_FIELDS {
                    "#[inline(never)]"
                } else {
                    ""
                };
                // A struct with no fields is no level of its own.
                let body = match fields {
                    Fields::Unit => read,
                    _ => format!("r.enter(); let read = {read}; r.leave(); read"),
                };
                format!(
                    "impl crate::canonical::Decode for {name} {{
                        {inline}
                        fn decode(r: &mut crate::canonical::Reader<'_>) -> Self {{ {body} }}
                    }}"
                )
            }
            Body::Enum(variants) => self.decode_enum(variants)?,
        };
        self.tokens(&written)
    }

    fn decode_enum(&self, variants: &[Variant]) -> Result<String, Refused> {
        let name = &self.name;
        // A blank enum is its first variant with no field, or the first
        // whose fields can each be blank. A `Box` can't: it is how a type
        // holds itself, so a blank one might never end.
        let blank = variants
            .iter()
            .find(|variant| variant.fields.len() == 0)
            .or_else(|| {
                variants
                    .iter()
                    .find(|variant| variant.fields.can_be_blank())
            })
            .ok_or_else(|| {
                Refused::new(
                    self.at,
                    "an enum in a plan needs a variant that holds no `Box` and no field with \
                     `serde(with)`, to stand in for one the bytes didn't give",
                )
            })?;
        let blank = blank
            .fields
            .build(&format!("{name}::{}", blank.name), Field::blank);
        let count = variants.len();
        let mut functions = String::new();
        let mut arms = String::new();
        for (index, variant) in variants.iter().enumerate() {
            let path = format!("{name}::{}", variant.name);
            let read = variant.fields.build(&path, Field::decode);
            arms += &match variant.fields.len() {
                0 if matches!(variant.fields, Fields::Unit) => format!("{index} => {path},"),
                0 | 1 => format!("{index} => {{ r.enter(); let read = {read}; r.leave(); read }}"),
                _ => {
                    functions += &format!(
                        "#[inline(never)]
                        fn variant_{index}(r: &mut crate::canonical::Reader<'_>) -> {name} {{
                            r.enter();
                            let read = {read};
                            r.leave();
                            read
                        }}"
                    );
                    format!("{index} => variant_{index}(r),")
                }
            };
        }
        let inline = if variants.iter().all(|variant| variant.fields.len() == 0) {
            ""
        } else {
            "#[inline(never)]"
        };
        Ok(format!(
            "impl crate::canonical::Decode for {name} {{
                {inline}
                fn decode(r: &mut crate::canonical::Reader<'_>) -> Self {{
                    {functions}
                    let read = match r.variant({count}) {{
                        {arms}
                        _ => <Self as crate::canonical::Blank>::BLANK,
                    }};
                    r.leave();
                    read
                }}
            }}
            impl crate::canonical::Blank for {name} {{
                const BLANK: Self = {blank};
            }}"
        ))
    }

    fn blank(&self) -> Result<TokenStream, Refused> {
        let Body::Struct(fields) = &self.body else {
            return Err(Refused::new(
                self.at,
                "`Decode` makes an enum `Blank` already",
            ));
        };
        if fields.len() > 0 && !fields.can_be_blank() {
            return Err(Refused::new(
                self.at,
                "a struct holding a `Box` or a field with `serde(with)` can't be blank",
            ));
        }
        let name = &self.name;
        self.tokens(&format!(
            "impl crate::canonical::Blank for {name} {{
                const BLANK: Self = {};
            }}",
            fields.build("Self", Field::blank)
        ))
    }

    fn tokens(&self, written: &str) -> Result<TokenStream, Refused> {
        written
            .parse()
            .map_err(|error| Refused::new(self.at, format!("what was derived isn't Rust: {error}")))
    }
}

impl Variant {
    fn parse(tokens: Vec<TokenTree>) -> Result<Variant, Refused> {
        let mut tokens = Tokens::new(tokens);
        tokens.no_serde("a variant")?;
        let name = tokens.ident("a variant's name")?;
        let fields = match tokens.next() {
            None => Fields::Unit,
            Some(TokenTree::Group(group)) => Fields::parse(&group)?,
            Some(other) => {
                return Err(Refused::new(
                    other.span(),
                    "a plan's variant is written by its place, so it has no number of its own",
                ));
            }
        };
        tokens.end()?;
        Ok(Variant {
            name: name.to_string(),
            fields,
        })
    }
}

impl Fields {
    fn parse(group: &Group) -> Result<Fields, Refused> {
        let named = match group.delimiter() {
            Delimiter::Brace => true,
            Delimiter::Parenthesis => false,
            _ => return Err(Refused::new(group.span(), "expected fields")),
        };
        let fields = split(group.stream())
            .into_iter()
            .map(|tokens| Field::parse(tokens, named))
            .collect::<Result<_, _>>()?;
        Ok(if named {
            Fields::Named(fields)
        } else {
            Fields::Tuple(fields)
        })
    }

    fn all(&self) -> &[Field] {
        match self {
            Fields::Unit => &[],
            Fields::Tuple(fields) | Fields::Named(fields) => fields,
        }
    }

    fn len(&self) -> usize {
        self.all().len()
    }

    /// Whether each field's type may be `Blank`, as far as its tokens say:
    /// the compiler says the rest, since each must be.
    fn can_be_blank(&self) -> bool {
        self.all().iter().all(|field| {
            matches!(field.how, How::Decode)
                && !field
                    .ty
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|word| word == "Box")
        })
    }

    /// `path` made of its fields, each as `of` writes it.
    fn build(&self, path: &str, of: impl Fn(&Field) -> String) -> String {
        let fields: String = self
            .all()
            .iter()
            .map(|field| match &field.name {
                Some(name) => format!("{name}: {},", of(field)),
                None => format!("{},", of(field)),
            })
            .collect();
        match self {
            Fields::Unit => path.to_string(),
            Fields::Tuple(_) => format!("{path}({fields})"),
            Fields::Named(_) => format!("{path} {{ {fields} }}"),
        }
    }
}

impl Field {
    fn parse(tokens: Vec<TokenTree>, named: bool) -> Result<Field, Refused> {
        let mut tokens = Tokens::new(tokens);
        let how = tokens.attributes()?.how;
        tokens.visibility();
        let name = if named {
            let name = tokens.ident("a field's name")?;
            match tokens.next() {
                Some(TokenTree::Punct(colon)) if colon.as_char() == ':' => {}
                _ => {
                    return Err(Refused::new(
                        name.span(),
                        "expected `:` and the field's type",
                    ));
                }
            }
            Some(name.to_string())
        } else {
            None
        };
        Ok(Field {
            name,
            ty: tokens.rest().to_string(),
            how,
        })
    }

    fn decode(&self) -> String {
        match &self.how {
            How::Decode => format!("<{} as crate::canonical::Decode>::decode(r)", self.ty),
            How::With(module) => format!("{module}::decode(r)"),
            How::Skip => "::core::default::Default::default()".to_string(),
        }
    }

    fn blank(&self) -> String {
        format!("<{} as crate::canonical::Blank>::BLANK", self.ty)
    }
}

/// Tokens being read in turn.
struct Tokens {
    tokens: std::iter::Peekable<std::vec::IntoIter<TokenTree>>,
    /// The last one read, to say where something is missing.
    last: Span,
}

impl Tokens {
    fn new(tokens: Vec<TokenTree>) -> Tokens {
        Tokens {
            tokens: tokens.into_iter().peekable(),
            last: Span::call_site(),
        }
    }

    fn of(stream: TokenStream) -> Tokens {
        Tokens::new(stream.into_iter().collect())
    }

    fn next(&mut self) -> Option<TokenTree> {
        let next = self.tokens.next();
        if let Some(token) = &next {
            self.last = token.span();
        }
        next
    }

    fn is_punct(&mut self, wanted: char) -> bool {
        matches!(self.tokens.peek(), Some(TokenTree::Punct(punct)) if punct.as_char() == wanted)
    }

    fn is_ident(&mut self, wanted: &str) -> bool {
        matches!(self.tokens.peek(), Some(TokenTree::Ident(ident)) if ident.to_string() == wanted)
    }

    fn ident(&mut self, wanted: &str) -> Result<Ident, Refused> {
        match self.next() {
            Some(TokenTree::Ident(ident)) => Ok(ident),
            _ => Err(Refused::new(self.last, format!("expected {wanted}"))),
        }
    }

    fn rest(self) -> TokenStream {
        self.tokens.collect()
    }

    fn end(mut self) -> Result<(), Refused> {
        match self.next() {
            None => Ok(()),
            Some(token) => Err(Refused::new(token.span(), "expected nothing more here")),
        }
    }

    /// `pub`, and what it is limited to.
    fn visibility(&mut self) {
        if self.is_ident("pub") {
            self.next();
            // `pub (crate) name`, but a tuple's field may itself be a tuple:
            // `pub (u32, u32)`.
            let limit = matches!(
                self.tokens.peek(),
                Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Parenthesis
                    && matches!(
                        group.stream().into_iter().next(),
                        Some(TokenTree::Ident(word))
                            if ["crate", "super", "self", "in"].contains(&word.to_string().as_str())
                    )
            );
            if limit {
                self.next();
            }
        }
    }

    /// The attributes before an item, a variant or a field. Only `serde`'s
    /// say how it is read.
    fn attributes(&mut self) -> Result<Attributes, Refused> {
        let mut read = Attributes {
            how: How::Decode,
            serde: None,
        };
        while self.is_punct('#') {
            self.next();
            let Some(TokenTree::Group(group)) = self.next() else {
                return Err(Refused::new(self.last, "expected an attribute"));
            };
            let mut inside = Tokens::of(group.stream());
            if !inside.is_ident("serde") {
                continue;
            }
            inside.next();
            read.serde.get_or_insert(group.span());
            let Some(TokenTree::Group(settings)) = inside.next() else {
                return Err(Refused::new(group.span(), "expected `serde(…)`"));
            };
            for setting in split(settings.stream()) {
                read.set(Tokens::new(setting))?;
            }
        }
        Ok(read)
    }

    /// The attributes before `what`, which `serde` may say nothing of.
    fn no_serde(&mut self, what: &str) -> Result<(), Refused> {
        match self.attributes()?.serde {
            None => Ok(()),
            Some(at) => Err(Refused::new(
                at,
                format!("`Decode` and `Blank` read no `serde` attribute on {what} of a plan"),
            )),
        }
    }
}

impl Attributes {
    /// One setting of a `serde` attribute.
    fn set(&mut self, mut setting: Tokens) -> Result<(), Refused> {
        let name = setting.ident("a `serde` setting")?;
        let value = if setting.is_punct('=') {
            setting.next();
            match setting.next() {
                Some(TokenTree::Literal(text)) => Some(text.to_string()),
                _ => return Err(Refused::new(name.span(), "expected text after `=`")),
            }
        } else {
            None
        };
        setting.end()?;
        let how = match (name.to_string().as_str(), value) {
            // Every field is written, so none is ever left to its default.
            ("default", _) => return Ok(()),
            ("skip", None) => How::Skip,
            ("with", Some(module)) => {
                let path = module.trim_matches('"');
                let is_path = path.split("::").all(|part| {
                    !part.is_empty() && part.chars().all(|c| c.is_alphanumeric() || c == '_')
                });
                if !is_path {
                    return Err(Refused::new(name.span(), "expected a module's path"));
                }
                How::With(path.to_string())
            }
            (other, _) => {
                return Err(Refused::new(
                    name.span(),
                    format!(
                        "`Decode` and `Blank` don't read `serde({other})`: only `default`, \
                         `skip` and `with = \"…\"`"
                    ),
                ));
            }
        };
        if !matches!(self.how, How::Decode) {
            return Err(Refused::new(
                name.span(),
                "a field is read one way: `skip` or one `with`",
            ));
        }
        self.how = how;
        Ok(())
    }
}

/// `stream` split at the commas between its parts, none inside a type's
/// `<…>`; what follows the last comma is a part only if it holds anything.
fn split(stream: TokenStream) -> Vec<Vec<TokenTree>> {
    let mut parts = Vec::new();
    let mut part = Vec::new();
    let mut angles = 0u32;
    let mut arrow = false;
    for token in stream {
        if let TokenTree::Punct(punct) = &token {
            match punct.as_char() {
                '<' => angles += 1,
                // Not the end of `->`.
                '>' if !arrow => angles = angles.saturating_sub(1),
                ',' if angles == 0 => {
                    parts.push(std::mem::take(&mut part));
                    arrow = false;
                    continue;
                }
                _ => {}
            }
            arrow = punct.as_char() == '-';
        } else {
            arrow = false;
        }
        part.push(token);
    }
    if !part.is_empty() {
        parts.push(part);
    }
    parts
}
