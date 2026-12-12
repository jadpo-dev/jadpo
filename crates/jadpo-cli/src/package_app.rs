//! Another Jadpo app's package in one step (area 11, "Packages from other
//! Jadpo apps"; area 14, "`jadpo package add`"; chunk K9): `jadpo package
//! add ../orders` reads the API of the app in that folder, and `jadpo
//! package add https://api.orders.example/v1` the document that API
//! serves, then makes the package the OpenAPI importer makes of it, exact
//! from its `x-jadpo` fields and with the events the app publishes, at
//! version 1.0.0 with its surface written, for `add` to verify, install
//! and lock as it does any package.
//!
//! - **A folder** holding `app.jadpo` is compiled as it stands, and its
//!   document worked out as its `jadpo check` would write it to
//!   `build/openapi/`, so nothing stale is read and nothing is written in
//!   it. The app has to check cleanly. With several APIs, `--api` names
//!   one.
//! - **An address** is the API's, as a client calls it: the document is
//!   `<address>/openapi.json`, where every API serves it (area 7,
//!   "Serving the document"), or the address itself when it ends in
//!   `.json`. It is fetched once over HTTPS, or HTTP to this machine,
//!   never following a redirect, at most 8 MB, with the key in
//!   `JADPO_PACKAGE_KEY`, when it is set, as `Authorization: Bearer`, since
//!   a document needs its API's sign-in. What comes back is untrusted: it
//!   is read only as JSON, by the importer, and refused unless it is a
//!   Jadpo application's.
//!
//! The lock records the folder or the address as given, as an `app`
//! source.

use std::path::{Path, PathBuf};

use jadpo_diag::{Diagnostic, rule};

use crate::package::{Scratch, and_list, arguments, write_failed};
use crate::package_import::model;
use crate::run::{Call, Reply};

/// Where the key that reads a served document comes from.
pub(crate) const KEY_VARIABLE: &str = "JADPO_PACKAGE_KEY";

/// The most of a served document that is read.
const MOST: usize = 8 << 20;

/// The version a package made from another app's API is installed at.
pub(crate) const FIRST_VERSION: &str = "1.0.0";

/// A package made from another app's API, in a scratch folder, ready for
/// `add` to verify.
pub(crate) struct Made {
    _scratch: Scratch,
    /// The package's folder, its `package.jadpo` at the root.
    pub(crate) folder: PathBuf,
    pub(crate) package: model::Package,
    /// The folder, from the project's root, or the address, as the lock
    /// records it.
    pub(crate) from: String,
    /// The API's name, when `--api` gave it.
    pub(crate) api: Option<String>,
    /// Its `surface.jadpo_record`, as written.
    pub(crate) surface: String,
}

/// The command reading another app's API, which the next steps of its
/// errors name.
pub(crate) enum Asked<'a> {
    /// `jadpo package add`, or `jadpo package update` of the package named.
    Package(Option<&'a str>),
    /// `jadpo client ts`, writing into the folder named.
    Client(&'a str),
}

impl Asked<'_> {
    /// The command naming `api` of the app `written` names.
    fn command(&self, written: &str, api: &str) -> String {
        match self {
            Asked::Package(Some(name)) => format!("jadpo package update {name} --api {api}"),
            Asked::Package(None) => format!("jadpo package add {written} --api {api}"),
            Asked::Client(out) => format!("jadpo client ts {written} --api {api} --out {out}"),
        }
    }

    /// The command for `address`, which is one API already.
    fn command_for_address(&self, address: &str) -> String {
        match self {
            Asked::Package(Some(name)) => format!("jadpo package update {name}"),
            Asked::Package(None) => format!("jadpo package add {address}"),
            Asked::Client(out) => format!("jadpo client ts {address} --out {out}"),
        }
    }

    fn arguments(&self, message: String, reason: String, next: String) -> Diagnostic {
        match self {
            Asked::Package(_) => arguments(message, reason, next),
            Asked::Client(_) => Diagnostic::new(&rule::CLI_CLIENT_ARGUMENTS, message)
                .reason(reason)
                .next(next),
        }
    }

    /// What is done again once the app is fixed.
    fn again(&self) -> &'static str {
        match self {
            Asked::Package(Some(_)) => "update it again",
            Asked::Package(None) => "add it again",
            Asked::Client(_) => "run `jadpo client ts` again",
        }
    }
}

/// An API of an app in a folder: its name, its OpenAPI document as its
/// `jadpo check` would write it, and the failure wording it would write
/// beside it, `(locale, wording)`.
pub(crate) struct FolderApi {
    pub(crate) api: String,
    pub(crate) document: jadpo_graph::json::Value,
    pub(crate) wording: Vec<(String, serde_json::Value)>,
}

