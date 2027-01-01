//! A map on a page (area 22, "A map on a page"; chunk PG15): each place as
//! a link, which is all there is without JavaScript, and the script that
//! draws them on a map in their place.
//!
//! The library that draws it is MapLibre GL JS 6.23.1, unchanged, from npm's
//! `maplibre-gl`. The app serves it itself, so only the map's own site is told
//! of whoever looks at one, and only a program with a map holds it. Its
//! licence, `map/LICENSE.txt`, is at the start of each file as it is served.

use std::borrow::Cow;
use std::sync::OnceLock;

use jadpo_std::http::RouteTable;
use jadpo_std::pages::{PageList, PageOpens};
use jadpo_std::translation::TranslationEntry;
use jadpo_value::{Record, Value};

use super::forms::Reader;
use super::listing;
use super::pages::field;
use super::parts::{Map, Place};
use super::{Request, Response};

/// Where the maps come from: what `application { maps: }` names, which the
/// checker holds to addresses that end no directive (`jadpo_check::maps`), or
/// else OpenFreeMap, which asks for no account and no key.
struct Service<'t> {
    /// What a page with a map may fetch from, as a policy lists it.
    sites: Cow<'t, str>,
    /// The style of its maps on a light page and a dark one.
    light: &'t str,
    dark: &'t str,
}

const SERVICE: Service<'static> = Service {
    sites: Cow::Borrowed("https://tiles.openfreemap.org"),
    light: "https://tiles.openfreemap.org/styles/positron",
    dark: "https://tiles.openfreemap.org/styles/dark",
};

/// Who made OpenFreeMap's maps, as they ask to be named.
pub(super) const CREDIT: &str = "<a href=\"https://openfreemap.org\" rel=\"noreferrer\">OpenFreeMap</a> <a href=\"https://www.openmaptiles.org/\" rel=\"noreferrer\">© OpenMapTiles</a> Data from <a href=\"https://www.openstreetmap.org/copyright\" rel=\"noreferrer\">OpenStreetMap</a>";

fn service(table: &RouteTable) -> Service<'_> {
    match &table.maps {
        Some(named) => Service {
            sites: Cow::Owned(named.sites.join(" ")),
            light: &named.light,
            dark: &named.dark,
        },
        None => SERVICE,
    }
}

/// A worker is held to its own policy, not to its page's.
fn worker_policy(table: &RouteTable) -> String {
    format!("default-src 'none'; connect-src {}", service(table).sites)
}

/// The script that puts a page's places on a map.
const SCRIPT: &str = include_str!("map.min.js");
const SCRIPT_PATH: &str = "/_jadpo/map-164f0547.js";
const SCRIPT_HASH: &str = "sha256-Fk8FRx5SGL1L92Ov+uDGgBbjKho2dPrH8LLlnk/Ml7Y=";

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

/// Where the worker is served. A browser keeps it, with its policy, for good,
/// so one for a service the app names says in its name which sites it is let
/// fetch from.
fn worker_path(table: &RouteTable) -> Cow<'static, str> {
    if table.maps.is_none() {
        return Cow::Borrowed(WORKER_PATH);
    }
    let by: String = jadpo_value::hash::sha256(worker_policy(table).as_bytes())
        .iter()
        .take(4)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Cow::Owned(WORKER_PATH.replacen(".js", &format!("-{by}.js"), 1))
}

/// Whether the page `name` has a map.
pub(super) fn on(table: &RouteTable, name: &str) -> bool {
    let mut pages = table.pages.iter().filter(|page| page.name == name);
    pages.any(jadpo_std::pages::PagePlan::has_map)
}

