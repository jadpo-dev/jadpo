//! What the PostgreSQL driver keeps prepared, and what it sends together
//! (docs/compiler-runtime.md §2.6), against a live server and seen on the
//! wire: a statement used again is named, only where the session is the
//! connection's own; reads that need nothing of each other go in one round
//! trip; and neither changes what is read or which error is given.

use std::rc::Rc;

use jadpo_host_native::{Postgres, Runtime};
use jadpo_runtime::{
    Database, Isolation, Reading, Readings, Row, SqlValue, StoreError, Transaction,
};
use jadpo_test::wire::{Reaches, Seen, Sent, Wire};

/// A runtime, a store on a new database holding `notes`, and what is seen
/// of it; `None` when skipped.
fn fresh(name: &str, reaches: Reaches) -> Option<(Runtime, Postgres, Rc<Seen>)> {
    if !jadpo_test::live() {
        return None;
    }
    let server = jadpo_test::database::server().unwrap_or_else(|error| panic!("{error}"));
    let url = server.create_database(name).unwrap();
    let runtime = Runtime::new().unwrap();
    // Set up over a store of its own, so a test's own begins with nothing.
    let setup = jadpo_host_native::postgres(&url).unwrap();
    runtime.block_on(async {
        setup
            .batch_outside_transaction(
                "CREATE TABLE notes (id int PRIMARY KEY, body text NOT NULL); INSERT INTO notes SELECT n, 'note ' || n FROM generate_series(1, 9) n",
            )
            .await
            .unwrap();
    });
    let (store, seen) = Wire::store(&url, reaches).unwrap();
    Some((runtime, store, seen))
}

const BY_ID: &str = "SELECT id, body FROM notes WHERE id = $1";

fn note(id: i32) -> Vec<Row> {
    vec![vec![
        SqlValue::Int4(id),
        SqlValue::Text(format!("note {id}")),
    ]]
}

async fn begin(store: &Postgres) -> Box<dyn Transaction> {
    store.begin_at(Isolation::RepeatableRead).await.unwrap()
}

/// One transaction reading a note as its only statement.
async fn read(store: &Postgres, id: i32) -> Vec<Row> {
    let mut transaction = begin(store).await;
    let rows = transaction
        .query(BY_ID, &[SqlValue::Int4(id)])
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    rows
}

/// Reads until the note's statement runs by name, and gives its name.
async fn named(store: &Postgres, seen: &Seen) -> String {
    for _ in 0..6 {
        seen.sent();
        read(store, 1).await;
        let bound = seen.sent().into_iter().find_map(|sent| match sent {
            Sent::Bind(name) if !name.is_empty() => Some(name),
            _ => None,
        });
        if let Some(name) = bound {
            return name;
        }
    }
    panic!("the statement was never named");
}

fn names(sent: &[Sent]) -> Vec<&Sent> {
    sent.iter()
        .filter(|sent| matches!(sent, Sent::Parse(name, _) | Sent::Bind(name) if !name.is_empty()))
        .collect()
}

