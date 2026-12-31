//! Area 22's components, in the checker: a `component` in a domain's
//! `components/` folder, with its script and its template beside it.

use jadpo_db::Layout;

use crate::support;

const DECLARED: &str = "domains/errands/components/piles.jadpo";
const SCRIPT: &str = "domains/errands/components/piles.js";
const TEMPLATE: &str = "domains/errands/components/piles.html";

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        "application {\n    apis: {\n        main: {\n            prefix: /api\n        }\n    }\n}\n\nlocales {\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}\n",
    ),
    (
        "domains/errands/failures/pile_closed.jadpo",
        "/// The pile takes no more errands.\ntype PileClosed = Failure {\n    kind: FailureKind.conflict\n    message: \"That pile is closed.\"\n}\n",
    ),
    (
        "domains/errands/entities/pile.jadpo",
        "/// A pile of the board.\nentity Pile {\n    id: Uuid\n    title: Text\n    closed: Bool\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/errands/entities/errand.jadpo",
        "use errands/entities { Pile }\n\n/// Something to be done.\nentity Errand {\n    id: Uuid\n    pile_id: Pile.id {\n        on_delete: OnDelete.cascade\n    }\n    title: Text\n\n    policy: {\n        read: [Access.public]\n        update: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/errands/types/errand_view.jadpo",
        "use errands/entities { Errand }\n\n/// An errand, as the board shows it.\ntype ErrandView = Output {\n    pick: [Errand.id, Errand.title]\n}\n",
    ),
    (
        "domains/errands/types/pile_view.jadpo",
        "use errands/entities { Pile }\nuse errands/types { ErrandView }\n\n/// A pile, and the errands in it.\ntype PileView = Output {\n    pick: [Pile.id, Pile.title]\n    errands: List<ErrandView>\n}\n",
    ),
    (
        "domains/errands/types/move_errand.jadpo",
        "use errands/entities { Pile }\n\n/// Where an errand goes.\ntype MoveErrand = Input {\n    pile_id: Pile.id\n}\n",
    ),
    (
        "domains/errands/queries/see_piles.jadpo",
        "use errands/entities { Errand, Pile }\nuse errands/types { PileView }\n\n/// The board's piles, and what is in each.\nquery see_piles() -> List<PileView> {\n    from: Pile\n    order: [Pile.title asc]\n    limit: 20\n    include: {\n        errands: {\n            via: Errand.pile_id\n            order: [Errand.title asc]\n            limit: 100\n        }\n    }\n}\n",
    ),
    (
        "domains/errands/actions/move_errand_to.jadpo",
        "use errands/entities { Errand, ErrandNotFound, Pile, PileNotFound }\nuse errands/types { MoveErrand }\nuse errands/failures { PileClosed }\n\n/// Moves an errand to a pile that is open.\naction move_errand_to(\n    errand_id: Errand.id,\n    input: MoveErrand\n) fails ErrandNotFound, PileNotFound, PileClosed -> Unit {\n    var pile: Pile = attempt Pile.get(input.pile_id)\n    if (pile.closed) {\n        reject PileClosed\n    }\n    attempt Errand.update(errand_id) {\n        set: {\n            pile_id: input.pile_id\n        }\n    }\n}\n",
    ),
    (
        "domains/errands/routes/api_piles.jadpo",
        "use errands/types { PileView }\nuse errands/queries { see_piles }\n\n/// The board.\nroutes ApiPiles {\n    prefix: /api/piles\n\n    /// Its piles.\n    GET / {\n        authentication: RouteAuthentication.none\n        output: List<PileView>\n        run: see_piles()\n    }\n}\n",
    ),
    (
        "domains/errands/routes/api_errands.jadpo",
        "use errands/entities { Errand }\nuse errands/types { MoveErrand }\nuse errands/actions { move_errand_to }\n\n/// Errands.\nroutes ApiErrands {\n    prefix: /api/errands\n\n    /// Puts one in a pile.\n    POST /{errand_id: Errand.id}/move {\n        authentication: RouteAuthentication.none\n        input: MoveErrand\n        status: SuccessStatus.no_content\n        run: move_errand_to(errand_id, input)\n    }\n}\n",
    ),
    (
        "domains/errands/components/piles.jadpo",
        "use errands/types { PileView }\n\n/// Errands in piles, moved by mouse or keyboard.\ncomponent Piles {\n    takes: [PileView]\n    calls: {\n        move: [errand_id, pile_id]\n    }\n    settings: {\n        piles_on_screen: 3\n    }\n}\n",
    ),
    (
        "domains/errands/components/piles.html",
        "<div class=\"piles\">\n  {{ for pile in data }}\n  <section>\n    <h2 id=\"pile-{{ pile.id }}\">{{ pile.title }}</h2>\n    <ul data-pile=\"{{ pile.id }}\" aria-labelledby=\"pile-{{ pile.id }}\">\n      {{ for errand in pile.errands }}\n      <li data-errand=\"{{ errand.id }}\" draggable=\"true\" tabindex=\"0\">{{ errand.title }}</li>\n      {{ /for }}\n    </ul>\n  </section>\n  {{ /for }}\n</div>\n<p role=\"status\"></p>\n",
    ),
    (
        "domains/errands/components/piles.js",
        "function start(el, { words, settings, call }) {\n  const status = el.querySelector('[role=status]');\n  const piles = [...el.querySelectorAll('[data-pile]')];\n  let dragged = null;\n\n  // The errand moves at once, and goes back if the app says no.\n  async function move(errand, pile) {\n    const from = errand.parentElement;\n    const next = errand.nextElementSibling;\n    if (!pile || pile === from) return;\n    pile.append(errand);\n    errand.focus();\n    try {\n      await call.move({ errand_id: errand.dataset.errand, pile_id: pile.dataset.pile });\n      const title = pile.previousElementSibling.textContent;\n      status.textContent = words.moved({ errand: errand.textContent, pile: title });\n    } catch (error) {\n      from.insertBefore(errand, next);\n      errand.focus();\n      status.textContent = error.message;\n    }\n  }\n\n  el.addEventListener('dragstart', (event) => { dragged = event.target; });\n  el.addEventListener('dragover', (event) => event.preventDefault());\n  el.addEventListener('drop', (event) => {\n    event.preventDefault();\n    const pile = event.target.closest('section')?.querySelector('[data-pile]');\n    if (dragged) move(dragged, pile);\n    dragged = null;\n  });\n  el.addEventListener('keydown', (event) => {\n    const step = { ArrowLeft: -1, ArrowRight: 1 }[event.key];\n    const errand = event.target.closest('[data-errand]');\n    if (!step || !errand) return;\n    event.preventDefault();\n    move(errand, piles[piles.indexOf(errand.parentElement) + step]);\n  });\n\n  const columns = Math.min(settings.piles_on_screen, piles.length || 1);\n  el.querySelector('.piles').style.gridTemplateColumns = `repeat(${columns}, 1fr)`;\n  status.textContent = words.help;\n}\n",
    ),
    (
        "domains/errands/pages/see_board.jadpo",
        "use errands/components { Piles }\n\n/// Everything to be done.\npage SeeBoard {\n    path: /board\n    load: GET /api/piles\n    component: Piles {\n        calls: {\n            move: POST /api/errands/{errand_id}/move\n        }\n        settings: {\n            piles_on_screen: 4\n        }\n    }\n}\n",
    ),
    (
        "domains/errands/translations/en_gb.jadpo",
        "translations {\n    see_board: \"The board\" {\n        none: \"Nothing to be done.\"\n    }\n    piles: {\n        help: \"Drag an errand, or move it with the arrow keys.\"\n        moved: \"{errand} is in {pile}.\"\n    }\n    errand_not_found: \"That errand isn't there any more.\"\n    pile_not_found: \"That pile isn't there any more.\"\n    pile_closed: \"That pile is closed, so the errand went back.\"\n}\n",
    ),
];

