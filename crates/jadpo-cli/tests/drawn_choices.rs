//! A form whose choices depend on an earlier answer, and which shows a price
//! that may have changed by the time it is sent (area 22, "Forms"; chunk
//! PG10), filled in as a browser with no script fills it in. The routes here
//! read no store: each id says what it is, and an older price is one the
//! page was sent before.

use std::path::Path;

use jadpo_runtime::http::Response;

use crate::drawn_forms::{at, escaped, filled, has};
use crate::drawn_kept::posted;
use crate::drawn_people::{Send, heading};
use crate::served_openapi::{get_with, project};
use crate::support::cli::Jadpo;

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        "use coats/failures { ToteBought }\n\napplication {\n    apis: {\n        main: {\n            prefix: /api\n        }\n    }\n    keeps: {\n        tote_id: {\n            made_by: POST /api/coats/totes\n            lasts: 30d\n            renewed_on: [ToteBought]\n        }\n    }\n}\n\nlocales {\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}\n",
    ),
    (
        "domains/coats/types/stage.jadpo",
        "/// Where a purchase is.\ntype Stage = Enum {\n    packing\n    delivered\n}\n",
    ),
    (
        "domains/coats/entities/tote.jadpo",
        "/// What someone is buying with it.\nentity Tote {\n    id: Uuid\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/coats/entities/dye.jadpo",
        "/// A colour coats come in.\nentity Dye {\n    id: Uuid\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/coats/entities/cut.jadpo",
        "/// A size of one colour.\nentity Cut {\n    id: Uuid\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/coats/entities/purchase.jadpo",
        "use coats/types { Stage }\n\n/// A coat on its way.\nentity Purchase {\n    id: Uuid\n    stage: Stage\n\n    lifecycle: {\n        initial: {\n            stage: Stage.packing\n        }\n        transitions: {\n            deliver: {\n                when: stage == Stage.packing\n                set: {\n                    stage: Stage.delivered\n                }\n            }\n        }\n    }\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/coats/failures/tote_bought.jadpo",
        "/// It was paid for already.\ntype ToteBought = Failure {\n    kind: FailureKind.conflict\n}\n",
    ),
    (
        "domains/coats/failures/cost_changed.jadpo",
        "/// It costs something else by now.\ntype CostChanged = Failure {\n    kind: FailureKind.conflict\n}\n",
    ),
    (
        "domains/coats/failures/dye_dropped.jadpo",
        "/// Nothing is made in it any more.\ntype DyeDropped = Failure {\n    kind: FailureKind.not_found\n}\n",
    ),
    (
        "domains/coats/types/dye_view.jadpo",
        "use coats/entities { Dye }\n\n/// A colour to choose.\ntype DyeView = Output {\n    id: Dye.id\n    name: Text\n}\n",
    ),
    (
        "domains/coats/types/cut_view.jadpo",
        "use coats/entities { Cut }\n\n/// A size to choose.\ntype CutView = Output {\n    id: Cut.id\n    name: Text\n    in_stock: Int\n}\n",
    ),
    (
        "domains/coats/types/cost_view.jadpo",
        "/// What one costs.\ntype CostView = Output {\n    cost: Money\n}\n",
    ),
    (
        "domains/coats/types/tote_view.jadpo",
        "use coats/entities { Tote }\n\n/// What else is in it.\ntype ToteView = Output {\n    id: Tote.id\n    coat_count: Int\n}\n",
    ),
    (
        "domains/coats/types/purchase_view.jadpo",
        "use coats/entities { Purchase }\nuse coats/types { Stage }\n\n/// A purchase.\ntype PurchaseView = Output {\n    id: Purchase.id\n    stage: Stage\n}\n",
    ),
    (
        "domains/coats/types/purchase_input.jadpo",
        "use coats/entities { Cut, Dye }\n\n/// What someone buys, and what they were shown.\ntype PurchaseInput = Input {\n    dye_id: Dye.id\n    cut_id: Cut.id\n    street: Text {\n        min_length: 1\n        max_length: 80\n    }\n    cost: Money\n    coat_count: Int\n}\n",
    ),
    (
        "domains/coats/actions/list_dyes.jadpo",
        r#"use coats/entities { Dye }
use coats/types { DyeView }

/// Every colour.
action list_dyes() -> List<DyeView> {
    return [
        DyeView {
            id: Dye.id(Uuid("00000000-0000-4000-8000-0000000000a1"))
            name: "Moss"
        },
        DyeView {
            id: Dye.id(Uuid("00000000-0000-4000-8000-0000000000a2"))
            name: "Slate"
        },
        DyeView {
            id: Dye.id(Uuid("00000000-0000-4000-8000-0000000000a3"))
            name: "Rust"
        }
    ]
}
"#,
    ),
    (
        "domains/coats/actions/list_cuts.jadpo",
        r#"use coats/entities { Cut, Dye }
use coats/failures { DyeDropped }
use coats/types { CutView }

/// The sizes one colour comes in.
action list_cuts(dye_id: Dye.id) fails DyeDropped -> List<CutView> {
    if (dye_id == Dye.id(Uuid("00000000-0000-4000-8000-0000000000a3"))) {
        reject DyeDropped
    }
    var large: CutView = CutView {
        id: Cut.id(Uuid("00000000-0000-4000-8000-0000000000c2"))
        name: "Large"
        in_stock: 4
    }
    if (dye_id == Dye.id(Uuid("00000000-0000-4000-8000-0000000000a1"))) {
        return [
            CutView {
                id: Cut.id(Uuid("00000000-0000-4000-8000-0000000000c1"))
                name: "Small"
                in_stock: 2
            },
            large
        ]
    }
    return [
        CutView {
            id: Cut.id(Uuid("00000000-0000-4000-8000-0000000000c3"))
            name: "Tiny"
            in_stock: 0
        },
        large
    ]
}
"#,
    ),
    (
        "domains/coats/actions/show_cost.jadpo",
        r#"use coats/entities { Cut }
use coats/types { CostView }

/// What one size costs now.
action show_cost(cut_id: Cut.id) -> CostView {
    if (cut_id == Cut.id(Uuid("00000000-0000-4000-8000-0000000000c1"))) {
        return CostView {
            cost: money.from_minor(4000, Currency.gbp)
        }
    }
    return CostView {
        cost: money.from_minor(4500, Currency.gbp)
    }
}
"#,
    ),
    (
        "domains/coats/actions/start_tote.jadpo",
        "use coats/entities { Tote }\nuse coats/types { ToteView }\n\n/// Makes an empty one.\naction start_tote() -> ToteView {\n    return ToteView {\n        id: Tote.id(Uuid(\"00000000-0000-4000-8000-0000000000b1\"))\n        coat_count: 0\n    }\n}\n",
    ),
    (
        "domains/coats/actions/show_tote.jadpo",
        r#"use coats/entities { Tote }
use coats/failures { ToteBought }
use coats/types { ToteView }

/// What is in one.
action show_tote(tote_id: Tote.id) fails ToteBought -> ToteView {
    if (tote_id == Tote.id(Uuid("00000000-0000-4000-8000-0000000000b9"))) {
        reject ToteBought
    }
    return ToteView {
        id: tote_id
        coat_count: 1
    }
}
"#,
    ),
    (
        "domains/coats/actions/buy_coat.jadpo",
        r#"use coats/actions { show_cost }
use coats/entities { Purchase, Tote }
use coats/failures { CostChanged, ToteBought }
use coats/types { PurchaseInput, PurchaseView, Stage }

/// Buys a coat for what the buyer was shown.
action buy_coat(tote_id: Tote.id, input: PurchaseInput) fails CostChanged, ToteBought -> PurchaseView {
    if (tote_id == Tote.id(Uuid("00000000-0000-4000-8000-0000000000b9"))) {
        reject ToteBought
    }
    var shown: Money = input.cost
    var now: Money = show_cost(input.cut_id).cost
    if (shown != now) {
        reject CostChanged
    }
    return PurchaseView {
        id: Purchase.id(Uuid("00000000-0000-4000-8000-0000000000d1"))
        stage: Stage.packing
    }
}
"#,
    ),
    (
        "domains/coats/actions/show_purchase.jadpo",
        "use coats/entities { Purchase }\nuse coats/types { PurchaseView, Stage }\n\n/// One purchase.\naction show_purchase(purchase_id: Purchase.id) -> PurchaseView {\n    return PurchaseView {\n        id: purchase_id\n        stage: Stage.packing\n    }\n}\n",
    ),
    (
        "domains/coats/routes/api_coats.jadpo",
        r"use coats/actions { buy_coat, list_cuts, list_dyes, show_cost, show_purchase, show_tote, start_tote }
use coats/entities { Cut, Dye, Purchase, Tote }
use coats/types { CostView, CutView, DyeView, PurchaseInput, PurchaseView, ToteView }

/// Coats and who buys them.
routes ApiCoats {
    prefix: /api/coats

    /// Every colour.
    GET /dyes {
        authentication: RouteAuthentication.none
        output: List<DyeView>
        run: list_dyes()
    }

    /// The sizes of one.
    GET /dyes/{dye_id: Dye.id}/cuts {
        authentication: RouteAuthentication.none
        output: List<CutView>
        run: list_cuts(dye_id)
    }

    /// What one costs.
    GET /cuts/{cut_id: Cut.id}/cost {
        authentication: RouteAuthentication.none
        output: CostView
        run: show_cost(cut_id)
    }

    /// A new tote.
    POST /totes {
        authentication: RouteAuthentication.none
        output: ToteView
        run: start_tote()
    }

    /// One tote.
    GET /totes/{tote_id: Tote.id} {
        authentication: RouteAuthentication.none
        output: ToteView
        run: show_tote(tote_id)
    }

    /// Buys a coat.
    POST /totes/{tote_id: Tote.id}/purchases {
        authentication: RouteAuthentication.none
        input: PurchaseInput
        output: PurchaseView
        run: buy_coat(tote_id, input)
    }

    /// One purchase.
    GET /purchases/{purchase_id: Purchase.id} {
        authentication: RouteAuthentication.none
        output: PurchaseView
        run: show_purchase(purchase_id)
    }
}
",
    ),
    (
        "domains/coats/entities/coat.jadpo",
        "/// A coat, in every colour and size.\nentity Coat {\n    id: Uuid\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/coats/types/coat_view.jadpo",
        "use coats/entities { Coat }\n\n/// A coat.\ntype CoatView = Output {\n    id: Coat.id\n    name: Text\n}\n",
    ),
    (
        "domains/coats/types/line_input.jadpo",
        "use coats/entities { Cut, Dye }\n\n/// What goes in a tote.\ntype LineInput = Input {\n    count: Int {\n        min: 1\n        max: 9\n    }\n    dye_id: Dye.id\n    cut_id: Cut.id\n}\n",
    ),
    (
        "domains/coats/actions/show_coat.jadpo",
        "use coats/entities { Coat }\nuse coats/types { CoatView }\n\n/// One coat.\naction show_coat(coat_id: Coat.id) -> CoatView {\n    return CoatView {\n        id: coat_id\n        name: \"Harbour coat\"\n    }\n}\n",
    ),
    (
        "domains/coats/actions/list_coat_dyes.jadpo",
        r#"use coats/actions { list_dyes }
use coats/entities { Coat, Dye }
use coats/types { DyeView }

/// The colours one coat comes in.
action list_coat_dyes(coat_id: Coat.id) -> List<DyeView> {
    if (coat_id == Coat.id(Uuid("00000000-0000-4000-8000-0000000000e2"))) {
        return [
            DyeView {
                id: Dye.id(Uuid("00000000-0000-4000-8000-0000000000a2"))
                name: "Slate"
            }
        ]
    }
    return list_dyes()
}
"#,
    ),
    (
        "domains/coats/actions/list_coat_cuts.jadpo",
        "use coats/actions { list_cuts }\nuse coats/entities { Coat, Dye }\nuse coats/failures { DyeDropped }\nuse coats/types { CutView }\n\n/// The sizes of one coat in one colour.\naction list_coat_cuts(coat_id: Coat.id, dye_id: Dye.id) fails DyeDropped -> List<CutView> {\n    return attempt list_cuts(dye_id)\n}\n",
    ),
    (
        "domains/coats/actions/add_coat.jadpo",
        r#"use coats/entities { Tote }
use coats/failures { ToteBought }
use coats/types { LineInput }

/// Puts coats in a tote.
action add_coat(tote_id: Tote.id, input: LineInput) fails ToteBought -> Unit {
    if (tote_id == Tote.id(Uuid("00000000-0000-4000-8000-0000000000b9"))) {
        reject ToteBought
    }
}
"#,
    ),
    (
        "domains/coats/routes/api_shelf.jadpo",
        r"use coats/actions { add_coat, list_coat_cuts, list_coat_dyes, show_coat }
use coats/entities { Coat, Dye, Tote }
use coats/types { CoatView, CutView, DyeView, LineInput }

/// Looking at a coat, and putting it in a tote.
routes ApiShelf {
    prefix: /api/shelf

    /// One coat.
    GET /{coat_id: Coat.id} {
        authentication: RouteAuthentication.none
        output: CoatView
        run: show_coat(coat_id)
    }

    /// The colours it comes in.
    GET /{coat_id: Coat.id}/dyes {
        authentication: RouteAuthentication.none
        output: List<DyeView>
        run: list_coat_dyes(coat_id)
    }

    /// Its sizes in one of them.
    GET /{coat_id: Coat.id}/dyes/{dye_id: Dye.id}/cuts {
        authentication: RouteAuthentication.none
        output: List<CutView>
        run: list_coat_cuts(coat_id, dye_id)
    }

    /// Puts coats in a tote.
    POST /totes/{tote_id: Tote.id}/lines {
        authentication: RouteAuthentication.none
        input: LineInput
        status: SuccessStatus.no_content
        run: add_coat(tote_id, input)
    }
}
",
    ),
    (
        "domains/coats/pages/choose_coat.jadpo",
        r"use coats/types { CutView, DyeView }

/// A coat to choose.
page ChooseCoat {
    path: /coats/{coat_id}
    load: GET /api/shelf/{coat_id}
    actions: {
        add: {
            on_press: POST /api/shelf/totes/{tote_id}/lines
            fields: {
                count: {}
                dye_id: {
                    from: GET /api/shelf/{coat_id}/dyes
                    name: DyeView.name
                }
                cut_id: {
                    from: GET /api/shelf/{coat_id}/dyes/{dye_id}/cuts
                    name: CutView.name
                    left: CutView.in_stock
                }
            }
            goes_to: /tote
        }
    }
}
",
    ),
    (
        "domains/coats/pages/see_tote.jadpo",
        "/// What someone has chosen.\npage SeeTote {\n    path: /tote\n    load: GET /api/coats/totes/{tote_id}\n}\n",
    ),
    (
        "domains/coats/journeys/get_coat.jadpo",
        r"use coats/entities { Purchase }
use coats/types { CostView, CutView, DyeView, ToteView }

/// Someone buys a coat and it arrives.
journey GetCoat {
    path: /purchases/{purchase_id}
    load: GET /api/coats/purchases/{purchase_id}

    form: {
        on_submit: POST /api/coats/totes/{tote_id}/purchases
        steps: {
            colour: {
                fields: {
                    dye_id: {
                        from: GET /api/coats/dyes
                        name: DyeView.name
                    }
                }
            }
            where_to: {
                fields: [street]
            }
            size: {
                fields: {
                    cut_id: {
                        from: GET /api/coats/dyes/{dye_id}/cuts
                        name: CutView.name
                        left: CutView.in_stock
                    }
                }
            }
        }
        agrees_to: {
            cost: {
                from: GET /api/coats/cuts/{cut_id}/cost
                name: CostView.cost
            }
            coat_count: {
                from: GET /api/coats/totes/{tote_id}
                name: ToteView.coat_count
            }
        }
        if_refused: {
            CostChanged: {
                back_to: check
            }
        }
    }

    stages: Purchase.stage {
        packing: {
            waits_for: {
                shop: 1d
            }
        }
        delivered: {
            ends: Ending.goal
        }
    }
}
",
    ),
    (
        "domains/coats/translations/en_gb.jadpo",
        r#"translations {
    choose_coat: "{name}" {
        actions: {
            add: "Add it" {
                fields: {
                    count: "How many"
                    dye_id: "Colour" {
                        none: "No colours today."
                    }
                    cut_id: "Size" {
                        none: "Nothing in that colour."
                        left: {
                            some: "{in_stock} left"
                            none: "Sold out"
                        }
                    }
                }
            }
        }
    }
    see_tote: "Your tote" {
        none: "Nothing in your tote"
    }
    get_coat: {
        form: {
            steps: {
                colour: "Which colour?" {
                    fields: {
                        dye_id: "Colour" {
                            none: "No coats today."
                        }
                    }
                }
                where_to: "Where to?" {
                    fields: {
                        street: "Street"
                    }
                }
                size: "Which size?" {
                    fields: {
                        cut_id: "Size" {
                            none: "Nothing in that colour."
                            left: {
                                some: "{in_stock} left"
                                none: "Sold out"
                            }
                        }
                    }
                }
            }
            agrees_to: {
                cost: "To pay"
                coat_count: "Coats before this one"
            }
            check: "Is that right?" {
                send: "Buy it"
            }
        }
        stages: {
            packing: "We're packing it"
            delivered: "It has arrived"
        }
    }
    cost_changed: "It costs something else now."
    dye_dropped: "We stopped making that colour."
    tote_bought: "That was bought already."
}
"#,
    ),
    (
        "policy.jadpo",
        "use coats\n\npolicy {\n    actions: {\n        coats.add_coat: [Access.public]\n        coats.buy_coat: [Access.public]\n        coats.list_coat_cuts: [Access.public]\n        coats.list_coat_dyes: [Access.public]\n        coats.list_cuts: [Access.public]\n        coats.list_dyes: [Access.public]\n        coats.show_coat: [Access.public]\n        coats.show_cost: [Access.public]\n        coats.show_purchase: [Access.public]\n        coats.show_tote: [Access.public]\n        coats.start_tote: [Access.public]\n    }\n}\n",
    ),
];

