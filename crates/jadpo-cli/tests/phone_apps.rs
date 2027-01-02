//! An app of its own for a shop's pages (area 22, "Signing in from an app",
//! "Sending from an app"; chunk PG23). It reads only what it is told as
//! data, and does all the shop's customer does: it looks through the teas,
//! fills a basket, signs in by an email's code, orders, leaves to pay,
//! cancels and signs out. There is no browser, and so no session's cookie.
//! It knows nothing of this shop: each thing it sends, it was told to.

use std::collections::BTreeMap;

use serde_json::Value;

use jadpo_runtime::test_authenticator::TestAuthenticator;

use crate::drawn_sign_in::{Exchange, after, headers, mail};
use crate::page_quality::AS_DATA;
use crate::support::fake_smtp::FakeSmtp;

/// Where the shop is served, as its settings say.
pub(crate) const SITE: &str = "https://leaf.example";

const ASSAM: &str = "00000000-0000-4000-8000-0000000000a1";
const MINT: &str = "00000000-0000-4000-8000-0000000000a2";

/// The shop as one deployable for `target`, whose emails go through the
/// server at `port`.
pub(crate) fn files(target: &str, port: u16) -> Vec<(&'static str, String)> {
    FILES
        .iter()
        .map(|(path, text)| {
            let text = text.replace("{port}", &port.to_string());
            (*path, text.replace("{target}", target))
        })
        .collect()
}

/// What an app keeps: its token where its phone keeps secrets, and the
/// cookies of what is kept with nobody signed in.
struct App<'a> {
    exchange: Exchange<'a>,
    token: Option<String>,
    cookies: BTreeMap<String, String>,
}

/// Something to press, as a page says it is sent.
#[derive(Debug)]
struct Press {
    words: String,
    sends: Vec<(String, String)>,
    asks: Vec<String>,
    /// Where it is sent, when that isn't the page's own address.
    to: Option<String>,
}

fn sends(held: &Value) -> Vec<(String, String)> {
    let all = held["sends"].as_array().into_iter().flatten();
    let text = |one: &Value, name: &str| one[name].as_str().expect("text").to_string();
    all.map(|one| (text(one, "name"), text(one, "value")))
        .collect()
}

/// Everything on `page` there is to press, in order.
fn presses(page: &Value, out: &mut Vec<Press>) {
    match page {
        Value::Array(all) => all.iter().for_each(|one| presses(one, out)),
        Value::Object(held) => {
            let words = |of: &Value| of["words"].as_str().unwrap_or_default().to_string();
            let asks = page["asks"].as_array().into_iter().flatten();
            let asks = asks.filter_map(|one| Some(one["name"].as_str()?.to_string()));
            let asks: Vec<String> = asks.collect();
            if page["kind"] == "form" {
                for go in ["on", "back"] {
                    if held.contains_key(go) {
                        out.push(Press {
                            words: words(&page[go]),
                            sends: [sends(page), sends(&page[go])].concat(),
                            asks: asks.clone(),
                            to: None,
                        });
                    }
                }
                return;
            }
            if page["press"].is_object() {
                out.push(Press {
                    words: words(page),
                    sends: sends(&page["press"]),
                    asks,
                    to: page["press"]["to"].as_str().map(str::to_string),
                });
                return;
            }
            if page["press"].is_string() && held.contains_key("sends") {
                out.push(Press {
                    words: words(page),
                    sends: sends(page),
                    asks,
                    to: None,
                });
                return;
            }
            held.values().for_each(|one| presses(one, out));
        }
        _ => {}
    }
}

fn encoded(fields: &[(String, String)]) -> String {
    let one = |text: &str| -> String {
        text.bytes()
            .map(|byte| match byte {
                b if b.is_ascii_alphanumeric() => char::from(b).to_string(),
                b => format!("%{b:02X}"),
            })
            .collect()
    };
    let all: Vec<String> = fields
        .iter()
        .map(|(name, value)| format!("{}={}", one(name), one(value)))
        .collect();
    all.join("&")
}

impl<'a> App<'a> {
    fn new(exchange: Exchange<'a>) -> Self {
        App {
            exchange,
            token: None,
            cookies: BTreeMap::new(),
        }
    }

    fn ask(&mut self, method: &str, path: &str, body: &str) -> (u16, Value) {
        let bearer = self.token.as_ref().map(|token| format!("Bearer {token}"));
        let cookies: Vec<String> = self
            .cookies
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        let cookies = cookies.join("; ");
        let mut sent = vec![AS_DATA];
        sent.extend(bearer.iter().map(|held| ("authorization", held.as_str())));
        if !cookies.is_empty() {
            sent.push(("cookie", &cookies));
        }
        if method == "POST" {
            sent.push(("content-type", "application/x-www-form-urlencoded"));
        }
        let (status, head, text) = (self.exchange)(method, path, &sent, body);
        assert_eq!(
            headers(&head, "content-type"),
            ["application/vnd.jadpo.page+json"],
            "{method} {path}: {status} {text}"
        );
        for cookie in headers(&head, "set-cookie") {
            let pair = cookie.split(';').next().expect("a cookie");
            let (name, value) = pair.split_once('=').expect("its value");
            // What signs a browser in is never given to an app.
            assert!(!name.contains("session"), "{cookie}");
            match value {
                "" => self.cookies.remove(name),
                _ => self.cookies.insert(name.to_string(), value.to_string()),
            };
        }
        (status, serde_json::from_str(&text).expect("JSON"))
    }

    /// The page at `path`, which its reader may open.
    fn opens(&mut self, path: &str) -> Value {
        let (status, page) = self.ask("GET", path, "");
        assert_eq!(status, 200, "{path}: {page}");
        page
    }