/// Whether `written` is an address rather than a folder or a package.
pub(crate) fn is_address(written: &str) -> bool {
    written.starts_with("https://") || written.starts_with("http://")
}

/// The package of the API of the app in `folder`, which `written` names.
pub(crate) fn from_folder(
    call: &Call,
    folder: &Path,
    from: String,
    written: &str,
) -> Result<Made, Reply> {
    let wanted = call.value("--api");
    let bytes = folder_document(folder, written, wanted, None)?;
    let api = wanted.map(str::to_string);
    made(call, &bytes, from, api, written)
}

/// The OpenAPI document of the API `wanted` names, or of the one API, of
/// the app in `folder`, which `written` names, as its `jadpo check` would
/// write it. `again` is the package being made again, which a next step
/// names in place of adding one.
pub(crate) fn folder_document(
    folder: &Path,
    written: &str,
    wanted: Option<&str>,
    again: Option<&str>,
) -> Result<Vec<u8>, Reply> {
    folder_api(folder, written, wanted, &Asked::Package(again))
        .map(|found| found.document.to_document().into_bytes())
}

/// The API `wanted` names, or the one API, of the app in `folder`, which
/// `written` names, for the command `asked`.
pub(crate) fn folder_api(
    folder: &Path,
    written: &str,
    wanted: Option<&str>,
    asked: &Asked<'_>,
) -> Result<FolderApi, Reply> {
    let command = |api: &str| asked.command(written, api);
    let loaded = jadpo_db::load(folder);
    let (db, project) = (&loaded.db, loaded.project);
    // Every finding is an error (area 1).
    let errors = jadpo_check::check(db, project).len();
    if errors > 0 || !loaded.unreadable.is_empty() {
        return Err(Reply::failed(
            Diagnostic::new(
                &rule::INSTALL_FETCH_FAILED,
                format!("`{written}`'s API can't be read"),
            )
            .reason(format!(
                "The app there doesn't check: {}, and its API is read from code that checks.",
                crate::package::plural(errors.max(1), "error", "errors")
            ))
            .next(format!(
                "Run `jadpo check` in `{written}` and fix what it says, then {}",
                asked.again()
            )),
        ));
    }
    let documents = documents(db, project);
    let names: Vec<String> = documents.iter().map(|(api, _)| api.clone()).collect();
    let document = match (wanted, documents.as_slice()) {
        (_, []) => {
            return Err(Reply::failed(
                Diagnostic::new(
                    &rule::INSTALL_FETCH_FAILED,
                    format!("`{written}` has no API to call"),
                )
                .reason(match asked {
                    Asked::Package(_) => "Its package is made from the OpenAPI document of one of its APIs, and it has no routes.",
                    Asked::Client(_) => "A client is made from the OpenAPI document of one of its APIs, and it has no routes.",
                })
                .next(match asked {
                    Asked::Package(Some(name)) => format!("Give `{written}` a route group again, or remove `{name}` once nothing calls it"),
                    Asked::Package(None) => format!("Give `{written}` a route group, or add the package of an app that has one"),
                    Asked::Client(_) => format!("Give `{written}` a route group, then run `jadpo client ts` again"),
                }),
            ));
        }
        (None, [one]) => one,
        (None, _) => {
            return Err(Reply::failed(asked.arguments(
                format!("`{written}` has {} APIs", names.len()),
                format!(
                    "{} made from one API's document, and it has {}.",
                    match asked {
                        Asked::Package(_) => "Its package is",
                        Asked::Client(_) => "A client is",
                    },
                    and_list(&crate::run::quoted(&names))
                ),
                format!("Run `{}`, naming the API to call", command(&names[0])),
            )));
        }
        (Some(api), _) => match documents.iter().find(|(name, _)| name == api) {
            Some(one) => one,
            None => {
                return Err(Reply::failed(asked.arguments(
                    format!("`{written}` has no API `{api}`"),
                    format!("Its APIs are {}.", and_list(&crate::run::quoted(&names))),
                    format!(
                        "Run `{}`",
                        command(
                            jadpo_diag::nearest(api, names.iter().map(String::as_str))
                                .unwrap_or(&names[0])
                        )
                    ),
                )));
            }
        },
    };
    let (api, document) = document.clone();
    let wording = crate::failure_text::documents(db, project)
        .into_iter()
        .filter_map(|(name, words)| {
            let locale = name.strip_prefix(&format!("{api}.failures."))?.to_string();
            let words = serde_json::from_str(&words.to_document()).ok()?;
            Some((locale, words))
        })
        .collect();
    Ok(FolderApi {
        api,
        document,
        wording,
    })
}

