//! What a page says of its records besides their fields (area 22, "Showing
//! records"): the stages one has been through, and a chart of a list.

use jadpo_db::Layout;

use crate::support;

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        "application {\n    apis: {\n        main: {\n            prefix: /api\n        }\n    }\n}\n\nlocales {\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}\n",
    ),
    (
        "domains/kilns/types/glaze_step.jadpo",
        "/// Where a pot is.\ntype GlazeStep = Enum {\n    dipped\n    fired\n}\n",
    ),
    (
        "domains/kilns/types/step_reached.jadpo",
        "use kilns/types { GlazeStep }\n\n/// When a pot reached a step.\ntype StepReached = Output {\n    step: GlazeStep\n    reached_at: Instant\n}\n",
    ),
    (
        "domains/kilns/types/pot_view.jadpo",
        "use kilns/types { StepReached }\n\n/// A pot.\ntype PotView = Output {\n    title: Text\n    steps: List<StepReached>\n    names: List<Text>\n    heat: Int?\n    dipped_on: CalendarDate\n}\n",
    ),
    (
        "domains/kilns/actions/pots.jadpo",
        "use kilns/types { PotView }\n\n/// Every pot.\naction every_pot() -> List<PotView> {\n    return []\n}\n\n/// The newest.\naction newest_pot() -> PotView {\n    return PotView {\n        title: \"Bowl\"\n        steps: []\n        names: []\n        heat: 1000\n        dipped_on: CalendarDate(\"2026-05-10\")\n    }\n}\n",
    ),
    (
        "domains/kilns/routes/api_pots.jadpo",
        "use kilns/actions { every_pot, newest_pot }\nuse kilns/types { PotView }\n\n/// Pots.\nroutes ApiPots {\n    prefix: /api/pots\n\n    /// Every one.\n    GET / {\n        authentication: RouteAuthentication.none\n        output: List<PotView>\n        run: every_pot()\n    }\n\n    /// The newest.\n    GET /newest {\n        authentication: RouteAuthentication.none\n        output: PotView\n        run: newest_pot()\n    }\n}\n",
    ),
    (
        "domains/kilns/pages/see_pots.jadpo",
        "use kilns/types { PotView }\n\n/// Every pot.\npage SeePots {\n    path: /pots\n    load: GET /api/pots\n    chart: {\n        across: PotView.dipped_on\n        up: PotView.heat\n    }\n}\n",
    ),
    (
        "domains/kilns/pages/see_newest.jadpo",
        "use kilns/types { PotView }\n\n/// The newest pot.\npage SeeNewest {\n    path: /newest\n    load: GET /api/pots/newest\n    timeline: PotView.steps\n}\n",
    ),
    (
        "domains/kilns/translations/en_gb.jadpo",
        "translations {\n    glaze_step: {\n        dipped: \"Dipped\"\n        fired: \"Fired\"\n    }\n    see_pots: \"Pots\" {\n        chart: \"How hot\" {\n            across: \"Day\"\n            up: \"Heat\"\n        }\n        each: \"{title}\"\n        none: \"No pots.\"\n    }\n    see_newest: \"{title}\" {\n        timeline: \"So far\"\n    }\n}\n",
    ),
];

/// The problems with the pages once each of `changes` is made.
fn problems(changes: &[(&str, &str)]) -> Vec<String> {
    let mut files: Vec<(&str, String)> = FILES
        .iter()
        .map(|(path, text)| (*path, (*text).to_string()))
        .collect();
    for (from, to) in changes {
        let mut held = files.iter_mut().filter(|(_, text)| text.contains(from));
        let (_, text) = held.next().unwrap_or_else(|| panic!("nothing has {from}"));
        *text = text.replacen(from, to, 1);
    }
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (*path, text.as_str()))
        .collect();
    let mut found = support::problems(Layout::Project, &files);
    found.retain(|line| line.contains("page.") || line.contains("translation"));
    found
}

fn refuses(from: &str, to: &str, says: &str) {
    let found = problems(&[(from, to)]);
    assert!(
        found.iter().any(|line| line.contains(says)),
        "{to}: {found:#?}"
    );
}

#[test]
fn a_timeline_lists_one_stage_and_when_it_was() {
    assert_eq!(problems(&[]), Vec::<String>::new());
    assert_eq!(
        problems(&[("reached_at: Instant", "reached_on: CalendarDate")]),
        Vec::<String>::new()
    );
    refuses(
        "timeline: PotView.steps",
        "timeline: PotView.names",
        "`timeline:` isn't a list the page is given",
    );
    for other in [
        "reached_at: Instant?",
        "reached_at: Text",
        "reached_at: Instant\n    seen_at: Instant",
        "reached_at: Instant\n    after: GlazeStep",
    ] {
        refuses(
            "reached_at: Instant",
            other,
            "`StepReached` doesn't say one stage and when it was",
        );
    }
}

#[test]
fn a_chart_draws_the_numbers_of_a_whole_list() {
    refuses(
        "up: PotView.heat",
        "up: PotView.title",
        "`up:` can't be drawn",
    );
    refuses(
        "across: PotView.dipped_on",
        "across: PotView.steps",
        "`across:` can't be drawn",
    );
    refuses(
        "        up: PotView.heat\n",
        "",
        "`chart:` doesn't say what to draw",
    );
    refuses(
        "timeline: PotView.steps",
        "chart: {\n        across: PotView.title\n        up: PotView.heat\n    }",
        "`chart:` has no whole list to draw",
    );
    refuses(
        "chart: {",
        "timeline: PotView.steps\n    chart: {",
        "`timeline:` is about one record",
    );
}

#[test]
fn a_page_shows_a_clocks_own_time() {
    let clock = "LocalTime {\n            hour: 9\n            minute: 30\n            second: 0\n        }";
    let dated = format!(
        "LocalDateTime {{\n            date: \"2026-05-10\"\n            time: {clock}\n        }}"
    );
    for (ty, at) in [
        ("LocalTime", clock),
        ("LocalTime?", "none"),
        ("LocalDateTime", &dated),
    ] {
        assert_eq!(
            problems(&[
                ("    names: List<Text>\n", &format!("    fired_at: {ty}\n")),
                ("        names: []\n", &format!("        fired_at: {at}\n")),
                (
                    "    chart: {\n        across: PotView.dipped_on\n",
                    "    chart: {\n        across: PotView.fired_at\n",
                ),
                (
                    "    timeline: PotView.steps\n",
                    "    timeline: PotView.steps\n    show: [fired_at]\n",
                ),
                (
                    "        timeline: \"So far\"\n",
                    "        timeline: \"So far\"\n        show: {\n            fired_at: \"Fired at\"\n        }\n",
                ),
            ]),
            Vec::<String>::new(),
            "{ty}"
        );
    }
}

#[test]
fn both_need_their_words() {
    for (words, key) in [
        ("        timeline: \"So far\"\n", "see_newest.timeline"),
        ("            up: \"Heat\"\n", "see_pots.chart.up"),
    ] {
        refuses(words, "", key);
    }
}