    /// Presses `words` on `page`, which is at `path`, once each of
    /// `answers` is given.
    fn presses(
        &mut self,
        path: &str,
        page: &Value,
        words: &str,
        answers: &[(&str, &str)],
    ) -> (u16, Value) {
        let mut all = Vec::new();
        presses(page, &mut all);
        let press = all
            .iter()
            .find(|press| press.words == words)
            .unwrap_or_else(|| panic!("no `{words}` in {all:?}: {page}"));
        let mut fields = press.sends.clone();
        for (name, answer) in answers {
            assert!(press.asks.iter().any(|asked| asked == name), "{press:?}");
            // What is sent for a question already, its answer replaces.
            fields.retain(|(held, _)| held != name);
            fields.push(((*name).to_string(), (*answer).to_string()));
        }
        let to = press.to.as_deref().unwrap_or(path);
        self.ask("POST", to, &encoded(&fields))
    }
}

/// Every word `page` says, which is enough to look for one.
fn says(page: &Value, words: &str) -> bool {
    page.to_string().contains(&format!("\"{words}\""))
}

/// All a customer does, from the first tea to signing out. `url` is the
/// host's own database.
pub(crate) fn a_customer_does_it_all(exchange: Exchange<'_>, server: &FakeSmtp, url: &str) {
    crate::drawn_people::changed(
        url,
        &format!(
            "INSERT INTO tea (id, name, in_stock) VALUES ('{ASSAM}', 'Assam', 3), ('{MINT}', 'Mint', 5)"
        ),
    );
    let mut app = App::new(exchange);

    // A tea, from the list.
    let teas = app.opens("/teas");
    assert_eq!(teas["title"], "Our teas", "{teas}");
    let assam = format!("/teas/{ASSAM}");
    assert!(says(&teas, &assam), "{teas}");
    let tea = app.opens(&assam);

    // More than there are is refused on the page, beside the question.
    let (status, page) = app.presses(&assam, &tea, "Add to basket", &[("how_many", "9")]);
    assert_eq!((status, &page["title"]), (409, &"Assam".into()), "{page}");
    assert!(says(&page, "We don't have that many."), "{page}");
    let (status, went) = app.presses(&assam, &page, "Add to basket", &[("how_many", "2")]);
    let added =
        serde_json::json!({ "version": 1, "goes_to": "/basket", "done": "It's in your basket." });
    assert_eq!((status, went), (200, added.clone()));
    let mint = format!("/teas/{MINT}");
    let tea = app.opens(&mint);
    let (_, went) = app.presses(&mint, &tea, "Add to basket", &[("how_many", "1")]);
    assert_eq!(went, added);

    // Both are in it, until one is taken out. Nobody is signed in.
    let basket = app.opens("/basket");
    assert!(says(&basket, "Basket (3)"), "{basket}");
    assert!(!says(&basket, "Your account"), "{basket}");
    assert!(basket.get("done").is_none(), "{basket}");
    let rows = &basket["parts"][0]["rows"];
    let row = rows.as_array().into_iter().flatten();
    let mut row = row.filter(|row| row["title"] == "Mint");
    let row = row.next().unwrap_or_else(|| panic!("no Mint: {basket}"));
    let (status, went) = app.presses("/basket", row, "Take it out", &[]);
    assert_eq!((status, &went["goes_to"]), (200, &"/basket".into()));
    let basket = app.opens("/basket");
    assert!(says(&basket, "Basket (2)"), "{basket}");
    assert!(!says(&basket, "Mint"), "{basket}");

    // Ordering needs someone signed in, which the app does itself.
    let (status, page) = app.ask("GET", "/orders", "");
    assert_eq!(status, 401);
    let to = "/sign-in?return_to=%2Forders";
    assert_eq!(page, serde_json::json!({ "version": 1, "sign_in": to }));
    signs_in(&mut app, to, "/orders", "ada@leaf.example", server, 1);

    // The form, a step at a time.
    let form = app.opens("/orders");
    assert_eq!(form["title"], "Where shall we send it?", "{form}");
    let (status, form) = app.presses("/orders", &form, "Continue", &[]);
    assert_eq!(status, 422, "{form}");
    let street = [("street", "1 High Street")];
    let (status, check) = app.presses("/orders", &form, "Continue", &street);
    assert_eq!(
        (status, &check["title"]),
        (200, &"Check your order".into()),
        "{check}"
    );
    let (status, went) = app.presses("/orders", &check, "Order it", &[]);
    assert_eq!(status, 200, "{went}");
    let order = went["goes_to"].as_str().expect("its page").to_string();
    assert!(order.starts_with("/orders/"), "{went}");
    // Sent twice is sent once.
    assert_eq!(app.presses("/orders", &check, "Order it", &[]), (200, went));

    // Another site is for a browser to open, and isn't followed.
    let page = app.opens(&order);
    assert_eq!(page["title"], "We're packing your tea", "{page}");
    assert!(says(&page, "1 High Street"), "{page}");
    let (status, went) = app.presses(&order, &page, "Pay", &[]);
    let left = serde_json::json!({ "version": 1, "leaves_for": "https://pay.test/till" });
    assert_eq!((status, went), (200, left));

    // Nobody else opens it or presses anything there.
    let mut other = App::new(exchange);
    for (method, body) in [("GET", ""), ("POST", "_press=packing.cancel")] {
        let (status, refused) = other.ask(method, &order, body);
        let to = format!("/sign-in?return_to={}", order.replace('/', "%2F"));
        assert_eq!(
            (status, &refused["sign_in"]),
            (401, &to.into()),
            "{refused}"
        );
    }
    signs_in(&mut other, "/sign-in", "/", "bo@leaf.example", server, 2);
    assert_eq!(other.ask("GET", &order, "").0, 404);

    // Cancelled, and then it is too late to.
    let (status, went) = app.presses(&order, &page, "Cancel it", &[]);
    assert_eq!((status, &went["goes_to"]), (200, &order.as_str().into()));
    let (status, late) = {
        let mut page = page.clone();
        // Pressed again once it has gone, as from a second phone.
        fresh_keys(&mut page);
        app.presses(&order, &page, "Cancel it", &[])
    };
    assert_eq!(
        (status, &late["title"], &late["refused"]),
        (
            409,
            &"You cancelled this".into(),
            &"It's too late to cancel.".into()
        ),
        "{late}"
    );

    // Their account, then out. The token is no more use after that.
    let account = app.opens("/account");
    assert!(says(&account, "ada@leaf.example"), "{account}");
    assert!(says(&account, &order), "{account}");
    let (status, went) = app.presses("/account", &account, "Sign out", &[]);
    let out = serde_json::json!({ "version": 1, "signed_out": true, "goes_to": "/teas" });
    assert_eq!((status, went), (200, out));
    assert_eq!(app.ask("GET", "/account", "").0, 401);
    assert!(!says(&app.opens("/teas"), "Your account"));

    a_link_opens_in_it(exchange, &order);
    a_passkey_signs_in(exchange, server, 3);

    // A browser always says which site a form came from, so one that says
    // another, or nothing, is refused as it was.
    let form = [
        AS_DATA,
        ("content-type", "application/x-www-form-urlencoded"),
    ];
    for (headers, allowed) in [
        (
            &[form[0], form[1], ("origin", "https://evil.example")][..],
            false,
        ),
        (
            &[form[0], form[1], ("sec-fetch-site", "cross-site")][..],
            false,
        ),
        (&[form[1]][..], false),
        (&[form[0], form[1]][..], true),
    ] {
        let (status, _, text) = exchange("POST", "/sign-in", headers, "address=ada");
        let wanted = if allowed { 422 } else { 403 };
        assert_eq!(status, wanted, "{headers:?}: {text}");
    }
}