const MOSS: &str = "00000000-0000-4000-8000-0000000000a1";
const SLATE: &str = "00000000-0000-4000-8000-0000000000a2";
const RUST: &str = "00000000-0000-4000-8000-0000000000a3";
const SMALL: &str = "00000000-0000-4000-8000-0000000000c1";
const LARGE: &str = "00000000-0000-4000-8000-0000000000c2";
const TINY: &str = "00000000-0000-4000-8000-0000000000c3";
const TOTE: &str = "__Host-jadpo_kept_tote_id=00000000-0000-4000-8000-0000000000b1";
const BOUGHT: &str = "__Host-jadpo_kept_tote_id=00000000-0000-4000-8000-0000000000b9";

/// Presses `go` on the form drawn as `html`, with `answers` in place of
/// what it holds.
fn go(root: &Path, cookie: &str, html: &str, answers: &[(&str, &str)], go: &str) -> Response {
    let mut fields = filled(html);
    for (name, value) in answers {
        fields.retain(|(held, _)| held != name);
        fields.push(((*name).to_string(), (*value).to_string()));
    }
    fields.push(("_go".to_string(), go.to_string()));
    posted(root, "/purchases", cookie, &fields)
}

fn opened(root: &Path) -> String {
    at(
        &get_with(root, "/purchases", &[("cookie", TOTE)]),
        200,
        "Which colour?",
    )
}

