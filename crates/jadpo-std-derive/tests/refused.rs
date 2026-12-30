//! What the derives don't read is a compile error where it is written, never
//! passed over: a crate of types is checked with cargo, and each must be
//! refused in the words beside it. The types they do read are the runtime
//! plan's own, in `jadpo-std`.

use std::path::Path;
use std::process::Command;

/// Types and what the compiler must say of each; `None` where it must say
/// nothing.
const CASES: &[(&str, Option<&str>)] = &[
    (
        "#[derive(Decode)] pub struct Read {
            pub a: std::collections::BTreeMap<u8, Vec<(u8, u8)>>,
            #[serde(default)] pub(crate) b: u8,
            #[serde(default, skip)] c: u8,
            #[serde(default = \"three\")] d: u8,
            /// A field a module reads.
            #[serde(with = \"crate::whole\")] e: u8,
            pub f: fn(u8) -> Vec<u8>,
        }",
        None,
    ),
    (
        "#[derive(Decode)] pub enum Kinds { A(Box<Kinds>), #[doc = \"b\"] B { b: u8, }, C(u8, u8,), }",
        None,
    ),
    (
        "#[derive(Decode)] pub struct Pair(pub (u8, u8), pub(crate) u8);",
        None,
    ),
    (
        "#[derive(Decode)] pub struct Generic<T>(T);",
        Some("a plan's type has no generics"),
    ),
    (
        "#[derive(Decode)] pub enum Lifetime<'a> { A(&'a str) }",
        Some("a plan's type has no generics"),
    ),
    (
        "#[derive(Decode)] pub union Either { a: u8, b: i8 }",
        Some("read a struct or an enum"),
    ),
    (
        "#[derive(Decode)] pub enum Numbered { A = 1, B = 5 }",
        Some("it has no number of its own"),
    ),
    (
        "#[derive(Decode)] #[serde(default)] pub struct Whole(u8);",
        Some("no `serde` attribute on a type"),
    ),
    (
        "#[derive(Decode)] pub enum Renamed { #[serde(skip)] A }",
        Some("no `serde` attribute on a variant"),
    ),
    (
        "#[derive(Decode)] pub struct Flat { #[serde(flatten)] a: u8 }",
        Some("don't read `serde(flatten)`"),
    ),
    (
        "#[derive(Decode)] pub struct Late { #[serde(default, skip_deserializing)] a: u8 }",
        Some("don't read `serde(skip_deserializing)`"),
    ),
    (
        "#[derive(Decode)] pub struct Unsaid { #[serde(skip_serializing_if = \"no\")] a: u8 }",
        Some("don't read `serde(skip_serializing_if)`"),
    ),
    (
        "#[derive(Decode)] pub struct NoPath { #[serde(with = \"a b\")] a: u8 }",
        Some("expected a module's path"),
    ),
    (
        "#[derive(Decode)] pub struct Twice { #[serde(skip, with = \"crate::whole\")] a: u8 }",
        Some("a field is read one way"),
    ),
    (
        "#[derive(Decode)] pub enum Endless { A(Box<Endless>) }",
        Some("needs a variant that holds no `Box`"),
    ),
    (
        "#[derive(Decode)] pub enum Never {}",
        Some("needs a variant that holds no `Box`"),
    ),
    (
        "#[derive(Blank)] pub struct Held(Box<u8>);",
        Some("can't be blank"),
    ),
    (
        "#[derive(Blank)] pub enum Already { A }",
        Some("makes an enum `Blank` already"),
    ),
];

/// What the derives' code names, as `jadpo-std` has it, for types enough.
const STUBS: &str = "
#![allow(dead_code)]
mod canonical {
    pub trait Decode: Sized { fn decode(r: &mut Reader<'_>) -> Self; }
    pub trait Blank { const BLANK: Self; }
    pub struct Reader<'a>(&'a [u8]);
    impl Reader<'_> {
        pub fn enter(&mut self) {}
        pub fn leave(&mut self) {}
        pub fn variant(&mut self, _: u32) -> u32 { 0 }
    }
    macro_rules! read {
        ($($ty:ty,)*) => {$(
            impl Decode for $ty { fn decode(_: &mut Reader<'_>) -> $ty { loop {} } }
        )*};
    }
    read!(u8, (u8, u8), Box<super::Kinds>, fn(u8) -> Vec<u8>,
        std::collections::BTreeMap<u8, Vec<(u8, u8)>>,);
    impl Blank for u8 { const BLANK: u8 = 0; }
}
mod whole { pub fn decode(_: &mut crate::canonical::Reader<'_>) -> u8 { 0 } }
use jadpo_std_derive::{Blank, Decode};
";

/// Checks a crate of `types`, and gives the errors cargo reports, a line
/// each.
fn errors(name: &str, types: &[&str]) -> Vec<String> {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::create_dir_all(root.join("src")).expect("a folder for the crate");
    let manifest = format!(
        "[package]\nname = \"{name}\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\n\
         [dependencies]\njadpo-std-derive = {{ path = {:?} }}\n\n[workspace]\n",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::write(root.join("Cargo.toml"), manifest).expect("its manifest is written");
    let source = format!("{STUBS}{}\n", types.join("\n"));
    std::fs::write(root.join("src/lib.rs"), source).expect("its source is written");
    let output = Command::new(env!("CARGO"))
        .args(["check", "--offline", "--message-format", "short"])
        .arg("--manifest-path")
        .arg(root.join("Cargo.toml"))
        .arg("--target-dir")
        .arg(root.join("target"))
        .output()
        .expect("cargo runs");
    let said = String::from_utf8_lossy(&output.stderr).into_owned();
    let errors: Vec<String> = said
        .lines()
        .filter(|line| line.contains("lib.rs:") && line.contains("error"))
        .map(str::to_string)
        .collect();
    assert_eq!(output.status.success(), errors.is_empty(), "{said}");
    errors
}

#[test]
fn the_shapes_a_plan_has_are_read() {
    let types: Vec<&str> = CASES
        .iter()
        .filter(|(_, said)| said.is_none())
        .map(|(source, _)| *source)
        .collect();
    let errors = errors("derive-read", &types);
    assert!(errors.is_empty(), "{errors:#?}");
}

#[test]
fn anything_else_is_a_compile_error_saying_what() {
    let refused: Vec<(&str, &str)> = CASES
        .iter()
        .filter_map(|(source, said)| said.map(|said| (*source, said)))
        .collect();
    let mut types: Vec<&str> = refused.iter().map(|(source, _)| *source).collect();
    // The stubs name the one type that holds itself.
    types.push("pub enum Kinds {}");
    let mut errors = errors("derive-refused", &types);
    for (source, said) in refused {
        let at = errors.iter().position(|error| error.contains(said));
        match at {
            Some(at) => {
                errors.remove(at);
            }
            None => panic!("no error says {said:?} for {source}: {errors:#?}"),
        }
    }
    assert!(errors.is_empty(), "each is refused once: {errors:#?}");
}