/// A phone asks the site whether the app is its own before it opens the
/// site's links in it, and a browser there is offered the app where it would
/// have to sign in again (area 22, "Opening links in the app"; chunk PG27).
fn a_link_opens_in_it(exchange: Exchange<'_>, order: &str) {
    let (status, head, said) = exchange("GET", "/.well-known/assetlinks.json", &[], "");
    assert_eq!(status, 200, "{said}");
    assert_eq!(headers(&head, "content-type"), ["application/json"]);
    let certificate = ["A1"; 32].join(":");
    assert_eq!(
        serde_json::from_str::<Value>(&said).expect("JSON"),
        serde_json::json!([{
            "relation": [
                "delegate_permission/common.handle_all_urls",
                "delegate_permission/common.get_login_creds",
            ],
            "target": {
                "namespace": "android_app",
                "package_name": "com.leaf.shop",
                "sha256_cert_fingerprints": [certificate],
            },
        }])
    );
    let phone = ("user-agent", "Mozilla/5.0 (Linux; Android 16) Chrome/150.0");
    let other = ("user-agent", "Mozilla/5.0 (iPhone; CPU iPhone OS 20_0)");
    let link = format!(
        "href=\"intent://leaf.example{order}#Intent;scheme=https;package=com.leaf.shop;end\""
    );
    for (agent, back, offered) in [
        (phone, order, true),
        (other, order, false),
        // No page of the app's, and another site's.
        (phone, "/orders/a/b", false),
        (phone, "//evil.example/orders", false),
    ] {
        let to = format!("/sign-in?return_to={}", back.replace('/', "%2F"));
        let (status, _, page) = exchange("GET", &to, &[agent], "");
        assert_eq!(status, 200, "{page}");
        assert_eq!(page.contains("intent:"), offered, "{back}: {page}");
        assert_eq!(page.contains(&link), offered, "{back}: {page}");
    }
}