/// The form with each question answered, where the answers are checked.
fn checked(root: &Path, cookie: &str, dye: &str, cut: &str) -> Response {
    let html = go(root, cookie, &opened(root), &[("dye_id", dye)], "next");
    let html = at(&html, 200, "Where to?");
    let html = go(root, cookie, &html, &[("street", "Mill Lane")], "next");
    let html = at(&html, 200, "Which size?");
    go(root, cookie, &html, &[("cut_id", cut)], "next")
}

#[test]
fn what_there_is_to_choose_depends_on_an_earlier_answer() {
    let (_dir, root) = project(FILES);
    let asked = |dye: &str| {
        let html = go(&root, TOTE, &opened(&root), &[("dye_id", dye)], "next");
        let html = at(&html, 200, "Where to?");
        go(&root, TOTE, &html, &[("street", "Mill Lane")], "next")
    };
    let moss = at(&asked(MOSS), 200, "Which size?");
    has(&moss, &["Small", "2 left", "Large", "4 left"]);
    assert!(!moss.contains("Tiny"), "{moss}");
    // What has sold out is shown, and can't be chosen.
    let slate = at(&asked(SLATE), 200, "Which size?");
    has(&slate, &["Tiny", "Sold out", "disabled"]);
    assert!(!slate.contains("Small"), "{slate}");
    let taken = go(&root, TOTE, &slate, &[("cut_id", TINY)], "next");
    at(&taken, 422, "Which size?");

    // A colour whose sizes the app refuses is answered again, with the
    // refusal's own words beside it.
    let dropped = at(&asked(RUST), 404, "Which colour?");
    has(&dropped, &["We stopped making that colour.", "Mill Lane"]);
    crate::page_quality::hold();
}

