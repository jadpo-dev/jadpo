//! What a browser keeps between visits with nobody signed in (area 22,
//! "Kept between visits"; chunk PG10): a hamper made by the first press
//! that needs one, shown, sent, and let go of once it is no use. The
//! routes here read no store, so each hamper's id says what it is.

use std::path::Path;

use jadpo_runtime::http::Response;

use crate::drawn_forms::{at, escaped, filled, has};
use crate::served_openapi::{get_with, posted_with, project};

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        "use picnic/failures { HamperSent }\n\napplication {\n    apis: {\n        main: {\n            prefix: /api\n        }\n    }\n    keeps: {\n        hamper_id: {\n            made_by: POST /api/picnic/hampers\n            lasts: 30d\n            renewed_on: [HamperSent]\n        }\n    }\n}\n\nlocales {\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}\n",
    ),
    (
        "domains/picnic/types/stage.jadpo",
        "/// Where a delivery is.\ntype Stage = Enum {\n    packing\n    delivered\n}\n",
    ),
    (
        "domains/picnic/entities/hamper.jadpo",
        "/// What someone is choosing.\nentity Hamper {\n    id: Uuid\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/picnic/entities/pot.jadpo",
        "/// Something in a pot.\nentity Pot {\n    id: Uuid\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/picnic/entities/delivery.jadpo",
        "use picnic/types { Stage }\n\n/// A hamper on its way.\nentity Delivery {\n    id: Uuid\n    stage: Stage\n\n    lifecycle: {\n        initial: {\n            stage: Stage.packing\n        }\n        transitions: {\n            deliver: {\n                when: stage == Stage.packing\n                set: {\n                    stage: Stage.delivered\n                }\n            }\n        }\n    }\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/picnic/failures/hamper_sent.jadpo",
        "/// It has gone already.\ntype HamperSent = Failure {\n    kind: FailureKind.conflict\n}\n",
    ),
    (
        "domains/picnic/failures/pot_gone.jadpo",
        "/// There are none left.\ntype PotGone = Failure {\n    kind: FailureKind.conflict\n}\n",
    ),
    (
        "domains/picnic/types/pot_view.jadpo",
        "use picnic/entities { Pot }\n\n/// A pot.\ntype PotView = Output {\n    id: Pot.id\n    name: Text\n}\n",
    ),
    (
        "domains/picnic/types/hamper_made.jadpo",
        "use picnic/entities { Hamper }\n\n/// A new hamper.\ntype HamperMade = Output {\n    id: Hamper.id\n}\n",
    ),
    (
        "domains/picnic/types/hamper_view.jadpo",
        "use picnic/entities { Hamper }\nuse picnic/types { PotView }\n\n/// A hamper.\ntype HamperView = Output {\n    id: Hamper.id\n    pots: List<PotView>\n    pot_count: Int\n}\n",
    ),
    (
        "domains/picnic/types/delivery_view.jadpo",
        "use picnic/entities { Delivery }\nuse picnic/types { PotView, Stage }\n\n/// A delivery.\ntype DeliveryView = Output {\n    id: Delivery.id\n    stage: Stage\n    pots: List<PotView>\n}\n",
    ),
    (
        "domains/picnic/types/send_input.jadpo",
        "/// Where it goes.\ntype SendInput = Input {\n    street: Text {\n        min_length: 1\n        max_length: 80\n    }\n}\n",
    ),
    (
        "domains/picnic/actions/list_pots.jadpo",
        r#"use picnic/entities { Pot }
use picnic/types { PotView }

/// Every pot.
action list_pots() -> List<PotView> {
    return [
        PotView {
            id: Pot.id(Uuid("00000000-0000-4000-8000-0000000000a1"))
            name: "Chutney"
        },
        PotView {
            id: Pot.id(Uuid("00000000-0000-4000-8000-0000000000a2"))
            name: "Honey"
        }
    ]
}
"#,
    ),
    (
        "domains/picnic/actions/start_hamper.jadpo",
        r#"use picnic/entities { Hamper }
use picnic/types { HamperMade }

/// Makes an empty hamper.
action start_hamper() -> HamperMade {
    return HamperMade {
        id: Hamper.id(Uuid("00000000-0000-4000-8000-0000000000b1"))
    }
}
"#,
    ),
    (
        "domains/picnic/actions/show_hamper.jadpo",
        r#"use picnic/entities { Hamper, Pot }
use picnic/failures { HamperSent }
use picnic/types { HamperView, PotView }

/// One hamper.
action show_hamper(hamper_id: Hamper.id) fails HamperSent -> HamperView {
    if (hamper_id == Hamper.id(Uuid("00000000-0000-4000-8000-0000000000b9"))) {
        reject HamperSent
    }
    return HamperView {
        id: hamper_id
        pots: [
            PotView {
                id: Pot.id(Uuid("00000000-0000-4000-8000-0000000000a1"))
                name: "Chutney"
            }
        ]
        pot_count: 1
    }
}
"#,
    ),
    (
        "domains/picnic/actions/add_pot.jadpo",
        r#"use picnic/entities { Hamper, Pot }
use picnic/failures { HamperSent, PotGone }

/// Puts a pot in.
action add_pot(hamper_id: Hamper.id, pot_id: Pot.id) fails HamperSent, PotGone -> Unit {
    if (hamper_id == Hamper.id(Uuid("00000000-0000-4000-8000-0000000000b9"))) {
        reject HamperSent
    }
    if (pot_id == Pot.id(Uuid("00000000-0000-4000-8000-0000000000a2"))) {
        reject PotGone
    }
}
"#,
    ),
    (
        "domains/picnic/actions/send_hamper.jadpo",
        r#"use picnic/entities { Delivery, Hamper }
use picnic/failures { HamperSent }
use picnic/types { DeliveryView, SendInput, Stage }

/// Sends a hamper somewhere.
action send_hamper(hamper_id: Hamper.id, input: SendInput) fails HamperSent -> DeliveryView {
    if (hamper_id == Hamper.id(Uuid("00000000-0000-4000-8000-0000000000b9"))) {
        reject HamperSent
    }
    return DeliveryView {
        id: Delivery.id(Uuid("00000000-0000-4000-8000-0000000000c1"))
        stage: Stage.packing
        pots: []
    }
}
"#,
    ),
    (
        "domains/picnic/actions/show_delivery.jadpo",
        "use picnic/entities { Delivery, Pot }\nuse picnic/types { DeliveryView, PotView, Stage }\n\n/// One delivery.\naction show_delivery(delivery_id: Delivery.id) -> DeliveryView {\n    return DeliveryView {\n        id: delivery_id\n        stage: Stage.packing\n        pots: [\n            PotView {\n                id: Pot.id(Uuid(\"00000000-0000-4000-8000-0000000000a1\"))\n                name: \"Chutney\"\n            }\n        ]\n    }\n}\n",
    ),
    (
        "domains/picnic/routes/api_picnic.jadpo",
        r"use picnic/actions { add_pot, list_pots, send_hamper, show_delivery, show_hamper, start_hamper }
use picnic/entities { Delivery, Hamper, Pot }
use picnic/types { DeliveryView, HamperMade, HamperView, PotView, SendInput }

/// Hampers and what goes in them.
routes ApiPicnic {
    prefix: /api/picnic

    /// What there is.
    GET /pots {
        authentication: RouteAuthentication.none
        output: List<PotView>
        run: list_pots()
    }

    /// A new hamper.
    POST /hampers {
        authentication: RouteAuthentication.none
        output: HamperMade
        run: start_hamper()
    }

    /// One hamper.
    GET /hampers/{hamper_id: Hamper.id} {
        authentication: RouteAuthentication.none
        output: HamperView
        run: show_hamper(hamper_id)
    }

    /// Puts a pot in it.
    POST /hampers/{hamper_id: Hamper.id}/pots/{pot_id: Pot.id} {
        authentication: RouteAuthentication.none
        status: SuccessStatus.no_content
        run: add_pot(hamper_id, pot_id)
    }

    /// Sends it.
    POST /hampers/{hamper_id: Hamper.id}/send {
        authentication: RouteAuthentication.none
        input: SendInput
        output: DeliveryView
        run: send_hamper(hamper_id, input)
    }

    /// One delivery.
    GET /deliveries/{delivery_id: Delivery.id} {
        authentication: RouteAuthentication.none
        output: DeliveryView
        run: show_delivery(delivery_id)
    }
}
",
    ),
    (
        "domains/picnic/pages/see_pots.jadpo",
        "/// Every pot.\npage SeePots {\n    path: /\n    load: GET /api/picnic/pots\n    each: {\n        actions: {\n            add: {\n                on_press: POST /api/picnic/hampers/{hamper_id}/pots/{pot_id}\n                if_refused: {\n                    PotGone: {}\n                }\n                goes_to: /hamper\n            }\n        }\n    }\n    links: {\n        hamper: /hamper\n    }\n}\n",
    ),
    (
        "domains/picnic/pages/see_hamper.jadpo",
        "use picnic/types { HamperView }\n\n/// What someone has chosen.\npage SeeHamper {\n    path: /hamper\n    load: GET /api/picnic/hampers/{hamper_id}\n    rows: HamperView.pots\n    links: {\n        pots: /\n        send: {\n            goes_to: /deliveries\n            button: Button.primary\n        }\n    }\n}\n",
    ),
    (
        "domains/picnic/journeys/have_hamper_delivered.jadpo",
        "use picnic/entities { Delivery }\nuse picnic/types { DeliveryView, HamperView }\n\n/// Sends a hamper to someone.\njourney HaveHamperDelivered {\n    path: /deliveries/{delivery_id}\n    load: GET /api/picnic/deliveries/{delivery_id}\n\n    form: {\n        on_submit: POST /api/picnic/hampers/{hamper_id}/send\n        steps: {\n            where_to: {\n                fields: [street]\n            }\n        }\n        check: {\n            load: GET /api/picnic/hampers/{hamper_id}\n            rows: HamperView.pots\n        }\n    }\n\n    rows: DeliveryView.pots\n\n    stages: Delivery.stage {\n        packing: {\n            waits_for: {\n                shop: 1d\n            }\n        }\n        delivered: {\n            ends: Ending.goal\n        }\n    }\n}\n",
    ),
    (
        "domains/picnic/translations/en_gb.jadpo",
        r#"translations {
    see_pots: "Pots" {
        each: "{name}" {
            actions: {
                add: "Add {name}"
            }
        }
        none: "No pots today."
        links: {
            hamper: "Your hamper"
        }
    }
    see_hamper: "Your hamper has {pot_count} in it" {
        each: "{name}"
        none: "Your hamper is empty"
        links: {
            pots: "More pots"
            send: "Send it"
        }
    }
    have_hamper_delivered: {
        each: "{name}"
        none: "Nothing in it"
        form: {
            steps: {
                where_to: "Where to?" {
                    fields: {
                        street: "Street"
                    }
                }
            }
            check: "Is that right?" {
                each: "{name}"
                none: "Nothing in it yet"
                send: "Send it"
            }
        }
        stages: {
            packing: "We're packing it"
            delivered: "It's there"
        }
    }
    hamper_sent: "That hamper has gone."
    pot_gone: "There are none of those left."
}
"#,
    ),
    (
        "policy.jadpo",
        "use picnic\n\npolicy {\n    actions: {\n        picnic.add_pot: [Access.public]\n        picnic.list_pots: [Access.public]\n        picnic.send_hamper: [Access.public]\n        picnic.show_delivery: [Access.public]\n        picnic.show_hamper: [Access.public]\n        picnic.start_hamper: [Access.public]\n    }\n}\n",
    ),
];

