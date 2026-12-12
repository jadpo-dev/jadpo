//! D1 through the Worker's binding (area 5, "Actions on D1"; chunk Q20):
//! each `Driver.d1` connection's database is the binding named after it,
//! `MAIN` for `main` ([`jadpo_std::connections::d1_binding`]), which
//! `jadpo build` writes into the Wrangler file under `d1_databases`. A
//! statement is `prepare(sql).bind(...params)`: one with rows is read with
//! `raw()`, in its columns' order, and one without with `run()`, whose
//! `meta.changes` says how many rows it changed; a batch is `batch()`,
//! which D1 runs as one transaction.

use std::rc::Rc;

use jadpo_drivers::d1::{Client, D1Error, Query, Ran, stored_from_json};
use jadpo_drivers::factory::D1Databases;
use jadpo_runtime::LocalFuture;
use jadpo_std::sqlite::value::Stored;
use js_sys::{Array, Function, Promise, Reflect, Uint8Array};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

use crate::js;

/// The Worker's D1 bindings, read from its `env`.
pub struct WorkersD1 {
    pub(crate) env: JsValue,
}

impl std::fmt::Debug for WorkersD1 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkersD1").finish_non_exhaustive()
    }
}

impl WorkersD1 {
    /// The D1 bindings of the Worker whose `env` this is.
    pub fn new(env: JsValue) -> WorkersD1 {
        WorkersD1 { env }
    }
}

impl D1Databases for WorkersD1 {
    fn database(&self, connection: &str) -> Option<Rc<dyn Client>> {
        let binding = jadpo_std::connections::d1_binding(connection);
        let database = Reflect::get(&self.env, &JsValue::from_str(&binding))
            .ok()
            .filter(JsValue::is_object)?;
        Some(Rc::new(Binding { database }))
    }
}

/// One D1 binding.
struct Binding {
    database: JsValue,
}

/// `object.name(args...)`.
fn call(object: &JsValue, name: &str, args: &Array) -> Result<JsValue, D1Error> {
    let method = Reflect::get(object, &JsValue::from_str(name))
        .ok()
        .and_then(|method| method.dyn_into::<Function>().ok())
        .ok_or_else(|| D1Error::Unavailable(format!("the D1 binding has no `{name}`")))?;
    method.apply(object, args).map_err(refused)
}

/// What D1 said, as the driver reads it.
fn refused(error: JsValue) -> D1Error {
    D1Error::Refused(js::said(&error))
}

async fn settled(value: JsValue) -> Result<JsValue, D1Error> {
    JsFuture::from(Promise::resolve(&value))
        .await
        .map_err(refused)
}

impl Binding {
    /// `prepare(sql).bind(...params)`.
    fn statement(&self, query: &Query) -> Result<JsValue, D1Error> {
        let prepared = call(
            &self.database,
            "prepare",
            &Array::of1(&JsValue::from_str(&query.sql)),
        )?;
        let params = Array::new();
        for param in &query.params {
            params.push(&match param {
                Stored::Null => JsValue::NULL,
                // A JavaScript number holds a whole number exactly only up
                // to 2^53; a larger one goes as text, which an `INTEGER`
                // column takes as the number it writes.
                Stored::Integer(n) if n.unsigned_abs() > (1 << 53) => {
                    JsValue::from_str(&n.to_string())
                }
                Stored::Integer(n) => JsValue::from_f64(*n as f64),
                Stored::Real(f) => JsValue::from_f64(*f),
                Stored::Text(text) => JsValue::from_str(text),
                Stored::Blob(bytes) => Uint8Array::from(bytes.as_slice()).buffer().into(),
            });
        }
        call(&prepared, "bind", &params)
    }
}

/// A value D1 gave back, as SQLite held it.
fn stored(value: &JsValue) -> Stored {
    if value.is_null() || value.is_undefined() {
        Stored::Null
    } else if let Some(n) = value.as_f64() {
        if n.fract() == 0.0 && n.abs() < 9.007_199_254_740_992e15 {
            Stored::Integer(n as i64)
        } else {
            Stored::Real(n)
        }
    } else if let Some(text) = value.as_string() {
        Stored::Text(text)
    } else if value.is_instance_of::<js_sys::ArrayBuffer>() {
        Stored::Blob(Uint8Array::new(value).to_vec())
    } else if let Ok(json) = js_sys::JSON::stringify(value) {
        let json: String = json.into();
        serde_json::from_str(&json)
            .map(|value| stored_from_json(&value))
            .unwrap_or(Stored::Text(json))
    } else {
        Stored::Null
    }
}

impl Client for Binding {
    fn run<'a>(&'a self, query: &'a Query) -> LocalFuture<'a, Result<Ran, D1Error>> {
        Box::pin(async move {
            let statement = self.statement(query)?;
            if query.rows {
                let rows = settled(call(&statement, "raw", &Array::new())?).await?;
                let rows: Vec<Vec<Stored>> = Array::from(&rows)
                    .iter()
                    .map(|row| {
                        Array::from(&row)
                            .iter()
                            .map(|value| stored(&value))
                            .collect()
                    })
                    .collect();
                let changes = rows.len() as u64;
                return Ok(Ran { rows, changes });
            }
            let result = settled(call(&statement, "run", &Array::new())?).await?;
            let changes = Reflect::get(&result, &JsValue::from_str("meta"))
                .ok()
                .and_then(|meta| Reflect::get(&meta, &JsValue::from_str("changes")).ok())
                .and_then(|changes| changes.as_f64())
                .unwrap_or(0.0);
            Ok(Ran {
                rows: Vec::new(),
                changes: changes as u64,
            })
        })
    }

    fn batch<'a>(&'a self, queries: &'a [Query]) -> LocalFuture<'a, Result<(), D1Error>> {
        Box::pin(async move {
            let statements = Array::new();
            for query in queries {
                statements.push(&self.statement(query)?);
            }
            settled(call(&self.database, "batch", &Array::of1(&statements))?)
                .await
                .map(|_| ())
        })
    }
}