#[test]
fn a_changed_answer_asks_again_for_what_depended_on_it() {
    let (_dir, root) = project(FILES);
    let html = at(&checked(&root, TOTE, MOSS, SMALL), 200, "Is that right?");
    let html = go(&root, TOTE, &html, &[], "change.dye_id");
    let html = at(&html, 200, "Which colour?");
    let again = go(&root, TOTE, &html, &[("dye_id", SLATE)], "next");
    let html = at(&again, 422, "Which size?");
    assert!(!html.contains(" checked"), "{html}");
    let html = go(&root, TOTE, &html, &[("cut_id", LARGE)], "next");
    let html = at(&html, 200, "Is that right?");
    has(&html, &["Slate", "Large", "£45.00"]);

    // One that is still offered is kept.
    let html = go(&root, TOTE, &html, &[], "change.dye_id");
    let html = at(&html, 200, "Which colour?");
    let kept = go(&root, TOTE, &html, &[("dye_id", MOSS)], "next");
    has(&at(&kept, 200, "Is that right?"), &["Moss", "Large"]);
    crate::page_quality::hold();
}

#[test]
fn a_choice_is_never_drawn_for_an_answer_nobody_gave() {
    let (_dir, root) = project(FILES);
    let html = go(&root, TOTE, &opened(&root), &[("dye_id", MOSS)], "next");
    let html = at(&html, 200, "Where to?");
    for made_up in ["", "..", "mauve", "../cuts"] {
        let sent = [("dye_id", made_up), ("street", "Mill Lane")];
        at(&go(&root, TOTE, &html, &sent, "next"), 422, "Which colour?");
    }
    // One that could be a colour, and isn't one here.
    let sent = [("dye_id", SMALL), ("street", "Mill Lane")];
    at(&go(&root, TOTE, &html, &sent, "next"), 422, "Which colour?");
    crate::page_quality::hold();
}

