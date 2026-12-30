//! What a button's choices depend on, in the checker (area 22, "Choices
//! that depend on an earlier answer"): the page's own address, and what the
//! button asks for before them.

use jadpo_db::Layout;

use crate::support;

const PAGE: &str = "use coats/types { CutView, DyeView }

/// A coat to choose.
page ChooseCoat {
    path: /coats/{coat_id}
    load: GET /api/shelf/{coat_id}
    actions: {
        add: {
            on_press: POST /api/shelf/lines
            fields: {
                dye_id: {
                    from: GET /api/shelf/{coat_id}/dyes
                    name: DyeView.name
                }
                cut_id: {
                    from: GET /api/shelf/{coat_id}/dyes/{dye_id}/cuts
                    name: CutView.name
                }
            }
        }
    }
}
";

const FILES: [(&str, &str); 12] = [
    (
        "app.jadpo",
        "application {\n    apis: {\n        main: {\n            prefix: /api\n        }\n    }\n}\n\nlocales {\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}\n",
    ),
    (
        "domains/coats/entities/coat.jadpo",
        "/// A coat.\nentity Coat {\n    id: Uuid\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/coats/entities/dye.jadpo",
        "/// A colour.\nentity Dye {\n    id: Uuid\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/coats/entities/cut.jadpo",
        "/// A size.\nentity Cut {\n    id: Uuid\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/coats/types/coat_view.jadpo",
        "use coats/entities { Coat }\n\n/// A coat.\ntype CoatView = Output {\n    id: Coat.id\n    name: Text\n}\n",
    ),
    (
        "domains/coats/types/dye_view.jadpo",
        "use coats/entities { Dye }\n\n/// A colour to choose.\ntype DyeView = Output {\n    id: Dye.id\n    name: Text\n}\n",
    ),
    (
        "domains/coats/types/cut_view.jadpo",
        "use coats/entities { Cut }\n\n/// A size to choose.\ntype CutView = Output {\n    id: Cut.id\n    name: Text\n}\n",
    ),
    (
        "domains/coats/types/line_input.jadpo",
        "use coats/entities { Cut, Dye }\n\n/// What someone wants.\ntype LineInput = Input {\n    dye_id: Dye.id\n    cut_id: Cut.id\n}\n",
    ),
    (
        "domains/coats/routes/api_shelf.jadpo",
        "use coats/actions { add_coat, list_cuts, list_dyes, show_coat }
use coats/entities { Coat, Dye }
use coats/types { CoatView, CutView, DyeView, LineInput }

/// Coats.
routes ApiShelf {
    prefix: /api/shelf

    /// One coat.
    GET /{coat_id: Coat.id} {
        authentication: RouteAuthentication.none
        output: CoatView
        run: show_coat(coat_id)
    }

    /// Its colours.
    GET /{coat_id: Coat.id}/dyes {
        authentication: RouteAuthentication.none
        output: List<DyeView>
        run: list_dyes(coat_id)
    }

    /// Its sizes in one of them.
    GET /{coat_id: Coat.id}/dyes/{dye_id: Dye.id}/cuts {
        authentication: RouteAuthentication.none
        output: List<CutView>
        run: list_cuts(coat_id, dye_id)
    }

    /// Puts one aside.
    POST /lines {
        authentication: RouteAuthentication.none
        input: LineInput
        status: SuccessStatus.no_content
        run: add_coat(input)
    }
}
",
    ),
    (
        "domains/coats/translations/en_gb.jadpo",
        "translations {
    choose_coat: \"{name}\" {
        actions: {
            add: \"Add it\" {
                fields: {
                    dye_id: \"Colour\" {
                        none: \"No colours today.\"
                    }
                    cut_id: \"Size\" {
                        none: \"Nothing in that colour.\"
                    }
                }
            }
        }
    }
}
",
    ),
    (
        "policy.jadpo",
        "use coats\n\npolicy {\n    actions: {\n        coats.add_coat: [Access.public]\n        coats.list_cuts: [Access.public]\n        coats.list_dyes: [Access.public]\n        coats.show_coat: [Access.public]\n    }\n}\n",
    ),
    ("domains/coats/pages/choose_coat.jadpo", PAGE),
];

