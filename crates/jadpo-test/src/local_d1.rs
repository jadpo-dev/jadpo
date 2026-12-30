//! workerd's local D1 (area 5, "Actions on D1"; chunk Q20): off
//! Cloudflare, a D1 store runs here, on the workerd Jadpo pins in
//! `tools/fixtures/workers/` ([`crate::workerd_install`]), so a developer's
//! machine, a test and a Worker under workerd run the same SQLite D1 does,
//! with nothing else installed.
//!
//! [`LocalD1::start`] serves every database at
//! `http://127.0.0.1:<port>/<database>`, each a SQLite-backed Durable
//! Object answering what D1's own binding posts (`local_d1.mjs`), kept in
//! a folder, a test's in a folder of its own removed when it stops. [`LocalD1::url`] is the address the
//! D1 driver's HTTP client posts to ([`jadpo_drivers::d1::Http`]).
//! [`services`] are the same services in another workerd configuration,
//! for a Worker whose D1 binding reaches them.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::workerd_install::{ANY_PORT, logged, serve};

/// The Durable Object every database is, and the entry that routes to it.
pub const MODULE: &str = include_str!("local_d1.mjs");

/// The module's file name in a configuration.
pub const MODULE_NAME: &str = "jadpo-local-d1.mjs";

/// The service holding every database, in a configuration [`services`]
/// writes.
pub const SERVICE: &str = "jadpo-d1";

/// How many this process has started, so each one's own folder is its own.
static STARTED: AtomicU64 = AtomicU64::new(0);

/// workerd serving local D1 databases, stopped when dropped.
pub struct LocalD1 {
    child: Child,
    port: u16,
    folder: PathBuf,
    /// Whether `folder` is its own, removed when it stops.
    own: bool,
}

impl std::fmt::Debug for LocalD1 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalD1").field("port", &self.port).finish()
    }
}

/// The services and the Worker a workerd configuration needs for local D1
/// databases, kept in the folder `keep`, since a Durable Object holds
/// SQLite only on disk: a service named [`SERVICE`] serving every database
/// at `/<database>`, and, for
/// each of `bindings` (a binding's name and its database's), a service
/// named `jadpo-d1-<binding>` a Worker's wrapped D1 binding reaches it
/// through. `MODULE_NAME` must be written beside the configuration.
pub fn services(keep: &Path, bindings: &[(String, String)]) -> (String, String) {
    let path = keep.display().to_string().replace('"', "\\\"");
    let storage = (
        format!("    (name = \"{SERVICE}-disk\", disk = (path = \"{path}\", writable = true)),\n"),
        format!("durableObjectStorage = (localDisk = \"{SERVICE}-disk\"),"),
    );
    let date = jadpo_codegen::workers::COMPATIBILITY_DATE;
    let mut services = format!(
        "    (name = \"{SERVICE}\", worker = (\n\
         \x20     modules = [(name = \"{MODULE_NAME}\", esModule = embed \"{MODULE_NAME}\")],\n\
         \x20     compatibilityDate = \"{date}\",\n\
         \x20     durableObjectNamespaces = [(className = \"Database\", uniqueKey = \"jadpo-local-d1\", enableSql = true)],\n\
         \x20     {}\n\
         \x20     bindings = [(name = \"DATABASES\", durableObjectNamespace = \"Database\")],\n\
         \x20   )),\n{}",
        storage.1, storage.0
    );
    for (binding, database) in bindings {
        services.push_str(&format!(
            "    (name = \"{SERVICE}-{binding}\", worker = (\n\
             \x20     modules = [(name = \"{MODULE_NAME}\", esModule = embed \"{MODULE_NAME}\")],\n\
             \x20     compatibilityDate = \"{date}\",\n\
             \x20     bindings = [\n\
             \x20       (name = \"DATABASE\", text = \"{database}\"),\n\
             \x20       (name = \"DATABASES\", durableObjectNamespace = (className = \"Database\", serviceName = \"{SERVICE}\")),\n\
             \x20     ],\n\
             \x20   )),\n"
        ));
    }
    let binding = |name: &str| {
        format!(
            "(name = \"{name}\", wrapped = (moduleName = \"cloudflare-internal:d1-api\", innerBindings = [(name = \"fetcher\", service = \"{SERVICE}-{name}\")]))"
        )
    };
    let wrapped = bindings
        .iter()
        .map(|(name, _)| binding(name))
        .collect::<Vec<_>>()
        .join(",\n      ");
    (services, wrapped)
}