#[test]
fn what_someone_agrees_to_is_sent_as_it_was_shown() {
    let (_dir, root) = project(FILES);
    let html = at(&checked(&root, TOTE, MOSS, SMALL), 200, "Is that right?");
    has(
        &html,
        &["To pay", "£40.00", "Coats before this one", "Buy it"],
    );

    // The page was drawn when it cost less.
    let mut older = filled(&html);
    let price = older
        .iter_mut()
        .find(|(name, _)| name == "_agreed.cost")
        .expect("the price is sent");
    let was = price.1.replace("40", "38");
    assert_ne!(was, price.1);
    let sent = go(&root, TOTE, &html, &[("_agreed.cost", &was)], "send");
    let html = at(&sent, 409, "Is that right?");
    has(&html, &["It costs something else now.", "£40.00", "Small"]);
    // Sending it again agrees to what is shown now.
    let sent = go(&root, TOTE, &html, &[], "send");
    assert_eq!(sent.status, 303, "{}", String::from_utf8_lossy(&sent.body));

    // Nothing is sent for one that was made up or left out.
    for made_up in ["", "cheap", "{}"] {
        let html = at(&checked(&root, TOTE, MOSS, SMALL), 200, "Is that right?");
        let sent = go(&root, TOTE, &html, &[("_agreed.cost", made_up)], "send");
        assert!(
            (400..500).contains(&sent.status),
            "{made_up}: {}",
            sent.status
        );
        has(&at(&sent, sent.status, "Is that right?"), &["£40.00"]);
    }
    crate::page_quality::hold();
}

/// `FILES`, where what a coat costs depends on how soon it is wanted too.
fn in_a_hurry() -> Vec<(&'static str, String)> {
    let mut files: Vec<(&str, String)> = FILES
        .iter()
        .map(|(path, text)| (*path, (*text).to_string()))
        .collect();
    let mut change = |path: &str, from: &str, to: &str| {
        let text = files.iter_mut().find(|(held, _)| held.ends_with(path));
        let (_, text) = text.expect("the file");
        assert_eq!(text.matches(from).count(), 1, "{path}: {from}");
        *text = text.replace(from, to);
    };
    let input = "types/purchase_input.jadpo";
    change(
        input,
        "{ Cut, Dye }",
        "{ Cut, Dye }\nuse coats/types { Hurry }",
    );
    change(
        input,
        "    cost: Money",
        "    hurry: Hurry\n    cost: Money",
    );
    let show = "actions/show_cost.jadpo";
    change(show, "{ CostView }", "{ CostInput, CostView, Hurry }");
    change(show, "(cut_id: Cut.id)", "(input: CostInput)");
    change(
        show,
        "    if (cut_id ==",
        "    if (input.hurry == Hurry.soon) {\n        return CostView {\n            cost: money.from_minor(9900, Currency.gbp)\n        }\n    }\n    if (input.cut_id ==",
    );
    let buy = "actions/buy_coat.jadpo";
    change(buy, "{ PurchaseInput,", "{ CostInput, PurchaseInput,");
    change(
        buy,
        "show_cost(input.cut_id).cost",
        "show_cost(CostInput {\n        cut_id: input.cut_id\n        hurry: input.hurry\n    }).cost",
    );
    let routes = "routes/api_coats.jadpo";
    change(routes, "{ CostView,", "{ CostInput, CostView,");
    change(
        routes,
        "/cuts/{cut_id: Cut.id}/cost {",
        "/cost {\n        input: CostInput",
    );
    change(routes, "show_cost(cut_id)", "show_cost(input)");
    change(routes, "{ Cut, Dye,", "{ Dye,");
    let page = "journeys/get_coat.jadpo";
    change(page, "[street]", "[street, hurry]");
    change(page, "/api/coats/cuts/{cut_id}/cost", "/api/coats/cost");
    change(
        "coats/translations/en_gb.jadpo",
        "                        street: \"Street\"\n",
        "                        street: \"Street\"\n                        hurry: \"How soon?\"\n",
    );
    change(
        "coats/translations/en_gb.jadpo",
        "    cost_changed:",
        "    hurry: {\n        usual: \"In a week\"\n        soon: \"Tomorrow\"\n    }\n    cost_changed:",
    );
    files.push((
        "domains/coats/types/hurry.jadpo",
        "/// How soon a coat is wanted.\ntype Hurry = Enum {\n    usual\n    soon\n}\n".to_string(),
    ));
    files.push((
        "domains/coats/types/cost_input.jadpo",
        "use coats/entities { Cut }\nuse coats/types { Hurry }\n\n/// What a coat's cost depends on.\ntype CostInput = Input {\n    cut_id: Cut.id\n    hurry: Hurry\n}\n".to_string(),
    ));
    files
}

#[test]
fn what_someone_agrees_to_depends_on_an_answer_no_address_can_hold() {
    let files = in_a_hurry();
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (*path, text.as_str()))
        .collect();
    let (_dir, root) = project(&files);
    for (hurry, cost) in [("usual", "£40.00"), ("soon", "£99.00")] {
        let html = go(&root, TOTE, &opened(&root), &[("dye_id", MOSS)], "next");
        let html = at(&html, 200, "Where to?");
        let sent = [("street", "Mill Lane"), ("hurry", hurry)];
        let html = at(&go(&root, TOTE, &html, &sent, "next"), 200, "Which size?");
        let html = go(&root, TOTE, &html, &[("cut_id", SMALL)], "next");
        let html = at(&html, 200, "Is that right?");
        has(&html, &["To pay", cost]);
        let sent = go(&root, TOTE, &html, &[], "send");
        assert_eq!(sent.status, 303, "{}", String::from_utf8_lossy(&sent.body));
    }
    crate::page_quality::hold();
}

#[test]
fn what_a_browser_keeps_is_made_to_show_what_it_comes_to() {
    let (_dir, root) = project(FILES);
    for cookie in ["", BOUGHT] {
        let checked = checked(&root, cookie, MOSS, SMALL);
        at(&checked, 200, "Is that right?");
        let kept = checked
            .headers
            .iter()
            .any(|(name, value)| name == "set-cookie" && value.starts_with(TOTE));
        assert!(kept, "{:?}", checked.headers);
    }
    crate::page_quality::hold();
}