const MADE: &str = "00000000-0000-4000-8000-0000000000b1";
const SENT: &str = "00000000-0000-4000-8000-0000000000b9";

fn opened(root: &Path, path: &str, cookie: &str) -> Response {
    get_with(root, path, &[("host", "picnic.test"), ("cookie", cookie)])
}

pub(crate) fn posted(
    root: &Path,
    path: &str,
    cookie: &str,
    fields: &[(String, String)],
) -> Response {
    let headers = [
        ("host", "picnic.test"),
        ("origin", "http://picnic.test"),
        ("content-type", "application/x-www-form-urlencoded"),
        ("cookie", cookie),
    ];
    posted_with(root, path, &headers, &encoded(fields))
}

fn encoded(fields: &[(String, String)]) -> String {
    let pairs: Vec<String> = fields
        .iter()
        .map(|(name, value)| format!("{name}={}", escaped(value)))
        .collect();
    pairs.join("&")
}

fn header<'r>(response: &'r Response, name: &str) -> Vec<&'r str> {
    response
        .headers
        .iter()
        .filter(|(held, _)| held == name)
        .map(|(_, value)| value.as_str())
        .collect()
}

/// Presses the button of the row about `name` on the list of pots.
fn add(root: &Path, name: &str, cookie: &str) -> Response {
    let html = at(&opened(root, "/", cookie), 200, "Pots");
    let row = html
        .split("<li>")
        .find(|row| row.contains(&format!(">Add {name}</button>")))
        .unwrap_or_else(|| panic!("no {name}: {html}"));
    let mut fields = filled(row);
    fields.push(("_press".to_string(), "each.add".to_string()));
    posted(root, "/", cookie, &fields)
}