/// A journey with a component, beside the board.
const TROLLEY: &[(&str, &str)] = &[
    (
        "domains/errands/types/trolley_stage.jadpo",
        "/// Where a trolley is.\ntype TrolleyStage = Enum {\n    out\n    back\n}\n",
    ),
    (
        "domains/errands/entities/trolley.jadpo",
        "use errands/types { TrolleyStage }\n\n/// A trolley someone took out.\nentity Trolley {\n    id: Uuid\n    spot: Text\n    stage: TrolleyStage\n\n    lifecycle: {\n        initial: {\n            stage: TrolleyStage.out\n        }\n        transitions: {\n            hand_in: {\n                when: stage == TrolleyStage.out\n                set: {\n                    stage: TrolleyStage.back\n                }\n            }\n        }\n    }\n\n    policy: {\n        read: [Access.public]\n        update: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/errands/types/trolley_view.jadpo",
        "use errands/entities { Trolley }\n\n/// A trolley, as its page shows it.\ntype TrolleyView = Output {\n    pick: [Trolley.spot, Trolley.stage]\n}\n",
    ),
    (
        "domains/errands/types/park_trolley.jadpo",
        "/// Where a trolley was left.\ntype ParkTrolley = Input {\n    spot: Text\n}\n",
    ),
    (
        "domains/errands/queries/trolley_by_id.jadpo",
        "use errands/entities { Trolley, TrolleyNotFound }\nuse errands/types { TrolleyView }\n\n/// One trolley.\nquery trolley_by_id(trolley_id: Trolley.id) fails TrolleyNotFound -> TrolleyView {\n    from: Trolley\n    where: Trolley.id == trolley_id\n    missing: TrolleyNotFound\n}\n",
    ),
    (
        "domains/errands/actions/park_trolley_at.jadpo",
        "use errands/entities { Trolley, TrolleyNotFound }\nuse errands/types { ParkTrolley }\n\n/// Says where a trolley was left.\naction park_trolley_at(\n    trolley_id: Trolley.id,\n    input: ParkTrolley\n) fails TrolleyNotFound -> Unit {\n    attempt Trolley.update(trolley_id) {\n        set: {\n            spot: input.spot\n        }\n    }\n}\n",
    ),
    (
        "domains/errands/routes/api_trolleys.jadpo",
        "use errands/entities { Trolley }\nuse errands/types { ParkTrolley, TrolleyView }\nuse errands/queries { trolley_by_id }\nuse errands/actions { park_trolley_at }\n\n/// Trolleys.\nroutes ApiTrolleys {\n    prefix: /api/trolleys\n\n    /// One of them.\n    GET /{trolley_id: Trolley.id} {\n        authentication: RouteAuthentication.none\n        output: TrolleyView\n        run: trolley_by_id(trolley_id)\n    }\n\n    /// Says where it was left.\n    POST /{trolley_id: Trolley.id}/spot {\n        authentication: RouteAuthentication.none\n        input: ParkTrolley\n        status: SuccessStatus.no_content\n        run: park_trolley_at(trolley_id, input)\n    }\n}\n",
    ),
    (
        "domains/errands/components/trolley_map.jadpo",
        "use errands/types { TrolleyView }\n\n/// Where a trolley is.\ncomponent TrolleyMap {\n    takes: TrolleyView\n    calls: {\n        park: [spot]\n    }\n}\n",
    ),
    (
        "domains/errands/journeys/follow_trolley.jadpo",
        "use errands/components { TrolleyMap }\nuse errands/entities { Trolley }\n\n/// Someone takes a trolley and brings it back.\njourney FollowTrolley {\n    path: /trolleys/{trolley_id}\n    load: GET /api/trolleys/{trolley_id}\n    component: TrolleyMap {\n        calls: {\n            park: POST /api/trolleys/{trolley_id}/spot\n        }\n    }\n\n    stages: Trolley.stage {\n        out: {\n            waits_for: {\n                you: 1h\n            }\n        }\n        back: {\n            ends: Ending.goal\n        }\n    }\n}\n",
    ),
    (
        "domains/errands/components/trolley_map.html",
        "<p class=\"spot\">{{ data.spot }}</p>\n<p>{{ words.help_text }}</p>\n",
    ),
    (
        "domains/errands/components/trolley_map.js",
        "function start(el, { data, call }) {\n  el.addEventListener('click', () => call.park({ spot: `${data.spot}, by the door` }));\n}\n",
    ),
];

/// The project's problems, once `(file, from, to)` is changed, or a file
/// left out when `to` is all there is and empty.
fn with(changes: &[(&str, &str, &str)]) -> Vec<String> {
    changed(FILES, changes)
}

fn changed(files: &[(&str, &str)], changes: &[(&str, &str, &str)]) -> Vec<String> {
    let mut files: Vec<(String, String)> = files
        .iter()
        .map(|(path, text)| ((*path).to_string(), (*text).to_string()))
        .collect();
    for (path, from, to) in changes {
        let at = files
            .iter()
            .position(|(held, _)| held == path)
            .expect("the file");
        if from.is_empty() {
            files.remove(at);
            continue;
        }
        assert_eq!(files[at].1.matches(from).count(), 1, "{from}");
        files[at].1 = files[at].1.replace(from, to);
    }
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    support::problems(Layout::Project, &files)
        .into_iter()
        .filter(|problem| !problem.contains(" record.out_of_date: "))
        .collect()
}

#[track_caller]
fn one(from: &str, to: &str, rule: &str, message: &str) {
    assert_eq!(
        with(&[(DECLARED, from, to)]),
        [format!("{DECLARED} {rule}: {message}")]
    );
}

#[test]
fn a_component_with_its_files_has_no_problems() {
    assert_eq!(with(&[]), Vec::<String>::new());
}

#[test]
fn a_component_has_a_script_and_a_template() {
    assert_eq!(
        with(&[(SCRIPT, "", "")]),
        [format!(
            "{DECLARED} component.file_missing: `Piles` has no script"
        )]
    );
    assert_eq!(
        with(&[(TEMPLATE, "", "")]),
        [format!(
            "{DECLARED} component.file_missing: `Piles` has no template"
        )]
    );
    // One that only draws has no script.
    let calls = "    calls: {\n        move: [errand_id, pile_id]\n    }\n";
    let settings = "    settings: {\n        piles_on_screen: 3\n    }\n";
    let used = " {\n        calls: {\n            move: POST /api/errands/{errand_id}/move\n        }\n        settings: {\n            piles_on_screen: 4\n        }\n    }";
    let found = with(&[
        (SCRIPT, "", ""),
        (DECLARED, calls, ""),
        (DECLARED, settings, ""),
        (PAGE, used, ""),
    ]);
    // Its script's words are nobody's now.
    let words = |problem: &String| problem.contains("translation.member_unknown");
    assert!(found.iter().all(words), "{found:?}");
    // The page that names it and the words it would have are told too.
    let found = with(&[(DECLARED, "", "")]);
    for problem in [
        format!("{TEMPLATE} component.file_missing: `piles.html` belongs to no component"),
        format!("{SCRIPT} component.file_missing: `piles.js` belongs to no component"),
        format!("{PAGE} component.use_invalid: The domain `errands` has no component `Piles`"),
    ] {
        assert!(found.contains(&problem), "{problem}: {found:?}");
    }
}