/// The coats, as `jadpo dev` serves them, or built for `target`.
pub(crate) fn files(target: Option<&str>) -> Vec<(&'static str, String)> {
    let mut files: Vec<(&str, String)> = FILES
        .iter()
        .map(|(path, text)| (*path, (*text).to_string()))
        .collect();
    let Some(target) = target else {
        return files;
    };
    let (limits, counted) = if target == "wasm" {
        (
            "        limits: {\n            driver: Driver.cloudflare_rate_limits\n            namespace: 1001\n        }\n",
            "    rate_limits: {\n        store: limits\n    }\n",
        )
    } else {
        ("", "")
    };
    let deployed = format!(
        "application {{\n    connections: {{\n{limits}        main: {{\n            driver: Driver.postgres\n            url: config.database_url\n        }}\n    }}\n{counted}    deployables: {{\n        coats: {{\n            serves: [main]\n            target: Target.{target}\n        }}\n    }}\n"
    );
    for (path, text) in &mut files {
        if *path == "app.jadpo" {
            *text = text.replace("application {\n", &deployed);
        }
    }
    files.push((
        "config.jadpo",
        "config {\n    database_url: PostgresUrl\n}\n".to_string(),
    ));
    files
}

/// Someone with no script buys a coat, on whatever host `send` reaches: the
/// sizes follow the colour, a dropped colour is chosen again, and a price
/// that changed since the page was drawn is agreed to again.
pub(crate) fn a_coat_is_chosen_and_bought(origin: &str, send: Send<'_>) {
    let go = |html: &str, answers: &[(&str, &str)], go: &str| {
        let mut fields = filled(html);
        for (name, value) in answers {
            fields.retain(|(held, _)| held != name);
            fields.push(((*name).to_string(), (*value).to_string()));
        }
        fields.push(("_go".to_string(), go.to_string()));
        let body: Vec<String> = fields
            .iter()
            .map(|(name, value)| format!("{name}={}", escaped(value)))
            .collect();
        let headers = [
            ("content-type", "application/x-www-form-urlencoded"),
            ("origin", origin),
            ("cookie", TOTE),
        ];
        send("POST", "/purchases", &headers, &body.join("&"))
    };
    let drawn = |(status, html): (u16, String), expected: (u16, &str)| {
        assert_eq!((status, heading(&html)), expected, "{html}");
        html
    };
    let first = send("GET", "/purchases", &[("cookie", TOTE)], "");
    let html = drawn(first, (200, "Which colour?"));
    let html = drawn(go(&html, &[("dye_id", RUST)], "next"), (200, "Where to?"));
    let html = go(&html, &[("street", "Mill Lane")], "next");
    let html = drawn(html, (404, "Which colour?"));
    has(&html, &["We stopped making that colour."]);
    // The other answers are still filled in.
    let html = drawn(go(&html, &[("dye_id", MOSS)], "next"), (200, "Where to?"));
    has(&html, &["Mill Lane"]);
    let html = drawn(go(&html, &[], "next"), (200, "Which size?"));
    has(&html, &["Small", "2 left", "Large"]);
    let html = go(&html, &[("cut_id", SMALL)], "next");
    let html = drawn(html, (200, "Is that right?"));
    has(&html, &["To pay", "£40.00", "Coats before this one"]);
    let price = filled(&html)
        .into_iter()
        .find(|(name, _)| name == "_agreed.cost")
        .expect("the price is sent")
        .1;
    let was = price.replace("40", "38");
    let html = go(&html, &[("_agreed.cost", &was)], "send");
    let html = drawn(html, (409, "Is that right?"));
    has(&html, &["It costs something else now.", "£40.00"]);
    let (status, html) = go(&html, &[], "send");
    assert_eq!(status, 303, "{html}");
    a_coat_is_put_in_a_tote(origin, send);
}

const COAT: &str = "/coats/00000000-0000-4000-8000-0000000000e1";

/// Someone with no script chooses a coat on its own page: each press asks
/// for what depends on the last answer, and only the one that has them all
/// calls the route.
fn a_coat_is_put_in_a_tote(origin: &str, send: Send<'_>) {
    let press = |html: &str, answers: &[(&str, &str)]| {
        let mut fields = filled(html);
        for (name, value) in answers {
            fields.retain(|(held, _)| held != name);
            fields.push(((*name).to_string(), (*value).to_string()));
        }
        fields.push(("_press".to_string(), pressed(html)));
        let body: Vec<String> = fields
            .iter()
            .map(|(name, value)| format!("{name}={}", escaped(value)))
            .collect();
        let headers = [
            ("content-type", "application/x-www-form-urlencoded"),
            ("origin", origin),
            ("cookie", TOTE),
        ];
        send("POST", COAT, &headers, &body.join("&"))
    };
    let drawn = |(status, html): (u16, String), expected: u16| {
        assert_eq!(
            (status, heading(&html)),
            (expected, "Harbour coat"),
            "{html}"
        );
        html
    };
    let first = drawn(send("GET", COAT, &[("cookie", TOTE)], ""), 200);
    has(&first, &["Moss", "Slate", "Rust", ">Continue</button>"]);
    has(&first, &["aria-label=\"Continue: Add it\""]);
    assert!(!first.contains("cut_id"), "{first}");
    // Its own mistakes are said first, and the size isn't one of them.
    let html = drawn(press(&first, &[("count", "")]), 422);
    has(&html, &["count-wrong", "dye_id-wrong"]);
    assert!(!html.contains("cut_id"), "{html}");
    // A colour that was dropped since is chosen again.
    let html = drawn(press(&first, &[("count", "2"), ("dye_id", RUST)]), 422);
    has(&html, &["We stopped making that colour.", "value=\"2\""]);
    assert!(!html.contains("cut_id"), "{html}");
    let html = drawn(press(&html, &[("dye_id", MOSS)]), 200);
    has(
        &html,
        &[
            "Small",
            "2 left",
            "Large",
            ">Add it</button>",
            "value=\"2\"",
        ],
    );
    assert!(
        !html.contains("-wrong") && !html.contains("Check"),
        "{html}"
    );
    // Asked for now, so a press without it leaves it out.
    let without = drawn(press(&html, &[]), 422);
    has(&without, &["cut_id-wrong"]);
    // Another colour has no Small, so the size is chosen again.
    let html = drawn(press(&html, &[("dye_id", SLATE), ("cut_id", SMALL)]), 422);
    has(&html, &["Tiny", "Sold out", "Large", "cut_id-wrong"]);
    assert!(!html.contains("Small"), "{html}");
    let (status, html) = press(&html, &[("cut_id", LARGE)]);
    assert_eq!(status, 303, "{html}");
}