#[test]
fn a_browser_keeps_what_its_first_press_made() {
    let (_dir, root) = project(FILES);
    // Nothing is made, or kept, by looking.
    let empty = opened(&root, "/hamper", "");
    assert!(header(&empty, "set-cookie").is_empty());
    let html = at(&empty, 200, "Your hamper is empty");
    has(
        &html,
        &[
            "<a href=\"/\">More pots</a>",
            "<a href=\"/deliveries\">Send it</a>",
        ],
    );

    let first = add(&root, "Chutney", "");
    assert_eq!(
        first.status,
        303,
        "{}",
        String::from_utf8_lossy(&first.body)
    );
    assert_eq!(header(&first, "location"), ["/hamper"]);
    let kept = format!(
        "__Host-jadpo_kept_hamper_id={MADE}; Path=/; Max-Age=2592000; HttpOnly; Secure; SameSite=Lax"
    );
    assert_eq!(header(&first, "set-cookie"), [kept.as_str()]);

    let cookie = format!("__Host-jadpo_kept_hamper_id={MADE}");
    at(
        &opened(&root, "/hamper", &cookie),
        200,
        "Your hamper has 1 in it",
    );
    // What to do next looks like a button once there is something to send.
    let html = at(
        &opened(&root, "/hamper", &cookie),
        200,
        "Your hamper has 1 in it",
    );
    has(
        &html,
        &["<a class=\"primary\" href=\"/deliveries\">Send it</a>"],
    );
    assert!(html.contains("<li><a href=\"/\">More pots</a></li>"));

    // What was made for a press that was refused is kept all the same.
    let refused = add(&root, "Honey", "");
    has(
        &at(&refused, 409, "Pots"),
        &["There are none of those left."],
    );
    assert_eq!(header(&refused, "set-cookie"), [kept.as_str()]);
    crate::page_quality::hold();
}

#[test]
fn a_page_of_words_is_drawn() {
    let mut files = FILES.to_vec();
    let at_words = files
        .iter()
        .position(|(path, _)| path.ends_with("translations/en_gb.jadpo"))
        .expect("the words");
    let words = files[at_words].1.trim_end();
    let words = words.strip_suffix('}').expect("the end").to_string()
        + "    about: \"About <us>\" {\n        say: \"We make pots.\"\n        sections: {\n            story: \"How it began\" {\n                say: \"With clay.\\nAnd a wheel.\"\n            }\n        }\n        links: {\n            browse: \"See the pots\"\n        }\n    }\n}\n";
    files[at_words].1 = &words;
    let page = files[at_words]
        .0
        .replace("translations/en_gb", "pages/about");
    files.push((
        &page,
        "/// About us.\npage About {\n    path: /about\n    sections: [story]\n    links: {\n        browse: {\n            goes_to: /\n            button: Button.primary\n        }\n    }\n}\n",
    ));
    let (_dir, root) = project(&files);
    let html = at(&opened(&root, "/about", ""), 200, "About &lt;us&gt;");
    has(
        &html,
        &[
            "<meta name=\"description\" content=\"We make pots.\">",
            "<meta property=\"og:title\" content=\"About &lt;us&gt;\">",
            "<p>We make pots.</p><div class=\"buttons\"><a class=\"primary\" href=\"/\">See the pots</a></div>",
            "<section><h2>How it began</h2><p>With clay.</p><p>And a wheel.</p></section>",
        ],
    );
    // The same, folded under its heading.
    let path = root.join(&page);
    let written = std::fs::read_to_string(&path).expect("the page");
    let folded = written.replace("[story]\n", "[story]\n    layout: Layout.accordion\n");
    std::fs::write(&path, folded).expect("the page is written");
    let html = at(&opened(&root, "/about", ""), 200, "About &lt;us&gt;");
    has(
        &html,
        &[
            "<div class=\"accordion\"><details><summary><h2>How it began</h2></summary><div><p>With clay.</p><p>And a wheel.</p></div></details></div>",
        ],
    );
    crate::page_quality::hold();
}

