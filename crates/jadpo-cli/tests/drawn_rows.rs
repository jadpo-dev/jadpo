//! Buttons in a list's rows, and the list a page's own record holds (area
//! 22, "General pages"; chunk PG9), pressed as a browser with no script
//! does. The routes here read no store.

use std::path::Path;

use crate::drawn_forms::{at, filled, has, posted};
use crate::served_openapi::{get_with, project};

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        "application {\n    apis: {\n        main: {\n            prefix: /api\n        }\n    }\n}\n\nlocales {\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}\n",
    ),
    (
        "domains/travel/entities/trip.jadpo",
        "/// Somewhere to go.\nentity Trip {\n    id: Uuid\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/travel/entities/belonging.jadpo",
        "/// Something to take.\nentity Belonging {\n    id: Uuid\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/travel/failures/too_heavy.jadpo",
        "/// It can't be carried.\ntype TooHeavy = Failure {\n    kind: FailureKind.conflict\n}\n",
    ),
    (
        "domains/travel/types/belonging_view.jadpo",
        "use travel/entities { Belonging }\n\n/// Something to take.\ntype BelongingView = Output {\n    id: Belonging.id\n    name: Text\n    dry: Bool\n}\n",
    ),
    (
        "domains/travel/types/trip_view.jadpo",
        "use travel/entities { Trip }\nuse travel/types { BelongingView }\n\n/// A trip, and what goes on it.\ntype TripView = Output {\n    id: Trip.id\n    place: Text\n    belongings: List<BelongingView>\n}\n",
    ),
    (
        "domains/travel/types/pack_input.jadpo",
        "/// Where it goes.\ntype PackInput = Input {\n    bag: Text {\n        min_length: 1\n        max_length: 20\n    }\n}\n",
    ),
    (
        "domains/travel/actions/show_trip.jadpo",
        r#"use travel/entities { Belonging, Trip }
use travel/types { BelongingView, TripView }

/// One trip.
action show_trip(trip_id: Trip.id) -> TripView {
    return TripView {
        id: trip_id
        place: "Skye"
        belongings: [
            BelongingView {
                id: Belonging.id(Uuid("00000000-0000-4000-8000-0000000000a1"))
                name: "Tent <big>"
                dry: true
            },
            BelongingView {
                id: Belonging.id(Uuid("00000000-0000-4000-8000-0000000000a2"))
                name: "Boots"
                dry: false
            },
            BelongingView {
                id: Belonging.id(Uuid("00000000-0000-4000-8000-0000000000a3"))
                name: "Anvil"
                dry: true
            }
        ]
    }
}
"#,
    ),
    (
        "domains/travel/actions/pack.jadpo",
        r#"use travel/entities { Belonging, Trip }
use travel/failures { TooHeavy }
use travel/types { PackInput }

/// Puts something in a bag.
action pack(trip_id: Trip.id, belonging_id: Belonging.id, input: PackInput) fails TooHeavy -> Unit {
    if (belonging_id == Belonging.id(Uuid("00000000-0000-4000-8000-0000000000a3"))) {
        reject TooHeavy
    }
}
"#,
    ),
    (
        "domains/travel/routes/api_trips.jadpo",
        r"use travel/actions { pack, show_trip }
use travel/entities { Belonging, Trip }
use travel/types { PackInput, TripView }

/// Trips.
routes ApiTrips {
    prefix: /api/trips

    /// One trip.
    GET /{trip_id: Trip.id} {
        authentication: RouteAuthentication.none
        output: TripView
        run: show_trip(trip_id)
    }

    /// Packs something.
    POST /{trip_id: Trip.id}/belongings/{belonging_id: Belonging.id}/pack {
        authentication: RouteAuthentication.none
        input: PackInput
        status: SuccessStatus.no_content
        run: pack(trip_id, belonging_id, input)
    }
}
",
    ),
    (
        "domains/travel/pages/pack_for_trip.jadpo",
        r"use travel/types { BelongingView, TripView }

/// What to take on a trip.
page PackForTrip {
    path: /trips/{trip_id}
    load: GET /api/trips/{trip_id}
    rows: TripView.belongings
    each: {
        actions: {
            pack: {
                on_press: POST /api/trips/{trip_id}/belongings/{belonging_id}/pack
                fields: [bag]
                needs: BelongingView.dry
            }
        }
    }
}
",
    ),
    (
        "domains/travel/translations/en_gb.jadpo",
        r#"translations {
    pack_for_trip: "Packing for {place}" {
        each: "{name}" {
            actions: {
                pack: "Pack {name}" {
                    needs: "Dry it first."
                    fields: {
                        bag: "Which bag"
                    }
                }
            }
        }
        none: "Nothing to take."
    }
    too_heavy: "That's too heavy to carry."
}
"#,
    ),
    (
        "policy.jadpo",
        "use travel\n\npolicy {\n    actions: {\n        travel.pack: [Access.public]\n        travel.show_trip: [Access.public]\n    }\n}\n",
    ),
];

const TRIP: &str = "/trips/00000000-0000-4000-8000-0000000000b1";

/// The row of `html` about `name`.
fn row<'h>(html: &'h str, name: &str) -> &'h str {
    let (_, rows) = html.split_once("<ul class=\"rows\">").expect("rows");
    rows.split("<li>")
        .find(|row| row.contains(&format!(">{name}</span>")))
        .unwrap_or_else(|| panic!("no row {name}: {html}"))
}

/// Presses the only button of `row`, as a browser does.
fn press(root: &Path, row: &str, bag: &str) -> jadpo_runtime::http::Response {
    let mut fields = filled(row);
    fields.retain(|(name, _)| name != "bag");
    fields.push(("bag".to_string(), bag.to_string()));
    fields.push(("_press".to_string(), "each.pack".to_string()));
    posted(root, TRIP, &fields)
}