#[test]
fn a_component_says_what_it_is_given() {
    let rule = "component.declaration_invalid";
    let found = with(&[(DECLARED, "    takes: [PileView]\n", "")]);
    assert!(
        found.contains(&format!("{DECLARED} {rule}: `Piles` has no `takes:`")),
        "{found:?}"
    );
    one(
        "takes: [PileView]",
        "takes: [PileView, PileView]",
        rule,
        "`takes:` doesn't name an `Output`",
    );
    let found = with(&[(DECLARED, "takes: [PileView]", "takes: Text")]);
    assert!(
        found.contains(&format!(
            "{DECLARED} {rule}: `takes:` doesn't name an `Output`"
        )),
        "{found:?}"
    );
}

#[test]
fn a_call_lists_each_name_it_sends_once() {
    let rule = "component.declaration_invalid";
    one(
        ", pile_id]",
        ", errand_id]",
        rule,
        "`move` sends `errand_id` twice",
    );
    one(
        ", pile_id]",
        ", 3]",
        rule,
        "`3` isn't a name `move` can send",
    );
    one(
        "move: [errand_id, pile_id]",
        "move: errand_id",
        rule,
        "`move` doesn't list what it sends",
    );
}

#[test]
fn a_setting_is_written_as_it_is_sent() {
    let rule = "component.declaration_invalid";
    let message = "`piles_on_screen` isn't a whole number, text, `true` or `false`";
    for value in ["config.piles", "2.5", "9007199254740992", "[3]"] {
        let to = format!("piles_on_screen: {value}");
        let found = with(&[(DECLARED, "piles_on_screen: 3", &to)]);
        assert!(
            found.contains(&format!("{DECLARED} {rule}: {message}")),
            "{value}: {found:?}"
        );
    }
    for value in ["-3", "\"wide\"", "true"] {
        let to = format!("piles_on_screen: {value}");
        assert_eq!(
            with(&[
                (DECLARED, "piles_on_screen: 3", &to),
                (
                    PAGE,
                    "        settings: {\n            piles_on_screen: 4\n        }\n",
                    "",
                ),
            ]),
            Vec::<String>::new(),
            "{value}"
        );
    }
}

#[test]
fn a_component_differs_by_platform_only_in_what_is_set_about_it() {
    let differs = |inside: &str| {
        let to = format!(
            "    takes: [PileView]
    platform_overrides: {{
        android: {inside}
    }}
"
        );
        of(
            DECLARED,
            "    takes: [PileView]
",
            &to,
        )
    };
    assert_eq!(
        differs("{ settings: { piles_on_screen: 1 } }"),
        Vec::<String>::new()
    );
    for (inside, message) in [
        (
            "{ settings: { piles_on_screen: \"one\" } }",
            "component.declaration_invalid: On Android, `piles_on_screen` is a whole number",
        ),
        (
            "{ settings: { wide: 1 } }",
            "page.platform_invalid: `Piles` has no `settings.wide` to change",
        ),
        (
            "{ settings: { piles_on_screen: none } }",
            "page.platform_invalid: `settings.piles_on_screen` can't be taken away",
        ),
        (
            "{ takes: PileView }",
            "page.platform_invalid: `takes` can't differ between platforms",
        ),
    ] {
        assert_eq!(differs(inside), [message], "{inside}");
    }
}

#[test]
fn a_page_uses_only_components_on_its_own_platforms() {
    let web = "    takes: [PileView]
    supported_platforms: [Platform.web]
";
    assert_eq!(
        with(&[(
            DECLARED,
            "    takes: [PileView]
",
            web
        )]),
        [format!(
            "{PAGE} component.use_invalid: On iOS and Android, `Piles` isn't there to use"
        )]
    );
    assert_eq!(
        with(&[
            (
                DECLARED,
                "    takes: [PileView]
",
                web
            ),
            (
                PAGE,
                "    path: /board
",
                "    path: /board
    supported_platforms: [Platform.web]
"
            ),
        ]),
        Vec::<String>::new()
    );
}

/// What is said of the script, the template or the page once `from` in it
/// is `to`.
#[track_caller]
fn of(path: &str, from: &str, to: &str) -> Vec<String> {
    with(&[(path, from, to)])
        .into_iter()
        .map(|problem| {
            problem
                .strip_prefix(&format!("{path} "))
                .map_or(problem.clone(), str::to_string)
        })
        .collect()
}

#[test]
fn a_template_s_shares_movements_and_pictures_are_ones_there_are() {
    let place = format!("{TEMPLATE} component.template_invalid");
    for (to, message) in [
        (
            "<i data-share=\"{{ pile.title }}\"></i>",
            format!("{TEMPLATE} template.value_invalid: `data-share` is a number, and this isn't"),
        ),
        (
            "<i data-share=\"{{ pile.title }}%\"></i>",
            format!("{place}: `data-share=` isn't one number"),
        ),
        (
            "<i data-share=\"3\" data-of=\"many\"></i>",
            format!("{place}: `data-of=` isn't one number"),
        ),
        (
            "<i data-motion=\"raise\"></i>",
            format!("{place}: Jadpo has no movement called `raise`"),
        ),
        (
            "<p data-motion=\"count\">1 <b>2</b></p>",
            format!("{place}: A `<b>` is inside a number that rolls"),
        ),
        (
            "<img src=\"shed.png\" alt=\"\">",
            "domains/errands/components/piles.html page.part_invalid: `domains/errands/pictures/` holds no `shed.png`".to_string(),
        ),
    ] {
        let found = with(&[(TEMPLATE, TITLE, to)]);
        assert_eq!(found.first(), Some(&message), "{to}");
    }
    let fine = "<b data-motion=\"count\">3</b><i data-motion=\"grow\" data-share=\"3\"></i>";
    assert_eq!(
        with(&[(TEMPLATE, TITLE, &format!("{TITLE}{fine}"))]),
        Vec::<String>::new()
    );
}

