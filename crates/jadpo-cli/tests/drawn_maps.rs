//! A map on a page (area 22, "A map on a page"), as a server draws it:
//! each place as a link, what the page's script needs to put them on a map,
//! and the policy that lets the map's own site in on those pages alone. The
//! routes here run actions that read no store, so nothing is live, and
//! nothing here asks the map's site for anything.

use crate::drawn_pages::text;
use crate::served_openapi::{get_with, project};

pub(crate) const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        r##"application {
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
"##,
    ),
    (
        "policy.jadpo",
        r##"use shops

policy {
    actions: {
        shops.list_shops: [Access.public]
        shops.show_shop: [Access.public]
    }
}
"##,
    ),
    (
        "domains/shops/types/shop_number.jadpo",
        r##"/// Which shop.
type ShopNumber = Int {
    min: 1
}
"##,
    ),
    (
        "domains/shops/types/shop_view.jadpo",
        r##"use shops/types { ShopNumber }

/// A shop to visit.
type ShopView = Output {
    id: ShopNumber
    title: Text
    place: Point?
}
"##,
    ),
    (
        "domains/shops/actions/show_shop.jadpo",
        r##"use shops/types { ShopNumber, ShopView }

/// One shop: the third has moved out, and isn't anywhere yet.
action show_shop(shop_id: ShopNumber) -> ShopView {
    if (shop_id == 3) {
        return ShopView {
            id: 3
            title: "Moving"
            place: none
        }
    }
    if (shop_id == 2) {
        return ShopView {
            id: 2
            title: "Leith & Shore"
            place: Point {
                latitude: 55.9757
                longitude: -3.1665
                altitude: none
            }
        }
    }
    return ShopView {
        id: 1
        title: "Old Town"
        place: Point {
            latitude: 55.9496
            longitude: -3.1909
            altitude: none
        }
    }
}
"##,
    ),
    (
        "domains/shops/actions/list_shops.jadpo",
        r##"use shops/types { ShopView }
use shops/actions { show_shop }

/// Every shop.
action list_shops() -> List<ShopView> {
    return [show_shop(1), show_shop(2), show_shop(3)]
}
"##,
    ),
    (
        "domains/shops/routes/api_shops.jadpo",
        r##"use shops/types { ShopNumber, ShopView }
use shops/actions { list_shops, show_shop }

/// Shops.
routes ApiShops {
    prefix: /api/shops

    /// Every one.
    GET / {
        authentication: RouteAuthentication.none
        output: List<ShopView>
        run: list_shops()
    }

    /// One.
    GET /{shop_id: ShopNumber} {
        authentication: RouteAuthentication.none
        output: ShopView
        run: show_shop(shop_id)
    }
}
"##,
    ),
    (
        "domains/shops/pages/find_shops.jadpo",
        r##"use shops/types { ShopView }

/// Every shop, on a map and in a list.
page FindShops {
    path: /shops
    load: GET /api/shops
    each: {
        goes_to: /shops/{shop_id}
        map: ShopView.place
    }
}
"##,
    ),
    (
        "domains/shops/pages/see_shop.jadpo",
        r##"use shops/types { ShopView }

/// One shop.
page SeeShop {
    path: /shops/{shop_id}
    load: GET /api/shops/{shop_id}
    map: ShopView.place
}
"##,
    ),
    (
        "domains/shops/translations/en_gb.jadpo",
        r##"translations {
    find_shops: "Our shops" {
        each: "{title}"
        none: "No shops."
    }
    see_shop: "{title}"
}
"##,
    ),
];

fn page(path: &str) -> (String, String) {
    let (_dir, root) = project(FILES);
    let page = get_with(&root, path, &[]);
    let html = text(&page);
    assert_eq!(page.status, 200, "{html}");
    let mut headers = page.headers.iter();
    let policy = headers
        .find(|(name, _)| name == "content-security-policy")
        .map(|(_, value)| value.clone())
        .expect("a policy");
    (html, policy)
}

/// What is in the map, without what its script is given.
fn map(html: &str) -> &str {
    let (_, map) = html.split_once("<div class=\"map\"").expect("a map");
    let (_, map) = map.split_once('>').expect("what is in it");
    map.split_once("<small").expect("who made it").0
}

#[test]
fn a_list_has_a_place_for_each_row_that_has_one() {
    let (html, policy) = page("/shops");
    assert_eq!(
        map(&html),
        "<p>Open a map</p><ul><li><a href=\"https://www.openstreetmap.org/?mlat=55.9496&amp;mlon=-3.1909#map=16/55.9496/-3.1909\" rel=\"noreferrer\" data-at=\"-3.1909,55.9496\" data-to=\"/shops/1\">Old Town</a></li><li><a href=\"https://www.openstreetmap.org/?mlat=55.9757&amp;mlon=-3.1665#map=16/55.9757/-3.1665\" rel=\"noreferrer\" data-at=\"-3.1665,55.9757\" data-to=\"/shops/2\">Leith &amp; Shore</a></li></ul>"
    );
    // The rows are still under it, the one that isn't anywhere too.
    assert!(html.contains("<a href=\"/shops/3\">Moving</a>"), "{html}");
    assert!(html.contains("data-start=\"map\""), "{html}");
    assert!(html.contains("OpenStreetMap</a></small>"), "{html}");
    assert!(html.contains("<script src=\"/_jadpo/map-"), "{html}");
    assert!(
        policy.contains("connect-src 'self' https://tiles.openfreemap.org; worker-src 'self'"),
        "{policy}"
    );
    crate::page_quality::hold();
}

#[test]
fn a_record_has_its_own_place() {
    let (html, _) = page("/shops/1");
    assert_eq!(
        map(&html),
        "<a href=\"https://www.openstreetmap.org/?mlat=55.9496&amp;mlon=-3.1909#map=16/55.9496/-3.1909\" rel=\"noreferrer\" data-at=\"-3.1909,55.9496\">Open a map</a>"
    );
    crate::page_quality::hold();
}

#[test]
fn a_record_that_isnt_anywhere_has_no_map() {
    let (html, _) = page("/shops/3");
    assert!(!html.contains("class=\"map\""), "{html}");
    crate::page_quality::hold();
}