/// Which button the only one drawn in `html` is.
fn pressed(html: &str) -> String {
    let (_, after) = html
        .split_once("name=\"_press\" value=\"")
        .expect("a button");
    after.split('"').next().expect("its name").to_string()
}

#[test]
fn a_page_asks_for_what_depends_on_an_answer() {
    let (_dir, root) = project(FILES);
    a_coat_is_put_in_a_tote("http://picnic.test", &|method, path, headers, body| {
        let mut sent = vec![("host", "picnic.test")];
        sent.extend(headers);
        let response = match method {
            "GET" => get_with(&root, path, &sent),
            _ => crate::served_openapi::posted_with(&root, path, &sent, body),
        };
        (
            response.status,
            String::from_utf8(response.body).expect("text"),
        )
    });
    // The page's own address says which colours there are.
    let other = get_with(
        &root,
        "/coats/00000000-0000-4000-8000-0000000000e2",
        &[("host", "picnic.test")],
    );
    let html = at(&other, 200, "Harbour coat");
    has(&html, &["Slate"]);
    assert!(!html.contains("Moss"), "{html}");
    crate::page_quality::hold();
}

#[test]
fn jadpo_dev_sells_a_coat() {
    if !jadpo_test::live() {
        return;
    }
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("drawn_choices");
    let _ = std::fs::remove_dir_all(&root);
    crate::sockets::write_at(&root, &files(None));
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        Jadpo::default().dated().succeeds(&root, args);
    }
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server.create_database("drawn_choices").expect("a database");
    crate::deployable::apply(&url, &crate::deployable::migrations(&root));
    let dev = crate::http::Dev::start_on(&root, &url);
    a_coat_is_chosen_and_bought("http://localhost", &|method, path, headers, body| {
        let reply = dev.send(method, path, headers, body);
        (reply.status, reply.body().to_string())
    });
    crate::page_quality::hold();
}

/// Every colour there is, with the coat it is a colour of; Rust was dropped,
/// and one is of no coat's.
const HUES: [(&str, &str); 6] = [
    (
        "domains/coats/types/hue_view.jadpo",
        "use coats/entities { Coat, Dye }\n\n/// A coat in one colour.\ntype HueView = Output {\n    id: Dye.id\n    coat_id: Coat.id?\n    dye_id: Dye.id?\n    name: Text\n}\n",
    ),
    (
        "domains/coats/actions/list_hues.jadpo",
        r#"use coats/entities { Coat, Dye }
use coats/types { HueView }

/// Every coat in every colour.
action list_hues() -> List<HueView> {
    var coat_id: Coat.id = Coat.id(Uuid("00000000-0000-4000-8000-0000000000e1"))
    var moss: Dye.id = Dye.id(Uuid("00000000-0000-4000-8000-0000000000a1"))
    return [
        HueView {
            id: moss
            coat_id: coat_id
            dye_id: moss
            name: "In moss"
        },
        HueView {
            id: moss
            coat_id: coat_id
            dye_id: none
            name: "In any"
        },
        HueView {
            id: moss
            coat_id: none
            dye_id: moss
            name: "On nothing"
        }
    ]
}
"#,
    ),
    (
        "domains/coats/actions/show_hue.jadpo",
        r#"use coats/entities { Coat, Dye }
use coats/types { HueView }

/// One coat's own colour; the second coat's is on nothing.
action show_hue(coat_id: Coat.id) -> HueView {
    var moss: Dye.id = Dye.id(Uuid("00000000-0000-4000-8000-0000000000a1"))
    if (coat_id == Coat.id(Uuid("00000000-0000-4000-8000-0000000000e2"))) {
        return HueView {
            id: moss
            coat_id: none
            dye_id: moss
            name: "Moss"
        }
    }
    return HueView {
        id: moss
        coat_id: coat_id
        dye_id: moss
        name: "Moss"
    }
}
"#,
    ),
    (
        "domains/coats/pages/one_hue.jadpo",
        "/// One colour.\npage OneHue {\n    path: /hue/{coat_id}\n    load: GET /api/shelf/every/hue/{coat_id}\n    links: {\n        coat: {\n            goes_to: /coats/{coat_id}\n            chosen: [dye_id]\n            button: Button.primary\n        }\n        all: /hues\n    }\n}\n",
    ),
    (
        "domains/coats/pages/see_hues.jadpo",
        "/// Every coat in every colour.\npage SeeHues {\n    path: /hues\n    load: GET /api/shelf/every/hue\n    each: {\n        goes_to: /coats/{coat_id}\n        chosen: [dye_id]\n    }\n}\n",
    ),
    (
        "domains/coats/pages/buy_hues.jadpo",
        "/// The same, to buy at once.\npage BuyHues {\n    path: /hues/buy\n    load: GET /api/shelf/every/hue\n    each: {\n        goes_to: /purchases\n        chosen: [dye_id]\n    }\n}\n",
    ),
];

