//! What a page's own styles can't say for one element (area 22, "Sizes and
//! movement", "A component's pictures" and "Links with icons"), as a server
//! draws it: how full a bar is, a number that rolls, the app's own pictures
//! and icons, and the movements an app asks for. Nothing here has a script
//! or reads a store.

use crate::drawn_pages::text;
use crate::served_openapi::{get_with, project};

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        r##"application {
    theme: {
        motion: {
            pages: Motion.fade
            lists: Motion.rise
            sections: Motion.fade
        }
    }
    site: {
        header: {
            plots: {
                goes_to: /plots
                icon: "plots/leaf.svg"
            }
            about: /about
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
"##,
    ),
    (
        "app.css",
        r##".bar {
    display: block;
    height: var(--size-12);
    background: var(--second);
}

.bar::before {
    content: "";
    display: block;
    width: calc(var(--share) * 100%);
    height: 100%;
    background: var(--brand);
}

@view-transition {
    navigation: auto;
}
"##,
    ),
    (
        "policy.jadpo",
        r##"use plots

policy {
    actions: {
        plots.list_plots: [Access.public]
    }
}
"##,
    ),
    (
        "shared/translations/en_gb.jadpo",
        r##"translations {
    site: "Allotment" {
        header: {
            plots: "Plots"
            about: "About"
        }
    }
}
"##,
    ),
    (
        "domains/plots/types/plot_view.jadpo",
        r##"/// How much of a plot is dug.
type PlotView = Output {
    title: Text
    dug: Int
    beds: Int
    weight: Int
}
"##,
    ),
    (
        "domains/plots/actions/list_plots.jadpo",
        r##"use plots/types { PlotView }

/// Every plot.
action list_plots() -> List<PlotView> {
    return [
        PlotView {
            title: "Top <corner>"
            dug: 3
            beds: 8
            weight: 1284
        },
        PlotView {
            title: "By the gate"
            dug: 9
            beds: 9
            weight: 70
        }
    ]
}
"##,
    ),
    (
        "domains/plots/routes/api_plots.jadpo",
        r##"use plots/actions { list_plots }
use plots/types { PlotView }

/// Plots.
routes ApiPlots {
    prefix: /api/plots

    /// Every one.
    GET / {
        authentication: RouteAuthentication.none
        output: List<PlotView>
        run: list_plots()
    }
}
"##,
    ),
    (
        "domains/plots/pages/see_plots.jadpo",
        r##"use plots/components { PlotBars }

/// How each plot is doing.
page SeePlots {
    path: /plots
    load: GET /api/plots
    component: PlotBars
}
"##,
    ),
    (
        "domains/plots/pages/about.jadpo",
        r##"/// About the allotment.
page About {
    path: /about
}
"##,
    ),
    (
        "domains/plots/components/plot_bars.jadpo",
        r##"use plots/types { PlotView }

/// A bar for each plot.
component PlotBars {
    takes: [PlotView]
}
"##,
    ),
    (
        "domains/plots/components/plot_bars.html",
        r##"<img src="shed.svg" alt="{{ words.shed }}">
{{ for plot in data }}
<div data-motion="rise">
  <h2>{{ plot.title }}</h2>
  <span class="bar" data-motion="grow" data-share="{{ plot.dug }}" data-of="{{ plot.beds }}"></span>
  <b data-motion="count">{{ plot.weight }}</b>
</div>
{{ /for }}
"##,
    ),
    (
        "domains/plots/pictures/leaf.svg",
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M4 20C4 9 11 4 20 4c0 10-6 16-16 16z"/></svg>
"##,
    ),
    (
        "domains/plots/pictures/shed.svg",
        r##"<?xml version="1.0"?>
<!-- A shed. -->
<svg xmlns="http://www.w3.org/2000/svg" width="160" height="90.5"><path d="M10 80V40l70-30 70 30v40z" fill="#7a5"/></svg>
"##,
    ),
    (
        "domains/plots/translations/en_gb.jadpo",
        r##"translations {
    see_plots: "The plots" {
        none: "No plots."
    }
    about: "About us"
    plot_bars: {
        shed: "The shed"
    }
}
"##,
    ),
];

#[test]
fn a_component_s_bars_and_numbers_need_no_script() {
    let (_dir, root) = project(FILES);
    let page = get_with(&root, "/plots", &[]);
    let html = text(&page);
    assert_eq!(page.status, 200, "{html}");
    for bar in [
        "data-share=\"037.5\" data-of=\"8\"",
        "data-share=\"100.0\" data-of=\"9\"",
    ] {
        assert!(html.contains(bar), "{html}");
    }
    assert!(
        html.contains("<b data-motion=\"count\"><span>1,284</span><span aria-hidden=\"true\"><i data-digit=\"1\"></i><i data-sign=\",\"></i><i data-digit=\"2\"></i>"),
        "{html}"
    );
    assert!(html.contains("Top &lt;corner&gt;"), "{html}");
    // Every style the page has is one its policy names.
    let policy = page.header("content-security-policy").expect("a policy");
    let styles = html.split("<style>").skip(1);
    for style in styles.map(|held| held.split("</style>").next().expect("its end")) {
        let hash = jadpo_value::hash::sha256(style.as_bytes());
        let hash = jadpo_value::encoding::to_base64(&hash);
        assert!(policy.contains(&hash), "{policy}");
    }
    assert!(!html.contains("style=\""), "{html}");
    for style in [
        "@property --share{",
        "@view-transition{navigation:auto}",
        "@keyframes jadpo-rise{",
        "@keyframes jadpo-fade{",
        "@keyframes jadpo-grow{",
        "@keyframes jadpo-count{",
        "@media(prefers-reduced-motion:reduce){@view-transition{navigation:none}}",
    ] {
        assert!(html.contains(style), "no {style}: {html}");
    }
    assert!(!html.contains("jadpo-slip"), "{html}");
    crate::page_quality::hold();
}

/// What is after `before` in `html`, up to a quote.
fn after<'h>(html: &'h str, before: &str) -> &'h str {
    let (_, held) = html.split_once(before).expect(before);
    held.split(['"', '\'']).next().expect("its end")
}

#[test]
fn an_app_s_own_pictures_are_its_component_s_and_its_links_icons() {
    let (_dir, root) = project(FILES);
    let html = text(&get_with(&root, "/plots", &[]));
    let shed = after(&html, "<img src=\"");
    assert!(
        html.contains(&format!(
            "<img src=\"{shed}\" width=\"160\" height=\"91\" alt=\"The shed\">"
        )),
        "{html}"
    );
    let icon = after(&html, "<i class=\"icon\" data-icon=\"");
    assert!(
        html.contains(&format!("data-icon=\"{icon}\"></i>Plots</a>")),
        "{html}"
    );
    assert!(
        html.contains(&format!(
            "[data-icon=\"{icon}\"]{{mask-image:url(\"/_jadpo/{icon}.svg\")}}"
        )),
        "{html}"
    );
    for path in [shed.to_string(), format!("/_jadpo/{icon}.svg")] {
        let served = get_with(&root, &path, &[]);
        assert_eq!(served.status, 200, "{path}");
        assert_eq!(served.header("content-type"), Some("image/svg+xml"));
        // Opened by itself it still runs nothing.
        let policy = served.header("content-security-policy");
        assert!(policy.is_some_and(|held| held.contains("sandbox")));
    }
    crate::page_quality::hold();
}