impl LocalD1 {
    /// Serves local D1 databases kept in `keep`, or in a folder of its own,
    /// removed when it stops, when `None`.
    pub fn start(keep: Option<&Path>) -> Result<LocalD1, String> {
        let folder = match keep {
            Some(folder) => folder.join(".workerd"),
            None => {
                let number = STARTED.fetch_add(1, Ordering::Relaxed);
                std::env::temp_dir().join(format!("jadpo-local-d1-{}-{number}", std::process::id()))
            }
        };
        fs::create_dir_all(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
        // A Durable Object holds SQLite only on disk: without a folder to
        // keep them in, the databases are kept in its own, removed with it.
        let kept = keep.map_or_else(|| folder.join("databases"), Path::to_path_buf);
        fs::create_dir_all(&kept).map_err(|error| format!("{}: {error}", kept.display()))?;
        let (services, _) = services(&kept, &[]);
        fs::write(folder.join(MODULE_NAME), MODULE).map_err(|error| error.to_string())?;
        fs::write(
            folder.join("config.capnp"),
            format!(
                "# The local D1, written by Jadpo.\n\
                 using Workerd = import \"/workerd/workerd.capnp\";\n\n\
                 const config :Workerd.Config = (\n\
                 \x20 services = [\n{services}  ],\n\
                 \x20 sockets = [(name = \"http\", address = \"{ANY_PORT}\", http = (), service = \"{SERVICE}\")],\n\
                 );\n"
            ),
        )
        .map_err(|error| format!("the local D1's configuration wasn't written: {error}"))?;
        let own = keep.is_none();
        match serve(&folder, &["--experimental"], &["http"]) {
            Ok((child, ports)) => Ok(LocalD1 {
                child,
                port: ports[0],
                folder,
                own,
            }),
            Err(why) => {
                if own {
                    let _ = fs::remove_dir_all(&folder);
                }
                Err(format!("the local D1: {why}"))
            }
        }
    }

    /// Where database `database` is: `http://127.0.0.1:<port>/<database>`.
    pub fn url(&self, database: &str) -> String {
        format!("http://127.0.0.1:{}/{database}", self.port)
    }

    /// What workerd has logged.
    pub fn log(&self) -> String {
        logged(&self.folder)
    }

    /// The D1 store `database`, its `tables` the plan's, over HTTP.
    pub fn store(
        &self,
        database: &str,
        tables: jadpo_std::sqlite::Tables,
    ) -> jadpo_drivers::d1::D1 {
        jadpo_drivers::d1::D1::new(client(&self.url(database)), tables)
    }

    /// Every database it serves, for the driver factory: each D1
    /// connection's the database named after it, as `jadpo dev` and
    /// `jadpo migrate` keep them.
    pub fn databases(&self) -> Databases {
        Databases {
            base: format!("http://127.0.0.1:{}", self.port),
        }
    }
}

/// The databases a [`LocalD1`] serves, each D1 connection's named after
/// it: what `jadpo dev` gives the driver factory ([`LocalD1::databases`]).
#[derive(Clone, Debug)]
pub struct Databases {
    base: String,
}

impl jadpo_drivers::factory::D1Databases for Databases {
    fn database(&self, connection: &str) -> Option<Rc<dyn jadpo_drivers::d1::Client>> {
        Some(client(&format!("{}/{connection}", self.base)))
    }
}

/// The D1 database at `url` over this machine's HTTP.
pub fn client(url: &str) -> Rc<dyn jadpo_drivers::d1::Client> {
    Rc::new(jadpo_drivers::d1::Http::new(
        Rc::new(jadpo_host_native::fetch::NativeFetch::new()),
        url,
    ))
}

impl Drop for LocalD1 {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if self.own {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jadpo_runtime::{Database, SqlValue};

    #[test]
    fn a_local_d1_database_runs_sqlite_d1_s_way() {
        use jadpo_std::SqlType;
        use jadpo_std::sqlite::{Column, Constraint, Table, Tables};
        let local = LocalD1::start(None).unwrap_or_else(|why| panic!("{why}"));
        let runtime = jadpo_host_native::Runtime::new().expect("a runtime");
        let column = |name: &str, ty| Column {
            name: name.to_string(),
            ty,
            default: None,
        };
        let tables = Tables {
            tables: vec![Table {
                name: "t".to_string(),
                columns: vec![column("a", SqlType::Int8), column("b", SqlType::Text)],
                versioned: false,
                unique: vec![Constraint::unique("t_pkey", &["a"])],
                references: Vec::new(),
            }],
        };
        let store = local.store("one", tables.clone());
        runtime.block_on(async {
            let mut transaction = store.begin().await.expect("begun");
            transaction
                .batch("CREATE TABLE \"t\" (\"a\" INTEGER NOT NULL, \"b\" TEXT, CONSTRAINT \"t_pkey\" PRIMARY KEY (\"a\"))")
                .await
                .expect("created");
            transaction.commit().await.expect("committed");
            // A write is held until its transaction commits.
            let mut transaction = store.begin().await.expect("begun");
            let changed = transaction
                .execute(
                    "INSERT INTO \"t\" (\"a\", \"b\") VALUES ($1, $2)",
                    &[SqlValue::Int8(1), SqlValue::Text("x".into())],
                )
                .await
                .expect("inserted");
            assert_eq!(changed, 1);
            transaction.commit().await.expect("committed");
            let mut transaction = store.begin().await.expect("begun");
            let rows = transaction
                .query("SELECT \"a\", \"b\" FROM \"t\" WHERE \"a\" = $1", &[SqlValue::Int8(1)])
                .await
                .expect("read");
            assert_eq!(rows, vec![vec![SqlValue::Int8(1), SqlValue::Text("x".into())]]);
            // Another database is another SQLite file.
            let other = local.store("two", tables);
            let mut transaction = other.begin().await.expect("begun");
            assert!(transaction.query("SELECT \"a\" FROM \"t\"", &[]).await.is_err());
        });
    }

    /// Many at once each answer for their own databases: no two share a
    /// port, and none is taken for another program's.
    #[test]
    fn local_d1s_started_together_are_each_their_own() {
        use jadpo_std::sqlite::Tables;
        let started: Vec<LocalD1> = std::thread::scope(|scope| {
            let starting: Vec<_> = (0..6)
                .map(|_| scope.spawn(|| LocalD1::start(None)))
                .collect();
            starting
                .into_iter()
                .map(|one| {
                    one.join()
                        .expect("a start")
                        .unwrap_or_else(|why| panic!("{why}"))
                })
                .collect()
        });
        let runtime = jadpo_host_native::Runtime::new().expect("a runtime");
        for local in &started {
            let store = local.store("one", Tables { tables: Vec::new() });
            runtime.block_on(async {
                let mut transaction = store.begin().await.expect("begun");
                // Refused if this one's database were another's.
                transaction
                    .batch("CREATE TABLE \"only_here\" (\"a\" INTEGER)")
                    .await
                    .expect("created");
                transaction.commit().await.expect("committed");
            });
        }
    }
}