#[test]
fn a_press_that_worked_is_told_once() {
    let mut files = FILES.to_vec();
    let words = files
        .iter()
        .position(|(path, _)| path.ends_with("translations/en_gb.jadpo"))
        .expect("the words");
    let told = files[words].1.replacen(
        "add: \"Add {name}\"",
        "add: \"Add {name}\" {\n                    done: \"In your <hamper>\"\n                }",
        1,
    );
    files[words].1 = &told;
    let (_dir, root) = project(&files);
    let pressed = add(&root, "Chutney", "");
    let which = "__Host-jadpo_done=SeePots.each.add";
    assert_eq!(
        header(&pressed, "set-cookie")[0],
        format!("{which}; Path=/; Max-Age=30; Secure; SameSite=Lax")
    );
    // The page it leads to says so, whichever that is, and then forgets it.
    let cookie = format!("__Host-jadpo_kept_hamper_id={MADE}; {which}");
    let opening = opened(&root, "/hamper", &cookie);
    let html = at(&opening, 200, "Your hamper has 1 in it");
    has(
        &html,
        &["<main><p class=\"done\" role=\"status\">In your &lt;hamper&gt;</p>"],
    );
    let over = "__Host-jadpo_done=; Path=/; Max-Age=0; Secure; SameSite=Lax";
    assert_eq!(header(&opening, "set-cookie"), [over]);
    assert_eq!(header(&opening, "cache-control"), ["no-store"]);
    // A cookie that names no button that says anything says nothing.
    for other in [
        "SeePots.each.gone",
        "Nothing.each.add",
        "SeePots",
        "",
        "a.b.c",
    ] {
        let opening = opened(&root, "/", &format!("__Host-jadpo_done={other}"));
        assert!(!at(&opening, 200, "Pots").contains("class=\"done\""));
        assert!(header(&opening, "set-cookie").is_empty());
    }
    // One that was refused didn't work.
    let refused = add(&root, "Honey", "");
    assert!(!at(&refused, 409, "Pots").contains("class=\"done\""));
    assert!(
        !header(&refused, "set-cookie")
            .join(";")
            .contains("jadpo_done")
    );
    crate::page_quality::hold();
}

/// A PNG `width` by `height` pixels, which is all of it that is read, as a
/// test's files hold it.
pub(crate) fn png(width: u8, height: u8) -> String {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0".to_vec();
    bytes.extend([width, 0, 0, 0, height, 8, 2, 0, 0, 0]);
    jadpo_db::picture_text(&bytes)
}

