//! An app's own component on its page (area 22, "An app's own components";
//! chunk PG8), as a server draws it from live PostgreSQL and answers its
//! calls: only the calls the page lists, with only the names each sends,
//! each through the route's own checks. What its script does in a browser is
//! tested in one (`jadpo-runtime`'s `tests/page_script/`).
//!
//! The server is the one `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips it.

use std::path::Path;

use serde_json::{Value, json};

use crate::support::cli::Jadpo;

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
        "use errands/types { FindPiles, PileView }\nuse errands/queries { see_piles, piles_by_title }\n\n/// The board.\nroutes ApiPiles {\n    prefix: /api/piles\n\n    /// Its piles.\n    GET / {\n        authentication: RouteAuthentication.none\n        output: List<PileView>\n        run: see_piles()\n    }\n\n    /// A few of them.\n    GET /some {\n        authentication: RouteAuthentication.none\n        input: FindPiles\n        output: Page<PileView>\n        run: piles_by_title(input)\n    }\n}\n",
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
        "domains/errands/types/trolley_stage.jadpo",
        "/// Where a trolley is.\ntype TrolleyStage = Enum {\n    out\n    back\n}\n",
    ),
    (
        "domains/errands/entities/trolley.jadpo",
        "use errands/types { TrolleyStage }\n\n/// A trolley someone took out.\nentity Trolley {\n    id: Uuid\n    spot: Text\n    note: Text?\n    due_on: CalendarDate?\n    stage: TrolleyStage\n\n    lifecycle: {\n        initial: {\n            stage: TrolleyStage.out\n        }\n        transitions: {\n            hand_in: {\n                when: stage == TrolleyStage.out\n                set: {\n                    stage: TrolleyStage.back\n                }\n            }\n        }\n    }\n\n    policy: {\n        read: [Access.public]\n        update: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/errands/types/trolley_view.jadpo",
        "use errands/entities { Trolley }\n\n/// A trolley, as its page shows it.\ntype TrolleyView = Output {\n    pick: [Trolley.spot, Trolley.stage, Trolley.note, Trolley.due_on]\n}\n",
    ),
    (
        "domains/errands/types/park_trolley.jadpo",
        "/// Where a trolley was left.\ntype ParkTrolley = Input {\n    spot: Text\n}\n",
    ),
    (
        "domains/errands/types/find_piles.jadpo",
        "/// Which piles to show.\ntype FindPiles = Input {\n    page_size: PageSize {\n        default: 2\n    }\n    after: PageCursor {\n        optional: true\n    }\n}\n",
    ),
    (
        "domains/errands/queries/trolley_by_id.jadpo",
        "use errands/entities { Trolley, TrolleyNotFound }\nuse errands/types { TrolleyView }\n\n/// One trolley.\nquery trolley_by_id(trolley_id: Trolley.id) fails TrolleyNotFound -> TrolleyView {\n    from: Trolley\n    where: Trolley.id == trolley_id\n    missing: TrolleyNotFound\n}\n",
    ),
    (
        "domains/errands/queries/piles_by_title.jadpo",
        "use errands/entities { Errand, Pile }\nuse errands/types { FindPiles, PileView }\n\n/// Some of the piles, and what is in each.\nquery piles_by_title(input: FindPiles) -> Page<PileView> {\n    from: Pile\n    order: [Pile.title asc]\n    include: {\n        errands: {\n            via: Errand.pile_id\n            order: [Errand.title asc]\n            limit: 100\n        }\n    }\n    page: {\n        size: input.page_size\n        after: input.after\n    }\n}\n",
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
        "domains/errands/components/trolley_map.html",
        "<p class=\"spot\">{{ data.spot }}</p>\n<p data-stage=\"{{ data.stage }}\">It is {{ data.stage }}.</p>\n{{ if (data.stage == TrolleyStage.out) }}<p>Bring it in.</p>{{ else }}<p>Thank you.</p>{{ /if }}\n{{ if (data.note == none or data.due_on == none) }}\n<p>Nothing is planned.</p>\n{{ else }}\n<p>{{ data.note }}, by {{ text.format(data.due_on, format: TimeFormat.date_long) }}</p>\n{{ /if }}\n<p>{{ words.help_text }}</p>\n",
    ),
    (
        "domains/errands/components/trolley_map.js",
        "function start(el, { data, call }) {\n  el.addEventListener('click', () => call.park({ spot: `${data.spot}, by the door` }));\n}\n",
    ),
    (
        "domains/errands/journeys/follow_trolley.jadpo",
        "use errands/components { TrolleyMap }\nuse errands/entities { Trolley }\n\n/// Someone takes a trolley and brings it back.\njourney FollowTrolley {\n    path: /trolleys/{trolley_id}\n    load: GET /api/trolleys/{trolley_id}\n    component: TrolleyMap {\n        calls: {\n            park: POST /api/trolleys/{trolley_id}/spot\n        }\n    }\n\n    stages: Trolley.stage {\n        out: {\n            waits_for: {\n                you: 1h\n            }\n        }\n        back: {\n            ends: Ending.goal\n        }\n    }\n}\n",
    ),
    (
        "domains/errands/pages/see_some_piles.jadpo",
        "use errands/components { Piles }\n\n/// The piles, a few at a time.\npage SeeSomePiles {\n    path: /piles\n    load: GET /api/piles/some\n    component: Piles {\n        calls: {\n            move: POST /api/errands/{errand_id}/move\n        }\n    }\n}\n",
    ),
    (
        "domains/errands/translations/en_gb.jadpo",
        "translations {\n    see_board: \"The board\" {\n        none: \"Nothing to be done.\"\n    }\n    see_some_piles: \"Some piles\" {\n        more: \"More piles\"\n        none: \"No piles.\"\n    }\n    follow_trolley: {\n        stages: {\n            out: \"Your trolley\"\n            back: \"Thanks for bringing it back\"\n        }\n    }\n    trolley_map: {\n        help_text: \"Bring it back when you can.\"\n    }\n    trolley_stage: {\n        out: \"out and about\"\n        back: \"back\"\n    }\n    trolley_not_found: \"That trolley isn't there.\"\n    piles: {\n        help: \"Drag an errand, or move it with the arrow keys.\"\n        moved: \"{errand} is in {pile}.\"\n    }\n    errand_not_found: \"That errand isn't there any more.\"\n    pile_not_found: \"That pile isn't there any more.\"\n    pile_closed: \"That pile is closed, so the errand went back.\"\n}\n",
    ),
    (
        "app.css",
        ".piles {\n    display: grid;\n    gap: var(--size-16);\n}\n",
    ),
];

