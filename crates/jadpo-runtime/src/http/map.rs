//! A map on a page (area 22, "A map on a page"; chunk PG15): each place as
//! a link, which is all there is without JavaScript, and the script that
//! draws them on a map in their place.
//!
//! The library that draws it is MapLibre GL JS 6.23.1, unchanged, from npm's
//! `maplibre-gl`. The app serves it itself, so only the map's own site is told
//! of whoever looks at one, and only a program with a map holds it. Its
//! licence, `map/LICENSE.txt`, is at the start of each file as it is served.

use std::sync::OnceLock;

use jadpo_std::email::escape_html;
use jadpo_std::http::RouteTable;
use jadpo_std::pages::PageList;
use jadpo_value::{Record, Value};

use super::forms::Reader;
use super::listing;
use super::pages::field;
use super::{Request, Response};

/// Where the maps come from: OpenFreeMap, which asks for no account and no
/// key. What an app may choose one day is all here.
struct Service {
    /// What a page with a map may fetch from.
    site: &'static str,
    /// The style of its maps on a light page and a dark one.
    light: &'static str,
    dark: &'static str,
    /// Who made them, as they ask to be named.
    credit: &'static str,
}

const SERVICE: Service = Service {
    site: "https://tiles.openfreemap.org",
    light: "https://tiles.openfreemap.org/styles/positron",
    dark: "https://tiles.openfreemap.org/styles/dark",
    credit: "<a href=\"https://openfreemap.org\" rel=\"noreferrer\">OpenFreeMap</a> <a href=\"https://www.openmaptiles.org/\" rel=\"noreferrer\">© OpenMapTiles</a> Data from <a href=\"https://www.openstreetmap.org/copyright\" rel=\"noreferrer\">OpenStreetMap</a>",
};

/// The script that puts a page's places on a map.
const SCRIPT: &str = include_str!("map.min.js");
const SCRIPT_PATH: &str = "/_jadpo/map-c71ca78c.js";
const SCRIPT_HASH: &str = "sha256-xxynjLVCQVY4WxkbyQBMEH6Vh+MTT5Mkro7h7vMyB+s=";

/// The library, which that script fetches once a map is nearly in view.
#[derive(Debug)]
pub struct MapLibrary {
    script: &'static str,
    /// What reads the map's data, on a thread of its own.
    worker: &'static str,
}

/// Only a program with a map names it, so no other's binary holds its 1.5 MB.
pub static MAP: MapLibrary = MapLibrary {
    // A page's policy lets in a script by its hash, and no script may import
    // another by one. So it is given what it needs of the library by name.
    script: concat!(
        "/*!\n",
        include_str!("map/LICENSE.txt"),
        "*/\n",
        include_str!("map/maplibre-gl.mjs"),
        "\nglobalThis.jadpoMapLibrary=Object.freeze({Map:GT,Marker:cE,LngLatBounds:Md,setWorkerUrl:HE});\n"
    ),
    worker: concat!(
        "/*!\n",
        include_str!("map/LICENSE.txt"),
        "*/\n",
        include_str!("map/maplibre-gl-worker.mjs")
    ),
};
const LIBRARY_PATH: &str = "/_jadpo/maplibre-2709562f.js";
const LIBRARY_HASH: &str = "sha256-JwlWL7r05UY/cmseO4hqtj6p23noxLbH89wgw6g37C8=";
const WORKER_PATH: &str = "/_jadpo/maplibre-worker-10676ac1.js";

/// Whether the page `name` has a map.
pub(super) fn on(table: &RouteTable, name: &str) -> bool {
    let mut pages = table.pages.iter().filter(|page| page.name == name);
    pages.any(jadpo_std::pages::PagePlan::has_map)
}

/// `policy`, that of a page with a script, with a map let in, and the tag of
/// the script that draws it.
pub(super) fn let_in(policy: &str) -> (String, String) {
    let policy = policy
        .replacen(
            "; script-src",
            &format!("; script-src '{SCRIPT_HASH}' '{LIBRARY_HASH}'"),
            1,
        )
        .replacen(
            "; connect-src 'self'",
            &format!("; connect-src 'self' {}; worker-src 'self'", SERVICE.site),
            1,
        );
    let tag = format!("<script src=\"{SCRIPT_PATH}\" integrity=\"{SCRIPT_HASH}\" defer></script>");
    (policy, tag)
}