const ACTIONS: [(&str, &str); 4] = [
    (
        "domains/coats/actions/show_coat.jadpo",
        "use coats/entities { Coat }\nuse coats/types { CoatView }\n\n/// One coat.\naction show_coat(coat_id: Coat.id) -> CoatView {\n    return CoatView {\n        id: coat_id\n        name: \"Harbour coat\"\n    }\n}\n",
    ),
    (
        "domains/coats/actions/list_dyes.jadpo",
        "use coats/entities { Coat }\nuse coats/types { DyeView }\n\n/// Its colours.\naction list_dyes(coat_id: Coat.id) -> List<DyeView> {\n    return []\n}\n",
    ),
    (
        "domains/coats/actions/list_cuts.jadpo",
        "use coats/entities { Coat, Dye }\nuse coats/types { CutView }\n\n/// Its sizes.\naction list_cuts(coat_id: Coat.id, dye_id: Dye.id) -> List<CutView> {\n    return []\n}\n",
    ),
    (
        "domains/coats/actions/add_coat.jadpo",
        "use coats/types { LineInput }\n\n/// Puts one aside.\naction add_coat(input: LineInput) -> Unit {}\n",
    ),
];

/// What is wrong with the app once each of `changes` is made to it.
fn problems(changes: &[(&str, &str)]) -> Vec<String> {
    problems_with(changes, &[])
}

/// The same with the files in `more` beside its own.
fn problems_with(changes: &[(&str, &str)], more: &[(&str, &str)]) -> Vec<String> {
    let mut left = changes.to_vec();
    let files: Vec<(String, String)> = FILES
        .iter()
        .chain(&ACTIONS)
        .chain(more)
        .map(|(path, text)| {
            let mut text = (*text).to_string();
            left.retain(|(from, to)| {
                let here = text.matches(from).count() == 1;
                if here {
                    text = text.replace(from, to);
                }
                !here
            });
            // What becomes a query is where queries are.
            let path = match text.contains("\nquery ") {
                true => path.replace("/actions/", "/queries/"),
                false => (*path).to_string(),
            };
            (path, text)
        })
        .collect();
    assert!(left.is_empty(), "{left:?}");
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    let mut found = support::problems(Layout::Project, &files);
    found.retain(|line| !line.contains("jadpo_record` is missing"));
    found
}

const DYE: &str = "                dye_id: {
                    from: GET /api/shelf/{coat_id}/dyes
                    name: DyeView.name
                }
";
const CUT: &str = "                cut_id: {
                    from: GET /api/shelf/{coat_id}/dyes/{dye_id}/cuts
                    name: CutView.name
                }
";

#[test]
fn a_choice_depends_on_the_address_and_on_an_earlier_answer() {
    assert_eq!(problems(&[]), Vec::<String>::new());
}

#[test]
fn a_choice_depends_on_nothing_asked_later() {
    let turned = PAGE.replace(&format!("{DYE}{CUT}"), &format!("{CUT}{DYE}"));
    assert_eq!(
        problems(&[(PAGE, &turned)]),
        [
            "domains/coats/pages/choose_coat.jadpo journey.route_invalid: Nothing gives `from:` its `{dye_id}`"
        ]
    );
}

#[test]
fn an_answer_that_may_be_missing_gives_nothing() {
    assert_eq!(
        problems(&[(
            "    dye_id: Dye.id\n    cut_id",
            "    dye_id: Dye.id {\n        optional: true\n    }\n    cut_id",
        )]),
        [
            "domains/coats/pages/choose_coat.jadpo journey.route_invalid: Nothing gives `from:` its `{dye_id}`"
        ]
    );
}