/// Each picture, question and thing to press has words for someone who can't
/// see it, and what has them already is left alone.
#[test]
fn what_a_template_draws_has_words() {
    for (to, message) in [
        (
            "<img src=\"/a.png\">",
            "This picture says nothing to someone who can't see it",
        ),
        (
            "<input name=\"of\">",
            "Nothing says what this `<input>` is for",
        ),
        (
            "<input name=\"of\" placeholder=\"Of\">",
            "Nothing says what this `<input>` is for",
        ),
        (
            "<label for=\"a\">Of</label><input id=\"b\">",
            "Nothing says what this `<input>` is for",
        ),
        (
            "<label for=\"a\"></label><select id=\"a\"></select>",
            "Nothing says what this `<select>` is for",
        ),
        (
            "<label><textarea></textarea></label>",
            "Nothing says what this `<textarea>` is for",
        ),
        (
            "<button type=\"button\"></button>",
            "This `<button>` has no words",
        ),
        (
            "<button aria-label=\"\"> </button>",
            "This `<button>` has no words",
        ),
        (
            "<button><span aria-hidden=\"true\">x</span></button>",
            "This `<button>` has no words",
        ),
        (
            "<button><img src=\"/a.png\" alt=\"\"></button>",
            "This `<button>` has no words",
        ),
        (
            "<a href=\"/piles/{{ pile.id }}\"><i></i></a>",
            "This `<a>` has no words",
        ),
        (
            "<details><summary></summary>x</details>",
            "This `<summary>` has no words",
        ),
        ("<input type=\"button\">", "This `<input>` has no words"),
    ] {
        let found = of(TEMPLATE, TITLE, &format!("{TITLE}{to}"));
        assert_eq!(
            found,
            [format!("component.name_missing: {message}")],
            "{to}"
        );
    }
    for to in [
        "<img src=\"/a.png\" alt=\"\">",
        "<img src=\"/a.png\" role=\"presentation\">",
        "<label>Of <input name=\"of\"></label>",
        "<label for=\"a\">{{ pile.title }}</label><input id=\"a\">",
        "<label for=\"a-{{ pile.id }}\">Of</label><input id=\"a-{{ pile.id }}\">",
        "<input type=\"hidden\" name=\"of\"><input type=\"submit\">",
        "<input aria-label=\"{{ pile.title }}\"><input aria-labelledby=\"pile-{{ pile.id }}\">",
        "<button><b>{{ pile.title }}</b></button>",
        "<button><img src=\"/a.png\" alt=\"Tidy\"></button>",
        "<button aria-label=\"Tidy\"><i></i></button>",
        // The script shows it, and may name it.
        "<button hidden></button><div aria-hidden=\"true\"><img src=\"/a.png\"></div>",
        "<a id=\"top\"></a>",
        "{{ if (pile.title == \"x\") }}<button>x</button>{{ else }}<button>y</button>{{ /if }}",
    ] {
        let found = of(TEMPLATE, TITLE, &format!("{TITLE}{to}"));
        assert_eq!(found, Vec::<String>::new(), "{to}");
    }
    assert_eq!(
        of(TEMPLATE, "tabindex=\"0\"", "tabindex=\"2\""),
        ["component.template_invalid: `tabindex=\"2\"` moves this ahead of the whole page"]
    );
}

/// What a component has a page load before anyone scrolls is at most as much
/// as one large picture; a picture shown twice is sent once.
#[test]
fn a_component_loads_only_so_much_at_once() {
    let picture = |size: usize| {
        let filler = "x".repeat(size);
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 4 3\"><!--{filler}--></svg>"
        )
    };
    let (shed, gate) = (picture(700_000), picture(600_000));
    let mut files = FILES.to_vec();
    files.push(("domains/errands/pictures/shed.svg", &shed));
    files.push(("domains/errands/pictures/gate.svg", &gate));
    let shown = |gate: &str| {
        let shed = "<img src=\"shed.svg\" alt=\"\">";
        let to = format!("{TITLE}{shed}{shed}<img src=\"gate.svg\" alt=\"\"{gate}>");
        changed(&files, &[(TEMPLATE, TITLE, &to)])
    };
    let heavy = "component.template_invalid: `Piles` loads 1301 KB of pictures at once, and the most is 1,000 KB";
    assert_eq!(shown(""), [format!("{TEMPLATE} {heavy}")]);
    assert_eq!(shown(" loading=\"lazy\""), Vec::<String>::new());
}

const PAGE: &str = "domains/errands/pages/see_board.jadpo";
const ROW: &str = "<li data-errand=\"{{ errand.id }}\"";
const TITLE: &str = "<h2 id=\"pile-{{ pile.id }}\">{{ pile.title }}</h2>";

#[test]
fn a_template_is_whole_html_with_values_where_they_are_safe() {
    for (to, message) in [
        ("<h2>{{ pile.title }}", "`<h2>` is never closed"),
        ("<h2><b>{{ pile.title }}</h2>", "`<b>` is never closed"),
        (
            "</form>{{ pile.title }}",
            "`</form>` closes nothing opened here",
        ),
        ("</div>{{ pile.title }}", "`<section>` is never closed"),
        (
            "<h2 {{ pile.title }}></h2>",
            "A value can't be here in the HTML",
        ),
        (
            "<h2 title={{ pile.title }}></h2>",
            "A value can't be here in the HTML",
        ),
        (
            "<!-- {{ pile.title }} -->",
            "A value can't be here in the HTML",
        ),
        (
            "<script>x</script>",
            "A component's template can't have a `<script>`",
        ),
        (
            "<style>x</style>",
            "A component's template can't have a `<style>`",
        ),
        ("<h1>x</h1>", "A component's template can't have a `<h1>`"),
        (
            "<b onclick=\"x\">x</b>",
            "A component's template can't have `onclick=`",
        ),
        (
            "<b style=\"x\">x</b>",
            "A component's template can't have `style=`",
        ),
        (
            "<b data-start=\"x\">x</b>",
            "A component's template can't have `data-start=`",
        ),
        (
            "<a href=\"{{ pile.title }}\">x</a>",
            "`href` could lead anywhere",
        ),
        (
            "<a href=\"javascript:{{ pile.title }}\">x</a>",
            "`href` could lead anywhere",
        ),
        (
            "<a href=\"//{{ pile.title }}\">x</a>",
            "`href` could lead anywhere",
        ),
    ] {
        let found = of(TEMPLATE, TITLE, to);
        assert_eq!(
            found,
            [format!("component.template_invalid: {message}")],
            "{to}"
        );
    }
    for to in [
        "<h2 title=\"{{ pile.title }}\" hidden>{{ pile.title }}</h2><hr><br/>",
        "<a href=\"/piles/{{ pile.id }}?of={{ pile.title }}\">{{ pile.title }}</a>",
        "{{ if (pile.title == \"x\") }}<b>x</b>{{ else }}<i>y</i>{{ /if }}",
        "<!-- a note --><img src=\"/pictures/{{ pile.id }}\" alt=\"{{ pile.title }}\">",
    ] {
        assert_eq!(of(TEMPLATE, TITLE, to), Vec::<String>::new(), "{to}");
    }
}

#[test]
fn a_template_is_checked_against_what_it_is_given() {
    let found = of(TEMPLATE, "{{ errand.title }}", "{{ errand.titel }}");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("titel"), "{found:?}");
    // An id is written in an attribute alone.
    let found = of(TEMPLATE, "{{ errand.title }}", "{{ errand.id }}");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("template.value_invalid"), "{found:?}");
    let found = of(TEMPLATE, ROW, "<li data-errand=\"{{ errand }}\"");
    assert_eq!(found.len(), 1, "{found:?}");
}