/// The answer to `request` when it is for one of a map's files, `library`
/// being the program's.
pub(super) fn file(
    request: &Request,
    table: &RouteTable,
    library: Option<&'static MapLibrary>,
) -> Option<Response> {
    static PACKED: [OnceLock<Vec<u8>>; 3] = [const { OnceLock::new() }; 3];
    if !matches!(request.method.as_str(), "GET" | "HEAD") {
        return None;
    }
    let [script, whole, worker] = &PACKED;
    let (text, packed) = match request.path.as_str() {
        SCRIPT_PATH if table.pages.iter().any(jadpo_std::pages::PagePlan::has_map) => {
            (SCRIPT, script)
        }
        LIBRARY_PATH => (library?.script, whole),
        WORKER_PATH => (library?.worker, worker),
        _ => return None,
    };
    let mut headers = vec![
        ("content-type", "text/javascript; charset=utf-8"),
        ("cache-control", "public, max-age=31536000, immutable"),
        ("x-content-type-options", "nosniff"),
    ];
    let policy = format!("default-src 'none'; connect-src {}", SERVICE.site);
    if request.path == WORKER_PATH {
        // A worker is held to its own policy, not to its page's.
        headers.push(("content-security-policy", &policy));
    }
    let gzipped = gzipped(request, text, packed);
    if gzipped.is_some() {
        headers.extend([("content-encoding", "gzip"), ("vary", "accept-encoding")]);
    }
    Some(Response {
        status: 200,
        headers: headers
            .into_iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect(),
        body: gzipped.unwrap_or_else(|| text.as_bytes().to_vec()),
        ..Response::default()
    })
}

/// `text` gzipped, for a browser that reads it so. It is large and never
/// changes, so that is done once and kept in `packed`.
#[cfg(not(target_arch = "wasm32"))]
fn gzipped(request: &Request, text: &str, packed: &'static OnceLock<Vec<u8>>) -> Option<Vec<u8>> {
    use super::squeezed;
    let reads = request.header("accept-encoding");
    reads.is_some_and(squeezed::reads_gzip).then(|| {
        packed
            .get_or_init(|| squeezed::gzip(text.as_bytes(), &[]))
            .clone()
    })
}

/// Cloudflare compresses what a Worker sends.
#[cfg(target_arch = "wasm32")]
fn gzipped(_: &Request, _: &str, _: &'static OnceLock<Vec<u8>>) -> Option<Vec<u8>> {
    None
}

/// Where `place` is, in degrees north and east.
fn degrees(place: &Record) -> Option<(String, String)> {
    let part = |name| match place.get(name)? {
        Value::Int(degrees) => Some(degrees.to_string()),
        Value::Decimal(degrees) => Some(degrees.to_string()),
        _ => None,
    };
    Some((part("latitude")?, part("longitude")?))
}

/// The address of a map on another site with `place` in the middle of it.
pub(super) fn elsewhere(place: &Record) -> Option<String> {
    let (latitude, longitude) = degrees(place)?;
    Some(format!(
        "https://www.openstreetmap.org/?mlat={latitude}&amp;mlon={longitude}#map=16/{latitude}/{longitude}"
    ))
}

/// The place `held` of `record` as a link called `called`, which on the map
/// leads `to` a page of the app's own when there is one; `None` within when
/// the record has no place.
fn link(record: &Value, held: &str, called: &str, to: Option<String>) -> Option<Option<String>> {
    let place = match field(record, held)? {
        Value::None => return Some(None),
        Value::Record(place) => place,
        _ => return None,
    };
    let (latitude, longitude) = degrees(place)?;
    let to = to.map_or_else(String::new, |to| {
        format!(" data-to=\"{}\"", escape_html(&to))
    });
    Some(Some(format!(
        "<a href=\"{}\" rel=\"noreferrer\" data-at=\"{longitude},{latitude}\"{to}>{}</a>",
        elsewhere(place)?,
        escape_html(called)
    )))
}

/// `links` with what the script needs to put them on a map.
fn around(reader: Reader<'_>, links: &str) -> Option<String> {
    let given = serde_json::json!({
        "library": LIBRARY_PATH,
        "hash": LIBRARY_HASH,
        "worker": WORKER_PATH,
        "light": SERVICE.light,
        "dark": SERVICE.dark,
        "words": {
            "shown": reader.own("page_map_shown", &[])?,
            "in": reader.own("page_map_in", &[])?,
            "out": reader.own("page_map_out", &[])?,
        },
    });
    Some(format!(
        "<div class=\"map\" data-start=\"map\" data-given=\"{}\">{links}<small lang=\"en\" hidden>{}</small></div>",
        escape_html(&given.to_string()),
        SERVICE.credit
    ))
}