#[test]
fn a_choice_starts_as_the_first_there_is() {
    let dye = "                    name: DyeView.name\n";
    let first = format!("{dye}                    starts_as: Choice.first\n");
    assert_eq!(problems(&[(dye, &first)]), Vec::<String>::new());

    let invalid = "domains/coats/pages/choose_coat.jadpo journey.form_invalid: ";
    // Its list waits for another answer.
    let cut = "                    name: CutView.name\n";
    let changed = format!("{cut}                    starts_as: Choice.first\n");
    assert_eq!(
        problems(&[(cut, &changed)]),
        [format!(
            "{invalid}`cut_id` is asked only once `dye_id` is answered"
        )]
    );
    // It is typed, not chosen.
    let asked = format!(
        "{CUT}                count: {{\n                    starts_as: Choice.first\n                }}\n"
    );
    let found = problems(&[
        (
            "    cut_id: Cut.id\n",
            "    cut_id: Cut.id\n    count: Int\n",
        ),
        (CUT, &asked),
        (
            "                    cut_id: \"Size\" {",
            "                    count: \"How many\"\n                    cut_id: \"Size\" {",
        ),
    ]);
    assert_eq!(
        found,
        [format!("{invalid}`count` has no first choice to start as")]
    );
}

#[test]
fn an_answer_with_no_choices_is_asked_for_beside_one_that_has_them() {
    let count = "    cut_id: Cut.id\n";
    let asked = format!("{CUT}                count: {{}}\n");
    let changes = [
        (count, "    cut_id: Cut.id\n    count: Int\n"),
        (CUT, asked.as_str()),
        (
            "                    cut_id: \"Size\" {",
            "                    count: \"How many\"\n                    cut_id: \"Size\" {",
        ),
    ];
    assert_eq!(problems(&changes), Vec::<String>::new());
    // Anything in it would say what it is chosen from.
    let chosen = asked.replace(
        "count: {}",
        "count: {\n                    name: CutView.name\n                }",
    );
    let found = problems(&[changes[0], (CUT, &chosen), changes[2]]);
    assert!(
        found.contains(
            &"domains/coats/pages/choose_coat.jadpo journey.form_invalid: `count` isn't chosen from a list".to_string()
        ),
        "{found:?}"
    );
}

/// The coat and each colour with a picture, the page's own giving way to the
/// one of the colour that is chosen.
const PICTURED: [(&str, &str); 11] = [
    (
        "application {\n",
        "application {\n    connections: {\n        pictures: {\n            driver: Driver.disk\n            path: \"/var/lib/coats\"\n        }\n    }\n",
    ),
    (
        "entity Coat {\n    id: Uuid\n",
        "entity Coat {\n    id: Uuid\n    picture: File {\n        store: pictures\n        max_size: 5mb\n        types: [FileType.png]\n    }\n",
    ),
    (
        "entity Dye {\n    id: Uuid\n",
        "entity Dye {\n    id: Uuid\n    picture: File {\n        store: pictures\n        max_size: 5mb\n        types: [FileType.png]\n    }\n",
    ),
    (
        "type CoatView = Output {\n    id: Coat.id\n    name: Text\n",
        "type CoatView = Output {\n    pick: [Coat.id, Coat.picture]\n",
    ),
    (
        "type DyeView = Output {\n    id: Dye.id\n",
        "type DyeView = Output {\n    pick: [Dye.id, Dye.picture]\n",
    ),
    (
        "use coats/entities { Coat }\nuse coats/types { CoatView }\n\n/// One coat.\naction show_coat(coat_id: Coat.id) -> CoatView {\n    return CoatView {\n        id: coat_id\n        name: \"Harbour coat\"\n    }\n}\n",
        "use coats/entities { Coat, CoatNotFound }\nuse coats/types { CoatView }\n\n/// One coat.\nquery show_coat(coat_id: Coat.id) fails CoatNotFound -> CoatView {\n    from: Coat\n    where: Coat.id == coat_id\n    missing: CoatNotFound\n}\n",
    ),
    (
        "use coats/actions { add_coat, list_cuts, list_dyes, show_coat }\n",
        "use coats/actions { add_coat, list_cuts, list_dyes }\nuse coats/queries { show_coat }\n",
    ),
    ("        coats.show_coat: [Access.public]\n", ""),
    (
        "use coats/types { CutView, DyeView }\n\n/// A coat to choose.\npage ChooseCoat {\n",
        "use coats/types { CoatView, CutView, DyeView }\n\n/// A coat to choose.\npage ChooseCoat {\n    photo: CoatView.picture {\n        follows: dye_id\n    }\n",
    ),
    (
        "                    name: DyeView.name\n",
        "                    name: DyeView.name\n                    photo: DyeView.picture\n",
    ),
    (
        "    choose_coat: \"{name}\" {\n        actions: {\n            add: \"Add it\" {\n                fields: {\n                    dye_id: \"Colour\" {\n",
        "    coat_not_found: \"There is no such coat.\"\n    choose_coat: \"A coat\" {\n        photo: \"The coat\"\n        actions: {\n            add: \"Add it\" {\n                fields: {\n                    dye_id: \"Colour\" {\n                        photo: \"The coat in {name}\"\n",
    ),
];