/// Someone adds a passkey in a browser, and then signs in to the Android app
/// with it (area 22, "Signing in from an app"; chunk PG25). Theirs is the
/// `count`th email.
fn a_passkey_signs_in(exchange: Exchange<'_>, server: &FakeSmtp, count: usize) {
    let form = ("content-type", "application/x-www-form-urlencoded");
    let from = ("origin", SITE);
    let asked = "return_to=%2Faccount&address=cy%40leaf.example";
    let (status, _, page) = exchange("POST", "/sign-in", &[form, from], asked);
    assert_eq!(status, 200, "{page}");
    let code = after(&mail(server, count), "code: ", 6).to_string();
    let typed = format!("{asked}&code={code}");
    let (status, head, page) = exchange("POST", "/sign-in", &[form, from], &typed);
    assert_eq!(status, 303, "{page}");
    let cookies: Vec<&str> = headers(&head, "set-cookie")
        .into_iter()
        .filter_map(|cookie| cookie.split(';').next())
        .collect();
    let csrf = cookies
        .iter()
        .find_map(|pair| pair.strip_prefix("leaf_session_csrf="));
    let browser = [
        from,
        ("cookie", &cookies.join("; ")),
        ("x-jadpo-csrf", csrf.expect("a CSRF token")),
        ("content-type", "application/json"),
    ];
    let mut phone = TestAuthenticator::new(SITE);
    let add = "/auth/passkey/register";
    let (status, _, options) = exchange("POST", &format!("{add}/options"), &browser, "");
    assert_eq!(status, 200, "{options}");
    let made = phone.create(&options).expect("a passkey");
    let made = format!("{{\"name\":\"Phone\",\"credential\":{made}}}");
    let (status, _, kept) = exchange("POST", add, &browser, &made);
    assert_eq!(status, 201, "{kept}");

    let android = (
        "accept",
        "application/vnd.jadpo.page+json; version=1; platform=android",
    );
    let ask = |method: &str, path: &str, body: &str| -> (u16, Value) {
        let (status, head, text) = exchange(method, path, &[android, form], body);
        assert!(headers(&head, "set-cookie").is_empty(), "{head}");
        (status, serde_json::from_str(&text).expect("JSON"))
    };
    // Only an app that the phone lets use one is offered it.
    let passkey = "Sign in with a passkey";
    let at = "/sign-in?return_to=%2Faccount";
    assert!(!says(&App::new(exchange).opens(at), passkey));
    let (_, page) = ask("GET", at, "");
    let button = &page["parts"][0]["buttons"][0];
    assert_eq!(
        (&button["words"], &button["needs"]),
        (&passkey.into(), &"passkey".into())
    );
    let press = || {
        let (status, asks) = ask("POST", "/sign-in", &encoded(&sends(button)));
        assert_eq!(
            (status, &asks["comes_back"]["to"]),
            (200, &"/sign-in".into()),
            "{asks}"
        );
        assert_eq!(asks["asks_passkey"]["rpId"], "leaf.example", "{asks}");
        let options = serde_json::json!({ "publicKey": asks["asks_passkey"] });
        (options.to_string(), sends(&asks["comes_back"]))
    };
    let ends = |kept: &[(String, String)], name: &str, given: String| {
        let all = [kept, &[(name.to_string(), given)]].concat();
        ask("POST", "/sign-in", &encoded(&all))
    };
    let refused = |(status, page): (u16, Value)| {
        assert_eq!(status, 401, "{page}");
        assert!(
            page["refused"]
                .as_str()
                .is_some_and(|why| why.contains("passkey")),
            "{page}"
        );
        assert!(page.get("token").is_none(), "{page}");
    };

    // The app is known by the certificate it is signed with, and no other
    // app nor a browser is.
    let ours = format!("android:apk-key-hash:{}", "oaGh".repeat(10) + "oaE");
    let other = format!("android:apk-key-hash:{}", "oaGh".repeat(10) + "oaI");
    for from in [other.as_str(), SITE] {
        let (options, kept) = press();
        let given = phone.at(from).get(&options).expect("an answer");
        refused(ends(&kept, "credential", given));
    }
    // One asked for by another phone is no use, and neither is none.
    let (options, _) = press();
    let (_, kept) = press();
    let given = phone.at(&ours).get(&options).expect("an answer");
    refused(ends(&kept, "credential", given));
    refused(ends(&kept, "error", "none".to_string()));

    let (options, kept) = press();
    let given = phone.at(&ours).get(&options).expect("an answer");
    let (status, went) = ends(&kept, "credential", given.clone());
    assert_eq!(
        (status, &went["goes_to"]),
        (200, &"/account".into()),
        "{went}"
    );
    refused(ends(&kept, "credential", given));
    let mut app = App::new(exchange);
    app.token = went["token"].as_str().map(str::to_string);
    assert!(says(&app.opens("/account"), "cy@leaf.example"));

    // What the app signs is no use in a browser.
    let start = "/auth/passkey/sign-in";
    let (status, head, options) = exchange("POST", &format!("{start}/options"), &[from], "");
    assert_eq!(status, 200, "{options}");
    let cookie = headers(&head, "set-cookie").concat();
    let cookie = cookie.split(';').next().expect("the binding").to_string();
    let given = phone.at(&ours).get(&options).expect("an answer");
    let sent = [
        from,
        ("cookie", &cookie),
        ("content-type", "application/json"),
    ];
    let given = format!("{{\"credential\":{given}}}");
    let (status, _, text) = exchange("POST", start, &sent, &given);
    assert!(status == 401 && text.contains("passkey_rejected"), "{text}");
}

/// Someone at `address` pays the claim at `page` from an app, in the
/// claims of `drawn_sign_in.rs`. Theirs is the `count`th email.
pub(crate) fn pays(
    exchange: Exchange<'_>,
    page: &str,
    address: &str,
    server: &FakeSmtp,
    count: usize,
) {
    let mut app = App::new(exchange);
    let (status, asked) = app.ask("GET", page, "");
    assert_eq!(status, 401, "{asked}");
    let at = asked["sign_in"].as_str().expect("where to sign in");
    signs_in(&mut app, at, page, address, server, count);
    let claim = app.opens(page);
    assert_eq!(claim["title"], "Ready to pay", "{claim}");
    let mut all = Vec::new();
    presses(&claim, &mut all);
    let pays = |press: &&Press| press.sends.iter().any(|(_, sent)| sent == "approved.pay");
    let words = &all.iter().find(pays).expect("a button to pay").words;
    let (status, went) = app.presses(page, &claim, words, &[]);
    assert_eq!((status, &went["goes_to"]), (200, &page.into()), "{went}");
}

/// Gives each button a key of its own.
fn fresh_keys(page: &mut Value) {
    match page {
        Value::Array(all) => all.iter_mut().for_each(fresh_keys),
        Value::Object(held) if held.get("name").is_some_and(|name| name == "_key") => {
            held.insert(
                "value".into(),
                "00000000-0000-4000-8000-00000000000f".into(),
            );
        }
        Value::Object(held) => held.values_mut().for_each(fresh_keys),
        _ => {}
    }
}

