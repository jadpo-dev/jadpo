// workerd's local D1 for Jadpo (area 5, "Actions on D1"; chunk Q20):
// each database a SQLite-backed Durable Object, answering what D1's own
// binding posts, `POST /query` with `{ "sql", "params" }` or a list of
// them, as one transaction. Off Cloudflare, `jadpo dev`, `jadpo test`,
// `jadpo sql` and `jadpo migrate` reach a D1 store here, over HTTP at
// `/<database>/query`, and a Worker's D1 binding through a service whose
// `DATABASE` names its database.
import { DurableObject } from "cloudflare:workers";

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    let name = env.DATABASE;
    if (!name) {
      const parts = url.pathname.split("/");
      name = decodeURIComponent(parts[1] || "");
      url.pathname = "/" + parts.slice(2).join("/");
    }
    if (!name) {
      return Response.json({ success: false, error: "no database named" }, { status: 404 });
    }
    const database = env.DATABASES.get(env.DATABASES.idFromName(name));
    return database.fetch(new Request(url, request));
  },
};

export class Database extends DurableObject {
  async fetch(request) {
    const url = new URL(request.url);
    if (request.method !== "POST" || !["/query", "/execute"].includes(url.pathname)) {
      return Response.json({ success: false, error: "not found" }, { status: 404 });
    }
    const body = await request.json();
    const queries = (Array.isArray(body) ? body : [body]).filter(
      (query) => query.sql.replace(/^\s*--.*$/gm, "").trim().length > 0,
    );
    const format = url.searchParams.get("resultsFormat") || "ARRAY_OF_OBJECTS";
    if (queries.length === 0) {
      return Response.json({ success: false, error: "No SQL statements detected." });
    }
    try {
      const results = this.ctx.storage.transactionSync(() =>
        queries.map((query) => this.run(query, format)),
      );
      return Response.json(results);
    } catch (error) {
      return Response.json({ success: false, error: String(error && error.message ? error.message : error) });
    }
  }

  run(query, format) {
    const sql = this.ctx.storage.sql;
    const before = this.changes();
    const params = (query.params || []).map((param) =>
      Array.isArray(param) ? new Uint8Array(param).buffer : param,
    );
    const cursor = sql.exec(query.sql, ...params);
    const columns = cursor.columnNames;
    const rows = Array.from(cursor.raw()).map((row) =>
      row.map((value) => (value instanceof ArrayBuffer ? Array.from(new Uint8Array(value)) : value)),
    );
    const after = this.changes();
    const meta = {
      served_by: "jadpo-local-d1",
      duration: 0,
      changes: after.total - before.total,
      last_row_id: after.last,
      changed_db: after.total !== before.total,
      size_after: sql.databaseSize,
      rows_read: cursor.rowsRead,
      rows_written: cursor.rowsWritten,
    };
    let results;
    if (format === "ROWS_AND_COLUMNS") {
      results = { columns, rows };
    } else if (format === "NONE") {
      results = null;
    } else {
      results = rows.map((row) => Object.fromEntries(columns.map((column, at) => [column, row[at]])));
    }
    return { success: true, results, meta };
  }

  changes() {
    const [total, last] = this.ctx.storage.sql
      .exec("SELECT total_changes(), last_insert_rowid()")
      .raw()
      .next().value;
    return { total, last };
  }
}