#[test]
fn the_words_are_the_ones_the_files_read() {
    let found = of(SCRIPT, "words.help", "words.hlep");
    assert!(
        found.iter().any(|said| said.contains("hlep")) && found.len() == 2,
        "{found:?}"
    );
    assert_eq!(
        of(SCRIPT, "words.help", "words.help({})"),
        ["component.script_invalid: `words.help` has nothing to fill in"]
    );
    assert_eq!(
        of(
            SCRIPT,
            "words.moved({ errand: errand.textContent, pile: title })",
            "words.moved"
        ),
        ["component.script_invalid: `words.moved` needs `errand` and `pile`"]
    );
    assert_eq!(
        of(
            TEMPLATE,
            "role=\"status\">",
            "role=\"status\">{{ words.help }}"
        ),
        Vec::<String>::new()
    );
    assert_eq!(
        of(
            TEMPLATE,
            "role=\"status\">",
            "role=\"status\">{{ words.moved }}"
        ),
        ["component.template_invalid: `words.moved` has something to fill in"]
    );
}

#[test]
fn a_page_and_its_component_agree() {
    for (from, to, message) in [
        (
            "component: Piles {",
            "component: Pile {",
            "The domain `errands` has no component `Pile`",
        ),
        (
            "/api/errands/{errand_id}/move",
            "/api/errands/{errand_id}/mvoe",
            "",
        ),
        (
            "move: POST",
            "remove: POST",
            "`Piles` has no `remove` in its `calls:`",
        ),
        (
            "piles_on_screen: 4",
            "piles: 4",
            "`Piles` has no `piles` in its `settings:`",
        ),
        (
            "piles_on_screen: 4",
            "piles_on_screen: \"4\"",
            "`piles_on_screen` is a whole number",
        ),
        (
            "            move: POST /api/errands/{errand_id}/move\n",
            "",
            "Nothing says which route `move` calls",
        ),
    ] {
        let found = of(PAGE, from, to);
        let wanted = match message {
            "" => "journey.route_invalid".to_string(),
            message => format!("component.use_invalid: {message}"),
        };
        assert!(
            found.iter().any(|said| said.starts_with(&wanted)),
            "{to}: {found:?}"
        );
    }
    let takes = with(&[(DECLARED, "takes: [PileView]", "takes: PileView")]);
    assert!(
        takes.iter().any(|said| said.ends_with(
            "component.use_invalid: `Piles` takes `PileView`, and `GET /api/piles` returns `List<PileView>`"
        )),
        "{takes:?}"
    );
    for (to, message) in [
        (
            "move: [errand_id]",
            "`move` never sends `pile_id`, which `POST /api/errands/{errand_id}/move` needs",
        ),
        (
            "move: [pile_id]",
            "`move` never sends `errand_id`, which `POST /api/errands/{errand_id}/move` needs",
        ),
        (
            "move: [errand_id, pile_id, rank]",
            "`POST /api/errands/{errand_id}/move` doesn't take `rank`, which `move` sends",
        ),
    ] {
        assert_eq!(
            with(&[(DECLARED, "move: [errand_id, pile_id]", to)]),
            [format!("{PAGE} component.use_invalid: {message}")]
        );
    }
}

/// The board and the journey, once the words of both are there and
/// `changes` are made.
fn trolley(changes: &[(&str, &str, &str)]) -> Vec<String> {
    let mut all = vec![(
        "domains/errands/translations/en_gb.jadpo",
        "translations {\n",
        "translations {\n    follow_trolley: {\n        stages: {\n            out: \"Your trolley\"\n            back: \"Thanks\"\n        }\n    }\n    trolley_map: {\n        help_text: \"Bring it back.\"\n    }\n    trolley_not_found: \"That trolley isn't there.\"\n",
    )];
    all.extend_from_slice(changes);
    changed(&[FILES, TROLLEY].concat(), &all)
}

#[test]
fn a_journey_s_page_has_a_component() {
    const JOURNEY: &str = "domains/errands/journeys/follow_trolley.jadpo";
    assert_eq!(trolley(&[]), Vec::<String>::new());
    // It is held to its page as on any other, and is used by it.
    assert_eq!(
        trolley(&[(JOURNEY, "park: POST", "leave: POST")]),
        [format!(
            "{JOURNEY} component.use_invalid: `TrolleyMap` has no `leave` in its `calls:`"
        )]
    );
    assert_eq!(
        trolley(&[(
            "domains/errands/components/trolley_map.jadpo",
            "takes: TrolleyView",
            "takes: [TrolleyView]"
        )])
        .into_iter()
        .filter(|said| said.starts_with(JOURNEY))
        .collect::<Vec<_>>(),
        [format!(
            "{JOURNEY} component.use_invalid: `TrolleyMap` takes `List<TrolleyView>`, and `GET /api/trolleys/{{trolley_id}}` returns `TrolleyView`"
        )]
    );
}

/// What is said of the trolley's template when it is `html`, once a trolley
/// may have a note and a day it is due, and its stages have words.
fn told(html: &str) -> Vec<String> {
    const MAP: &str = "domains/errands/components/trolley_map.html";
    trolley(&[
        (
            "domains/errands/entities/trolley.jadpo",
            "    spot: Text\n",
            "    spot: Text\n    url: Text\n    note: Text?\n    due_on: CalendarDate?\n",
        ),
        (
            "domains/errands/types/trolley_view.jadpo",
            "Trolley.stage]",
            "Trolley.stage, Trolley.url, Trolley.note, Trolley.due_on]",
        ),
        (
            "domains/errands/translations/en_gb.jadpo",
            "    piles: {\n",
            "    trolley_stage: {\n        out: \"Out\"\n        back: \"Back\"\n    }\n    piles: {\n",
        ),
        (MAP, "<p class=\"spot\">{{ data.spot }}</p>\n", html),
    ])
    .into_iter()
    .map(|said| {
        said.strip_prefix(&format!("{MAP} "))
            .map_or(said.clone(), str::to_string)
    })
    .collect()
}

#[test]
fn a_template_writes_a_value_it_has_asked_about() {
    for html in [
        "{{ if (data.note != none) }}<p>{{ data.note }}</p>{{ /if }}",
        "{{ if (none != data.note) }}<p>{{ data.note }}</p>{{ /if }}",
        "{{ if (data.due_on != none) }}<p>{{ text.format(data.due_on, format: TimeFormat.date_long) }}</p>{{ /if }}",
        "<p{{ if (data.due_on != none) }} data-due=\"{{ data.due_on }}\"{{ /if }}>due</p>",
        // The other way round, and what comes after it.
        "{{ if (data.note == none) }}<p>none</p>{{ else }}<p>{{ data.note }}</p>{{ /if }}",
        "{{ if (data.note == none) }}<p>none</p>{{ else if (data.spot == \"x\") }}<p>{{ data.note }}</p>{{ else }}<b>{{ data.note }}</b>{{ /if }}",
        // Several at once.
        "{{ if (data.note != none and data.due_on != none) }}<p>{{ data.note }}, {{ text.format(data.due_on, format: TimeFormat.date_long) }}</p>{{ /if }}",
        "{{ if (data.note == none or data.due_on == none) }}<p>no</p>{{ else }}<p>{{ data.note }}, {{ text.format(data.due_on, format: TimeFormat.date_long) }}</p>{{ /if }}",
        "{{ if (not (data.note == none)) }}<p>{{ data.note }}</p>{{ /if }}",
        "{{ if (data.note != none) }}{{ if (data.due_on != none) }}<p>{{ data.note }}, {{ text.format(data.due_on, format: TimeFormat.date_long) }}</p>{{ /if }}{{ /if }}",
        // Asked about, and nothing more.
        "{{ if (data.note != none) }}<p>There is a note.</p>{{ /if }}",
    ] {
        assert_eq!(told(html), Vec::<String>::new(), "{html}");
    }
    // Where nothing says it is there, it still can't be written.
    for html in [
        "<p>{{ data.note }}</p>",
        "{{ if (data.note != none) }}<p>y</p>{{ /if }}<p>{{ data.note }}</p>",
        "{{ if (data.note != none) }}<p>y</p>{{ else }}<p>{{ data.note }}</p>{{ /if }}",
        "{{ if (data.note == none) }}<p>{{ data.note }}</p>{{ /if }}",
        "{{ if (data.due_on != none) }}<p>{{ data.note }}</p>{{ /if }}",
        "{{ if (data.note != none or data.due_on != none) }}<p>{{ data.note }}</p>{{ /if }}",
    ] {
        assert_eq!(
            told(html),
            ["template.value_invalid: `{{ data.note }}` can't be written out"],
            "{html}"
        );
    }
    let found = told("<p>{{ text.format(data.due_on, format: TimeFormat.date_long) }}</p>");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("type.mismatch"), "{found:?}");
}

