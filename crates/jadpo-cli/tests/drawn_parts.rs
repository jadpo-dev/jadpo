//! The parts of a page an app draws in place of Jadpo's own (area 22,
//! "Changing how a part is drawn"), as a server draws them: a table's rows,
//! the header, the footer, a price and a tag. The routes here run actions
//! that read no store, so nothing is live.

use crate::drawn_pages::text;
use crate::served_openapi::{get_with, project};

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        r##"application {
    site: {
        header: {
            kites: /kites
            about: /about
        }
        footer: {
            about: /about
        }
        search: /kites
    }
    apis: {
        main: {
            prefix: /api
        }
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb, Locale.en_us]
}
"##,
    ),
    (
        "policy.jadpo",
        r##"use kites

policy {
    actions: {
        kites.list_kites: [Access.public]
        kites.show_kite: [Access.public]
    }
}
"##,
    ),
    (
        "shared/translations/en_gb.jadpo",
        r##"translations {
    site: "Kites" {
        header: {
            kites: "All kites"
            about: "About"
        }
        footer: {
            about: "Who we are"
        }
        search: "Find a kite"
    }
}
"##,
    ),
    (
        "domains/kites/types/kite_number.jadpo",
        r##"/// Which kite.
type KiteNumber = Int {
    min: 1
}
"##,
    ),
    (
        "domains/kites/types/stock.jadpo",
        r##"/// Whether there are any.
type Stock = Enum {
    plenty
    few
}
"##,
    ),
    (
        "domains/kites/types/find_kites.jadpo",
        r##"/// What to look for.
type FindKites = Input {
    called: Text? {
        default: none
    }
}
"##,
    ),
    (
        "domains/kites/types/kite_row.jadpo",
        r##"use kites/types { KiteNumber, Stock }

/// A kite in the table.
type KiteRow = Output {
    id: KiteNumber
    title: Text
    left: Int
    stock: Stock
    price: Money
    was_price: Money
}
"##,
    ),
    (
        "domains/kites/actions/show_kite.jadpo",
        r##"use kites/types { KiteNumber, KiteRow, Stock }

/// One kite: the second is nearly gone, and never cost more.
action show_kite(kite_id: KiteNumber) -> KiteRow {
    if (kite_id == 2) {
        return KiteRow {
            id: 2
            title: "Box <td> & string"
            left: 2
            stock: Stock.few
            price: money.from_minor(900, Currency.gbp)
            was_price: money.from_minor(900, Currency.gbp)
        }
    }
    return KiteRow {
        id: 1
        title: "Delta"
        left: 40
        stock: Stock.plenty
        price: money.from_minor(1200, Currency.gbp)
        was_price: money.from_minor(1500, Currency.gbp)
    }
}
"##,
    ),
    (
        "domains/kites/actions/list_kites.jadpo",
        r##"use kites/actions { show_kite }
use kites/types { FindKites, KiteRow }

/// Every kite, whatever is looked for.
action list_kites(input: FindKites) -> List<KiteRow> {
    return [show_kite(1), show_kite(2)]
}
"##,
    ),
    (
        "domains/kites/routes/api_kites.jadpo",
        r##"use kites/actions { list_kites, show_kite }
use kites/types { FindKites, KiteNumber, KiteRow }

/// Kites.
routes ApiKites {
    prefix: /api/kites

    /// Every one.
    GET / {
        authentication: RouteAuthentication.none
        input: FindKites
        output: List<KiteRow>
        run: list_kites(input)
    }

    /// One.
    GET /{kite_id: KiteNumber} {
        authentication: RouteAuthentication.none
        output: KiteRow
        run: show_kite(kite_id)
    }
}
"##,
    ),
    (
        "domains/kites/pages/see_kites.jadpo",
        r##"use kites/types { KiteRow }

/// Every kite, in a table.
page SeeKites {
    path: /kites
    load: GET /api/kites
    find_by: [called]
    each: {
        goes_to: /kites/{kite_id}
        show: [left, stock]
        price: KiteRow.price {
            was: KiteRow.was_price
        }
    }
}
"##,
    ),
    (
        "domains/kites/pages/see_kite.jadpo",
        r##"use kites/types { KiteRow }

/// One kite.
page SeeKite {
    path: /kites/{kite_id}
    load: GET /api/kites/{kite_id}
    show: [stock]
    price: KiteRow.price
}
"##,
    ),
    (
        "domains/kites/pages/about.jadpo",
        r##"/// About the shop.
page About {
    path: /about
}
"##,
    ),
    (
        "domains/kites/components/kite_line.jadpo",
        r##"use kites/types { KiteRow }

/// A kite in the table.
component KiteLine {
    replaces: Part.row
    takes: KiteRow
}
"##,
    ),
    (
        "domains/kites/components/kite_line.html",
        r##"<td class="who"><b>{{ jadpo.name }}</b>{{ jadpo.price }}</td>
<td data-low="{{ data.left < 5 }}">{{ jadpo.left }} {{ words.left }}</td>
<td>{{ jadpo.stock }}</td>
"##,
    ),
    (
        "domains/kites/components/shop_top.jadpo",
        r##"/// The top of every page.
component ShopTop {
    replaces: Part.header
}
"##,
    ),
    (
        "domains/kites/components/shop_top.html",
        r##"<div class="bar">{{ jadpo.links }}<strong>{{ jadpo.search }}</strong></div>
<p class="big">{{ jadpo.name }}</p>
"##,
    ),
    (
        "domains/kites/components/shop_foot.jadpo",
        r##"/// The foot of every page.
component ShopFoot {
    replaces: Part.footer
}
"##,
    ),
    (
        "domains/kites/components/shop_foot.html",
        r##"<p>{{ words.made }}</p>
<div>{{ jadpo.languages }}{{ jadpo.links }}</div>
"##,
    ),
    (
        "domains/kites/components/cost_tag.jadpo",
        r##"/// What something costs.
component CostTag {
    replaces: Part.price
}
"##,
    ),
    (
        "domains/kites/components/cost_tag.html",
        r##"{{ jadpo.was }}<b>{{ jadpo.now }}</b>"##,
    ),
    (
        "domains/kites/components/stock_dot.jadpo",
        r##"use kites/types { Stock }

/// Whether there are any left.
component StockDot {
    replaces: Part.tag
    takes: Stock
}
"##,
    ),
    (
        "domains/kites/components/stock_dot.html",
        r##"<i data-is="{{ data }}"></i>{{ jadpo.name }}{{ if (data == Stock.few) }}!{{ /if }}"##,
    ),
    (
        "domains/kites/translations/en_gb.jadpo",
        r##"translations {
    stock: {
        plenty: "Plenty"
        few: "Nearly gone"
    }
    see_kites: "Our kites" {
        each: "{title}" {
            show: {
                left: "How many"
                stock: "Stock"
            }
            price: {
                was: "was {was_price, number, currency}"
            }
        }
        find: "Find"
        fields: {
            called: "Called"
        }
        none: "No kites."
    }
    see_kite: "{title}" {
        show: {
            stock: "Stock"
        }
    }
    about: "About us"
    kite_line: {
        left: "left"
    }
    shop_foot: {
        made: "Made by hand"
    }
}
"##,
    ),
];