#[test]
fn a_front_page_is_drawn_with_its_pictures_and_records() {
    let mut files = FILES.to_vec();
    let find = |end: &str| {
        let at = FILES.iter().position(|(path, _)| path.ends_with(end));
        at.expect("the file")
    };
    let words = files[find("translations/en_gb.jadpo")].1.trim_end();
    let words = words.strip_suffix('}').expect("the end").to_string()
        + "    front: \"Good pots\" {\n        say: \"Made by hand.\"\n        picture: \"A shelf of \\\"good\\\" pots\"\n        sections: {\n            picked: \"New in\" {\n                each: \"{name}\"\n                none: \"None today\"\n                links: {\n                    all: \"See them all\"\n                }\n            }\n            rare: \"Rare ones\" {\n                each: \"{name}\"\n                none: \"None today\"\n            }\n            story: \"How it began\" {\n                say: \"With clay.\"\n                picture: \"A wheel\"\n            }\n        }\n        links: {\n            browse: \"See the pots\"\n        }\n    }\n    shelf: \"On the shelf\" {\n        say: \"Ready today.\"\n        picture: \"The shelf\"\n        each: \"{name}\"\n        none: \"None today\"\n    }\n}\n";
    files[find("translations/en_gb.jadpo")].1 = &words;
    let routes_at = find("routes/api_picnic.jadpo");
    let routes = files[routes_at].1.replacen("{ ", "{ rare_pots, ", 1);
    let routes = routes
        .trim_end()
        .strip_suffix('}')
        .expect("the end")
        .to_string()
        + "\n    /// The rare ones.\n    GET /rare {\n        authentication: RouteAuthentication.none\n        output: List<PotView>\n        run: rare_pots()\n    }\n}\n";
    files[routes_at].1 = &routes;
    let policy_at = find("policy.jadpo");
    let policy = files[policy_at].1.replacen(
        "    actions: {\n",
        "    actions: {\n        picnic.rare_pots: [Access.public]\n",
        1,
    );
    files[policy_at].1 = &policy;
    files.push((
        "domains/picnic/actions/rare_pots.jadpo",
        "use picnic/failures { PotGone }\nuse picnic/types { PotView }\n\n/// The rare ones.\naction rare_pots() fails PotGone -> List<PotView> {\n    reject PotGone\n}\n",
    ));
    let (wide, tall, icon) = (png(200, 100), png(90, 120), png(192, 192));
    files.push(("icon.png", &icon));
    files.push(("domains/picnic/pictures/shelf.png", &wide));
    files.push(("domains/picnic/pictures/shelf_tall.png", &tall));
    files.push((
        "domains/picnic/pages/front.jadpo",
        "/// The way in.\npage Front {\n    path: /front\n    picture: {\n        file: \"shelf.png\"\n        phone: \"shelf_tall.png\"\n    }\n    sections: {\n        picked: {\n            load: GET /api/picnic/pots\n            links: {\n                all: /\n            }\n        }\n        rare: {\n            load: GET /api/picnic/rare\n        }\n        story: {\n            picture: \"shelf.png\"\n        }\n    }\n    links: {\n        browse: {\n            goes_to: /\n            button: Button.primary\n        }\n    }\n}\n",
    ));
    files.push((
        "domains/picnic/pages/shelf.jadpo",
        "/// What is on the shelf.\npage Shelf {\n    path: /shelf\n    load: GET /api/picnic/pots\n    picture: \"shelf.png\"\n}\n",
    ));
    let (_dir, root) = project(&files);
    let drawn = opened(&root, "/front", "");
    assert_eq!(header(&drawn, "cache-control"), ["no-store"]);
    let html = at(&drawn, 200, "Good pots");
    has(
        &html,
        &[
            "<div class=\"front\"><div><h1>Good pots</h1><p>Made by hand.</p><div class=\"buttons\"><a class=\"primary\" href=\"/\">See the pots</a></div></div><picture><source media=\"(max-width:40rem)\" srcset=\"/_jadpo/shelf_tall-",
            "width=\"90\" height=\"120\"><img class=\"picture\" src=\"/_jadpo/shelf-",
            "width=\"200\" height=\"100\" alt=\"A shelf of &quot;good&quot; pots\"",
            "<section class=\"picked\"><h2>New in</h2><ul class=\"rows\"><li><span>Chutney</span></li><li><span>Honey</span></li></ul><ul class=\"links\"><li><a href=\"/\">See them all</a></li></ul></section>",
            "<section class=\"beside\"><div><h2>How it began</h2><p>With clay.</p></div><picture><img class=\"picture\"",
        ],
    );
    // An app that says nowhere what its address is has no picture to share.
    assert!(!html.contains("og:image"), "{html}");
    // What a route refuses is left out, and the page is there without it.
    assert!(!html.contains("Rare ones"), "{html}");

    // A list has one beside its title, with its rows under both.
    let html = at(&opened(&root, "/shelf", ""), 200, "On the shelf");
    has(
        &html,
        &[
            "<div class=\"front\"><div><h1>On the shelf</h1><p>Ready today.</p></div><picture><img class=\"picture\" src=\"/_jadpo/shelf-",
            "alt=\"The shelf\"",
            "</picture></div><ul class=\"rows\"><li><span>Chutney</span></li>",
        ],
    );

    // Folded, each section keeps its picture, its records and its links.
    let page = root.join("domains/picnic/pages/front.jadpo");
    let written = std::fs::read_to_string(&page).expect("the page");
    let folded = written.replacen(
        "    sections: {",
        "    layout: Layout.accordion\n    sections: {",
        1,
    );
    std::fs::write(&page, folded).expect("the page is written");
    let folded = at(&opened(&root, "/front", ""), 200, "Good pots");
    has(
        &folded,
        &[
            "<details><summary><h2>New in</h2></summary><div><ul class=\"rows\"><li><span>Chutney</span></li><li><span>Honey</span></li></ul><ul class=\"links\">",
            "<details><summary><h2>How it began</h2></summary><div><p>With clay.</p><picture><img class=\"picture\"",
        ],
    );
    assert!(!folded.contains("Rare ones"), "{folded}");

    let address = html.split("src=\"").nth(1).expect("a picture");
    let address = address.split('"').next().expect("its address");
    let picture = opened(&root, address, "");
    assert_eq!(picture.status, 200);
    assert_eq!(picture.body, jadpo_db::picture_bytes(&wide));
    assert_eq!(header(&picture, "content-type"), ["image/png"]);
    assert_eq!(
        header(&picture, "cache-control"),
        ["public, max-age=31536000, immutable"]
    );
    assert_eq!(opened(&root, "/_jadpo/shelf-00000000.png", "").status, 404);

    // The site's own icon, on every page.
    let listed = at(&opened(&root, "/", ""), 200, "Pots");
    let (_, address) = listed
        .split_once("<link rel=\"icon\" href=\"")
        .expect("an icon");
    let address = address.split('"').next().expect("its address");
    assert!(address.starts_with("/_jadpo/icon/"), "{address}");
    let phone = format!("<link rel=\"apple-touch-icon\" href=\"{address}\">");
    has(&listed, &[&phone]);
    has(&html, &[&phone]);
    let picture = opened(&root, address, "");
    assert_eq!(picture.status, 200);
    assert_eq!(picture.body, jadpo_db::picture_bytes(&icon));
    crate::page_quality::hold();
}

#[test]
fn every_page_has_the_same_top_and_foot() {
    let mut files = FILES.to_vec();
    let app = files[0].1.replacen(
        "application {\n",
        "application {\n    site: {\n        header: {\n            pots: /\n            hamper: /hamper\n        }\n        footer: {\n            send: /deliveries\n        }\n    }\n",
        1,
    );
    files[0].1 = &app;
    files.push((
        "shared/translations/en_gb.jadpo",
        "translations {\n    site: \"Pots & co\" {\n        notice: \"Free delivery & a card\"\n        header: {\n            pots: \"Pots\"\n            hamper: \"Hamper\"\n        }\n        footer: {\n            send: \"Send one\"\n        }\n    }\n}\n",
    ));
    let (_dir, root) = project(&files);
    let html = at(&opened(&root, "/", ""), 200, "Pots");
    has(
        &html,
        &[
            "<title>Pots \u{b7} Pots &amp; co</title>",
            "<header class=\"site\"><p class=\"notice\">Free delivery &amp; a card</p><div><a class=\"home\" href=\"/\">Pots &amp; co</a>",
            "<li><a href=\"/\" aria-current=\"page\">Pots</a></li><li><a href=\"/hamper\">Hamper</a></li>",
            "</main><footer class=\"foot\"><ul><li><a href=\"/deliveries\">Send one</a></li></ul></footer>",
        ],
    );
    // One with nothing to show has them too, and so has a form.
    let html = at(&opened(&root, "/hamper", ""), 200, "Your hamper is empty");
    has(&html, &["href=\"/hamper\" aria-current=\"page\""]);
    let html = at(&opened(&root, "/deliveries", ""), 200, "Where to?");
    has(
        &html,
        &["<header class=\"site\">", "<footer class=\"foot\">"],
    );
    crate::page_quality::hold();
}