#[test]
fn a_rows_button_acts_on_that_row() {
    let (_dir, root) = project(FILES);
    let title = "Packing for Skye";
    let html = at(
        &get_with(&root, TRIP, &[("host", "spokes.test")]),
        200,
        title,
    );
    let tent = row(&html, "Tent &lt;big&gt;");
    has(
        tent,
        &[
            ">Pack Tent &lt;big&gt;</button>",
            "name=\"_row.belonging_id\" value=\"00000000-0000-4000-8000-0000000000a1\"",
            "value=\"each.pack\"",
            // Every row's button says "Pack", so each says which row is its.
            "aria-describedby=\"row-0\">Pack",
            " id=\"row-0\">Tent",
        ],
    );
    // What a row's button waits for is that row's own.
    assert!(!tent.contains("Dry it first."), "{tent}");
    has(row(&html, "Boots"), &["Dry it first.", " disabled"]);
    // No two of them share an id, or the key that makes twice once.
    let every = |start: &str| {
        let mut found: Vec<&str> = html
            .split(start)
            .skip(1)
            .filter_map(|rest| rest.split('"').next())
            .collect();
        let count = found.len();
        found.sort_unstable();
        found.dedup();
        (count, found.len())
    };
    for start in [" id=\"", "name=\"_key\" value=\""] {
        let (count, kept) = every(start);
        assert!(count >= 2 && count == kept, "{start}: {html}");
    }

    let sent = press(&root, tent, "red");
    assert_eq!(sent.status, 303, "{}", String::from_utf8_lossy(&sent.body));
    let to = sent.headers.iter().find(|(name, _)| name == "location");
    assert_eq!(to.map(|(_, to)| to.as_str()), Some(TRIP));

    // A mistake is said in the row it is about, and nowhere else.
    let wrong = at(&press(&root, tent, ""), 422, title);
    has(row(&wrong, "Tent &lt;big&gt;"), &["class=\"wrong\""]);
    assert!(!row(&wrong, "Anvil").contains("class=\"wrong\""), "{wrong}");

    // What the route refuses is said above, and what was typed is kept in
    // its own row.
    let anvil = row(&html, "Anvil");
    let refused = at(&press(&root, anvil, "blue"), 409, title);
    assert!(refused.contains("too heavy to carry."), "{refused}");
    has(row(&refused, "Anvil"), &["value=\"blue\""]);
    assert!(!row(&refused, "Tent &lt;big&gt;").contains("value=\"blue\""));

    // A row that says nothing, or tries to name another route, is no row.
    for id in ["", "..", "../../x"] {
        let fields = [
            ("_press".to_string(), "each.pack".to_string()),
            ("_row.belonging_id".to_string(), id.to_string()),
            ("bag".to_string(), "red".to_string()),
        ];
        let sent = posted(&root, TRIP, &fields);
        assert!((400..500).contains(&sent.status), "{id}: {}", sent.status);
    }
    let sent = posted(
        &root,
        TRIP,
        &[("_press".to_string(), "each.pack".to_string())],
    );
    assert_eq!(sent.status, 400);
    crate::page_quality::hold();
}

/// What a button makes of its row is drawn ahead, in a list and in a table.
#[test]
fn what_a_row_will_be_is_drawn_ahead() {
    let changes = [
        (", input: PackInput)", ")"),
        ("use travel/types { PackInput }\n", ""),
        ("        input: PackInput\n", ""),
        ("{ PackInput, TripView }", "{ TripView }"),
        (
            "run: pack(trip_id, belonging_id, input)",
            "run: pack(trip_id, belonging_id)",
        ),
        ("fields: [bag]", "show_at_once: { dry: false }"),
        (
            "\n                    fields: {\n                        bag: \"Which bag\"\n                    }",
            "",
        ),
    ];
    let table = [
        (
            "    each: {\n        actions",
            "    each: {\n        show: [dry, name]\n        actions",
        ),
        (
            "each: \"{name}\" {\n",
            "each: \"{name}\" {\n            show: {\n                dry: \"Dry\"\n                name: \"Name\"\n            }\n",
        ),
    ];
    for (more, starts, says) in [
        (&[][..], "<li><span id=\"row-0\"", "Dry it first."),
        (&table[..], "<tr role=\"row\"", ">No</td>"),
    ] {
        let mut texts: Vec<(&str, String)> = FILES
            .iter()
            .filter(|(path, _)| !path.ends_with("pack_input.jadpo"))
            .map(|(path, text)| (*path, (*text).to_string()))
            .collect();
        for (from, to) in changes.iter().chain(more) {
            for (_, text) in &mut texts {
                *text = text.replace(from, to);
            }
        }
        let files: Vec<(&str, &str)> = texts
            .iter()
            .map(|(path, text)| (*path, text.as_str()))
            .collect();
        let (_dir, root) = project(&files);
        let sent = get_with(&root, TRIP, &[("host", "spokes.test")]);
        let html = at(&sent, 200, "Packing for Skye");
        // The boots aren't dry, so packing them isn't drawn.
        assert_eq!(
            html.matches("<template data-then=\"each.pack\">").count(),
            2
        );
        let (_, then) = html
            .split_once("<template data-then=\"each.pack\">")
            .expect("one");
        let (then, _) = then.split_once("</template>").expect("its end");
        assert!(then.starts_with(starts), "{then}");
        has(then, &["Tent &lt;big&gt;", says]);
        assert!(!then.contains("Anvil"), "{then}");
    }
    crate::page_quality::hold();
}