/// The board, as `jadpo dev` serves it, or built for `target`.
pub(crate) fn files(target: Option<&str>) -> Vec<(&'static str, String)> {
    let mut files: Vec<(&str, String)> = FILES
        .iter()
        .map(|(path, text)| (*path, (*text).to_string()))
        .collect();
    let Some(target) = target else {
        return files;
    };
    let (limits, counted) = match target {
        "wasm" => (
            "        limits: {\n            driver: Driver.cloudflare_rate_limits\n            namespace: 1001\n        }\n",
            "    rate_limits: {\n        store: limits\n    }\n",
        ),
        _ => ("", ""),
    };
    files.push((
        "config.jadpo",
        "config {\n    database_url: PostgresUrl\n}\n".to_string(),
    ));
    let deployed = format!(
        "application {{\n    connections: {{\n{limits}        main: {{\n            driver: Driver.postgres\n            url: config.database_url\n        }}\n    }}\n{counted}    deployables: {{\n        errands: {{\n            serves: [main]\n            target: Target.{target}\n        }}\n    }}\n"
    );
    for (path, text) in &mut files {
        if *path == "app.jadpo" {
            *text = text.replacen("application {\n", &deployed, 1);
        }
    }
    files
}

const TODO: &str = "00000000-0000-4000-8000-0000000000a1";
const DONE: &str = "00000000-0000-4000-8000-0000000000a2";
const SHUT: &str = "00000000-0000-4000-8000-0000000000a3";
const ERRAND: &str = "00000000-0000-4000-8000-0000000000b1";

/// One request, and its answer's status, head and text.
pub(crate) type Send<'a> = &'a dyn Fn(&str, &str, &[(&str, &str)], &str) -> (u16, String, String);

/// The header `name` of an answer that began with `head`.
fn line<'h>(head: &'h str, name: &str) -> &'h str {
    head.lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(held, _)| held.eq_ignore_ascii_case(name))
        .map_or("", |(_, value)| value.trim())
}

