//! `application { phone_apps: }` (area 22, "An app for Android"; chunk PG24).

use jadpo_db::Layout;

use crate::support;

const NAMED: &str = "display_name: \"Leaf\"\n    ";
const GOOD: &str = "android: {\n            application_id: \"com.leaf.shop\"\n        }";

fn app(name: &str, items: &str) -> String {
    format!(
        "application {{\n    {name}phone_apps: {{\n        {items}\n    }}\n}}\n\nlocales {{\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}}\n"
    )
}

/// Every problem of an app whose `phone_apps:` holds `items`.
fn told(name: &str, items: &str) -> Vec<String> {
    support::problems(Layout::Project, &[("app.jadpo", &app(name, items))])
}

/// The titles of what is wrong with `phone_apps:`, and that nothing else is.
fn wrong(name: &str, items: &str) -> Vec<String> {
    let found = told(name, items).into_iter();
    found
        .map(|line| match line.split_once("page.phone_app_invalid: ") {
            Some((_, title)) => title.to_string(),
            None => panic!("{line}"),
        })
        .collect()
}

#[test]
fn an_app_with_a_name_and_an_id_has_no_problems() {
    assert_eq!(told(NAMED, GOOD), Vec::<String>::new());
}

#[test]
fn an_id_android_would_refuse_is_refused_here() {
    for id in ["Leaf Shop", "leaf", "com.leaf.class", "com.leaf-shop", ""] {
        let items = format!("android: {{\n            application_id: \"{id}\"\n        }}");
        assert_eq!(
            wrong(NAMED, &items),
            ["`application_id:` isn't a name Android takes"],
            "{id}"
        );
    }
    assert_eq!(
        wrong(NAMED, "android: {}"),
        ["`android:` has no `application_id:`"]
    );
}

#[test]
fn what_it_doesnt_have_is_refused_by_name() {
    assert_eq!(wrong(NAMED, ""), ["`phone_apps:` names no app"]);
    assert_eq!(
        wrong(
            NAMED,
            "ios: {\n            application_id: \"com.leaf.shop\"\n        }"
        ),
        ["Jadpo can't make an app for iPhones yet"]
    );
    assert_eq!(
        wrong(NAMED, &GOOD.replace("android", "androit")),
        ["`androit` isn't a phone Jadpo makes an app for"]
    );
    let more = GOOD.replace(
        "application_id",
        "icon: \"a.png\"\n            application_id",
    );
    assert_eq!(
        wrong(NAMED, &more),
        ["`icon` isn't something `android:` has"]
    );
}

#[test]
fn an_app_needs_a_name_to_go_under_its_icon() {
    assert_eq!(wrong("", GOOD), ["An app for a phone needs a name"]);
}

/// Links to the site open in the app once the site can say whose it is
/// (chunk PG27).
#[test]
fn a_certificate_is_told_by_its_sha_256() {
    let with = |list: &str| {
        format!(
            "android: {{\n            application_id: \"com.leaf.shop\"\n            certificates: {list}\n        }}"
        )
    };
    let one = ["a1"; 32].join(":");
    let good = with(&format!("[\"{one}\"]"));
    assert_eq!(told(NAMED, &good), Vec::<String>::new());
    for (list, title) in [
        (
            "[]".to_string(),
            "`certificates:` isn't a list of certificates",
        ),
        (
            format!("\"{one}\""),
            "`certificates:` isn't a list of certificates",
        ),
        (
            format!("[\"{}\"]", ["a1"; 20].join(":")),
            "This isn't the SHA-256 of a certificate",
        ),
        (
            format!("[\"{one}\", \"{}\"]", one.to_uppercase()),
            "A certificate is listed twice",
        ),
    ] {
        assert_eq!(wrong(NAMED, &with(&list)), [title], "{list}");
    }
}