#[test]
fn a_photo_follows_a_choice_that_has_pictures() {
    assert_eq!(problems(&PICTURED), Vec::<String>::new());
    for (follows, told) in [
        ("cut_id", "`cut_id` has no pictures to follow"),
        ("hue_id", "Nothing on the page asks for `hue_id`"),
        ("\"dye_id\"", "`follows:` doesn't name an answer"),
    ] {
        let changed = PICTURED.map(|(from, to)| {
            (
                from,
                to.replace("follows: dye_id", &format!("follows: {follows}")),
            )
        });
        let changed: Vec<(&str, &str)> = changed
            .iter()
            .map(|(from, to)| (*from, to.as_str()))
            .collect();
        assert_eq!(
            problems(&changed),
            [format!(
                "domains/coats/pages/choose_coat.jadpo page.part_invalid: {told}"
            )]
        );
    }
}

/// A list of every coat in every colour, whose rows open the coat in it.
const HUES: [(&str, &str); 3] = [
    (
        "domains/coats/types/hue_view.jadpo",
        "use coats/entities { Coat, Dye }\n\n/// A coat in one colour.\ntype HueView = Output {\n    id: Dye.id\n    coat_id: Coat.id\n    name: Text\n}\n",
    ),
    (
        "domains/coats/actions/list_hues.jadpo",
        "use coats/types { HueView }\n\n/// Every coat in every colour.\naction list_hues() -> List<HueView> {\n    return []\n}\n",
    ),
    (
        "domains/coats/pages/see_hues.jadpo",
        "/// Every coat in every colour.\npage SeeHues {\n    path: /hues\n    load: GET /api/shelf/every/hue\n    each: {\n        goes_to: /coats/{coat_id}\n        chosen: [dye_id]\n    }\n}\n",
    ),
];

const HUED: [(&str, &str); 5] = [
    (
        "use coats/actions { add_coat, list_cuts, list_dyes, show_coat }\n",
        "use coats/actions { add_coat, list_cuts, list_dyes, list_hues, show_coat }\n",
    ),
    (
        "use coats/types { CoatView, CutView, DyeView, LineInput }\n",
        "use coats/types { CoatView, CutView, DyeView, HueView, LineInput }\n",
    ),
    (
        "    /// One coat.\n    GET /{coat_id: Coat.id} {\n",
        "    /// Every coat in every colour.\n    GET /every/hue {\n        authentication: RouteAuthentication.none\n        output: List<HueView>\n        run: list_hues()\n    }\n\n    /// One coat.\n    GET /{coat_id: Coat.id} {\n",
    ),
    (
        "translations {\n    choose_coat",
        "translations {\n    see_hues: \"Colours\" {\n        each: \"{name}\"\n        none: \"None yet\"\n    }\n    choose_coat",
    ),
    (
        "        coats.list_dyes: [Access.public]\n",
        "        coats.list_dyes: [Access.public]\n        coats.list_hues: [Access.public]\n",
    ),
];