#[test]
fn notices_take_turns_and_a_footer_has_headings() {
    let mut files = FILES.to_vec();
    let app = files[0].1.replacen(
        "application {\n",
        "application {\n    site: {\n        notices: {\n            free: /\n            fresh: /hamper\n        }\n        footer: {\n            send: /deliveries\n            shop: {\n                links: {\n                    pots: /\n                    pictures: \"https://pictures.example/pots\"\n                }\n            }\n        }\n    }\n",
        1,
    );
    files[0].1 = &app;
    files.push((
        "shared/translations/en_gb.jadpo",
        "translations {\n    site: \"Pots & co\" {\n        notices: {\n            free: \"Free delivery\"\n            fresh: \"New & fresh\"\n        }\n        footer: {\n            send: \"Send one\"\n            shop: \"The shop\" {\n                links: {\n                    pots: \"Pots\"\n                    pictures: \"Pictures\"\n                }\n            }\n        }\n    }\n}\n",
    ));
    let at_the_list = files
        .iter()
        .position(|(path, _)| path.ends_with("pages/see_pots.jadpo"))
        .expect("the list");
    let row =
        files[at_the_list]
            .1
            .replacen("    each: {", "    layout: Layout.row\n    each: {", 1);
    files[at_the_list].1 = &row;
    let (_dir, root) = project(&files);
    let html = at(&opened(&root, "/", ""), 200, "Pots");
    has(
        &html,
        &[
            "<header class=\"site\"><section class=\"notice turns\"><input type=\"checkbox\" aria-label=\"Stop the messages changing\"><ul><li><a href=\"/\" aria-current=\"page\">Free delivery</a></li><li><a href=\"/hamper\">New &amp; fresh</a></li></ul></section><div>",
            "<footer class=\"foot\"><div class=\"groups\"><section><h2>The shop</h2><ul><li><a href=\"/\" aria-current=\"page\">Pots</a></li><li><a href=\"https://pictures.example/pots\">Pictures</a></li></ul></section></div><ul><li><a href=\"/deliveries\">Send one</a></li></ul></footer>",
            "<div class=\"across\"><ul class=\"rows\"><li>",
            "</ul><div class=\"arrows\" hidden><button type=\"button\" value=\"-1\" aria-label=\"Previous\"></button><button type=\"button\" value=\"1\" aria-label=\"Next\"></button></div></div>",
            // What shows the arrows.
            "<script",
        ],
    );
    crate::page_quality::hold();
}

#[test]
fn what_is_no_more_use_is_let_go_of() {
    let (_dir, root) = project(FILES);
    let old = format!("__Host-jadpo_kept_hamper_id={SENT}");
    let gone = opened(&root, "/hamper", &old);
    at(&gone, 200, "Your hamper is empty");
    assert!(
        header(&gone, "set-cookie")[0]
            .starts_with("__Host-jadpo_kept_hamper_id=; Path=/; Max-Age=0;"),
        "{:?}",
        gone.headers
    );
    // A press that needs one makes another, and does what it says.
    let again = add(&root, "Chutney", &old);
    assert_eq!(
        again.status,
        303,
        "{}",
        String::from_utf8_lossy(&again.body)
    );
    assert!(header(&again, "set-cookie")[0].contains(MADE));

    // One that can't be an id reaches no other route.
    for made_up in ["..", "a/../../pots", "%2E%2E"] {
        let cookie = format!("__Host-jadpo_kept_hamper_id={made_up}");
        let answered = opened(&root, "/hamper", &cookie);
        assert!(
            (400..500).contains(&answered.status),
            "{made_up}: {}",
            answered.status
        );
    }
    crate::page_quality::hold();
}

#[test]
fn a_form_is_sent_with_what_is_kept() {
    let (_dir, root) = project(FILES);
    let cookie = format!("__Host-jadpo_kept_hamper_id={MADE}");
    let go = |html: &str, street: Option<&str>, go: &str| {
        let mut fields = filled(html);
        if let Some(street) = street {
            fields.retain(|(name, _)| name != "street");
            fields.push(("street".to_string(), street.to_string()));
        }
        fields.push(("_go".to_string(), go.to_string()));
        posted(&root, "/deliveries", &cookie, &fields)
    };
    let html = at(&opened(&root, "/deliveries", &cookie), 200, "Where to?");
    let html = at(&go(&html, Some("Mill Lane"), "next"), 200, "Is that right?");
    // What is in the hamper is above the answers, and no part of what is sent.
    has(
        &html,
        &["<ul class=\"rows\"><li><span>Chutney</span></li></ul><dl class=\"answers\">"],
    );
    assert!(!filled(&html).iter().any(|(_, value)| value == "Chutney"));
    let sent = go(&html, None, "send");
    assert_eq!(sent.status, 303, "{}", String::from_utf8_lossy(&sent.body));
    assert_eq!(
        header(&sent, "location"),
        ["/deliveries/00000000-0000-4000-8000-0000000000c1"]
    );
    // Its page lists what was sent.
    let page = opened(
        &root,
        "/deliveries/00000000-0000-4000-8000-0000000000c1",
        "",
    );
    let html = at(&page, 200, "We&#39;re packing it");
    has(&html, &["<ul class=\"rows\">", "<span>Chutney</span>"]);
    crate::page_quality::hold();
}