#[test]
fn a_page_opens_with_what_a_row_had_chosen() {
    let changed: Vec<(&str, String)> = FILES
        .iter()
        .map(|(path, text)| {
            let mut text = text.replace(
                "translations {\n    choose_coat",
                "translations {\n    see_hues: \"Colours\" {\n        each: \"{name}\"\n        none: \"None yet\"\n    }\n    one_hue: \"{name}\" {\n        links: {\n            coat: \"The coat in {name}\"\n            all: \"Every colour\"\n        }\n    }\n    buy_hues: \"Colours to buy\" {\n        each: \"{name}\"\n        none: \"None yet\"\n    }\n    choose_coat",
            );
            text = text.replace(
                "        coats.list_dyes: [Access.public]\n",
                "        coats.list_dyes: [Access.public]\n        coats.list_hues: [Access.public]\n        coats.show_hue: [Access.public]\n",
            );
            if path.ends_with("/api_shelf.jadpo") {
                let first = text.find("\n    /// ").expect("a route");
                text.insert_str(first, "\n    /// Every coat in every colour.\n    GET /every/hue {\n        authentication: RouteAuthentication.none\n        output: List<HueView>\n        run: list_hues()\n    }\n\n    /// One coat's own.\n    GET /every/hue/{coat_id: Coat.id} {\n        authentication: RouteAuthentication.none\n        output: HueView\n        run: show_hue(coat_id)\n    }\n");
                text = text.replace("DyeView, LineInput", "DyeView, HueView, LineInput");
                text = text.replace("list_coat_dyes, show", "list_coat_dyes, list_hues, show_hue, show");
            }
            (*path, text)
        })
        .collect();
    let mut files: Vec<(&str, &str)> = changed
        .iter()
        .map(|(path, text)| (*path, text.as_str()))
        .collect();
    files.extend(HUES);
    let (_dir, root) = project(&files);
    let open = |path: &str| get_with(&root, path, &[("cookie", TOTE)]);
    let rows = at(&open("/hues"), 200, "Colours");
    has(
        &rows,
        &[
            &format!("<a href=\"{COAT}?dye_id={MOSS}\">In moss</a>"),
            &format!("<a href=\"{COAT}\">In any</a>"),
        ],
    );
    // One that names no coat leads to none.
    assert!(!rows.contains("On nothing</a>"), "{rows}");
    let hue = |coat: &str| at(&open(&coat.replace("coats", "hue")), 200, "Moss");
    let to = format!("<a class=\"primary\" href=\"{COAT}?dye_id={MOSS}\">The coat in Moss</a>");
    has(&hue(COAT), &[&to, ">Every colour</a>"]);
    let html = hue("/coats/00000000-0000-4000-8000-0000000000e2");
    assert!(
        !html.contains("The coat in") && html.contains(">Every colour</a>"),
        "{html}"
    );
    let ticked = format!("value=\"{MOSS}\" checked");
    // The colour is chosen, its sizes are asked for, and nothing is wrong.
    let html = at(&open(&format!("{COAT}?dye_id={MOSS}")), 200, "Harbour coat");
    has(&html, &[&ticked, "Small", "2 left", ">Add it</button>"]);
    assert!(!html.contains("-wrong"), "{html}");
    // What was dropped, or never was, is chosen again.
    let html = at(&open(&format!("{COAT}?dye_id={RUST}")), 200, "Harbour coat");
    has(
        &html,
        &["We stopped making that colour.", ">Continue</button>"],
    );
    let html = at(&open(&format!("{COAT}?dye_id=mauve")), 200, "Harbour coat");
    has(&html, &[">Continue</button>"]);
    assert!(!html.contains(" checked"), "{html}");
    // Only what some row chooses is: no address fills in the rest.
    let html = at(&open(&format!("{COAT}?count=7")), 200, "Harbour coat");
    assert!(!html.contains("value=\"7\""), "{html}");

    // A journey's form, the same way.
    let rows = at(&open("/hues/buy"), 200, "Colours to buy");
    has(&rows, &[&format!("href=\"/purchases?dye_id={MOSS}\"")]);
    let html = at(
        &open(&format!("/purchases?dye_id={MOSS}&street=Mill+Lane")),
        200,
        "Which colour?",
    );
    has(&html, &[&ticked]);
    assert!(!html.contains("Mill Lane"), "{html}");
    let html = at(&open("/purchases?dye_id=mauve"), 200, "Which colour?");
    assert!(!html.contains(" checked"), "{html}");
    crate::page_quality::hold();
}

#[test]
fn a_page_opens_with_its_first_choice_made() {
    let changed: Vec<(&str, String)> = FILES
        .iter()
        .map(|(path, text)| {
            let mut text = text.to_string();
            if path.ends_with("/choose_coat.jadpo") {
                let name = "name: DyeView.name\n";
                assert!(text.contains(name));
                text = text.replace(
                    name,
                    "name: DyeView.name\n                    starts_as: Choice.first\n",
                );
            }
            (*path, text)
        })
        .collect();
    let files: Vec<(&str, &str)> = changed
        .iter()
        .map(|(path, text)| (*path, text.as_str()))
        .collect();
    let (_dir, root) = project(&files);
    let open = |path: &str| {
        at(
            &get_with(&root, path, &[("cookie", TOTE)]),
            200,
            "Harbour coat",
        )
    };
    // Its sizes are asked for at once, and nothing is wrong yet.
    let html = open(COAT);
    has(
        &html,
        &[
            &format!("value=\"{MOSS}\" checked"),
            " data-opens=\"dye_id\"",
            "Small",
            ">Add it</button>",
        ],
    );
    assert_eq!(html.matches(" checked").count(), 1, "{html}");
    assert!(!html.contains("-wrong"), "{html}");
    // The address may hold another, with no link that says so.
    let html = open(&format!("{COAT}?dye_id={SLATE}"));
    has(&html, &[&format!("value=\"{SLATE}\" checked")]);
    assert_eq!(html.matches(" checked").count(), 1, "{html}");
    crate::page_quality::hold();
}
