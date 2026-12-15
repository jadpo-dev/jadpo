//! Each API's own OpenAPI document, served at `<prefix>/openapi.json`
//! (area 7, "OpenAPI"; chunk 7.2): every API that has a document, that is
//! routes of its own, the passkey or magic-link routes or, for the `webhooks`
//! API, the connections' webhooks (chunk 7.7), unless its entry in `apis: { }`
//! says `serve_openapi: false`. The route is the runtime's, listed like
//! any generated route: in the API's record (`generated openapi`), its
//! OpenAPI document (`x-jadpo-generated`) and `jadpo routes`.
//!
//! It is under the API's own default authentication: a signed-in caller,
//! by any method the API accepts, so an admin API's document needs
//! sign-in. Where the API accepts no way to sign in that is built, because
//! the app declares none or its entry says `authentication: []`, every
//! route it has lets anyone call it, so its document tells no one more
//! than its routes do, and anyone may read it.

use jadpo_db::{Db, Project};
use jadpo_std::http::{Authentication, OPENAPI_PATH};

/// One API's served document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Served {
    /// The API's name.
    pub api: String,
    /// The path's segments: the API's prefix, then `openapi.json`.
    pub segments: Vec<String>,
    pub authentication: Authentication,
}

impl Served {
    /// `/v1/openapi.json`.
    pub fn path(&self) -> String {
        self.segments
            .iter()
            .map(|segment| format!("/{segment}"))
            .collect()
    }
}

/// Every API's served document, in API name order.
pub fn served(db: &dyn Db, project: Project) -> Vec<Served> {
    let apis = super::api_table(db, project);
    let groups = super::groups(db, project);
    let identity = crate::identity::identity(db, project);
    // The passkey and magic-link routes belong to the first API that
    // accepts browser sessions (area 8), routes of its own or not.
    let sign_in = sign_in_api(db, project);
    apis.apis
        .iter()
        .filter(|api| api.serve_openapi)
        .filter(|api| {
            sign_in.as_deref() == Some(api.name.as_str())
                || groups.routes().any(|(group, _)| group.api == api.name)
                || !crate::webhooks::declared_in(db, project, &api.name).is_empty()
        })
        .map(|api| {
            let signs_in = super::apis::accepted_methods(db, project, &api.name)
                .into_iter()
                .any(|method| identity.built(method));
            Served {
                api: api.name.clone(),
                segments: api
                    .prefix
                    .iter()
                    .cloned()
                    .chain([OPENAPI_PATH.to_string()])
                    .collect(),
                authentication: if signs_in {
                    Authentication::Required
                } else {
                    Authentication::Public
                },
            }
        })
        .collect()
}

/// Each API's generated `GET <prefix>/flags` while a flag has `client:
/// true` (area 16, "Flags in browsers and apps"; chunk B10): every API
/// with routes of its own or sign-in's, authenticated as its routes are,
/// in API name order.
pub fn flags_served(db: &dyn Db, project: Project) -> Vec<Served> {
    if !crate::flags::flags(db, project)
        .flags
        .iter()
        .any(|flag| flag.client)
    {
        return Vec::new();
    }
    let apis = super::api_table(db, project);
    let groups = super::groups(db, project);
    let identity = crate::identity::identity(db, project);
    let sign_in = sign_in_api(db, project);
    apis.apis
        .iter()
        .filter(|api| {
            sign_in.as_deref() == Some(api.name.as_str())
                || groups.routes().any(|(group, _)| group.api == api.name)
        })
        .map(|api| {
            let signs_in = super::apis::accepted_methods(db, project, &api.name)
                .into_iter()
                .any(|method| identity.built(method));
            Served {
                api: api.name.clone(),
                segments: api
                    .prefix
                    .iter()
                    .cloned()
                    .chain([jadpo_std::http::FLAGS_PATH.to_string()])
                    .collect(),
                authentication: if signs_in {
                    Authentication::Required
                } else {
                    Authentication::Public
                },
            }
        })
        .collect()
}

/// API `api`'s generated `GET <prefix>/flags`, if it has one.
pub fn flags_served_by(db: &dyn Db, project: Project, api: &str) -> Option<Served> {
    flags_served(db, project)
        .into_iter()
        .find(|served| served.api == api)
}

/// API `api`'s served document, if it serves one.
pub fn served_by(db: &dyn Db, project: Project, api: &str) -> Option<Served> {
    served(db, project)
        .into_iter()
        .find(|served| served.api == api)
}

/// The API a bulk email's unsubscribe route belongs to (area 16, "Bulk
/// mail"; chunk L2e): the first that accepts browser sessions, whose
/// origin its links name, when `email: { bulk: }` is written.
pub fn unsubscribe_api(db: &dyn Db, project: Project) -> Option<String> {
    crate::emails::settings(db, project).bulk.as_ref()?;
    browser_api(db, project)
}

/// The first API that accepts browser sessions.
fn browser_api(db: &dyn Db, project: Project) -> Option<String> {
    super::api_table(db, project)
        .apis
        .iter()
        .find(|api| {
            super::apis::accepted_methods(db, project, &api.name)
                .contains(&jadpo_std::AuthenticationMethod::BrowserSession)
        })
        .map(|api| api.name.clone())
}

/// The API each OAuth grant's routes belong to (area 11, "Connecting";
/// chunk K12): the first that accepts browser sessions, at the origin the
/// provider sends the person back to, when a connection's credential is a
/// grant.
pub fn grants_api(db: &dyn Db, project: Project) -> Option<String> {
    if crate::grants::grants(db, project).connections.is_empty() {
        return None;
    }
    browser_api(db, project)
}

/// The API the routes `sign_in:` generates belong to (area 8, "Passkeys"
/// and "Magic links"): the first that accepts browser sessions, when
/// passkeys, magic links or sign-in providers are declared.
pub fn sign_in_api(db: &dyn Db, project: Project) -> Option<String> {
    let identity = crate::identity::identity(db, project);
    if identity.passkeys().is_none()
        && identity.magic_link_routes().is_none()
        && identity.providers.is_empty()
        && identity.oauth().is_none()
    {
        return None;
    }
    super::api_table(db, project)
        .apis
        .iter()
        .find(|api| {
            super::apis::accepted_methods(db, project, &api.name)
                .contains(&jadpo_std::AuthenticationMethod::BrowserSession)
        })
        .map(|api| api.name.clone())
}