#[test]
fn a_template_writes_an_enum_s_words() {
    for html in [
        "<p>{{ data.stage }}</p>",
        "<p title=\"{{ data.stage }}\">x</p>",
    ] {
        assert_eq!(told(html), Vec::<String>::new(), "{html}");
    }
    // Words translated or formatted go in any attribute too.
    let html = "{{ if (data.due_on != none) }}<p data-due=\"{{ text.format(data.due_on, format: TimeFormat.date_long) }}\">x</p>{{ /if }}";
    assert_eq!(told(html), Vec::<String>::new());
    // Where a program reads it, it is written by its own name, and it is
    // compared by that too.
    for html in [
        "<p data-stage=\"{{ data.stage }}\" class=\"at at-{{ data.stage }}\">x</p>",
        "{{ if (data.stage == TrolleyStage.back) }}<p>x</p>{{ else }}<p>y</p>{{ /if }}",
        "{{ if (data.stage in [TrolleyStage.out, TrolleyStage.back]) }}<p>x</p>{{ /if }}",
    ] {
        assert_eq!(told(html), Vec::<String>::new(), "{html}");
    }
    let found = told("{{ if (data.stage == TrolleyStage.lost) }}<p>x</p>{{ /if }}");
    assert_eq!(found.len(), 1, "{found:?}");
}

#[test]
fn a_template_leads_to_nothing_a_value_chose() {
    // Only a `File`'s own `url` may start an address: this one is text.
    for (html, name) in [
        ("<img src=\"{{ data.url }}\" alt=\"\">", "src"),
        ("<a href=\"{{ data.url }}\">x</a>", "href"),
        ("<a href=\"https:{{ data.url }}\">x</a>", "href"),
    ] {
        assert_eq!(
            told(html),
            [format!(
                "component.template_invalid: `{name}` could lead anywhere"
            )],
            "{html}"
        );
    }
    // What is wrong with one value is said, and nothing of those after it.
    let html = "<a href=\"{{ data.spot }}\">x</a>{{ if (data.due_on != none) }}<p>{{ text.format(data.due_on, format: TimeFormat.date_long) }}</p>{{ /if }}";
    assert_eq!(
        told(html),
        ["component.template_invalid: `href` could lead anywhere"]
    );
}

#[test]
fn a_component_is_given_a_list_that_comes_a_page_at_a_time() {
    const QUERY: &str = "domains/errands/queries/see_piles.jadpo";
    const ROUTE: &str = "domains/errands/routes/api_piles.jadpo";
    const WORDS: &str = "domains/errands/translations/en_gb.jadpo";
    let input = "/// Which piles to show.\ntype FindPiles = Input {\n    page_size: PageSize {\n        default: 2\n    }\n    after: PageCursor {\n        optional: true\n    }\n}\n";
    let files = [FILES, &[("domains/errands/types/find_piles.jadpo", input)]].concat();
    let paged = [
        (
            QUERY,
            "use errands/types { PileView }",
            "use errands/types { FindPiles, PileView }",
        ),
        (
            QUERY,
            "see_piles() -> List<PileView>",
            "see_piles(input: FindPiles) -> Page<PileView>",
        ),
        (
            QUERY,
            "    limit: 20\n",
            "    page: {\n        size: input.page_size\n        after: input.after\n    }\n",
        ),
        (
            ROUTE,
            "use errands/types { PileView }",
            "use errands/types { FindPiles, PileView }",
        ),
        (
            ROUTE,
            "        output: List<PileView>\n        run: see_piles()",
            "        input: FindPiles\n        output: Page<PileView>\n        run: see_piles(input)",
        ),
    ];
    // The page links to the rest, so its words name that link.
    assert_eq!(
        changed(&files, &paged),
        [format!(
            "{WORDS} translation.wording_missing: `see_board.more` has no wording in `{WORDS}`"
        )]
    );
    let words = (
        WORDS,
        "        none: \"Nothing to be done.\"\n",
        "        none: \"Nothing to be done.\"\n        more: \"More piles\"\n",
    );
    assert_eq!(
        changed(&files, &[&paged[..], &[words]].concat()),
        Vec::<String>::new()
    );
}

#[test]
fn a_page_gives_nothing_an_answer() {
    let (_, script) = FILES
        .iter()
        .find(|(path, _)| path.ends_with("piles.js"))
        .expect("the script");
    let from = script
        .lines()
        .find(|line| line.starts_with("function start("))
        .expect("its start");
    let to = from.replacen("{ ", "{ answer, ", 1);
    assert_eq!(
        with(&[("domains/errands/components/piles.js", from, &to)]),
        [
            "domains/errands/pages/see_board.jadpo component.use_invalid: `Piles` gives an answer, and a page asks nothing"
        ]
    );
}

#[test]
fn a_component_nothing_uses_is_said() {
    let found = with(&[(
        PAGE,
        "    component: Piles {\n        calls: {\n            move: POST /api/errands/{errand_id}/move\n        }\n        settings: {\n            piles_on_screen: 4\n        }\n    }\n",
        "",
    )]);
    assert!(
        found.contains(&format!(
            "{DECLARED} component.unused: No page uses `Piles`"
        )),
        "{found:?}"
    );
}

#[test]
fn a_component_is_its_domains_own_and_in_its_folder() {
    let found = with(&[(DECLARED, "component Piles", "public component Piles")]);
    assert_eq!(found.len(), 1, "{found:?}");
}

#[test]
fn a_mistake_in_a_component_isnt_said_of_the_css_too() {
    let css = ("app.css", ".rail { margin: 0 }\n");
    let mut files = FILES.to_vec();
    files.push(css);
    let of_css = |problems: Vec<String>| -> Vec<String> {
        let own = problems.into_iter().filter(|held| held.contains("app.css"));
        own.collect()
    };
    assert_eq!(of_css(changed(&files, &[])).len(), 1);
    let broken = changed(&files, &[(TEMPLATE, "<p role", "<p onclick=\"go()\" role")]);
    assert_eq!(of_css(broken), Vec::<String>::new());
}

const CARD: &str = "domains/errands/components/errand_card.jadpo";
const CARD_HTML: &str = "domains/errands/components/errand_card.html";
const ERRANDS: &str = "domains/errands/pages/see_errands.jadpo";