/// `policy`, that of a page with a script, with a map let in, and the tag of
/// the script that draws it.
pub(super) fn let_in(table: &RouteTable, policy: &str) -> (String, String) {
    let policy = policy
        .replacen(
            "; script-src",
            &format!("; script-src '{SCRIPT_HASH}' '{LIBRARY_HASH}'"),
            1,
        )
        .replacen(
            "; connect-src 'self'",
            &format!(
                "; connect-src 'self' {}; worker-src 'self'",
                service(table).sites
            ),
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
    let is_worker =
        request.path.starts_with("/_jadpo/maplibre-worker-") && request.path == worker_path(table);
    let (text, packed) = match request.path.as_str() {
        SCRIPT_PATH if table.pages.iter().any(jadpo_std::pages::PagePlan::has_map) => {
            (SCRIPT, script)
        }
        LIBRARY_PATH => (library?.script, whole),
        _ if is_worker => (library?.worker, worker),
        _ => return None,
    };
    let mut headers = vec![
        ("content-type", "text/javascript; charset=utf-8"),
        ("cache-control", "public, max-age=31536000, immutable"),
        ("x-content-type-options", "nosniff"),
    ];
    let policy = worker_policy(table);
    if is_worker {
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
    Some(at(&latitude, &longitude))
}

fn at(latitude: &str, longitude: &str) -> String {
    format!(
        "https://www.openstreetmap.org/?mlat={latitude}&mlon={longitude}#map=16/{latitude}/{longitude}"
    )
}

/// The place `held` of `record`, called `called`, which on the map leads
/// `to` a page of the app's own when there is one; `None` within when the
/// record has no place.
#[allow(clippy::option_option)]
fn place(record: &Value, held: &str, called: String, to: Option<String>) -> Option<Option<Place>> {
    let place = match field(record, held)? {
        Value::None => return Some(None),
        Value::Record(place) => place,
        _ => return None,
    };
    let (latitude, longitude) = degrees(place)?;
    Some(Some(Place {
        called,
        elsewhere: at(&latitude, &longitude),
        latitude,
        longitude,
        to,
    }))
}

/// Who made the maps of a service the app names: what each link says, and
/// where it leads; `None` within for Jadpo's own, [`CREDIT`].
#[allow(clippy::option_option)]
fn credit(reader: Reader<'_>) -> Option<Option<Vec<(String, String)>>> {
    let Some(named) = &reader.app.table.maps else {
        return Some(None);
    };
    let links = named.credit.iter();
    let links = links.map(|(words, to)| Some((reader.says(words)?, to.clone())));
    Some(Some(links.collect::<Option<_>>()?))
}

/// What the script needs to put links on a map.
fn given(reader: Reader<'_>) -> Option<String> {
    let table = reader.app.table;
    let service = service(table);
    let mut given = serde_json::json!({
        "library": LIBRARY_PATH,
        "hash": LIBRARY_HASH,
        "worker": worker_path(table),
        "light": service.light,
        "dark": service.dark,
        "words": {
            "shown": reader.own("page_map_shown", &[])?,
            "in": reader.own("page_map_in", &[])?,
            "out": reader.own("page_map_out", &[])?,
        },
    });
    // Jadpo's own choice is too dark to read as it is. A style an app names is
    // shown as whoever made it drew it.
    if let Some(given) = given.as_object_mut().filter(|_| table.maps.is_some()) {
        given.insert("as_it_is".into(), true.into());
    }
    Some(given.to_string())
}

/// The map of a page about `record`, whose place `held` is; `None` within
/// when it has none.
#[allow(clippy::option_option)]
pub(super) fn of_record(reader: Reader<'_>, held: &str, record: &Value) -> Option<Option<Map>> {
    match place(record, held, reader.own("page_map", &[])?, None)? {
        Some(place) => Some(Some(Map {
            given: given(reader)?,
            called: None,
            places: vec![place],
            credit: credit(reader)?,
        })),
        None => Some(None),
    }
}

/// The map of the rows of `list` that `answered` holds, whose places `held`
/// are; `None` within when none has one.
#[allow(clippy::option_option)]
pub(super) fn of_list(
    reader: Reader<'_>,
    held: &str,
    list: &PageList,
    answered: &serde_json::Value,
) -> Option<Option<Map>> {
    let rows = listing::held(list, answered)?
        .iter()
        .map(|sent| Some((listing::item(reader, list.item, sent)?, sent)))
        .collect::<Option<Vec<_>>>()?;
    of_rows(reader, held, (&list.each.title, list.opens.as_ref()), &rows)
}

/// The map of `rows`, each as it is read and as it was sent, whose places
/// `held` are, called `title` and opening the page `opens`; `None` within
/// when none has a place.
#[allow(clippy::option_option)]
pub(super) fn of_rows(
    reader: Reader<'_>,
    held: &str,
    (title, opens): (&TranslationEntry, Option<&PageOpens>),
    rows: &[(Value, &serde_json::Value)],
) -> Option<Option<Map>> {
    let mut places = Vec::new();
    for (item, sent) in rows {
        let called = reader.said(title, item)?;
        let to = opens.and_then(|opens| listing::opened(opens, sent));
        places.extend(place(item, held, called, to)?);
    }
    if places.is_empty() {
        return Some(None);
    }
    Some(Some(Map {
        given: given(reader)?,
        called: Some(reader.own("page_map", &[])?),
        places,
        credit: credit(reader)?,
    }))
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

    const POLICY: &str =
        "default-src 'none'; img-src 'self'; script-src 'sha256-A='; connect-src 'self'";

    /// A table whose maps come from `sites`.
    fn named(sites: &[&str]) -> RouteTable {
        RouteTable {
            maps: Some(jadpo_std::pages::PageMaps {
                light: "https://maps.example.com/light".into(),
                dark: "https://maps.example.com/dark".into(),
                sites: sites.iter().map(|site| (*site).to_string()).collect(),
                credit: Vec::new(),
            }),
            ..RouteTable::default()
        }
    }

    /// A browser keeps the worker for good with the policy it came with, so
    /// one that may fetch from other sites has another address.
    #[test]
    fn a_named_service_is_the_only_one_let_in() {
        let sites = ["https://maps.example.com", "https://tiles.example.com"];
        let table = named(&sites);
        let (policy, _) = let_in(&table, POLICY);
        assert!(
            policy.ends_with(
                "; connect-src 'self' https://maps.example.com https://tiles.example.com; worker-src 'self'"
            ),
            "{policy}"
        );
        let paths = [&table, &named(&sites[..1]), &RouteTable::default()].map(worker_path);
        assert_eq!(paths[2], WORKER_PATH);
        assert!(paths[0] != paths[1] && paths[0] != paths[2] && paths[1] != paths[2]);
        let get = |path: &str| Request {
            method: "GET".into(),
            path: path.into(),
            ..Request::default()
        };
        let worker = file(&get(&paths[0]), &table, Some(&MAP)).expect("served");
        assert_eq!(worker.body, MAP.worker.as_bytes());
        assert!(worker.headers.contains(&(
            "content-security-policy".to_string(),
            "default-src 'none'; connect-src https://maps.example.com https://tiles.example.com"
                .to_string()
        )));
        for path in [&paths[1], &paths[2]] {
            assert!(file(&get(path), &table, Some(&MAP)).is_none(), "{path}");
        }
    }

    #[test]
    fn a_policy_lets_in_the_map_and_its_site() {
        let (policy, tag) = let_in(&RouteTable::default(), POLICY);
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
