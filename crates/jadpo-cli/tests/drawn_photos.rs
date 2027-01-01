//! A picture of each record on the pages Jadpo draws (area 22, "Photos"), by
//! the link its route gives, from a store whose files go through the app and
//! from one with an address of its own. How a refresh keeps it is tested in a
//! browser (`jadpo-runtime`'s `tests/page_script/`).

use std::path::Path;

use crate::components::Send;
use crate::drawn_forms::{escaped, filled};
use crate::support::cli::Jadpo;

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        r#"use gallery/entities { Friend }

application {
    connections: {
        pictures: {
            driver: Driver.disk
            path: "/var/lib/gallery/pictures"
        }
    }
    apis: {
        main: {
            prefix: /api
        }
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}

principal {
    user: {
        subject: Friend.handle
        active: Friend.welcome == true
    }
}
"#,
    ),
    // Where it says it is, which a card of a page needs.
    (
        "authentication.jadpo",
        r#"authentication {
    browser_session: {
        cookie: "gallery_session"
        origin: config.site
    }
}
"#,
    ),
    (
        "domains/gallery/types/handle.jadpo",
        "/// What a friend of the gallery is called.\ntype Handle = Text {\n    min_length: 3\n    max_length: 40\n}\n",
    ),
    (
        "domains/gallery/entities/friend.jadpo",
        r#"use gallery/types { Handle }

/// A friend of the gallery.
entity Friend {
    id: Uuid
    handle: Handle {
        unique: true
    }
    welcome: Bool

    policy: {
        read: [Access.public]
    }
}
"#,
    ),
    (
        "domains/gallery/actions/ask_to_visit.jadpo",
        r#"use gallery/entities { PrintNotFound, Visit }
use gallery/types { AskVisit }

/// Asks to see a print.
action ask_to_visit(input: AskVisit) fails PrintNotFound -> Unit {
    attempt Visit.create {
        set: {
            print_id: input.print_id
            guest: input.guest
        }
    }
}
"#,
    ),
    (
        "domains/gallery/actions/hang_print_up.jadpo",
        r#"use app { pictures }
use gallery/entities { Print }
use gallery/failures { NoRoom }
use gallery/types { HangPrint }

/// Hangs a print, with its picture.
action hang_print_up(input: HangPrint) fails NoRoom -> Unit {
    var picture: File = attempt pictures.put(input.picture, FileType.png) {
        storage_full: NoRoom
    }
    Print.create {
        set: {
            title: input.title
            artist: input.artist
            price: input.price
            picture: picture
        }
    }
}
"#,
    ),
    (
        "domains/gallery/actions/put_together.jadpo",
        r#"use gallery/entities { Print, PrintNotFound }
use gallery/queries { all_prints, print_by_id }
use gallery/types { PrintView, SetView }

/// A print beside all the others, which once cost twice as much.
action put_together(print_id: Print.id) fails PrintNotFound -> SetView {
    var print: PrintView = attempt print_by_id(print_id)
    return SetView {
        title: print.title
        picture: print.picture
        price: print.price
        was_price: Print.price(print.price * 2)
        others: all_prints()
    }
}
"#,
    ),
    (
        "domains/gallery/types/set_view.jadpo",
        r#"use gallery/entities { Print }
use gallery/types { PrintView }

/// A print, and the others.
type SetView = Output {
    title: Print.title
    picture: Print.picture
    price: Print.price
    was_price: Print.price
    others: List<PrintView>
}
"#,
    ),
    (
        "domains/gallery/pages/show_set.jadpo",
        r#"use gallery/types { PrintView, SetView }

/// A print and the others, to move through.
page ShowSet {
    path: /sets/{print_id}
    load: GET /api/prints/{print_id}/set
    photo: SetView.picture {
        follows: print_id
        more: SetView.others {
            photo: PrintView.picture
        }
    }
    price: SetView.price {
        was: SetView.was_price
    }
    actions: {
        visit: {
            on_press: POST /api/prints/visits
            fields: {
                print_id: {
                    from: GET /api/prints
                    name: PrintView.stage
                    photo: PrintView.picture
                }
                guest: {}
            }
        }
    }
}
"#,
    ),
    (
        "domains/gallery/components/covers.html",
        r#"<ul>
  {{ for print in data }}
  {{ if (print.picture != none) }}
  <li><a href="{{ print.picture.url }}"><img src="{{ print.picture.url }}" alt="{{ print.title }}"></a> {{ print.picture.size }}</li>
  {{ else }}
  <li>{{ print.title }}</li>
  {{ /if }}
  {{ /for }}
</ul>
"#,
    ),
    (
        "domains/gallery/components/covers.jadpo",
        r#"use gallery/types { PrintView }

/// The prints, picture first.
component Covers {
    takes: [PrintView]
}
"#,
    ),
    (
        "domains/gallery/components/covers.js",
        "function start() {}\n",
    ),
    (
        "domains/gallery/components/pick_cover.html",
        r#"<ul>
  {{ for print in data }}
  <li><button type="button" value="{{ print.id }}">{{ if (print.picture != none) }}<img src="{{ print.picture.url }}" alt="{{ print.title }}">{{ else }}{{ print.title }}{{ /if }}</button></li>
  {{ /for }}
</ul>
"#,
    ),
    (
        "domains/gallery/components/pick_cover.jadpo",
        r#"use gallery/types { PrintView }

/// The prints to choose from, picture first.
component PickCover {
    takes: [PrintView]
}
"#,
    ),
    (
        "domains/gallery/components/pick_cover.js",
        "function start(el, { answer }) {\n  el.addEventListener('click', (event) => answer(event.target.closest('button')?.value));\n}\n",
    ),
    (
        "domains/gallery/actions/hold_a_print.jadpo",
        r#"use gallery/entities { PrintNotFound }
use gallery/queries { print_by_id }
use gallery/types { HoldPrint, PrintView }

/// Holds a print for someone.
action hold_a_print(input: HoldPrint) fails PrintNotFound -> PrintView {
    return attempt print_by_id(input.print_id)
}
"#,
    ),
    (
        "domains/gallery/types/hold_print.jadpo",
        r#"use gallery/entities { Print }

/// Which print to hold.
type HoldPrint = Input {
    print_id: Print.id
}
"#,
    ),
    (
        "domains/gallery/pages/see_covers.jadpo",
        r#"use gallery/components { Covers }

/// Every print, as a wall of pictures.
page SeeCovers {
    path: /covers
    load: GET /api/prints
    component: Covers {}
}
"#,
    ),
    (
        "domains/gallery/entities/print.jadpo",
        r#"use gallery/types { Stage }

/// A print on the wall.
entity Print {
    id: Uuid
    title: Text
    artist: Text
    price: Money
    picture: File? {
        store: pictures
        max_size: 5mb
        types: [FileType.png, FileType.jpeg]
    }
    stage: Stage

    lifecycle: {
        initial: {
            stage: Stage.hanging
        }
        transitions: {
            sell: {
                when: stage == Stage.hanging
                set: {
                    stage: Stage.sold
                }
            }
        }
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
"#,
    ),
    (
        "domains/gallery/entities/visit.jadpo",
        r#"use gallery/entities { Print }

/// Someone coming to look at a print.
entity Visit {
    id: Uuid
    print_id: Print.id {
        on_delete: OnDelete.cascade
    }
    guest: Text

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
"#,
    ),
    (
        "domains/gallery/failures/no_room.jadpo",
        r#"/// The store of pictures is full.
type NoRoom = Failure {
    kind: FailureKind.unavailable
}
"#,
    ),
    (
        "domains/gallery/journeys/sell_print.jadpo",
        r#"use gallery/components { PickCover }
use gallery/entities { Print }
use gallery/types { PrintView }

/// A print is hung and sold.
journey SellPrint {
    path: /sales/{print_id}
    load: GET /api/prints/{print_id}
    photo: PrintView.picture

    form: {
        on_submit: POST /api/prints/holds
        steps: {
            which: {
                fields: {
                    print_id: {
                        from: GET /api/prints
                        name: PrintView.title
                        component: PickCover
                    }
                }
            }
        }
        if_refused: {
            PrintNotFound: {
                back_to: print_id
            }
        }
    }

    stages: Print.stage {
        hanging: {
            waits_for: {
                buyer: 30d
            }
        }
        sold: {
            ends: Ending.goal
        }
    }
}
"#,
    ),
    (
        "domains/gallery/pages/see_prints.jadpo",
        r#"use gallery/types { PrintView }

/// Every print on the wall.
page SeePrints {
    path: /prints
    load: GET /api/prints
    each: {
        goes_to: /prints/{print_id}
        photo: PrintView.picture
        price: PrintView.price
    }
}
"#,
    ),
    (
        "domains/gallery/pages/show_print.jadpo",
        r#"use gallery/types { PrintView }

/// One print, and asking to see another.
page ShowPrint {
    path: /prints/{print_id}
    load: GET /api/prints/{print_id}
    photo: PrintView.picture {
        follows: print_id
    }
    show: [artist, price, picture]
    actions: {
        visit: {
            on_press: POST /api/prints/visits
            fields: {
                print_id: {
                    from: GET /api/prints
                    name: PrintView.stage
                    price: PrintView.price
                    photo: PrintView.picture
                }
                guest: {}
            }
        }
    }
}
"#,
    ),
    (
        "domains/gallery/pages/work_wall.jadpo",
        r#"use gallery/types { PrintView }

/// What staff see of the wall.
board WorkWall {
    path: /wall
    load: GET /api/prints
    photo: PrintView.picture
    show: [artist]
}
"#,
    ),
    (
        "domains/gallery/queries/all_prints.jadpo",
        r#"use gallery/entities { Print }
use gallery/types { PrintView }

/// Every print.
query all_prints() -> List<PrintView> {
    from: Print
    order: [Print.title asc]
    limit: 100
}
"#,
    ),
    (
        "domains/gallery/queries/print_by_id.jadpo",
        r#"use gallery/entities { Print, PrintNotFound }
use gallery/types { PrintView }

/// One print.
query print_by_id(print_id: Print.id) fails PrintNotFound -> PrintView {
    from: Print
    where: Print.id == print_id
    missing: PrintNotFound
}
"#,
    ),
    (
        "domains/gallery/routes/api_prints.jadpo",
        r#"use gallery/actions { ask_to_visit, hang_print_up, hold_a_print, put_together }
use gallery/entities { Print }
use gallery/queries { all_prints, print_by_id }
use gallery/types { AskVisit, HangPrint, HoldPrint, PrintView, SetView }

/// Prints.
routes ApiPrints {
    prefix: /api/prints

    /// All of them.
    GET / {
        authentication: RouteAuthentication.none
        output: List<PrintView>
        run: all_prints()
    }

    /// Hangs one.
    POST / {
        authentication: RouteAuthentication.none
        input: HangPrint
        status: SuccessStatus.no_content
        run: hang_print_up(input)
    }

    /// Asks to see one.
    POST /visits {
        authentication: RouteAuthentication.none
        input: AskVisit
        status: SuccessStatus.no_content
        run: ask_to_visit(input)
    }

    /// Holds one.
    POST /holds {
        authentication: RouteAuthentication.none
        input: HoldPrint
        output: PrintView
        run: hold_a_print(input)
    }

    /// One beside the others.
    GET /{print_id: Print.id}/set {
        authentication: RouteAuthentication.none
        output: SetView
        run: put_together(print_id)
    }

    /// One of them.
    GET /{print_id: Print.id} {
        authentication: RouteAuthentication.none
        output: PrintView
        run: print_by_id(print_id)
    }
}
"#,
    ),
    (
        "domains/gallery/translations/en_gb.jadpo",
        r#"translations {
    stage: {
        hanging: "on the wall"
        sold: "sold & gone"
    }
    come_in: "Come <in>" {
        say: "Free on Sundays."
        picture: "The \"front\" door"
        sections: {
            newest: "Just hung" {
                each: "{title}"
                none: "The wall is bare"
            }
        }
    }
    see_covers: "Covers" {
        none: "The wall is bare"
    }
    see_hours: "When to come" {
        say: "Ten until four."
        picture: "A clock"
    }
    see_drawn: "All of them" {
        picture: "A clock"
        each: "{title}"
        none: "The wall is bare"
    }
    see_prints: "On the wall" {
        each: "{title}" {
            say: "By {artist}, {stage}"
            photo: "The print {title}"
        }
        none: "The wall is bare"
    }
    show_set: "{title}" {
        say: "With all the others."
        photo: "{title}, on its own" {
            more: "{title}, by {artist}"
        }
        price: {
            was: "Was {was_price, number, currency}"
        }
        actions: {
            visit: "Come and see one" {
                fields: {
                    print_id: "Which print?" {
                        none: "The wall is bare"
                        photo: "The print {title}"
                    }
                    guest: "Your name"
                }
            }
        }
    }
    show_print: "{title}" {
        photo: "{title}, a print by {artist}"
        show: {
            artist: "Artist"
            price: "Price"
            picture: "The file"
        }
        actions: {
            visit: "Come and see one" {
                fields: {
                    print_id: "Which print?" {
                        none: "The wall is bare"
                        photo: "The print {title}"
                    }
                    guest: "Your name"
                }
            }
        }
    }
    work_wall: "The wall" {
        card: "{title}"
        photo: "The print {title}"
        show: {
            artist: "Artist"
        }
        none: "The wall is bare"
    }
    sell_print: {
        photo: "The print {title}"
        form: {
            steps: {
                which: "Which one would you like?" {
                    fields: {
                        print_id: "Pick a print" {
                            none: "The wall is bare"
                        }
                    }
                }
            }
            check: "Is that the one?" {
                send: "Hold it"
            }
        }
        stages: {
            hanging: "{title} is for sale"
            sold: "{title} is sold"
        }
    }
    no_room: "There is no room for more pictures."
    print_not_found: "That print isn't here."
}
"#,
    ),
    (
        "domains/gallery/types/ask_visit.jadpo",
        r#"use gallery/entities { Print }

/// Who is coming, and to see what.
type AskVisit = Input {
    print_id: Print.id
    guest: Text
}
"#,
    ),
    (
        "domains/gallery/types/hang_print.jadpo",
        r#"/// A print to hang, and its picture as Base64.
type HangPrint = Input {
    title: Text
    artist: Text
    price: Money
    picture: Bytes
}
"#,
    ),
    (
        "domains/gallery/types/print_view.jadpo",
        r#"use gallery/entities { Print }

/// A print, as its pages show it.
type PrintView = Output {
    pick: [Print.id, Print.title, Print.artist, Print.price, Print.picture, Print.stage]
}
"#,
    ),
    (
        "domains/gallery/types/stage.jadpo",
        r#"/// Where a print is.
type Stage = Enum {
    hanging
    sold
}
"#,
    ),
];

const BARE: &str = "00000000-0000-4000-8000-0000000000f1";

/// The `src` and `alt` of each picture in `html`, in order.
fn pictures(html: &str) -> Vec<(String, String)> {
    let part = |tag: &str, name: &str| {
        let (_, rest) = tag.split_once(&format!(" {name}=\"")).expect("it is given");
        let (text, _) = rest.split_once('"').expect("its end");
        text.replace("&amp;", "&")
    };
    html.split("<img ")
        .skip(1)
        .map(|rest| format!(" {}", rest.split_once('>').expect("its end").0))
        .map(|tag| (part(&tag, "src"), part(&tag, "alt")))
        .collect()
}

/// The gallery, its pictures on a disk or on S3, which `jadpo dev`
/// keeps on a disk too, and built
/// for `target` when there is one.
pub(crate) fn files(s3: bool, target: Option<&str>) -> Vec<(&'static str, String)> {
    let mut files: Vec<(&str, String)> = FILES
        .iter()
        .map(|(path, text)| (*path, (*text).to_string()))
        .collect();
    let app = &mut files[0].1;
    let mut config = String::from("    site: Url\n");
    if s3 {
        *app = app.replacen(
            "            driver: Driver.disk\n            path: \"/var/lib/gallery/pictures\"\n",
            "            driver: Driver.s3\n            host: config.s3_host\n            region: \"auto\"\n            bucket: \"pictures\"\n            credential: {\n                key_id: config.s3_key_id\n                secret: config.s3_secret\n            }\n",
            1,
        );
        config.push_str("    s3_host: Text\n    s3_key_id: Text\n    s3_secret: Text {\n        secret: true\n    }\n");
    }
    if let Some(target) = target {
        // A built one signs nobody in, and says where it is itself.
        *app = app
            .replacen("use gallery/entities { Friend }\n\n", "", 1)
            .replacen(
                "application {\n",
                "application {\n    site: {\n        origin: config.site\n    }\n",
                1,
            );
        let end = app.find("\nprincipal {").expect("who signs in");
        app.truncate(end);
        let (limits, counted) = match target {
            "wasm" => (
                "        limits: {\n            driver: Driver.cloudflare_rate_limits\n            namespace: 1001\n        }\n",
                "    rate_limits: {\n        store: limits\n    }\n",
            ),
            _ => ("", ""),
        };
        *app = app.replacen(
            "    connections: {\n",
            &format!("    connections: {{\n{limits}        main: {{\n            driver: Driver.postgres\n            url: config.database_url\n        }}\n"),
            1,
        );
        *app = app.replacen(
            "    apis: {\n",
            &format!("{counted}    deployables: {{\n        gallery: {{\n            serves: [main]\n            target: Target.{target}\n        }}\n    }}\n    apis: {{\n"),
            1,
        );
        config.insert_str(0, "    database_url: PostgresUrl\n");
    }
    files.push(("config.jadpo", format!("config {{\n{config}}}\n")));
    if target.is_some() {
        files.retain(|(path, _)| {
            ![
                "authentication.jadpo",
                "domains/gallery/types/handle.jadpo",
                "domains/gallery/entities/friend.jadpo",
            ]
            .contains(path)
        });
        files.push((
            "shared/translations/en_gb.jadpo",
            "translations {\n    site: \"The gallery\"\n}\n".into(),
        ));
    }
    files.push((
        "domains/gallery/pages/come_in.jadpo",
        "use gallery/types { PrintView }\n\n/// Where it is.\npage ComeIn {\n    path: /welcome\n    picture: \"door.png\"\n    sections: {\n        newest: {\n            load: GET /api/prints\n            each: {\n                price: PrintView.price\n            }\n        }\n    }\n}\n"
            .into(),
    ));
    files.push((
        "domains/gallery/pictures/door.png",
        crate::drawn_kept::png(200, 100),
    ));
    files.push((
        "domains/gallery/pages/see_hours.jadpo",
        "/// When it opens.\npage SeeHours {\n    path: /hours\n    picture: \"clock.svg\"\n}\n"
            .into(),
    ));
    files.push((
        "domains/gallery/pages/see_drawn.jadpo",
        "/// Every print, under a drawing.\npage SeeDrawn {\n    path: /drawn\n    load: GET /api/prints\n    picture: \"clock.svg\"\n}\n".into(),
    ));
    files.push((
        "domains/gallery/pictures/clock.svg",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"80\" height=\"80\"><circle cx=\"40\" cy=\"40\" r=\"30\"/></svg>\n".into(),
    ));
    files.push((".env.local", format!("SITE={SITE}\n")));
    files
}

/// What a store on S3 is reached with, at `host`.
pub(crate) fn settings(host: &str) -> [(&'static str, &str); 4] {
    [
        ("SITE", SITE),
        ("S3_HOST", host),
        ("S3_KEY_ID", KEY_ID),
        ("S3_SECRET", SECRET),
    ]
}

/// Where the gallery says it is, which is never where a test asks for it.
pub(crate) const SITE: &str = "https://gallery.example";
pub(crate) const BUCKET: &str = "pictures";
pub(crate) const KEY_ID: &str = "gallery-key";
pub(crate) const SECRET: &str = "gallery-secret";

/// Hangs a print and opens every page that shows its picture. `site` is
/// that of the store its picture is kept in, when that has its own, and
/// `origin` where its forms are sent from.
pub(crate) fn each_page_shows_its_picture(
    send: Send<'_>,
    sql: &dyn Fn(&str),
    site: Option<&str>,
    origin: &str,
) {
    let (status, _, hung) = send(
        "POST",
        "/api/prints",
        &[("content-type", "application/json")],
        r#"{"title":"Kelp & <b>tide</b>","artist":"Una","price":{"amount":4000,"currency":"GBP"},"picture":"aGVsbG8="}"#,
    );
    assert_eq!(status, 204, "{hung}");
    let (_, _, all) = send("GET", "/api/prints", &[], "");
    let all: serde_json::Value = serde_json::from_str(&all).expect("JSON");
    let id = all[0]["id"].as_str().expect("its id").to_string();
    // One with no picture.
    sql(&format!(
        "INSERT INTO print (id, title, artist, price_amount, price_currency, picture, stage)
         SELECT '{BARE}', 'Bare', artist, price_amount, price_currency, NULL, stage FROM print;"
    ));
    let get = |path: &str| {
        let (status, head, html) = send("GET", path, &[], "");
        assert_eq!(status, 200, "{path}: {html}");
        // Its browser may load a picture from the store, and nowhere else.
        let let_in = match site {
            Some(site) => format!("img-src 'self' {site};"),
            None => "img-src 'self';".to_string(),
        };
        assert!(head.contains(&let_in), "{path}: {head}");
        html
    };
    for (path, empty) in [
        ("/prints".to_string(), 1),
        ("/wall".to_string(), 1),
        (format!("/sales/{id}"), 0),
    ] {
        let html = get(&path);
        let found = pictures(&html);
        assert_eq!(found.len(), 1, "{html}");
        let (src, alt) = &found[0];
        assert_eq!(alt, "The print Kelp & &lt;b&gt;tide&lt;/b&gt;", "{html}");
        assert_eq!(html.matches("<span class=\"photo\"></span>").count(), empty);
        if let Some(site) = site {
            assert!(src.starts_with(&format!("{site}/{BUCKET}/")), "{src}");
            continue;
        }
        // What the link opens is the picture itself.
        assert!(src.starts_with("/files/pictures/"), "{src}");
        let (status, head, file) = send("GET", src, &[], "");
        assert_eq!((status, file.as_str()), (200, "hello"));
        assert!(head.contains("image/png"), "{head}");
    }
    // A file that `show:` names is a link to it, with how big it is.
    let html = get(&format!("/prints/{id}"));
    let (_, file) = html
        .split_once("<dt>The file</dt><dd><a class=\"attached\" href=\"")
        .unwrap_or_else(|| panic!("no file: {html}"));
    let (src, rest) = file.split_once("\">").expect("its name");
    assert!(src.contains("/pictures/"), "{src}");
    assert!(
        rest.contains("</a> <small>1&nbsp;KB</small></dd>"),
        "{rest}"
    );
    // Its record with none says nothing of one.
    let bare = get(&format!("/prints/{BARE}"));
    assert!(!bare.contains("The file"), "{bare}");
    // A component of the app's own draws one by the same link.
    let html = get("/covers");
    let found = pictures(&html);
    assert_eq!(found.len(), 1, "{html}");
    let (src, alt) = &found[0];
    assert_eq!(alt, "Kelp & &lt;b&gt;tide&lt;/b&gt;", "{html}");
    let link = src.replace('&', "&amp;");
    assert!(html.contains(&format!("<a href=\"{link}\">")), "{html}");
    assert!(html.contains("</a> 5</li>"), "{html}");
    assert!(html.contains("<li>Bare</li>"), "{html}");
    match site {
        Some(site) => assert!(src.starts_with(&format!("{site}/{BUCKET}/")), "{src}"),
        None => assert_eq!(send("GET", src, &[], "").2, "hello"),
    }
    // So does one that draws a form's question, beside Jadpo's choices.
    let html = get("/sales");
    let found = pictures(&html);
    assert_eq!(found.len(), 1, "{html}");
    assert!(html.contains("data-asks hidden><ul>"), "{html}");
    assert_eq!(html.matches("type=\"radio\"").count(), 2, "{html}");
    match site {
        Some(site) => assert!(
            found[0].0.starts_with(&format!("{site}/{BUCKET}/")),
            "{html}"
        ),
        None => assert_eq!(send("GET", &found[0].0, &[], "").2, "hello"),
    }
    // A page about one, whose choices have pictures too, and stay laid out.
    // Its own picture is there twice: shown, and set aside for when no
    // choice's takes its place.
    let page = format!("/prints/{id}");
    let html = get(&page);
    let found = pictures(&html);
    assert_eq!(found.len(), 3, "{html}");
    assert!(found[0].1.ends_with(", a print by Una"), "{html}");
    assert!(
        html.contains("<div data-follows=\"print_id\"><img "),
        "{html}"
    );
    assert!(html.contains("/_jadpo/page-"), "{html}");
    assert_eq!(html.matches("type=\"radio\"").count(), 2, "{html}");
    // Its choices are named by an enum, as the language files call it.
    assert_eq!(html.matches("on the wall").count(), 2, "{html}");
    assert!(get("/prints").contains("By Una, on the wall"));
    // With no script, what someone has chosen is shown once it is sent, here
    // without a name.
    let chosen = |page: &str, id: &str| {
        let mut fields = filled(&get(page));
        fields.retain(|(name, _)| name != "print_id" && name != "_press");
        fields.push(("print_id".into(), id.into()));
        fields.push(("_press".into(), ".visit".into()));
        let body: Vec<String> = fields
            .iter()
            .map(|(name, value)| format!("{name}={}", escaped(value)))
            .collect();
        let headers = [
            ("content-type", "application/x-www-form-urlencoded"),
            ("origin", origin),
        ];
        let (status, _, html) = send("POST", page, &headers, &body.join("&"));
        assert_eq!(status, 422, "{html}");
        pictures(&html)
    };
    let bare = format!("/prints/{BARE}");
    let own = "Bare, a print by Una";
    assert!(chosen(&page, &id)[0].1.starts_with("The print Kelp"));
    // One with no picture leaves the page its own.
    assert!(chosen(&page, BARE)[0].1.ends_with(", a print by Una"));
    // A page with none of its own shows the one chosen.
    let html = get(&bare);
    assert!(
        html.contains("<div data-follows=\"print_id\"><template></template></div>"),
        "{html}"
    );
    let found = chosen(&bare, &id);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found[0].1.starts_with("The print Kelp"), "{found:?}");
    assert!(!found.iter().any(|(_, alt)| alt == own), "{found:?}");
    a_print_among_others(&get(&format!("/sets/{id}")));
    // One with no picture of its own has only the other's to show.
    let html = get(&format!("/sets/{BARE}"));
    assert!(html.contains("<div id=\"photo-1\"><div data-follows=\"print_id\"><template></template></div></div><div id=\"photo-2\"><img "), "{html}");
    // What each costs is under its name in a list.
    let html = get("/prints");
    assert_eq!(html.matches("<p class=\"cost\">£40.00</p>").count(), 2);
    // Nothing is said of a picture there isn't, on its own page.
    let html = get(&format!("/sales/{BARE}"));
    assert!(!html.contains("class=\"photo\""), "{html}");
    a_card_shows_the_picture(send, &id, site);
}

/// The picture on a card of a page, such as a message shows of a link to it,
/// is at an address that lasts, and each time leads to a link made then.
fn a_card_shows_the_picture(send: Send<'_>, id: &str, site: Option<&str>) {
    let get = |path: &str| send("GET", path, &[], "");
    let lasting = format!("/_jadpo/photo/prints/{id}");
    let (_, _, html) = get(&format!("/prints/{id}"));
    assert!(
        html.contains(&format!(
            "<meta property=\"og:image\" content=\"{SITE}{lasting}\"><meta property=\"og:image:alt\" content=\"Kelp &amp; &lt;b&gt;tide&lt;/b&gt;, a print by Una\">"
        )),
        "{html}"
    );
    let (status, head, body) = get(&lasting);
    assert_eq!((status, body.as_str()), (302, ""), "{head}");
    let head = head.to_string();
    let line = |name: &str| {
        let found = head.lines().find_map(|line| {
            let (held, value) = line.split_once(':')?;
            held.trim().eq_ignore_ascii_case(name).then(|| value.trim())
        });
        found.unwrap_or_default().to_string()
    };
    assert_eq!(line("cache-control"), "no-store", "{head}");
    let link = line("location");
    match site {
        Some(site) => assert!(link.starts_with(&format!("{site}/{BUCKET}/")), "{link}"),
        None => assert_eq!(get(&link).2, "hello"),
    }
    // Neither a print with no picture, nor one that isn't there, nor a page
    // about one person's own, nor one that shows no record, has one.
    let gone = "00000000-0000-4000-8000-0000000000f9";
    for (page, shown) in [
        (format!("/prints/{BARE}"), 200),
        (format!("/sales/{id}"), 200),
        ("/prints".to_string(), 200),
        (format!("/prints/{gone}"), 404),
    ] {
        let (status, _, html) = get(&page);
        assert_eq!(status, shown, "{page}: {html}");
        assert!(!html.contains("og:image"), "{page}: {html}");
        let (status, head, _) = get(&format!("/_jadpo/photo{page}"));
        assert_eq!(status, 404, "{page}: {head}");
        assert!(!head.to_lowercase().contains("location:"), "{head}");
    }
    // A page of words has its own picture, which is always at one address.
    let (_, _, html) = get("/welcome");
    let start = format!("<meta property=\"og:image\" content=\"{SITE}/_jadpo/door-");
    let (_, rest) = html.split_once(&start).expect("its picture");
    assert!(
        rest.contains(".png\"><meta property=\"og:image:alt\" content=\"The &quot;front&quot; door\"><meta name=\"twitter:card\" content=\"summary_large_image\"><meta property=\"og:image:width\" content=\"200\"><meta property=\"og:image:height\" content=\"100\">"),
        "{html}"
    );
    // Nothing that shows a card draws an SVG, so a page with one has none, and
    // is the same page.
    for (page, title) in [("/hours", "When to come"), ("/drawn", "All of them")] {
        let (status, _, html) = get(page);
        assert_eq!(status, 200, "{page}: {html}");
        assert!(html.contains(&format!("<h1>{title}</h1>")), "{html}");
        assert!(html.contains("src=\"/_jadpo/clock-"), "{html}");
        assert!(!html.contains("og:image"), "{page}: {html}");
    }
    // Its section says what each record costs.
    assert!(
        html.contains("<section class=\"picked\"><h2>Just hung</h2>")
            && html.contains("<p class=\"cost\">£40.00</p>"),
        "{html}"
    );
    let nothing = send("POST", &lasting, &[("origin", SITE)], "");
    assert_eq!(nothing.0, 404, "{}", nothing.2);
}

/// Several pictures to move through, what it costs and used to, and choices
/// with short names as small buttons.
fn a_print_among_others(html: &str) {
    // Its own is first, then each other that has one, and again smaller.
    let alts: Vec<String> = pictures(html).into_iter().map(|(_, alt)| alt).collect();
    let (own, other) = (
        "Kelp & &lt;b&gt;tide&lt;/b&gt;, on its own",
        "Kelp & &lt;b&gt;tide&lt;/b&gt;, by Una",
    );
    // The first is there twice each time, once set aside for the script.
    assert_eq!(alts[..6], [own, own, other, own, own, other], "{html}");
    assert!(html.contains("<li><a href=\"#photo-2\"><img "), "{html}");
    assert!(!html.contains("photo-3"), "{html}");
    assert!(
        html.contains(
            "</h1><p class=\"cost\">£40.00 <s>Was £80.00</s></p><p>With all the others.</p>"
        ),
        "{html}"
    );
    assert!(html.contains("<div class=\"choices brief\">"), "{html}");
}

#[test]
fn jadpo_dev_shows_a_picture() {
    if !jadpo_test::live() {
        return;
    }
    let name = "photos";
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&root);
    crate::sockets::write_at(&root, &files(false, None));
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        Jadpo::default().dated().succeeds(&root, args);
    }
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server.create_database(name).expect("a database");
    crate::deployable::apply(&url, &crate::deployable::migrations(&root));
    let dev = crate::http::Dev::start_on(&root, &url);
    let send: Send<'_> = &|method, path, headers, body| {
        let reply = dev.send(method, path, headers, body);
        (reply.status, reply.head(), reply.body().to_string())
    };
    each_page_shows_its_picture(
        send,
        &|sql| crate::drawn_people::changed(&url, sql),
        None,
        SITE,
    );
    pictures_leave_a_visitor_their_requests(send);
    crate::page_quality::hold();
}

/// Pictures load with their page, so they aren't counted among the requests
/// an address may make in a minute; a link that opens nothing is.
fn pictures_leave_a_visitor_their_requests(send: Send<'_>) {
    let (_, _, html) = send("GET", "/prints", &[], "");
    let (src, _) = pictures(&html).remove(0);
    let status = |path: &str| send("GET", path, &[], "").0;
    let most = jadpo_std::http::ADDRESS_LIMIT.requests;
    assert!((0..=most).all(|_| status(&src) == 200));
    assert_eq!(status("/prints"), 200);
    let broken = format!("{src}x");
    let last = (0..=most).fold(0, |_, _| status(&broken));
    assert_eq!(last, 429);
    assert_eq!((status("/prints"), status(&src)), (429, 200));
}