/// A list of errands, each drawn as a card by the app.
const CARDS: &[(&str, &str)] = &[
    (
        "domains/errands/types/errand_row.jadpo",
        "use errands/entities { Errand }\n\n/// An errand in the list.\ntype ErrandRow = Output {\n    pick: [Errand.id, Errand.title]\n}\n",
    ),
    (
        "domains/errands/queries/see_every_errand.jadpo",
        "use errands/entities { Errand }\nuse errands/types { ErrandRow }\n\n/// Every errand.\nquery see_every_errand() -> List<ErrandRow> {\n    from: Errand\n    order: [Errand.title asc]\n    limit: 100\n}\n",
    ),
    (
        "domains/errands/routes/api_every_errand.jadpo",
        "use errands/actions { finish_errand }\nuse errands/entities { Errand }\nuse errands/types { ErrandRow }\nuse errands/queries { see_every_errand }\n\n/// Every errand.\nroutes ApiEveryErrand {\n    prefix: /api/every-errand\n\n    /// All of them.\n    GET / {\n        authentication: RouteAuthentication.none\n        output: List<ErrandRow>\n        run: see_every_errand()\n    }\n\n    /// Finishes one.\n    POST /{errand_id: Errand.id}/finish {\n        authentication: RouteAuthentication.none\n        status: SuccessStatus.no_content\n        run: finish_errand(errand_id)\n    }\n}\n",
    ),
    (
        "domains/errands/actions/finish_errand.jadpo",
        "use errands/entities { Errand, ErrandNotFound }\n\n/// Says an errand is done.\naction finish_errand(errand_id: Errand.id) fails ErrandNotFound -> Unit {\n    attempt Errand.update(errand_id) {\n        set: {\n            title: \"Done\"\n        }\n    }\n}\n",
    ),
    (
        ERRANDS,
        "/// Every errand.\npage SeeErrands {\n    path: /errands\n    load: GET /api/every-errand\n    layout: Layout.grid\n    each: {\n        show: [title]\n    }\n}\n",
    ),
    (
        CARD,
        "use errands/types { ErrandRow }\n\n/// An errand in the list.\ncomponent ErrandCard {\n    replaces: Part.card\n    takes: ErrandRow\n}\n",
    ),
    (
        CARD_HTML,
        "<div class=\"top\" data-errand=\"{{ data.id }}\">{{ jadpo.name }}</div>\n<p>{{ words.hint }}</p>\n{{ jadpo.facts }}\n",
    ),
];

/// The board and the list, once the list has its words and `changes` are
/// made.
fn cards(changes: &[(&str, &str, &str)]) -> Vec<String> {
    let mut all = vec![(
        "domains/errands/translations/en_gb.jadpo",
        "translations {\n",
        "translations {\n    see_errands: \"Errands\" {\n        each: \"{title}\" {\n            show: {\n                title: \"To do\"\n            }\n        }\n        none: \"Nothing to do.\"\n    }\n    errand_card: {\n        hint: \"Soon, please.\"\n    }\n",
    )];
    all.extend_from_slice(changes);
    changed(&[FILES, CARDS].concat(), &all)
}

#[test]
fn a_component_draws_cards_in_place_of_jadpo_s() {
    assert_eq!(cards(&[]), Vec::<String>::new());
}

#[track_caller]
fn card(path: &str, from: &str, to: &str, problem: &str) {
    let found = cards(&[(path, from, to)]);
    let problem = format!("{path} {problem}");
    assert!(found.contains(&problem), "{problem}: {found:?}");
}

#[test]
fn a_card_s_component_is_a_template_for_one_record() {
    let rule = "component.declaration_invalid";
    let takes = "    takes: ErrandRow\n";
    card(
        CARD,
        "Part.card",
        "Part.crad",
        &format!("{rule}: `replaces:` doesn't name a part"),
    );
    card(
        CARD,
        "Part.card",
        "Part.header",
        &format!("{rule}: A header is given nothing"),
    );
    card(
        CARD,
        "Part.card",
        "Part.tag",
        &format!("{rule}: `takes:` doesn't name an enum"),
    );
    card(
        CARD,
        takes,
        "    takes: [ErrandRow]\n",
        &format!("{rule}: A card is given one record, not a list"),
    );
    for (item, held) in [
        ("calls", "        move: [errand_id]\n"),
        ("settings", "        wide: true\n"),
    ] {
        card(
            CARD,
            takes,
            &format!("{takes}    {item}: {{\n{held}    }}\n"),
            &format!("{rule}: A component with `replaces:` has no `{item}:`"),
        );
    }
    let mut files = [FILES, CARDS].concat();
    files.push((
        "domains/errands/components/errand_card.js",
        "function start() {}\n",
    ));
    let found = changed(&files, &[]);
    let problem = format!("{CARD} {rule}: `ErrandCard` has a script, and a card has none");
    assert!(found.contains(&problem), "{found:?}");
}

#[test]
fn a_type_has_one_component_for_its_cards_and_a_page_that_lists_it() {
    let mut files = [FILES, CARDS].concat();
    files.push((
        "domains/errands/components/plain_card.jadpo",
        "use errands/types { ErrandRow }\n\n/// The same.\ncomponent PlainCard {\n    replaces: Part.card\n    takes: ErrandRow\n}\n",
    ));
    files.push((
        "domains/errands/components/plain_card.html",
        "{{ jadpo.name }}\n",
    ));
    let found = changed(&files, &[]);
    let both = "domains/errands/components/plain_card.jadpo component.declaration_invalid: `ErrandCard` and `PlainCard` both draw `ErrandRow`";
    assert!(found.contains(&both.to_string()), "{found:?}");

    let unused = "component.unused: No page lists `ErrandRow` as cards";
    let found = cards(&[(ERRANDS, "", "")]);
    assert!(found.contains(&format!("{CARD} {unused}")), "{found:?}");
}

#[test]
fn a_page_does_not_name_a_card_s_component() {
    card(
        ERRANDS,
        "    layout: Layout.grid\n    each: {\n        show: [title]\n    }\n",
        "    component: ErrandCard\n",
        "component.use_invalid: `ErrandCard` draws cards, not a page",
    );
}

#[test]
fn a_card_puts_each_piece_once_where_it_can_go() {
    let name = "{{ jadpo.name }}";
    for (to, message) in [
        ("{{ jadpo.nam }}", "A card has no piece called `nam`"),
        (
            "{{ jadpo.name }}{{ jadpo.name }}",
            "`jadpo.name` is written more than once",
        ),
        (
            "{{ if (data.title == \"x\") }}{{ jadpo.name }}{{ /if }}",
            "`jadpo.name` is only sometimes there",
        ),
        (
            "{{ jadpo.name }}<p>{{ jadpo.say }}</p>",
            "`jadpo.say` can't be in a `<p>`",
        ),
        (
            "<i title=\"{{ jadpo.name }}\"></i>",
            "`jadpo.name` can't be in an attribute",
        ),
    ] {
        card(
            CARD_HTML,
            name,
            to,
            &format!("component.template_invalid: {message}"),
        );
    }
    assert_eq!(
        cards(&[(CARD_HTML, name, "")]),
        [format!(
            "{CARD} component.template_invalid: `ErrandCard` leaves out its records' names"
        )]
    );
    // A heading may hold what a record is called.
    let heading = (CARD_HTML, name, "<h2>{{ jadpo.name }}</h2>");
    assert_eq!(cards(&[heading]), Vec::<String>::new());
    // Only what draws a card has Jadpo's pieces.
    let found = with(&[(
        TEMPLATE,
        "<p role=\"status\"></p>",
        "<div>{{ jadpo.name }}</div>",
    )]);
    let problem = format!(
        "{TEMPLATE} component.template_invalid: `jadpo.name` is for a component with `replaces:`"
    );
    assert!(found.contains(&problem), "{found:?}");
}