/// Signs `address` in at `at` by the code in the `count`th email, which
/// leads `back`.
fn signs_in(
    app: &mut App<'_>,
    at: &str,
    back: &str,
    address: &str,
    server: &FakeSmtp,
    count: usize,
) {
    let page = app.opens(at);
    assert_eq!(page["title"], "Sign in", "{page}");
    let send = "Email me a link";
    let (status, page) = app.presses("/sign-in", &page, send, &[("address", "ada")]);
    assert_eq!(status, 422, "{page}");
    let asked = &page["parts"][0]["asks"][0];
    assert_eq!(
        (&asked["kind"], &asked["value"]),
        (&"email".into(), &"ada".into())
    );
    assert!(asked["wrong"].is_string(), "{page}");
    let (status, sent) = app.presses("/sign-in", &page, send, &[("address", address)]);
    assert_eq!(
        (status, &sent["title"]),
        (200, &"Check your email".into()),
        "{sent}"
    );
    let code = after(&mail(server, count), "code: ", 6).to_string();
    let other = if code == "000000" { "000001" } else { "000000" };
    let (status, sent) = app.presses("/sign-in", &sent, "Sign in", &[("code", other)]);
    assert_eq!(status, 401, "{sent}");
    assert!(sent["refused"].is_string(), "{sent}");
    // It is where they sign in, so it doesn't lead there.
    assert!(sent.get("sign_in").is_none(), "{sent}");
    let (status, done) = app.presses("/sign-in", &sent, "Sign in", &[("code", &code)]);
    assert_eq!((status, &done["goes_to"]), (200, &back.into()), "{done}");
    let token = done["token"].as_str().expect("a token");
    assert!(token.starts_with("jadpo_token_"), "{done}");
    app.token = Some(token.to_string());
}

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        r#"use accounts/entities { Member }
use shop/types { BasketView }

application {
    phone_apps: {
        android: {
            application_id: "com.leaf.shop"
            certificates: ["a1:a1:a1:a1:a1:a1:a1:a1:a1:a1:a1:a1:a1:a1:a1:a1:a1:a1:a1:a1:a1:a1:a1:a1:a1:a1:a1:a1:a1:a1:a1:a1"]
        }
    }
    display_name: "Leaf"
    connections: {
        mail: {
            driver: Driver.smtp
            host: "127.0.0.1"
            port: {port}
        }
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
    }
    email: {
        connection: mail
        from: config.mail_sender
    }
    deployables: {
        shop: {
            serves: [main]
            runs: [Trigger.subscribers]
            target: Target.{target}
        }
    }
    keeps: {
        basket_id: {
            made_by: POST /api/baskets
            lasts: 30d
        }
    }
    site: {
        header: {
            teas: /teas
            basket: {
                goes_to: /basket
                count: {
                    from: GET /api/baskets/{basket_id}
                    name: BasketView.tea_count
                }
            }
            account: {
                goes_to: /account
                shown_to: Viewer.signed_in
            }
            sign_out: {
                on_press: POST /api/session/end
                goes_to: /teas
                shown_to: Viewer.signed_in
            }
        }
    }
}