async fn setting(store: &Postgres, name: &str) -> String {
    let sql = format!("SELECT current_setting('{name}')");
    match store.query_once(&sql, &[]).await.unwrap().as_slice() {
        [row] => match row.as_slice() {
            [SqlValue::Text(value)] => value.clone(),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_statement_used_again_is_prepared_beside_it_and_then_named() {
    let Some((runtime, store, seen)) = fresh("named", Reaches::Server) else {
        return;
    };
    runtime.block_on(async {
        // The first transaction opens the connection.
        assert_eq!(read(&store, 1).await, note(1));
        seen.trips();
        let mut prepared = 0;
        for id in 2..=9 {
            seen.sent();
            assert_eq!(read(&store, id).await, note(id));
            let sent = seen.sent();
            prepared += sent
                .iter()
                .filter(|sent| matches!(sent, Sent::Parse(name, _) if !name.is_empty()))
                .count();
            // Finding out, preparing and naming each add no round trip:
            // `BEGIN` goes with the statement, then `COMMIT`.
            assert_eq!(seen.trips(), 2, "note {id}: {sent:?}");
            if id > 5 {
                assert!(
                    matches!(
                        sent.as_slice(),
                        [Sent::Query(_), Sent::Bind(name), Sent::Query(_)] if !name.is_empty()
                    ),
                    "note {id}: {sent:?}"
                );
            }
        }
        assert_eq!(prepared, 1, "it is prepared once");

        // A statement on its own runs by the same name, and a write counts
        // what it changed.
        seen.sent();
        assert_eq!(
            store.query_once(BY_ID, &[SqlValue::Int4(3)]).await.unwrap(),
            note(3)
        );
        assert_eq!(names(&seen.sent()).len(), 1);
        for _ in 0..4 {
            let mut transaction = begin(&store).await;
            let changed = transaction
                .execute(
                    "UPDATE notes SET body = body WHERE id < $1",
                    &[SqlValue::Int4(5)],
                )
                .await
                .unwrap();
            assert_eq!(changed, 4);
            transaction.commit().await.unwrap();
        }
        assert_eq!(names(&seen.sent()).len(), 3, "prepared, then run twice");
    });
}

/// One plan for every value would leave out the index a value needs, or use
/// it for one it doesn't suit, so each run is planned for its own.
#[test]
fn a_named_statement_is_planned_for_its_values() {
    let Some((runtime, store, seen)) = fresh("planned", Reaches::Server) else {
        return;
    };
    runtime.block_on(async {
        let name = named(&store, &seen).await;
        for id in 1..=9 {
            read(&store, id).await;
        }
        assert_eq!(
            store
                .query_once(
                    "SELECT generic_plans, custom_plans > 8 FROM pg_prepared_statements WHERE name = $1",
                    &[SqlValue::Text(name)],
                )
                .await
                .unwrap(),
            vec![vec![SqlValue::Int8(0), SqlValue::Bool(true)]]
        );
        // The setting is the session's, so a transaction undone keeps it.
        begin(&store).await.rollback().await.unwrap();
        assert_eq!(setting(&store, "plan_cache_mode").await, "force_custom_plan");
    });
}

#[test]
fn a_connection_keeps_only_the_statements_it_used_last() {
    let Some((runtime, store, seen)) = fresh("kept", Reaches::Server) else {
        return;
    };
    runtime.block_on(async {
        named(&store, &seen).await;
        for n in 0..100 {
            let sql = format!("SELECT {n} + $1::int8");
            for _ in 0..2 {
                let read = store.query_once(&sql, &[SqlValue::Int8(1)]).await.unwrap();
                assert_eq!(read, vec![vec![SqlValue::Int8(n + 1)]]);
            }
        }
        let count = store
            .query_once("SELECT count(*) FROM pg_prepared_statements", &[])
            .await
            .unwrap();
        // The statement asking takes a place, unprepared.
        assert_eq!(count, vec![vec![SqlValue::Int8(63)]]);
        let closed = seen
            .sent()
            .iter()
            .filter(|sent| matches!(sent, Sent::Close(_)))
            .count();
        assert_eq!(closed, 38, "each that made room was let go on the server");
        // One let go of is prepared again as if it were new.
        assert_eq!(read(&store, 4).await, note(4));
        assert!(names(&seen.sent()).is_empty());
    });
}

/// A pooler's sessions are lent a transaction at a time, so nothing is left
/// on one, whether the pooler says what it is or not.
#[test]
fn nothing_is_named_or_set_through_a_pooler() {
    for (name, reaches) in [
        ("lent", Reaches::Pooler),
        ("lent_by_hyperdrive", Reaches::Hyperdrive),
    ] {
        let Some((runtime, store, seen)) = fresh(name, reaches) else {
            return;
        };
        runtime.block_on(async {
            for _ in 0..8 {
                assert_eq!(read(&store, 1).await, note(1));
                store.query_once(BY_ID, &[SqlValue::Int4(2)]).await.unwrap();
            }
            let sent = seen.sent();
            assert!(names(&sent).is_empty(), "{reaches:?}: {sent:?}");
            assert!(
                !sent
                    .iter()
                    .any(|sent| matches!(sent, Sent::Query(sql) if sql.contains("SET"))),
                "{reaches:?}: {sent:?}"
            );
            assert_eq!(setting(&store, "plan_cache_mode").await, "auto");
            assert_eq!(
                store
                    .query_once("SELECT count(*) FROM pg_prepared_statements", &[])
                    .await
                    .unwrap(),
                vec![vec![SqlValue::Int8(0)]]
            );
        });
    }
}

#[test]
fn a_type_only_the_database_knows_and_a_batchs_transaction_name_nothing() {
    let Some((runtime, store, seen)) = fresh("unnamed", Reaches::Server) else {
        return;
    };
    runtime.block_on(async {
        store
            .batch_outside_transaction(
                "CREATE EXTENSION IF NOT EXISTS vector; CREATE TABLE meanings (meaning vector(2)); INSERT INTO meanings VALUES ('[1,2]')",
            )
            .await
            .unwrap();
        named(&store, &seen).await;
        let vector = SqlValue::Vector(vec![1f32.to_bits(), 2f32.to_bits()]);
        for _ in 0..4 {
            let read = store
                .query_once(
                    "SELECT meaning FROM meanings WHERE meaning = $1",
                    std::slice::from_ref(&vector),
                )
                .await
                .unwrap();
            assert_eq!(read, vec![vec![vector.clone()]]);
        }
        assert!(names(&seen.sent()).is_empty());
        // Only its column is one: that is read the same however it was sent.
        for _ in 0..4 {
            let read = store
                .query_once(
                    "SELECT meaning FROM meanings WHERE $1::int8 = 1",
                    &[SqlValue::Int8(1)],
                )
                .await
                .unwrap();
            assert_eq!(read, vec![vec![vector.clone()]]);
        }
        assert_eq!(names(&seen.sent()).len(), 3, "prepared, then run twice");

        // A migration changes the tables its own statements read.
        let mut transaction = begin(&store).await;
        transaction
            .batch("ALTER TABLE notes ALTER COLUMN id TYPE bigint")
            .await
            .unwrap();
        for id in 1..=4 {
            let rows = transaction
                .query(BY_ID, &[SqlValue::Int4(id)])
                .await
                .unwrap();
            assert_eq!(rows[0][0], SqlValue::Int8(i64::from(id)));
        }
        transaction.commit().await.unwrap();
        assert!(names(&seen.sent()).is_empty());
    });
}

/// PostgreSQL refuses a prepared statement whose columns' types have
/// changed, for as long as it is prepared. None of the store's connections
/// is left failing, and a transaction that had begun runs again.
#[test]
fn a_schema_change_under_a_named_statement_is_followed() {
    let Some((runtime, store, seen)) = fresh("changed", Reaches::Server) else {
        return;
    };
    runtime.block_on(async {
        // Two connections, the statement named on both.
        let mut both = [begin(&store).await, begin(&store).await];
        for transaction in &mut both {
            transaction.query("SELECT 1", &[]).await.unwrap();
        }
        for transaction in both {
            transaction.commit().await.unwrap();
        }
        for _ in 0..4 {
            let mut both = [begin(&store).await, begin(&store).await];
            for transaction in &mut both {
                transaction
                    .query(BY_ID, &[SqlValue::Int4(1)])
                    .await
                    .unwrap();
            }
            for transaction in both {
                transaction.commit().await.unwrap();
            }
        }
        assert!(names(&seen.sent()).len() >= 4, "named on both");
        let change = async |ty: &str| {
            store
                .batch_outside_transaction(&format!("ALTER TABLE notes ALTER COLUMN id TYPE {ty}"))
                .await
                .unwrap();
        };
        let first = async |transaction: &mut Box<dyn Transaction>| {
            transaction
                .query(BY_ID, &[SqlValue::Int4(1)])
                .await
                .map(|rows| rows[0][0].clone())
        };

        change("bigint").await;
        // A transaction's first statement: nothing came before it, so the
        // driver begins again itself. The other connection forgot too.
        let mut both = [begin(&store).await, begin(&store).await];
        for transaction in &mut both {
            assert_eq!(first(transaction).await, Ok(SqlValue::Int8(1)));
        }
        for transaction in both {
            transaction.commit().await.unwrap();
        }

        // One on its own ran nothing either.
        named(&store, &seen).await;
        change("int").await;
        assert_eq!(
            store.query_once(BY_ID, &[SqlValue::Int4(1)]).await,
            Ok(note(1))
        );

        // Later in a transaction, what came before it is undone: the
        // action runs again.
        named(&store, &seen).await;
        change("bigint").await;
        let mut transaction = begin(&store).await;
        transaction.query("SELECT 1", &[]).await.unwrap();
        assert_eq!(
            first(&mut transaction).await,
            Err(StoreError::ConcurrentChange)
        );
        assert_eq!(
            transaction.commit().await,
            Err(StoreError::ConcurrentChange)
        );
        let mut transaction = begin(&store).await;
        transaction.query("SELECT 1", &[]).await.unwrap();
        assert_eq!(first(&mut transaction).await, Ok(SqlValue::Int8(1)));
        transaction.commit().await.unwrap();
    });
}

/// A prepared statement that isn't there says the session isn't the
/// connection's alone after all, so the store names none again.
#[test]
fn a_named_statement_that_is_gone_is_the_last_one_named() {
    let Some((runtime, store, seen)) = fresh("gone", Reaches::Server) else {
        return;
    };
    runtime.block_on(async {
        named(&store, &seen).await;
        let mut transaction = begin(&store).await;
        transaction.batch("DEALLOCATE ALL").await.unwrap();
        transaction.commit().await.unwrap();
        assert_eq!(read(&store, 7).await, note(7));
        seen.sent();
        for id in 1..=9 {
            assert_eq!(read(&store, id).await, note(id));
        }
        assert!(names(&seen.sent()).is_empty());
    });
}

fn reading(sql: &str, params: Vec<SqlValue>) -> Reading<'_> {
    Reading {
        sql,
        params,
        loads: None,
        variants: Vec::new(),
    }
}

/// `reads` as a store that sends them one after another gives them.
async fn one_by_one(store: &Postgres, reads: &[Reading<'_>]) -> Readings {
    let mut transaction = begin(store).await;
    let mut read = Readings::new();
    for reading in reads {
        let rows = transaction.query(reading.sql, &reading.params).await;
        let refused = rows.is_err();
        read.push(rows);
        if refused {
            break;
        }
    }
    transaction.rollback().await.unwrap();
    read
}

#[test]
fn reads_sent_together_take_one_round_trip_and_read_the_same() {
    let Some((runtime, store, seen)) = fresh("together", Reaches::Server) else {
        return;
    };
    runtime.block_on(async {
        let reads = [
            reading(BY_ID, vec![SqlValue::Int4(1)]),
            reading("SELECT count(*) FROM notes", vec![]),
            reading(BY_ID, vec![SqlValue::Int4(2)]),
            reading(
                "SELECT id, body FROM notes WHERE id > $1 ORDER BY id",
                vec![SqlValue::Int4(3)],
            ),
        ];
        let wanted = one_by_one(&store, &reads).await;
        // Unnamed, being prepared, and named, one statement twice in each.
        for _ in 0..6 {
            let mut transaction = begin(&store).await;
            transaction.query("SELECT 1", &[]).await.unwrap();
            seen.trips();
            assert_eq!(transaction.query_each(&reads).await, wanted);
            assert_eq!(seen.trips(), 1);
            transaction.commit().await.unwrap();
        }
        // First in a transaction, `BEGIN` goes with the first.
        let mut transaction = begin(&store).await;
        seen.trips();
        assert_eq!(transaction.query_each(&reads).await, wanted);
        assert_eq!(seen.trips(), 2);
        assert_eq!(transaction.query_each(&[]).await, vec![]);
        assert_eq!(seen.trips(), 0);
        transaction.commit().await.unwrap();
    });
}

#[test]
fn a_read_refused_among_others_gives_its_own_error_and_is_undone() {
    let Some((runtime, store, _)) = fresh("refused", Reaches::Server) else {
        return;
    };
    runtime.block_on(async {
        let reads = [
            reading(BY_ID, vec![SqlValue::Int4(1)]),
            reading("SELECT 1 / (id - $1) FROM notes ORDER BY id", vec![
                SqlValue::Int4(1),
            ]),
            reading(BY_ID, vec![SqlValue::Int4(2)]),
            reading("SELECT nothing FROM notes", vec![]),
        ];
        let refusal = StoreError::Statement("22012: a value the server can't take".into());
        let wanted: Readings = vec![Ok(note(1)), Err(refusal.clone())];
        for _ in 0..4 {
            assert_eq!(one_by_one(&store, &reads).await, wanted);
            let mut transaction = begin(&store).await;
            transaction
                .execute("UPDATE notes SET body = body WHERE id = 1", &[])
                .await
                .unwrap();
            transaction.savepoint().await.unwrap();
            assert_eq!(transaction.query_each(&reads).await, wanted);
            // Back to before it, the transaction carries on and commits.
            transaction.rollback_to_savepoint().await.unwrap();
            assert_eq!(
                transaction.query_each(&reads[..1]).await,
                vec![Ok(note(1))]
            );
            transaction.commit().await.unwrap();
        }
        // Left as it is, it can't commit, and the refusal says why.
        let mut transaction = begin(&store).await;
        assert_eq!(transaction.query_each(&reads).await, wanted);
        assert_eq!(transaction.commit().await, Err(refusal));

        // One refused after an extension's type its driver has to ask the
        // name of: that question fails, and isn't the reason given.
        store
            .batch_outside_transaction(
                "CREATE EXTENSION IF NOT EXISTS vector; CREATE TABLE meanings (meaning vector(2)); INSERT INTO meanings VALUES ('[1,2]')",
            )
            .await
            .unwrap();
        let mut transaction = begin(&store).await;
        transaction.query("SELECT 1", &[]).await.unwrap();
        let read = transaction
            .query_each(&[
                reading("SELECT meaning FROM meanings", vec![]),
                reading("SELECT 1 / 0", vec![]),
            ])
            .await;
        assert!(
            matches!(read.last(), Some(Err(StoreError::Statement(why))) if why.starts_with("22012")),
            "{read:?}"
        );
        transaction.rollback().await.unwrap();
    });
}

/// How many sessions of the store's database, but the one asking, run a
/// statement.
async fn running(store: &Postgres) -> SqlValue {
    store
        .query_once(
            "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() AND pid <> pg_backend_pid() AND state = 'active'",
            &[],
        )
        .await
        .unwrap()[0][0]
        .clone()
}

#[test]
fn reads_given_up_on_together_all_stop_on_the_server() {
    let Some((runtime, store, _)) = fresh("given_up", Reaches::Server) else {
        return;
    };
    runtime.block_on(async {
        let sleeping = "SELECT 1 FROM pg_sleep(60)";
        for _ in 0..12 {
            let mut transaction = begin(&store).await;
            transaction.query("SELECT 1", &[]).await.unwrap();
            let reads = [
                reading(BY_ID, vec![SqlValue::Int4(1)]),
                reading(sleeping, vec![]),
                reading(sleeping, vec![]),
            ];
            let given_up = jadpo_drivers::within(
                &jadpo_host_native::NativeTransport,
                50,
                transaction.query_each(&reads),
            )
            .await;
            assert!(given_up.is_none(), "they ended before they were given up");
        }
        // Each left its place for another, though more were left than the
        // store has connections, and none runs on.
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while running(&store).await != SqlValue::Int8(0) {
            assert!(
                std::time::Instant::now() < until,
                "the server still runs a statement nobody waits for"
            );
            jadpo_drivers::Transport::sleep(&jadpo_host_native::NativeTransport, 20).await;
        }
        assert_eq!(read(&store, 5).await, note(5));
    });
}