/// `text` as an attribute held it.
fn unescaped(text: &str) -> String {
    text.replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// The board, drawn and used as its script uses it.
pub(crate) fn a_board_is_drawn_and_its_errands_are_moved(
    origin: &str,
    send: Send<'_>,
    sql: &dyn Fn(&str),
) {
    sql(&format!(
        "INSERT INTO pile (id, title, closed) VALUES
          ('{TODO}', 'To do', false), ('{DONE}', 'Done & <b>dusted</b>', false),
          ('{SHUT}', 'Shut', true);
         INSERT INTO errand (id, pile_id, title) VALUES ('{ERRAND}', '{TODO}', 'Bench \"A\" <script>');"
    ));
    let get = |path: &str| send("GET", path, &[], "");
    let (status, head, html) = get("/board");
    assert_eq!(status, 200, "{html}");
    assert!(html.contains("<h1>The board</h1>"), "{html}");
    let (_, drawn) = html
        .split_once("<div class=\"component-piles\" ")
        .expect("drawn");

    // Its values are text, in the HTML and in an attribute.
    assert!(
        drawn.contains("Done &amp; &lt;b&gt;dusted&lt;/b&gt;</h2>"),
        "{html}"
    );
    assert!(!html.contains("Bench \"A\" <script>"), "{html}");
    assert!(drawn.contains(&format!("data-pile=\"{TODO}\"")), "{html}");
    assert!(
        drawn.contains(&format!("data-errand=\"{ERRAND}\"")),
        "{html}"
    );

    // Its script is given what it reads, and nothing it doesn't.
    let given = drawn.split_once("data-given=\"").expect("given").1;
    let given: Value =
        serde_json::from_str(&unescaped(given.split_once('"').expect("its end").0)).expect("JSON");
    assert_eq!(
        given,
        json!({
            "words": {
                "help": "Drag an errand, or move it with the arrow keys.",
                "moved": ["", "errand", " is in ", "pile", "."],
            },
            "settings": { "piles_on_screen": 4 },
            "calls": ["move"],
        })
    );
    assert!(drawn.starts_with("data-start=\"errands.piles\" "), "{html}");

    // Each script is let in by its own hash, and served to be kept.
    let tags: Vec<&str> = html.split("<script src=\"").skip(1).collect();
    assert_eq!(tags.len(), 2, "{html}");
    let (path, rest) = tags[1].split_once('"').expect("its path");
    assert!(path.starts_with("/_jadpo/errands-piles-"), "{path}");
    let hash = rest
        .split_once("integrity=\"")
        .and_then(|(_, rest)| rest.split_once('"'))
        .expect("its hash")
        .0;
    let policy = line(&head, "content-security-policy");
    assert!(
        policy.contains(&format!(" '{hash}'; connect-src 'self'")),
        "{policy}"
    );
    assert!(!policy.contains("script-src 'self'"), "{policy}");
    let (status, head, script) = get(path);
    assert_eq!(status, 200);
    assert_eq!(
        line(&head, "content-type"),
        "text/javascript; charset=utf-8"
    );
    assert_eq!(
        line(&head, "cache-control"),
        "public, max-age=31536000, immutable"
    );
    assert_eq!(line(&head, "x-content-type-options"), "nosniff");
    let own = jadpo_value::hash::sha256(script.as_bytes());
    assert_eq!(
        hash,
        format!("sha256-{}", jadpo_value::encoding::to_base64(&own))
    );
    assert!(
        script.starts_with("jadpo.component('errands.piles', "),
        "{script}"
    );

    let call = |sent: &str, headers: &[(&str, &str)]| {
        let mut all = vec![
            ("content-type", "application/x-www-form-urlencoded"),
            ("accept", "application/json"),
        ];
        all.extend_from_slice(headers);
        if headers.is_empty() {
            all.push(("origin", origin));
        }
        send("POST", "/board", &all, sent)
    };
    let sent = |values: &Value| {
        let text: String = values
            .to_string()
            .bytes()
            .map(|byte| format!("%{byte:02X}"))
            .collect();
        format!("_call=move&_sent={text}")
    };
    let pile = |errand: &str| {
        let (_, _, html) = get("/board");
        let (before, _) = html
            .split_once(&format!("data-errand=\"{errand}\""))
            .expect("the errand");
        let (_, pile) = before.rsplit_once("data-pile=\"").expect("its pile");
        pile.split_once('"').expect("its end").0.to_string()
    };

    // Done: what the route answered, never a page.
    let to = |pile: &str| sent(&json!({ "errand_id": ERRAND, "pile_id": pile }));
    let (status, head, body) = call(&format!("{}&_key=call-key-0001", to(DONE)), &[]);
    assert_eq!((status, body.as_str()), (204, ""), "{head}");
    assert_eq!(line(&head, "cache-control"), "no-store");
    assert_eq!(line(&head, "jadpo-page").len(), 8, "{head}");
    assert_eq!(pile(ERRAND), DONE);

    // Refused, in the language files' words, and nothing is moved.
    let (status, head, body) = call(&to(SHUT), &[]);
    assert_eq!(status, 409, "{body}");
    assert_eq!(line(&head, "content-type"), "application/json");
    let error: Value = serde_json::from_str(&body).expect("JSON");
    assert_eq!(error["error"]["code"], "pile_closed");
    assert_eq!(
        error["error"]["message"],
        "That pile is closed, so the errand went back."
    );
    assert_eq!(pile(ERRAND), DONE);

    // The same call twice under one key is one call.
    let again = format!("{}&_key=call-key-0002", to(TODO));
    assert_eq!(call(&again, &[]).0, 204);
    sql(&format!(
        "UPDATE errand SET pile_id = '{DONE}' WHERE id = '{ERRAND}';"
    ));
    assert_eq!(call(&again, &[]).0, 204);
    assert_eq!(pile(ERRAND), DONE);

    // What the page doesn't list is refused before any route is called.
    let good = to(TODO);
    for (what, wrong) in [
        ("another call", good.replace("_call=move", "_call=remove")),
        (
            "a route",
            good.replace("_call=move", "_call=POST+%2Fapi%2Ferrands%2Fx%2Fmove"),
        ),
        (
            "another name",
            sent(&json!({ "errand_id": ERRAND, "pile_id": TODO, "title": "x" })),
        ),
        ("no id", sent(&json!({ "pile_id": TODO }))),
        (
            "an empty id",
            sent(&json!({ "errand_id": "", "pile_id": TODO })),
        ),
        (
            "an id that isn't text",
            sent(&json!({ "errand_id": [ERRAND], "pile_id": TODO })),
        ),
        ("a press too", format!("{good}&_press=.move")),
        ("two calls", format!("{good}&_call=move")),
        ("nothing sent", "_call=move".to_string()),
        ("no JSON", "_call=move&_sent=%7B".to_string()),
        (
            "a name twice",
            format!(
                "_call=move&_sent=%7B%22errand_id%22%3A%22{ERRAND}%22%2C%22pile_id%22%3A%22{TODO}%22%2C%22pile_id%22%3A%22{TODO}%22%7D"
            ),
        ),
        (
            "deep nesting",
            format!("_call=move&_sent={}", "%5B".repeat(5000)),
        ),
    ] {
        let (status, _, body) = call(&wrong, &[]);
        assert_eq!(status, 400, "{what}: {body}");
        let error: Value = serde_json::from_str(&body).expect("JSON");
        assert_eq!(error["error"]["code"], "invalid_request", "{what}");
    }
    // An id is one part of the route's path, whatever is in it.
    let held = |after: &str| format!("{ERRAND}{after}");
    for id in [
        "..".to_string(),
        "../../piles".to_string(),
        "x/move".to_string(),
        "%2e%2e".to_string(),
        "a?b#c".to_string(),
        held("/more"),
        held("/"),
        held("?more"),
        held("%2Fmore"),
    ] {
        let (status, _, body) = call(&sent(&json!({ "errand_id": id, "pile_id": TODO })), &[]);
        assert!(matches!(status, 400 | 404 | 422), "{id}: {status} {body}");
    }
    // The route checks what it is sent, as ever.
    let (status, _, body) = call(&sent(&json!({ "errand_id": ERRAND, "pile_id": 3 })), &[]);
    assert_eq!(status, 422, "{body}");
    // Another site's page can't make the call.
    let (status, _, body) = call(&good, &[("origin", "https://elsewhere.example")]);
    assert_eq!(status, 403, "{body}");
    let (status, _, body) = call(&good, &[("sec-fetch-site", "cross-site")]);
    assert_eq!(status, 403, "{body}");
    assert_eq!(pile(ERRAND), DONE);
}

/// A call too large to read is still answered as a call. workerd answers
/// one before all of it is sent, which its tests' client can't follow, so
/// only the other two hosts are held to this.
pub(crate) fn a_call_too_large_is_answered_as_one(origin: &str, send: Send<'_>) {
    let headers = [
        ("content-type", "application/x-www-form-urlencoded"),
        ("accept", "application/json"),
        ("origin", origin),
    ];
    let large = format!("_call=move&_sent=%7B%7D&_key={}", "x".repeat(1_100_000));
    let (status, _, body) = send("POST", "/board", &headers, &large);
    let start = body.get(..200).unwrap_or(&body);
    assert_eq!(status, 413, "{start}");
    assert!(body.starts_with('{'), "{start}");
}

/// A component on a journey's page, at each stage, and one given a list that
/// comes a page at a time.
pub(crate) fn a_journey_and_a_long_list_have_components(
    origin: &str,
    send: Send<'_>,
    sql: &dyn Fn(&str),
) {
    let trolley = "00000000-0000-4000-8000-0000000000c1";
    sql(&format!(
        "INSERT INTO trolley (id, spot, stage) VALUES ('{trolley}', 'Shed <2>', 'out');"
    ));
    let get = |path: &str| send("GET", path, &[], "");
    let page = format!("/trolleys/{trolley}");
    let (status, _, html) = get(&page);
    assert_eq!(status, 200, "{html}");
    assert!(html.contains("<h1>Your trolley</h1>"), "{html}");
    let (_, drawn) = html
        .split_once("<div class=\"component-trolley-map\" ")
        .expect("drawn");
    assert!(
        drawn.contains("<p class=\"spot\">Shed &lt;2&gt;</p>"),
        "{html}"
    );
    assert!(drawn.contains("Bring it back when you can."), "{html}");
    // An enum in its words, and what may be missing only when it is there.
    let stage = "<p data-stage=\"out\">It is out and about.</p>\n<p>Bring it in.</p>\n";
    assert!(drawn.contains(stage), "{html}");
    assert!(drawn.contains("<p>Nothing is planned.</p>"), "{html}");
    let note = |note: &str, due: &str| {
        sql(&format!(
            "UPDATE trolley SET note = {note}, due_on = {due} WHERE id = '{trolley}';"
        ));
        get(&page).2
    };
    let html = note("'Mind the <wheel>'", "NULL");
    assert!(html.contains("<p>Nothing is planned.</p>"), "{html}");
    let html = note("'Mind the <wheel>'", "'2026-12-29'");
    assert!(
        html.contains("<p>Mind the &lt;wheel&gt;, by 29 December 2026</p>"),
        "{html}"
    );
    assert!(!html.contains("Nothing is planned."), "{html}");
    assert_eq!(html.matches("<script src=\"").count(), 2, "{html}");

    // Its call goes to the journey's address, which gives the route its id.
    let form = [
        ("content-type", "application/x-www-form-urlencoded"),
        ("accept", "application/json"),
        ("origin", origin),
    ];
    let park = |call: &str| {
        let sent = format!("_call={call}&_sent=%7B%22spot%22%3A%22Yard%22%7D");
        send("POST", &page, &form, &sent)
    };
    assert_eq!(park("lose").0, 400);
    let (status, _, body) = park("park");
    assert_eq!(status, 204, "{body}");
    sql(&format!(
        "UPDATE trolley SET stage = 'back' WHERE id = '{trolley}';"
    ));
    let (_, _, html) = get(&page);
    assert!(
        html.contains("<h1>Thanks for bringing it back</h1>")
            && html.contains("<p class=\"spot\">Yard</p>"),
        "{html}"
    );
    // A page that can't be read draws no component.
    let (status, _, html) = get("/trolleys/00000000-0000-4000-8000-0000000000c9");
    assert_eq!(status, 404, "{html}");
    assert!(!html.contains("component-trolley-map"), "{html}");

    // Two piles, a link to the third, and none after that.
    let (status, _, html) = get("/piles");
    assert_eq!(status, 200, "{html}");
    assert_eq!(html.matches(" data-pile=\"").count(), 2, "{html}");
    let (before, rest) = html.split_once(">More piles</a>").expect("a link");
    assert!(before.contains("class=\"component-piles\""), "{html}");
    assert!(!rest.contains("data-pile"), "{html}");
    let (_, next) = before.rsplit_once("href=\"").expect("its address");
    let next = next.split_once('"').expect("its end").0;
    let (status, _, html) = get(&format!("/piles{}", unescaped(next)));
    assert_eq!(status, 200, "{html}");
    assert_eq!(html.matches(" data-pile=\"").count(), 1, "{html}");
    assert!(!html.contains("More piles"), "{html}");
}

/// An app of its own shows the component by itself, and sends its calls
/// (chunk PG27).
fn an_app_has_it_as_a_document_of_its_own(send: Send<'_>) {
    let as_data = crate::page_quality::AS_DATA;
    let (status, _, text) = send("GET", "/board", &[as_data], "");
    assert_eq!(status, 200, "{text}");
    let page: Value = serde_json::from_str(&text).expect("JSON");
    let parts = page["parts"].as_array().into_iter().flatten();
    let mut own = parts.filter(|part| part["kind"] == "component");
    let own = own.next().unwrap_or_else(|| panic!("none: {page}"));
    assert_eq!(own["web_view"], true, "{own}");
    let document = own["document"].as_str().expect("a document");
    for held in [
        "<main><div class=\"component-piles\" data-start=\"errands.piles\" ",
        &format!("data-errand=\"{ERRAND}\""),
        "; form-action 'none'",
        "src=\"/_jadpo/errands-piles-",
    ] {
        assert!(document.contains(held), "{held}: {document}");
    }
    // It asks nothing of the site, and the page around it is the app's.
    for left in [
        "connect-src",
        "frame-ancestors",
        "<h1",
        "csrf",
        "/_jadpo/page-",
    ] {
        assert!(!document.contains(left), "{left}: {document}");
    }
    let call = |headers: &[(&str, &str)]| {
        let mut all = vec![("content-type", "application/x-www-form-urlencoded")];
        all.extend_from_slice(headers);
        let values =
            format!("%7B%22errand_id%22%3A%22{ERRAND}%22%2C%22pile_id%22%3A%22{TODO}%22%7D");
        send(
            "POST",
            "/board",
            &all,
            &format!("_call=move&_sent={values}"),
        )
    };
    let (status, head, text) = call(&[as_data]);
    assert_eq!(status, 204, "{text}");
    assert!(!line(&head, "jadpo-page").is_empty(), "{head}");
    assert_eq!(call(&[]).0, 403);
}

#[test]
fn jadpo_dev_draws_a_component_and_answers_its_calls() {
    if !jadpo_test::live() {
        return;
    }
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("components");
    let _ = std::fs::remove_dir_all(&root);
    crate::sockets::write_at(&root, &files(None));
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        Jadpo::default().dated().succeeds(&root, args);
    }
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server.create_database("components").expect("a database");
    crate::deployable::apply(&url, &crate::deployable::migrations(&root));
    let dev = crate::http::Dev::start_on(&root, &url);
    let send: Send<'_> = &|method, path, headers, body| {
        let reply = dev.send(method, path, headers, body);
        (reply.status, reply.head(), reply.body().to_string())
    };
    a_board_is_drawn_and_its_errands_are_moved("http://localhost", send, &|sql| {
        crate::drawn_people::changed(&url, sql)
    });
    a_call_too_large_is_answered_as_one("http://localhost", send);
    a_journey_and_a_long_list_have_components("http://localhost", send, &|sql| {
        crate::drawn_people::changed(&url, sql)
    });
    an_app_has_it_as_a_document_of_its_own(send);
    // One address may send twenty reports a minute (chunk PG16).
    let here = [("origin", "http://localhost")];
    let report = |_| send("POST", "/_jadpo/report", &here, "{}").0;
    let answered: Vec<u16> = (0..21).map(report).collect();
    assert_eq!(answered[..20], [202; 20]);
    assert_eq!(answered[20], 429);
    crate::page_quality::hold();
}