principal {
    user: {
        subject: Member.email
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
"#,
    ),
    (
        "config.jadpo",
        r#"config {
    database_url: PostgresUrl
    mail_sender: Email {
        default: "hello@leaf.example"
    }
    site: Url
    pay_site: Url {
        default: "https://pay.test"
    }
}
"#,
    ),
    (
        "authentication.jadpo",
        r#"use accounts

authentication {
    browser_session: {
        cookie: "leaf_session"
        origin: config.site
    }
    api_token: {}
    sign_in: {
        magic_link: {
            link: "/sign-in/confirm"
        }
        passkey: {}
    }
    on_first_sign_in: accounts.create_member
}
"#,
    ),
    (
        "domains/accounts/entities/member.jadpo",
        r#"/// Someone with an account.
public entity Member {
    id: Uuid
    email: Email {
        unique: true
    }

    policy: {
        create: [Access.system]
        read: [id]
    }
}
"#,
    ),
    (
        "domains/accounts/failures/sign_up_closed.jadpo",
        r#"/// Nobody new may join.
type SignUpClosed = Failure {
    kind: FailureKind.conflict
}
"#,
    ),
    (
        "domains/accounts/actions/create_member.jadpo",
        r#"use accounts/entities { Member }
use accounts/failures { SignUpClosed }

/// Gives someone an account the first time they sign in.
action create_member(first: FirstSignIn) fails SignUpClosed -> Member.id {
    match first.address {
        none -> {
            reject SignUpClosed
        }
        some(address) -> {
            var member: Member = attempt Member.create {
                set: {
                    email: address
                }
                conflict: {
                    Member.email: SignUpClosed
                }
            }
            return member.id
        }
    }
}
"#,
    ),
    (
        "domains/accounts/actions/sign_out.jadpo",
        r#"/// Signs someone out.
action sign_out() -> Unit {
    sessions.end()
}
"#,
    ),
    (
        "domains/accounts/routes/api_session.jadpo",
        r#"use accounts/actions { sign_out }

/// Being signed in.
routes ApiSession {
    prefix: /api/session

    /// Signs out.
    POST /end {
        status: SuccessStatus.no_content
        run: sign_out()
    }
}
"#,
    ),
    (
        "domains/shop/types/order_stage.jadpo",
        r#"/// Where an order is.
type OrderStage = Enum {
    packing
    cancelled
}
"#,
    ),
    (
        "domains/shop/types/how_many.jadpo",
        r#"/// How many of one tea.
type HowMany = Int {
    min: 1
    max: 9
}
"#,
    ),
    (
        "domains/shop/entities/tea.jadpo",
        r#"use shop/types { HowMany }

/// A tea the shop sells.
entity Tea {
    id: Uuid
    name: Text {
        max_length: 40
    }
    in_stock: HowMany

    policy: {
        read: [Access.public]
    }
}
"#,
    ),
    (
        "domains/shop/entities/basket.jadpo",
        r#"/// What a visitor means to buy.
entity Basket {
    id: Uuid
    bought: Bool

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
"#,
    ),
    (
        "domains/shop/entities/basket_line.jadpo",
        r#"use shop/entities { Basket, Tea }
use shop/types { HowMany }

/// One tea in a basket.
entity BasketLine {
    id: Uuid
    basket_id: Basket.id {
        on_delete: OnDelete.cascade
    }
    tea_id: Tea.id {
        on_delete: OnDelete.cascade
    }
    name: Tea.name
    how_many: HowMany

    policy: {
        create: [Access.public]
        read: [Access.public]
        delete: [Access.public]
    }
}
"#,
    ),
    (
        "domains/shop/entities/tea_order.jadpo",
        r#"use accounts/entities { Member }
use shop/types { OrderStage }

/// Tea on its way to someone.
entity TeaOrder {
    id: Uuid
    member_id: Member.id {
        on_delete: OnDelete.cascade
    }
    street: Text {
        max_length: 80
    }
    pay_at: Url
    stage: OrderStage

    lifecycle: {
        initial: {
            stage: OrderStage.packing
        }
        transitions: {
            cancel: {
                when: stage == OrderStage.packing
                set: {
                    stage: OrderStage.cancelled
                }
            }
        }
    }

    policy: {
        create: [member_id]
        read: [member_id]
        update: [member_id]
    }
}
"#,
    ),
    (
        "domains/shop/failures/sold_out.jadpo",
        r#"/// There isn't that much left.
type SoldOut = Failure {
    kind: FailureKind.conflict
}
"#,
    ),
    (
        "domains/shop/failures/basket_empty.jadpo",
        r#"/// There is nothing to buy.
type BasketEmpty = Failure {
    kind: FailureKind.conflict
}
"#,
    ),
    (
        "domains/shop/failures/order_moved.jadpo",
        r#"/// It is too late for that.
type OrderMoved = Failure {
    kind: FailureKind.conflict
}
"#,
    ),
    (
        "domains/shop/types/tea_view.jadpo",
        r#"use shop/entities { Tea }

/// A tea as the shop shows it.
type TeaView = Output {
    pick: [Tea.id, Tea.name, Tea.in_stock]
}
"#,
    ),
    (
        "domains/shop/types/basket_made.jadpo",
        r#"use shop/entities { Basket }

/// A new basket.
type BasketMade = Output {
    id: Basket.id
}
"#,
    ),
    (
        "domains/shop/types/basket_line_view.jadpo",
        r#"use shop/entities { BasketLine }

/// One tea in a basket.
type BasketLineView = Output {
    pick: [BasketLine.id, BasketLine.name, BasketLine.how_many]
}
"#,
    ),
    (
        "domains/shop/types/basket_view.jadpo",
        r#"use shop/entities { Basket }
use shop/types { BasketLineView }

/// A basket.
type BasketView = Output {
    id: Basket.id
    lines: List<BasketLineView>
    tea_count: Int
}
"#,
    ),
    (
        "domains/shop/types/add_tea.jadpo",
        r#"use shop/types { HowMany }

/// How much to put in a basket.
type AddTea = Input {
    how_many: HowMany
}
"#,
    ),
    (
        "domains/shop/types/check_out.jadpo",
        r#"/// Where an order goes.
type CheckOut = Input {
    street: Text {
        min_length: 1
        max_length: 80
    }
}
"#,
    ),
    (
        "domains/shop/types/order_view.jadpo",
        r#"use shop/entities { TeaOrder }

/// An order as its buyer sees it.
type OrderView = Output {
    pick: [TeaOrder.id, TeaOrder.street, TeaOrder.pay_at, TeaOrder.stage]
}
"#,
    ),
    (
        "domains/shop/types/account_view.jadpo",
        r#"use shop/types { OrderView }

/// Someone's account.
type AccountView = Output {
    email: Email
    orders: List<OrderView>
}
"#,
    ),
    (
        "domains/shop/queries/list_teas.jadpo",
        r#"use shop/entities { Tea }
use shop/types { TeaView }

/// Every tea.
query list_teas() -> List<TeaView> {
    from: Tea
    order: [Tea.name asc]
    limit: 50
}
"#,
    ),
    (
        "domains/shop/queries/find_tea.jadpo",
        r#"use shop/entities { Tea, TeaNotFound }
use shop/types { TeaView }

/// One tea.
query find_tea(tea_id: Tea.id) fails TeaNotFound -> TeaView {
    from: Tea
    where: Tea.id == tea_id
    missing: TeaNotFound
}
"#,
    ),
    (
        "domains/shop/queries/lines_in.jadpo",
        r#"use shop/entities { Basket, BasketLine }
use shop/types { BasketLineView }

/// What is in a basket.
query lines_in(basket_id: Basket.id) -> List<BasketLineView> {
    from: BasketLine
    where: BasketLine.basket_id == basket_id
    order: [BasketLine.id asc]
    limit: 50
}
"#,
    ),
    (
        "domains/shop/queries/find_order.jadpo",
        r#"use shop/entities { TeaOrder, TeaOrderNotFound }
use shop/types { OrderView }

/// One order.
query find_order(order_id: TeaOrder.id) fails TeaOrderNotFound -> OrderView {
    from: TeaOrder
    where: TeaOrder.id == order_id
    missing: TeaOrderNotFound
}
"#,
    ),
    (
        "domains/shop/queries/orders_of.jadpo",
        r#"use accounts/entities { Member }
use shop/entities { TeaOrder }
use shop/types { OrderView }

/// What someone has ordered.
query orders_of(member_id: Member.id) -> List<OrderView> {
    from: TeaOrder
    where: TeaOrder.member_id == member_id
    order: [TeaOrder.id asc]
    limit: 50
}
"#,
    ),
    (
        "domains/shop/actions/start_basket.jadpo",
        r#"use shop/entities { Basket }
use shop/types { BasketMade }

/// Makes an empty basket.
action start_basket() -> BasketMade {
    var basket: Basket = Basket.create {
        set: {
            bought: false
        }
    }
    return BasketMade {
        id: basket.id
    }
}
"#,
    ),
    (
        "domains/shop/actions/show_basket.jadpo",
        r#"use shop/entities { Basket, BasketNotFound }
use shop/queries { lines_in }
use shop/types { BasketLineView, BasketView }

/// One basket.
action show_basket(basket_id: Basket.id) fails BasketNotFound -> BasketView {
    var basket: Basket = attempt Basket.get(basket_id)
    var lines: List<BasketLineView> = lines_in(basket.id)
    return BasketView {
        id: basket.id
        lines: lines
        tea_count: list.sum(list.map(lines, line -> line.how_many))
    }
}
"#,
    ),
    (
        "domains/shop/actions/add_to_basket.jadpo",
        r#"use shop/entities { Basket, BasketLine, BasketNotFound, Tea, TeaNotFound }
use shop/failures { SoldOut }
use shop/types { AddTea }

/// Puts a tea in a basket.
action add_to_basket(
    basket_id: Basket.id,
    tea_id: Tea.id,
    input: AddTea
) fails BasketNotFound, SoldOut, TeaNotFound {
    var tea: Tea = attempt Tea.get(tea_id)
    if (tea.in_stock < input.how_many) {
        reject SoldOut
    }
    attempt BasketLine.create {
        set: {
            basket_id: basket_id
            tea_id: tea.id
            name: tea.name
            how_many: input.how_many
        }
    }
}
"#,
    ),
    (
        "domains/shop/actions/take_out.jadpo",
        r#"use shop/entities { BasketLine, BasketLineNotFound }

/// Takes a tea out of a basket.
action take_out(basket_line_id: BasketLine.id) fails BasketLineNotFound {
    attempt BasketLine.delete(basket_line_id)
}
"#,
    ),
    (
        "domains/shop/actions/buy_basket.jadpo",
        r#"use shop/entities { Basket, TeaOrder }
use shop/failures { BasketEmpty }
use shop/queries { lines_in }
use shop/types { CheckOut, OrderView }

/// Orders what is in a basket.
action buy_basket(
    basket_id: Basket.id,
    input: CheckOut,
    caller: Principal.user
) fails BasketEmpty -> OrderView {
    if (list.count(lines_in(basket_id)) == 0) {
        reject BasketEmpty
    }
    var order: TeaOrder = TeaOrder.create {
        set: {
            member_id: caller.id
            street: input.street
            pay_at: Url("https://pay.test/till")
        }
    }
    return OrderView {
        id: order.id
        street: order.street
        pay_at: order.pay_at
        stage: order.stage
    }
}
"#,
    ),
    (
        "domains/shop/actions/cancel_order.jadpo",
        r#"use shop/entities { TeaOrder, TeaOrderNotFound }
use shop/failures { OrderMoved }

/// Cancels an order.
action cancel_order(order_id: TeaOrder.id) fails OrderMoved, TeaOrderNotFound {
    attempt TeaOrder.cancel(order_id) {
        conflict: {
            TeaOrder.cancel: OrderMoved
        }
    }
}
"#,
    ),
    (
        "domains/shop/actions/show_account.jadpo",
        r#"use shop/queries { orders_of }
use shop/types { AccountView }

/// Whoever is signed in, and what they ordered.
action show_account(caller: Principal.user) -> AccountView {
    return AccountView {
        email: caller.subject
        orders: orders_of(caller.id)
    }
}
"#,
    ),
    (
        "domains/shop/pages/see_teas.jadpo",
        r#"/// Every tea.
page SeeTeas {
    path: /teas
    load: GET /api/teas
    each: {
        goes_to: /teas/{tea_id}
    }
}
"#,
    ),
    (
        "domains/shop/pages/show_tea.jadpo",
        r#"/// One tea, and buying it.
page ShowTea {
    path: /teas/{tea_id}
    load: GET /api/teas/{tea_id}
    show: [in_stock]
    actions: {
        add: {
            on_press: POST /api/baskets/{basket_id}/teas/{tea_id}
            fields: [how_many]
            if_refused: {
                SoldOut: {
                    back_to: how_many
                }
            }
            goes_to: /basket
        }
    }
}
"#,
    ),
    (
        "domains/shop/pages/see_basket.jadpo",
        r#"use shop/types { BasketView }

/// What a visitor means to buy.
page SeeBasket {
    path: /basket
    load: GET /api/baskets/{basket_id}
    rows: BasketView.lines
    each: {
        show: [how_many]
        actions: {
            remove: {
                on_press: POST /api/basket-lines/{basket_line_id}/remove
                button: Button.secondary
            }
        }
    }
    links: {
        check_out: {
            goes_to: /orders
            button: Button.primary
        }
    }
}
"#,
    ),
    (
        "domains/shop/pages/your_account.jadpo",
        r#"use shop/types { AccountView }

/// What someone has ordered.
page YourAccount {
    path: /account
    load: GET /api/account
    rows: AccountView.orders
    show: [email]
    each: {
        show: [stage]
        goes_to: /orders/{order_id}
    }
}
"#,
    ),
    (
        "domains/shop/journeys/buy_tea.jadpo",
        r#"use shop/entities { TeaOrder }
use shop/types { OrderView }

/// Someone buys the tea in their basket.
journey BuyTea {
    path: /orders/{order_id}
    load: GET /api/orders/{order_id}

    form: {
        on_submit: POST /api/baskets/{basket_id}/buy
        steps: {
            where_to: {
                fields: [street]
            }
        }
        if_refused: {
            BasketEmpty: {
                back_to: street
            }
        }
    }

    show: [street]

    stages: TeaOrder.stage {
        packing: {
            waits_for: {
                warehouse: 1d
            }
            actions: {
                pay: {
                    leaves_for: OrderView.pay_at {
                        only: config.pay_site
                    }
                }
                cancel: {
                    on_press: POST /api/orders/{order_id}/cancel
                    button: Button.secondary
                    if_refused: {
                        OrderMoved: {}
                    }
                }
            }
        }
        cancelled: {
            ends: Ending.stopped
        }
    }
}
"#,
    ),
    (
        "domains/shop/routes/api.jadpo",
        r#"use shop/actions {
    add_to_basket,
    buy_basket,
    cancel_order,
    show_account,
    show_basket,
    start_basket,
    take_out
}
use shop/entities { Basket, BasketLine, Tea, TeaOrder }
use shop/queries { find_order, find_tea, list_teas }
use shop/types { AccountView, AddTea, BasketMade, BasketView, CheckOut, OrderView, TeaView }

/// The shop.
routes Api {
    prefix: /api

    /// Every tea.
    GET /teas {
        authentication: RouteAuthentication.none
        output: List<TeaView>
        run: list_teas()
    }

    /// One tea.
    GET /teas/{tea_id: Tea.id} {
        authentication: RouteAuthentication.none
        output: TeaView
        run: find_tea(tea_id)
    }

    /// A new basket.
    POST /baskets {
        authentication: RouteAuthentication.none
        output: BasketMade
        run: start_basket()
    }

    /// One basket.
    GET /baskets/{basket_id: Basket.id} {
        authentication: RouteAuthentication.none
        output: BasketView
        run: show_basket(basket_id)
    }

    /// Puts a tea in.
    POST /baskets/{basket_id: Basket.id}/teas/{tea_id: Tea.id} {
        authentication: RouteAuthentication.none
        input: AddTea
        status: SuccessStatus.no_content
        run: add_to_basket(basket_id, tea_id, input)
    }

    /// Takes one out.
    POST /basket-lines/{basket_line_id: BasketLine.id}/remove {
        authentication: RouteAuthentication.none
        status: SuccessStatus.no_content
        run: take_out(basket_line_id)
    }

    /// Orders what is in it.
    POST /baskets/{basket_id: Basket.id}/buy {
        input: CheckOut
        output: OrderView
        run: buy_basket(basket_id, input, current_principal.user)
    }

    /// One order.
    GET /orders/{order_id: TeaOrder.id} {
        output: OrderView
        run: find_order(order_id)
    }

    /// Cancels it.
    POST /orders/{order_id: TeaOrder.id}/cancel {
        status: SuccessStatus.no_content
        run: cancel_order(order_id)
    }

    /// Whoever is signed in.
    GET /account {
        output: AccountView
        run: show_account(current_principal.user)
    }
}
"#,
    ),
    (
        "shared/translations/en_gb.jadpo",
        r#"translations {
    site: "Leaf" {
        header: {
            teas: "Teas"
            basket: "Basket" {
                count: "Basket ({tea_count})"
            }
            account: "Your account"
            sign_out: "Sign out"
        }
    }
}
"#,
    ),
    (
        "domains/accounts/translations/en_gb.jadpo",
        r#"translations {
    member_not_found: "We can't find your account."
    sign_up_closed: "We can't make an account for that address."
}
"#,
    ),
    (
        "domains/shop/translations/en_gb.jadpo",
        r#"translations {
    order_stage: {
        packing: "Packing"
        cancelled: "Cancelled"
    }
    see_teas: "Our teas" {
        each: "{name}"
        none: "We've sold out."
    }
    show_tea: "{name}" {
        show: {
            in_stock: "In stock"
        }
        actions: {
            add: "Add to basket" {
                done: "It's in your basket."
                fields: {
                    how_many: "How many"
                }
            }
        }
    }
    see_basket: "Your basket" {
        each: "{name}" {
            show: {
                how_many: "How many"
            }
            actions: {
                remove: "Take it out"
            }
        }
        none: "There's nothing in it yet."
        links: {
            check_out: "Check out"
        }
    }
    your_account: "Your account" {
        show: {
            email: "Email"
        }
        each: "{street}" {
            show: {
                stage: "Where it is"
            }
        }
        none: "You haven't ordered anything."
    }
    buy_tea: {
        form: {
            steps: {
                where_to: "Where shall we send it?" {
                    fields: {
                        street: "Street"
                    }
                }
            }
            check: "Check your order" {
                send: "Order it"
            }
        }
        show: {
            street: "Going to"
        }
        stages: {
            packing: "We're packing your tea" {
                actions: {
                    pay: "Pay"
                    cancel: "Cancel it"
                }
            }
            cancelled: "You cancelled this"
        }
    }
    basket_empty: "Your basket is empty."
    basket_line_not_found: "That isn't in your basket."
    basket_not_found: "We can't find your basket."
    order_moved: "It's too late to cancel."
    sold_out: "We don't have that many."
    tea_not_found: "We can't find that tea."
    tea_order_not_found: "We can't find that order."
}
"#,
    ),
];