#[test]
fn a_card_has_somewhere_for_its_page_s_buttons() {
    let buttons = (
        ERRANDS,
        "        show: [title]\n",
        "        show: [title]\n        actions: {\n            finish: {\n                on_press: POST /api/every-errand/{errand_id}/finish\n            }\n        }\n",
    );
    let problem = format!(
        "{CARD} component.template_invalid: `ErrandCard` leaves out the buttons of `SeeErrands`"
    );
    let found = cards(&[buttons]);
    assert!(found.contains(&problem), "{found:?}");
    let put = (CARD_HTML, "{{ jadpo.facts }}", "{{ jadpo.buttons }}");
    let found = cards(&[buttons, put]);
    assert!(!found.contains(&problem), "{found:?}");
}

/// The list as a table, and what draws its rows.
const TABLE: &[(&str, &str, &str)] = &[
    (
        "domains/errands/entities/errand.jadpo",
        "    title: Text\n",
        "    title: Text\n    note: Text\n",
    ),
    (
        "domains/errands/types/errand_row.jadpo",
        "Errand.title]",
        "Errand.title, Errand.note]",
    ),
    (ERRANDS, "    layout: Layout.grid\n", ""),
    (ERRANDS, "show: [title]", "show: [title, note]"),
    (CARD, "Part.card", "Part.row"),
    (
        CARD_HTML,
        "<div class=\"top\" data-errand=\"{{ data.id }}\">{{ jadpo.name }}</div>\n<p>{{ words.hint }}</p>\n{{ jadpo.facts }}\n",
        "<td>{{ jadpo.name }} {{ words.hint }}</td>\n<td><b>{{ jadpo.title }}</b></td>\n<td>{{ data.note }}</td>\n",
    ),
];

fn rows(changes: &[(&str, &str, &str)]) -> Vec<String> {
    let words = (
        "domains/errands/translations/en_gb.jadpo",
        "                title: \"To do\"\n",
        "                title: \"To do\"\n                note: \"Note\"\n",
    );
    cards(&[&[words], TABLE, changes].concat())
}

#[test]
fn a_table_s_rows_are_a_cell_for_each_column() {
    assert_eq!(rows(&[]), Vec::<String>::new());
    let last = "<td>{{ data.note }}</td>";
    for (to, at, message) in [
        (
            "",
            CARD,
            "`ErrandCard` has 2 cells, and the table of `SeeErrands` has 3 columns",
        ),
        (
            "<div>{{ data.note }}</div>",
            CARD_HTML,
            "A row's `<div>` is in no cell",
        ),
        (
            "<td></td>{{ data.note }}",
            CARD_HTML,
            "This is in no cell of the row",
        ),
        (
            "{{ if (data.title == \"x\") }}<td></td>{{ /if }}",
            CARD_HTML,
            "This cell is only sometimes there",
        ),
        (
            "<td><table><tr><td></td></tr></table></td>",
            CARD,
            "`ErrandCard` has a `<td>` that isn't one of the row's cells",
        ),
        (
            "<td>{{ jadpo.nam }}</td>",
            CARD_HTML,
            "A row has no piece called `nam`",
        ),
    ] {
        let found = rows(&[(CARD_HTML, last, to)]);
        let problem = format!("{at} component.template_invalid: {message}");
        assert_eq!(found, [problem], "{to}");
    }
    // A row is for a table, and a card for any other list.
    let found = rows(&[(ERRANDS, "[title, note]", "[title]")]);
    let unused = format!("{CARD} component.unused: No page lists `ErrandRow` as a table");
    assert!(found.contains(&unused), "{found:?}");
}

const TOP: &str = "domains/errands/components/shop_top.jadpo";
const TOP_HTML: &str = "domains/errands/components/shop_top.html";

/// The board, with a site that has links and a search, and `part` drawn by
/// `html`.
fn part(part: &str, html: &str) -> Vec<String> {
    let declared = format!("/// A part.\ncomponent ShopTop {{\n    replaces: {part}\n}}\n");
    let mut files = [FILES, CARDS].concat();
    files.push((TOP, &declared));
    files.push((TOP_HTML, html));
    files.push((
        "shared/translations/en_gb.jadpo",
        "translations {\n    site: \"Errands\" {\n        header: {\n            all: \"All\"\n        }\n        footer: {\n            all: \"All\"\n        }\n    }\n}\n",
    ));
    let app = (
        "app.jadpo",
        "application {\n",
        "application {\n    site: {\n        header: {\n            all: /errands\n        }\n        footer: {\n            all: /errands\n        }\n    }\n",
    );
    let words = (
        "domains/errands/translations/en_gb.jadpo",
        "translations {\n",
        "translations {\n    see_errands: \"Errands\" {\n        each: \"{title}\" {\n            show: {\n                title: \"To do\"\n            }\n        }\n        none: \"Nothing to do.\"\n    }\n    errand_card: {\n        hint: \"Soon, please.\"\n    }\n",
    );
    changed(&files, &[app, words])
}

#[test]
fn a_header_and_a_footer_have_all_the_site_has() {
    let rule = "component.template_invalid";
    let whole = "<b>{{ jadpo.name }}</b><div>{{ jadpo.links }}</div>";
    let none = Vec::<String>::new();
    assert_eq!(part("Part.header", whole), none);
    assert_eq!(part("Part.footer", "<div>{{ jadpo.links }}</div>"), none);
    for (named, html, at, message) in [
        (
            "Part.header",
            "<b>{{ jadpo.name }}</b>",
            TOP,
            "`ShopTop` leaves out the site's links",
        ),
        (
            "Part.header",
            "<div>{{ jadpo.links }}</div>",
            TOP,
            "`ShopTop` leaves out the site's name",
        ),
        (
            "Part.footer",
            "<p>Hello</p>",
            TOP,
            "`ShopTop` leaves out the site's links",
        ),
        (
            "Part.header",
            "{{ jadpo.name }}{{ if (locale == Locale.en_gb) }}{{ jadpo.links }}{{ /if }}",
            TOP_HTML,
            "`jadpo.links` is only sometimes there",
        ),
        (
            "Part.footer",
            "<p>{{ jadpo.links }}</p>",
            TOP_HTML,
            "`jadpo.links` can't be in a `<p>`",
        ),
    ] {
        let problem = format!("{at} {rule}: {message}");
        assert_eq!(part(named, html), [problem], "{html}");
    }
}

#[test]
fn a_price_and_a_tag_are_drawn_where_a_page_has_one() {
    assert_eq!(
        part("Part.price", "<b>{{ jadpo.now }}</b>{{ jadpo.was }}"),
        [format!("{TOP} component.unused: No page shows a price")]
    );
    assert_eq!(
        part("Part.price", "{{ jadpo.was }}")[0],
        format!("{TOP} component.template_invalid: `ShopTop` leaves out what things cost")
    );
}