/// The picnic with a page of words, and a header that says how many pots are
/// in the hamper; `pots` is how many its route says there are.
fn with_a_count(pots: u32) -> Vec<(&'static str, String)> {
    let mut files: Vec<(&str, String)> = FILES
        .iter()
        .map(|(path, text)| {
            (
                *path,
                text.replace("pot_count: 1\n", &format!("pot_count: {pots}\n")),
            )
        })
        .collect();
    files[0].1 = files[0]
        .1
        .replacen("use picnic/failures { HamperSent }\n", "use picnic/failures { HamperSent }\nuse picnic/types { HamperView }\n", 1)
        .replacen(
            "application {\n",
            "application {\n    site: {\n        header: {\n            pots: /\n            hamper: {\n                goes_to: /hamper\n                count: {\n                    from: GET /api/picnic/hampers/{hamper_id}\n                    name: HamperView.pot_count\n                }\n            }\n        }\n    }\n",
            1,
        );
    files.push((
        "shared/translations/en_gb.jadpo",
        "translations {\n    site: \"Pots & co\" {\n        header: {\n            pots: \"Pots\"\n            hamper: \"Hamper\" {\n                count: \"Hamper <{pot_count}>\"\n            }\n        }\n    }\n}\n".to_string(),
    ));
    for (path, text) in &mut files {
        if path.ends_with("picnic/translations/en_gb.jadpo") {
            let words = text.trim_end().strip_suffix('}').expect("the end");
            *text = format!("{words}    about: \"About us\"\n}}\n");
        }
    }
    files.push((
        "domains/picnic/pages/about.jadpo",
        "/// About us.\npage About {\n    path: /about\n}\n".to_string(),
    ));
    files
}

#[test]
fn a_link_on_every_page_says_how_many_there_are() {
    let files = with_a_count(3);
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (*path, text.as_str()))
        .collect();
    let (_dir, root) = project(&files);
    let plain = [">Hamper</a>"];
    let counted = [">Hamper &lt;3&gt;</a>"];
    let pages = [
        ("/", "Pots"),
        ("/deliveries", "Where to?"),
        ("/about", "About us"),
    ];
    let mine = format!("__Host-jadpo_kept_hamper_id={MADE}");
    // One that is finished with, or that nobody made, counts nothing, and
    // the page is still there.
    let gone = format!("__Host-jadpo_kept_hamper_id={SENT}");
    let made_up = "__Host-jadpo_kept_hamper_id=../pots".to_string();
    for (path, title) in pages {
        let shown = opened(&root, path, &mine);
        has(&at(&shown, 200, title), &counted);
        for cookie in ["", gone.as_str(), made_up.as_str()] {
            let shown = opened(&root, path, cookie);
            has(&at(&shown, 200, title), &plain);
            // Looking makes nothing.
            assert!(header(&shown, "set-cookie").is_empty(), "{path} {cookie}");
        }
        // The number may have changed by the time someone comes back.
        let kept = header(&shown, "cache-control");
        assert!(
            kept == ["no-store"] || path == "/deliveries",
            "{path} {kept:?}"
        );
    }
    has(
        &at(
            &opened(&root, "/hamper", &mine),
            200,
            "Your hamper has 3 in it",
        ),
        &counted,
    );
    has(
        &at(&opened(&root, "/hamper", ""), 200, "Your hamper is empty"),
        &plain,
    );
    crate::page_quality::hold();
}

#[test]
fn a_link_that_counts_none_says_no_number() {
    let files = with_a_count(0);
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (*path, text.as_str()))
        .collect();
    let (_dir, root) = project(&files);
    let mine = format!("__Host-jadpo_kept_hamper_id={MADE}");
    has(
        &at(&opened(&root, "/", &mine), 200, "Pots"),
        &[">Hamper</a>"],
    );
    crate::page_quality::hold();
}

/// The picnic in two languages, with a way round it on every page.
fn with_a_way_round() -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = FILES
        .iter()
        .map(|(path, text)| ((*path).to_string(), (*text).to_string()))
        .collect();
    let mut change = |path: &str, old: &str, new: &str| {
        let held = files.iter_mut().find(|(at, _)| at.ends_with(path));
        let (_, text) = held.unwrap_or_else(|| panic!("no {path}"));
        assert!(text.contains(old), "{path}: {text}");
        *text = text.replacen(old, new, 1);
    };
    change(
        "app.jadpo",
        "application {\n",
        "application {\n    site: {\n        header: {\n            pots: /\n        }\n        sidebar: {\n            hamper: /hamper\n            about: /about\n        }\n        breadcrumbs: true\n        search: /\n    }\n",
    );
    change(
        "app.jadpo",
        "supported: [Locale.en_gb]",
        "supported: [Locale.en_gb, Locale.en_us]",
    );
    change(
        "pages/see_pots.jadpo",
        "    each: {",
        "    find_by: [words]\n    each: {",
    );
    change(
        "translations/en_gb.jadpo",
        "    see_pots: \"Pots\" {\n",
        "    about: \"About us\"\n    see_pots: \"Pots\" {\n        fields: {\n            words: \"Name\"\n        }\n        find: \"Find\"\n",
    );
    change(
        "actions/list_pots.jadpo",
        "use picnic/types { PotView }",
        "use picnic/types { FindPots, PotView }",
    );
    change(
        "actions/list_pots.jadpo",
        "list_pots()",
        "list_pots(input: FindPots)",
    );
    change(
        "routes/api_picnic.jadpo",
        "use picnic/types { ",
        "use picnic/types { FindPots, ",
    );
    change(
        "routes/api_picnic.jadpo",
        "run: list_pots()",
        "input: FindPots\n        run: list_pots(input)",
    );
    let words = files
        .iter()
        .find(|(path, _)| path.ends_with("translations/en_gb.jadpo"))
        .map(|(path, text)| {
            (
                path.replace("en_gb", "en_us"),
                text.replace("\"Pots\"", "\"Jars\""),
            )
        })
        .expect("the words");
    files.push(words);
    for (locale, search) in [("en_gb", "Search"), ("en_us", "Look for")] {
        files.push((
            format!("shared/translations/{locale}.jadpo"),
            format!("translations {{\n    site: \"Pots & co\" {{\n        search: \"{search}\"\n        header: {{\n            pots: \"All pots\"\n        }}\n        sidebar: {{\n            hamper: \"Hamper\"\n            about: \"About\"\n        }}\n    }}\n}}\n"),
        ));
    }
    files.push((
        "domains/picnic/types/find_pots.jadpo".to_string(),
        "/// What a pot is found by.\ntype FindPots = Input {\n    words: Text {\n        optional: true\n        max_length: 40\n    }\n}\n".to_string(),
    ));
    files.push((
        "domains/picnic/pages/about.jadpo".to_string(),
        "/// About us.\npage About {\n    path: /about\n}\n".to_string(),
    ));
    files
}