#[test]
fn a_row_opens_a_page_with_an_answer_chosen() {
    // By its `id`, and by a field of the question's own name.
    assert_eq!(problems_with(&HUED, &HUES), Vec::<String>::new());
    let named = (
        "    id: Dye.id\n    coat_id",
        "    dye_id: Dye.id\n    coat_id",
    );
    let mut changed = HUED.to_vec();
    changed.push(named);
    assert_eq!(problems_with(&changed, &HUES), Vec::<String>::new());

    // A row that points at the coat names it as the coat's own `id` does.
    let mut changed = HUED.to_vec();
    changed.extend([
        (
            "/// A colour.\nentity Dye {\n    id: Uuid\n",
            "use coats/entities { Coat }\n\n/// A colour.\nentity Dye {\n    id: Uuid\n    coat_id: Coat.id {\n        on_delete: OnDelete.cascade\n    }\n",
        ),
        (
            "use coats/entities { Coat, Dye }\n\n/// A coat in one colour.",
            "use coats/entities { Dye }\n\n/// A coat in one colour.",
        ),
        (
            "    id: Dye.id\n    coat_id: Coat.id\n",
            "    pick: [Dye.id, Dye.coat_id]\n",
        ),
    ]);
    assert_eq!(problems_with(&changed, &HUES), Vec::<String>::new());

    for (from, to, told) in [
        (
            "chosen: [dye_id]",
            "chosen: [cut_id]",
            "`id` isn't the `cut_id` that `/coats/{coat_id}` asks for",
        ),
        (
            "chosen: [dye_id]",
            "chosen: [hue_id]",
            "`/coats/{coat_id}` doesn't ask for `hue_id`",
        ),
        (
            "chosen: [dye_id]",
            "chosen: dye_id",
            "`chosen:` doesn't list what is chosen",
        ),
        (
            "        goes_to: /coats/{coat_id}\n",
            "",
            "`chosen:` is for a row that opens a page",
        ),
        (
            "    id: Dye.id\n    coat_id",
            "    hue: Dye.id\n    coat_id",
            "`HueView` doesn't say its `dye_id`",
        ),
    ] {
        let mut changed = HUED.to_vec();
        changed.push((from, to));
        assert_eq!(
            problems_with(&changed, &HUES),
            [format!(
                "domains/coats/pages/see_hues.jadpo page.link_invalid: {told}"
            )]
        );
    }
}

/// The coat's page with one link, worded `words`.
fn linked(link: &str, words: &str) -> Vec<String> {
    let page = format!(
        "    load: GET /api/shelf/{{coat_id}}\n    links: {{\n        same: {link}\n    }}\n"
    );
    let says = format!(
        "choose_coat: \"{{name}}\" {{\n        links: {{\n            same: \"{words}\"\n        }}\n"
    );
    problems(&[
        ("    load: GET /api/shelf/{coat_id}\n", &page),
        ("choose_coat: \"{name}\" {\n", &says),
    ])
}

#[test]
fn a_records_page_links_to_what_the_record_names() {
    // Its words may hold what the record does.
    let none = Vec::<String>::new();
    assert_eq!(linked("/coats/{coat_id}", "{name} again"), none);
    let chosen =
        "{\n            goes_to: /coats/{coat_id}\n            button: Button.secondary\n        }";
    assert_eq!(linked(chosen, "Again"), none);
    let page = "domains/coats/pages/choose_coat.jadpo page.link_invalid: ";
    for (link, told) in [
        (
            "/hats/{hat_id}",
            "No page of the app is at `/hats/{hat_id}`",
        ),
        (
            "{\n            goes_to: /coats/{coat_id}\n            chosen: [dye_id]\n        }",
            "`id` isn't the `dye_id` that `/coats/{coat_id}` asks for",
        ),
    ] {
        assert_eq!(linked(link, "Again"), [format!("{page}{told}")]);
    }
}