/// The map of a page about `record`, whose place `held` is; empty when it
/// has none.
pub(super) fn of_record(reader: Reader<'_>, held: &str, record: &Value) -> Option<String> {
    match link(record, held, &reader.own("page_map", &[])?, None)? {
        Some(link) => around(reader, &link),
        None => Some(String::new()),
    }
}

/// The map of the rows of `list` that `answered` holds, whose places `held`
/// are; empty when none has one.
pub(super) fn of_rows(
    reader: Reader<'_>,
    held: &str,
    list: &PageList,
    answered: &serde_json::Value,
) -> Option<String> {
    let mut links = String::new();
    for sent in listing::held(list, answered)? {
        let item = listing::item(reader, list.item, sent)?;
        let called = reader.said(&list.each.title, &item)?;
        let to = list
            .opens
            .as_ref()
            .and_then(|opens| listing::opened(opens, sent));
        if let Some(link) = link(&item, held, &called, to)? {
            links.push_str(&format!("<li>{link}</li>"));
        }
    }
    if links.is_empty() {
        return Some(links);
    }
    let called = escape_html(&reader.own("page_map", &[])?);
    around(reader, &format!("<p>{called}</p><ul>{links}</ul>"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_file_is_named_by_its_own_hash() {
        let hash = |text: &str| jadpo_value::hash::sha256(text.as_bytes());
        let named = |name: &str, text: &str| {
            let short: String = hash(text)
                .iter()
                .take(4)
                .map(|byte| format!("{byte:02x}"))
                .collect();
            format!("/_jadpo/{name}-{short}.js")
        };
        let whole =
            |text: &str| format!("sha256-{}", jadpo_value::encoding::to_base64(&hash(text)));
        assert_eq!(SCRIPT_PATH, named("map", SCRIPT));
        assert_eq!(SCRIPT_HASH, whole(SCRIPT));
        assert_eq!(LIBRARY_PATH, named("maplibre", MAP.script));
        assert_eq!(LIBRARY_HASH, whole(MAP.script));
        assert_eq!(WORKER_PATH, named("maplibre-worker", MAP.worker));
    }

    #[test]
    fn the_library_is_used_by_the_names_it_gives() {
        let (library, ours) = MAP
            .script
            .rsplit_once("globalThis.jadpoMapLibrary")
            .expect("what the page's script takes");
        let (_, exports) = library.rsplit_once("export{").expect("its exports");
        let (_, taken) = ours.split_once('{').expect("the names");
        let (taken, _) = taken.split_once('}').expect("the names");
        for pair in taken.split(',') {
            let (name, held) = pair.split_once(':').expect("a name");
            let export = format!("{held} as {name}");
            assert!(
                exports.split([',', '}']).any(|one| one == export),
                "{export}"
            );
        }
        assert!(!include_str!("map/LICENSE.txt").contains("*/"));
    }

    #[test]
    fn a_policy_lets_in_the_map_and_its_site() {
        let (policy, tag) = let_in(
            "default-src 'none'; img-src 'self'; script-src 'sha256-A='; connect-src 'self'",
        );
        assert_eq!(
            policy,
            format!(
                "default-src 'none'; img-src 'self'; script-src '{SCRIPT_HASH}' '{LIBRARY_HASH}' 'sha256-A='; connect-src 'self' https://tiles.openfreemap.org; worker-src 'self'"
            )
        );
        assert!(tag.contains(SCRIPT_PATH));
    }

    #[test]
    fn only_a_program_with_a_map_serves_its_files() {
        let get = |path: &str, reads: &str| Request {
            method: "GET".into(),
            path: path.into(),
            headers: vec![("accept-encoding".into(), reads.into())],
            ..Request::default()
        };
        let table = RouteTable::default();
        for path in [SCRIPT_PATH, LIBRARY_PATH, WORKER_PATH] {
            assert!(file(&get(path, ""), &table, None).is_none());
        }
        let plain = file(&get(WORKER_PATH, ""), &table, Some(&MAP)).expect("served");
        assert_eq!(plain.body, MAP.worker.as_bytes());
        assert!(plain.headers.contains(&(
            "content-security-policy".to_string(),
            "default-src 'none'; connect-src https://tiles.openfreemap.org".to_string()
        )));
        let packed = file(&get(LIBRARY_PATH, "gzip"), &table, Some(&MAP)).expect("served");
        assert!(packed.body.len() < MAP.script.len() / 3);
    }
}