/// Each API's OpenAPI document of the app `db` holds, as its `jadpo check`
/// writes them, by the API's name.
pub(crate) fn documents(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
) -> Vec<(String, jadpo_graph::json::Value)> {
    let title = jadpo_check::routes::openapi::title(db, project);
    jadpo_check::routes::openapi::documents(db, project, &title)
}

/// The package of the API served at `address`.
pub(crate) fn from_served(call: &Call, address: &str) -> Result<Made, Reply> {
    let bytes = served_document(call, address, &Asked::Package(None))?;
    made(call, &bytes, address.to_string(), None, address)
}

/// The OpenAPI document the API at `address` serves.
pub(crate) fn served_document(
    call: &Call,
    address: &str,
    asked: &Asked<'_>,
) -> Result<Vec<u8>, Reply> {
    if call.value("--api").is_some() {
        return Err(Reply::failed(asked.arguments(
            "`--api` doesn't go with an address".to_string(),
            "An address is one API's already; `--api` names one of the APIs of an app's folder."
                .to_string(),
            format!("Run `{}`", asked.command_for_address(address)),
        )));
    }
    if address.contains(char::is_whitespace) || address.contains(['?', '#']) {
        return Err(Reply::failed(asked.arguments(
            format!("`{address}` isn't an API's address"),
            "An API's address is where its routes are, such as `https://api.orders.example/v1`, with no spaces, query or fragment.".to_string(),
            "Give the address the API is called at".to_string(),
        )));
    }
    let document = if address.ends_with(".json") {
        address.to_string()
    } else {
        format!("{}/openapi.json", address.trim_end_matches('/'))
    };
    let key = call
        .environment
        .var(KEY_VARIABLE)
        .filter(|key| !key.is_empty());
    if let Some(key) = &key
        && !key.bytes().all(|b| b.is_ascii_graphic())
    {
        return Err(Reply::failed(
            asked.arguments(
                format!("{KEY_VARIABLE} isn't a key"),
                "A key is sent as `Authorization: Bearer`, so it is one word of printable characters.".to_string(),
                format!("Set {KEY_VARIABLE} to a key the API accepts, as it was issued"),
            ),
        ));
    }
    let fetched = crate::download::get_once(&document, key, MOST).map_err(|said| {
        Reply::failed(
            Diagnostic::new(
                &rule::INSTALL_FETCH_FAILED,
                format!("`{document}` couldn't be read"),
            )
            .reason(said)
            .next("Check the API's address, then run the command again"),
        )
    })?;
    match fetched.status {
        200 => {}
        401 | 403 => {
            let reason = match key {
                Some(_) => format!(
                    "It answered {}: the API doesn't accept the key in {KEY_VARIABLE} for its document.",
                    fetched.status
                ),
                None => format!(
                    "It answered {}: the API serves its document to callers it signs in, and {KEY_VARIABLE} isn't set.",
                    fetched.status
                ),
            };
            return Err(Reply::failed(
                Diagnostic::new(
                    &rule::INSTALL_FETCH_FAILED,
                    format!("`{document}` couldn't be read"),
                )
                .reason(reason)
                .next_for(
                    format!(
                        "Set {KEY_VARIABLE} to a service key the API accepts, then run the command again"
                    ),
                    jadpo_diag::Decider::Human,
                ),
            ));
        }
        404 => {
            return Err(Reply::failed(
                Diagnostic::new(
                    &rule::INSTALL_FETCH_FAILED,
                    format!("`{document}` couldn't be read"),
                )
                .reason("It answered 404: no document is served there, as an API whose entry says `serve_openapi: false` serves none.")
                .next("Check the API's address; in one repository, add the app's folder instead"),
            ));
        }
        status => {
            return Err(Reply::failed(
                Diagnostic::new(
                    &rule::INSTALL_FETCH_FAILED,
                    format!("`{document}` couldn't be read"),
                )
                .reason(format!("It answered {status}."))
                .next("Check the API's address, then run the command again"),
            ));
        }
    }
    Ok(fetched.body)
}