#[test]
fn every_page_has_a_way_round() {
    let files = with_a_way_round();
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    let (_dir, root) = project(&files);
    let html = at(&opened(&root, "/about", ""), 200, "About us");
    has(
        &html,
        &[
            "<a class=\"skip\" href=\"#main\">Skip to main content</a><header",
            "<form method=\"get\" action=\"/\" role=\"search\" class=\"search\"><input type=\"search\" name=\"words\" aria-label=\"Search\" placeholder=\"Search\">",
            // The side's links are in a narrow screen's menu too.
            "<li><a href=\"/\">All pots</a></li><li class=\"aside\"><a href=\"/hamper\">Hamper</a></li>",
            "<nav class=\"sidebar\" aria-label=\"Menu\"><ul class=\"nav\"><li><a href=\"/hamper\">Hamper</a></li><li><a href=\"/about\" aria-current=\"page\">About</a></li></ul></nav><main id=\"main\">",
            "<nav class=\"breadcrumbs\" aria-label=\"Breadcrumbs\"><ol><li><a href=\"/\">All pots</a></li></ol></nav><h1>",
            "<input type=\"hidden\" name=\"back\" value=\"/about\"><button type=\"submit\" name=\"to\" value=\"en-GB\" lang=\"en-GB\" aria-current=\"true\">British English</button><button type=\"submit\" name=\"to\" value=\"en-US\" lang=\"en-US\">American English</button></form></footer>",
        ],
    );
    // Nothing is above the first page.
    let first = at(&opened(&root, "/", ""), 200, "Pots");
    assert!(!first.contains("breadcrumbs\" aria"));
    crate::page_quality::hold();
}

#[test]
fn a_front_page_that_no_link_names_is_called_home() {
    let mut files = with_a_way_round();
    let link = |(path, _): &&mut (String, String)| path.ends_with("app.jadpo");
    let (_, app) = files.iter_mut().find(link).expect("the application");
    *app = app.replacen("            pots: /\n", "            hamper: /hamper\n", 1);
    for (path, text) in &mut files {
        if path.starts_with("shared/translations/") {
            *text = text.replacen("pots: \"All pots\"", "hamper: \"Hamper\"", 1);
        }
    }
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    let (_dir, root) = project(&files);
    let html = at(&opened(&root, "/about", ""), 200, "About us");
    has(
        &html,
        &["aria-label=\"Breadcrumbs\"><ol><li><a href=\"/\">Home</a></li></ol></nav><h1>"],
    );
    crate::page_quality::hold();
}

#[test]
fn a_picked_language_is_kept() {
    let files = with_a_way_round();
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    let (_dir, root) = project(&files);
    let pick = |to: &str, back: &str| {
        let fields =
            [("back", back), ("to", to)].map(|(name, value)| (name.to_string(), value.to_string()));
        posted(&root, "/_jadpo/language", "", &fields)
    };
    let picked = pick("en-US", "/?words=a");
    assert_eq!(picked.status, 303);
    assert_eq!(header(&picked, "location"), ["/?words=a"]);
    assert_eq!(
        header(&picked, "set-cookie"),
        ["__Host-jadpo_language=en-US; Path=/; Max-Age=31536000; HttpOnly; Secure; SameSite=Lax"]
    );
    let html = at(
        &opened(&root, "/", "__Host-jadpo_language=en-US"),
        200,
        "Jars",
    );
    has(&html, &["<html lang=\"en-US\"", "placeholder=\"Look for\""]);
    // It never leads off the site, and only to a language there is.
    for back in [
        "//elsewhere.test",
        "https://elsewhere.test",
        "/\\elsewhere.test",
        "",
    ] {
        assert_eq!(header(&pick("en-US", back), "location"), ["/"], "{back}");
    }
    for to in ["de", "", "en-US; Domain=picnic.test"] {
        let refused = pick(to, "/");
        assert_eq!(refused.status, 400, "{to}");
        assert!(header(&refused, "set-cookie").is_empty());
    }
    // What the cookie was made to say otherwise is let be.
    for cookie in ["de", "nonsense", "en-US,en-GB;q=1"] {
        let cookie = format!("__Host-jadpo_language={cookie}");
        at(&opened(&root, "/", &cookie), 200, "Pots");
    }
    // Another site's page can't pick one.
    let headers = [
        ("host", "picnic.test"),
        ("origin", "http://elsewhere.test"),
        ("content-type", "application/x-www-form-urlencoded"),
    ];
    let elsewhere = posted_with(&root, "/_jadpo/language", &headers, "to=en-US&back=%2F");
    assert_eq!(elsewhere.status, 403);
    crate::page_quality::hold();
}