fn page(path: &str) -> String {
    // The same words again, for a second language to pick.
    let words = |held: &&(&str, &str)| held.0.ends_with("en_gb.jadpo");
    let again: Vec<(String, &str)> = FILES
        .iter()
        .filter(words)
        .map(|(path, text)| (path.replace("en_gb", "en_us"), *text))
        .collect();
    let mut files = FILES.to_vec();
    files.extend(again.iter().map(|(path, text)| (path.as_str(), *text)));
    let (_dir, root) = project(&files);
    let page = get_with(&root, path, &[]);
    let html = text(&page);
    assert_eq!(page.status, 200, "{html}");
    html
}

const PLENTY: &str =
    "<span class=\"tag component-stock-dot\"><i data-is=\"plenty\"></i>Plenty</span>";
const FEW: &str =
    "<span class=\"tag component-stock-dot\"><i data-is=\"few\"></i>Nearly gone!</span>";

#[test]
fn a_table_s_rows_are_the_app_s_under_jadpo_s_headings() {
    let html = page("/kites");
    let (head, body) = html
        .split_once("<tbody role=\"rowgroup\">")
        .expect("a table");
    assert!(head.contains(">How many</th>"), "{html}");
    let rows: Vec<&str> = body.split("<tr role=\"row\"").skip(1).collect();
    assert_eq!(rows.len(), 2, "{html}");
    assert!(
        rows[0].starts_with(&format!(
            " class=\"component-kite-line\"><th role=\"rowheader\" scope=\"row\" class=\"who\"><b><a data-opens href=\"/kites/1\">Delta</a></b><div class=\"cost component-cost-tag\"><s>was £15.00</s><b>£12.00</b></div></th>\n<td role=\"cell\" data-name=\"How many\" data-number data-low=\"false\">40 left</td>\n<td role=\"cell\" data-name=\"Stock\">{PLENTY}</td>\n</tr>"
        )),
        "{html}"
    );
    // What a record holds is never a cell, and an old price that isn't
    // more is left out.
    assert!(
        rows[1].contains("<a data-opens href=\"/kites/2\">Box &lt;td&gt; &amp; string</a>"),
        "{html}"
    );
    assert!(
        rows[1].contains("component-cost-tag\"><b>£9.00</b></div>"),
        "{html}"
    );
    assert!(rows[1].contains(&format!("\"Stock\">{FEW}")), "{html}");
    crate::page_quality::hold();
}

#[test]
fn a_record_s_price_and_tag_are_the_app_s_too() {
    let html = page("/kites/2");
    assert!(
        html.contains("<div class=\"cost component-cost-tag\"><b>£9.00</b></div>"),
        "{html}"
    );
    assert!(html.contains(&format!("<dd>{FEW}</dd>")), "{html}");
    crate::page_quality::hold();
}

#[test]
fn every_page_has_the_app_s_header_and_footer() {
    // Even one that reads nothing.
    for path in ["/kites", "/about"] {
        let html = page(path);
        let (_, top) = html
            .split_once("<header class=\"site component-shop-top\"><div class=\"bar\"><nav>")
            .expect("its header");
        let (top, _) = top.split_once("</header>").expect("its end");
        assert!(top.contains("<a href=\"/kites\""), "{html}");
        assert!(top.contains("<strong><form method=\"get\""), "{html}");
        // The site has no page of its own at its front.
        assert!(
            top.ends_with("<p class=\"big\"><span class=\"home\">Kites</span></p>\n"),
            "{html}"
        );
        let (_, foot) = html
            .split_once("<footer class=\"foot component-shop-foot\"><p>Made by hand</p>\n<div>")
            .expect("its footer");
        let (languages, links) = foot.split_once("<ul>").expect("its links");
        assert!(languages.contains(">American English<"), "{html}");
        assert!(links.contains(">Who we are</a>"), "{html}");
        // The way past it all is still first.
        assert!(html.contains("<a class=\"skip\" href=\"#main\">"), "{html}");
    }
    crate::page_quality::hold();
}