/// The package `bytes`, another app's document, makes, in a scratch
/// folder with its surface written at [`FIRST_VERSION`], named by
/// `--as` or from the document.
fn made(
    call: &Call,
    bytes: &[u8],
    from: String,
    api: Option<String>,
    written: &str,
) -> Result<Made, Reply> {
    let document = read_document(bytes, written, &Asked::Package(None))?;
    let (name, version) = match call.value("--as") {
        Some(written_as) => crate::package_import::named(written_as).ok_or_else(|| {
            Reply::failed(
                Diagnostic::new(
                    &rule::CLI_PACKAGE_ARGUMENTS,
                    format!("`{written_as}` isn't a package's name and version"),
                )
                .reason("A package is named in `UpperCamelCase` with its version: `Orders.v1`.")
                .next("Give `--as` a name and version, such as `--as Orders.v1`"),
            )
        })?,
        None => crate::package_import::derived(&document),
    };
    made_as(
        &document,
        bytes,
        &format!("{name}.{version}"),
        FIRST_VERSION,
        (from, api),
        written,
    )
}

/// `bytes`, another app's OpenAPI document, read as JSON, refused unless
/// it is a Jadpo application's.
pub(crate) fn read_document(
    bytes: &[u8],
    written: &str,
    asked: &Asked<'_>,
) -> Result<serde_json::Value, Reply> {
    let document: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| {
        let message = format!("`{written}`'s document isn't JSON");
        let reason =
            "Another Jadpo app's API is read from the OpenAPI document it serves, which is JSON.";
        let next = "Give the address of a Jadpo app's API";
        Reply::failed(match asked {
            Asked::Package(_) => Diagnostic::new(&rule::CLI_PACKAGE_UNREADABLE, message)
                .reason(reason)
                .next(next),
            Asked::Client(_) => asked.arguments(message, reason.to_string(), next.to_string()),
        })
    })?;
    if document.get("openapi").is_none() || !crate::package_import::is_jadpo_application(&document)
    {
        return Err(Reply::failed(match asked {
            Asked::Package(_) => arguments(
                format!("`{written}` isn't a Jadpo app's API"),
                "`jadpo package add` makes a package exactly from a Jadpo app's OpenAPI document and its `x-jadpo` fields, and this document has none. Another provider's document is imported as the app's own integration, where what it leaves out can be corrected.".to_string(),
                "Save the document and run `jadpo package import openapi <file>`".to_string(),
            ),
            Asked::Client(_) => asked.arguments(
                format!("`{written}` isn't a Jadpo app's API"),
                "`jadpo client ts` makes a client from a Jadpo app's OpenAPI document and its `x-jadpo` fields, and this document has none.".to_string(),
                "Give the folder or the address of a Jadpo app's API".to_string(),
            ),
        }));
    }
    Ok(document)
}

/// The package `document`, read from `bytes`, makes as `package`
/// (`Depot.v2`), in a scratch folder with its surface written at
/// `version`; `source` is the folder or address and the API it was read
/// from, as the lock records them.
pub(crate) fn made_as(
    document: &serde_json::Value,
    bytes: &[u8],
    package: &str,
    version: &str,
    (from, api): (String, Option<String>),
    written: &str,
) -> Result<Made, Reply> {
    let (name, label) = package.rsplit_once('.').unwrap_or((package, "v1"));
    let digest = crate::package_import::digest(bytes);
    let package = crate::package_import::read_openapi(document, name, label, &from, &digest)
        .map_err(|why| {
            Reply::failed(
                Diagnostic::new(
                    &rule::CLI_PACKAGE_NOT_OPENAPI,
                    format!("`{written}`'s document isn't one the importer reads"),
                )
                .reason(format!(
                    "The importer reads OpenAPI 3.0 and 3.1, and {why}."
                ))
                .next("Give the address of a Jadpo app's API"),
            )
        })?;
    let failed =
        |error: std::io::Error| write_failed("package add", "a scratch folder", &error.to_string());
    let scratch = Scratch::new().map_err(failed)?;
    let folder = scratch.0.join("package");
    for (path, text) in package.files() {
        let text = jadpo_fmt::format_file(&text).unwrap_or(text);
        let to = folder.join(&path);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(failed)?;
        }
        std::fs::write(&to, text).map_err(failed)?;
    }
    // Its surface, at the version it is installed at, as `jadpo package
    // check` writes a package's own.
    let compiled = crate::package::compile(&folder, "package add").map_err(|reply| {
        reply.unwrap_or_else(|| {
            Reply::failed(
                Diagnostic::new(
                    &rule::CLI_PACKAGE_NOT_OPENAPI,
                    format!("`{written}`'s document made no package"),
                )
                .reason("The importer wrote no package index from it.")
                .next("Give the address of a Jadpo app's API"),
            )
        })
    })?;
    let mut surface = String::new();
    if let Some(made) = compiled.surface() {
        surface = made.text(Some(version));
        std::fs::write(folder.join(jadpo_db::record::SURFACE_FILE), &surface).map_err(failed)?;
    }
    Ok(Made {
        _scratch: scratch,
        folder,
        package,
        from,
        api,
        surface,
    })
}
