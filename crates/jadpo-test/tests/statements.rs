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

async fn begin_reading(store: &Postgres) -> Box<dyn Transaction> {
    store
        .begin_read_only(Isolation::RepeatableRead)
        .await
        .unwrap()
}

/// How many transactions the store's sessions have left open.
async fn left_open(store: &Postgres) -> SqlValue {
    store
        .query_once(
            "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() AND state LIKE 'idle in transaction%'",
            &[],
        )
        .await
        .unwrap()[0][0]
        .clone()
}

/// Whoever answers: the server itself, a statement of it unnamed, being
/// prepared and then named, or a pooler, where none is.
#[test]
fn a_read_said_to_be_the_last_takes_its_commit_with_it() {
    for (name, reaches) in [
        ("last", Reaches::Server),
        ("last_lent", Reaches::Pooler),
        ("last_lent_by_hyperdrive", Reaches::Hyperdrive),
    ] {
        let Some((runtime, store, seen)) = fresh(name, reaches) else {
            return;
        };
        runtime.block_on(async {
            for id in 1..=9 {
                let mut transaction = begin_reading(&store).await;
                // After another, such as what lets its caller in.
                if id > 5 {
                    transaction.query("SELECT 1", &[]).await.unwrap();
                }
                seen.trips();
                seen.sent();
                transaction.last();
                let rows = transaction.query(BY_ID, &[SqlValue::Int4(id)]).await;
                assert_eq!(rows, Ok(note(id)));
                transaction.commit().await.unwrap();
                assert_eq!(seen.trips(), 1, "{reaches:?}, note {id}");
                let sent = seen.sent();
                assert_eq!(
                    sent.last(),
                    Some(&Sent::Query("COMMIT".into())),
                    "{reaches:?}: {sent:?}"
                );
                if reaches != Reaches::Server {
                    assert!(names(&sent).is_empty(), "{reaches:?}: {sent:?}");
                } else if id > 5 {
                    assert_eq!(names(&sent).len(), 1, "note {id}: {sent:?}");
                }
                assert_eq!(left_open(&store).await, SqlValue::Int8(0));
            }
            // Rolled back instead, it sends nothing more either.
            let mut transaction = begin_reading(&store).await;
            seen.trips();
            transaction.last();
            transaction.query("SELECT 1", &[]).await.unwrap();
            transaction.rollback().await.unwrap();
            assert_eq!(seen.trips(), 1);
            // One that sent nothing has nothing to end.
            let mut transaction = begin_reading(&store).await;
            transaction.last();
            transaction.commit().await.unwrap();
            assert_eq!(seen.trips(), 0);
        });
    }
}

#[test]
fn a_last_read_sees_what_the_reads_before_it_saw() {
    let Some((runtime, store, _)) = fresh("last_snapshot", Reaches::Server) else {
        return;
    };
    runtime.block_on(async {
        let count = "SELECT count(*) FROM notes";
        let mut transaction = begin_reading(&store).await;
        let before = transaction.query(count, &[]).await.unwrap();
        store
            .query_once("INSERT INTO notes VALUES (10, 'note 10')", &[])
            .await
            .unwrap();
        transaction.last();
        assert_eq!(transaction.query(count, &[]).await.unwrap(), before);
        transaction.commit().await.unwrap();
        let after = store.query_once(count, &[]).await.unwrap();
        assert_eq!(after, vec![vec![SqlValue::Int8(10)]]);
    });
}

/// A `COMMIT` can fail when its statement hasn't: here for a rule held to
/// the end, on a table of the session's own, which a transaction that only
/// reads may still write.
#[test]
fn a_commit_refused_behind_the_last_read_is_still_what_ending_it_gives() {
    let Some((runtime, store, _)) = fresh("last_commit", Reaches::Server) else {
        return;
    };
    runtime.block_on(async {
        let ending = async |last: bool| {
            let mut transaction = begin(&store).await;
            transaction
                .batch("CREATE TEMP TABLE IF NOT EXISTS twice (id int UNIQUE DEFERRABLE INITIALLY DEFERRED)")
                .await
                .unwrap();
            transaction.commit().await.unwrap();
            let mut transaction = begin_reading(&store).await;
            if last {
                transaction.last();
            }
            let given = transaction
                .query("INSERT INTO twice VALUES (1), (1) RETURNING id", &[])
                .await;
            (given, transaction.commit().await)
        };
        let (given, ended) = ending(false).await;
        assert!(given.is_ok() && ended.is_err(), "{given:?} {ended:?}");
        assert_eq!(ending(true).await, (given, ended));
        assert_eq!(read_last(&store, 3).await, note(3));
    });
}

/// How many of the store's sessions run a statement, once none does or 20
/// seconds have passed.
async fn left_running(store: &Postgres) -> SqlValue {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let running = running(store).await;
        if running == SqlValue::Int8(0) || std::time::Instant::now() > until {
            return running;
        }
        jadpo_drivers::Transport::sleep(&jadpo_host_native::NativeTransport, 20).await;
    }
}

#[test]
fn a_last_read_given_up_on_stops_on_the_server_and_its_connection_with_it() {
    let Some((runtime, store, _)) = fresh("last_given_up", Reaches::Server) else {
        return;
    };
    runtime.block_on(async {
        let give_up = async |transaction: &mut Box<dyn Transaction>, sql: &str| {
            transaction.last();
            let given_up = jadpo_drivers::within(
                &jadpo_host_native::NativeTransport,
                200,
                transaction.query(sql, &[]),
            )
            .await;
            assert!(given_up.is_none(), "it ended before it was given up");
        };
        // More than the store has connections.
        for _ in 0..12 {
            let mut transaction = begin_reading(&store).await;
            give_up(&mut transaction, "SELECT 1 FROM pg_sleep(60)").await;
        }
        assert_eq!(left_running(&store).await, SqlValue::Int8(0));
        assert_eq!(read_last(&store, 5).await, note(5));

        // Given up on once the read is answered and its `COMMIT` isn't: the
        // connection, known by a table of its own, isn't used again.
        store
            .batch_outside_transaction(
                "CREATE FUNCTION wait() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN PERFORM pg_sleep(60); RETURN NULL; END $$",
            )
            .await
            .unwrap();
        let mut transaction = begin(&store).await;
        transaction
            .batch(
                "CREATE TEMP TABLE slow (id int); CREATE CONSTRAINT TRIGGER waits AFTER INSERT ON slow DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION wait()",
            )
            .await
            .unwrap();
        transaction.commit().await.unwrap();
        let its_own = "SELECT to_regclass('pg_temp.slow') IS NOT NULL";
        assert_eq!(
            store.query_once(its_own, &[]).await,
            Ok(vec![vec![SqlValue::Bool(true)]])
        );
        let mut transaction = begin_reading(&store).await;
        give_up(&mut transaction, "INSERT INTO slow VALUES (1) RETURNING id").await;
        drop(transaction);
        assert_eq!(
            store.query_once(its_own, &[]).await,
            Ok(vec![vec![SqlValue::Bool(false)]])
        );
        assert_eq!(left_running(&store).await, SqlValue::Int8(0));
    });
}

/// As for any other statement ([`a_schema_change_under_a_named_statement_is_followed`]).
#[test]
fn a_schema_change_under_a_named_last_read_is_followed() {
    let Some((runtime, store, seen)) = fresh("last_changed", Reaches::Server) else {
        return;
    };
    runtime.block_on(async {
        let change = async |ty: &str| {
            store
                .batch_outside_transaction(&format!("ALTER TABLE notes ALTER COLUMN id TYPE {ty}"))
                .await
                .unwrap();
        };
        // All its transaction runs: begun again by the driver itself.
        named(&store, &seen).await;
        change("bigint").await;
        let rows = read_last(&store, 1).await;
        assert_eq!(rows[0][0], SqlValue::Int8(1));
        assert_eq!(left_open(&store).await, SqlValue::Int8(0));
        // After another, the action runs again.
        named(&store, &seen).await;
        change("int").await;
        let mut transaction = begin_reading(&store).await;
        transaction.query("SELECT 1", &[]).await.unwrap();
        transaction.last();
        assert_eq!(
            transaction.query(BY_ID, &[SqlValue::Int4(1)]).await,
            Err(StoreError::ConcurrentChange)
        );
        assert_eq!(
            transaction.commit().await,
            Err(StoreError::ConcurrentChange)
        );
        assert_eq!(left_open(&store).await, SqlValue::Int8(0));
        assert_eq!(read_last(&store, 1).await, note(1));
    });
}

/// A connection the server closed while it was idle ran none of it.
#[test]
fn a_last_read_on_a_connection_that_is_gone_goes_again_on_another() {
    let Some((runtime, store, _)) = fresh("last_gone", Reaches::Server) else {
        return;
    };
    runtime.block_on(async {
        assert_eq!(read_last(&store, 1).await, note(1));
        let mut transaction = begin(&store).await;
        let own = transaction
            .query("SELECT pg_backend_pid()", &[])
            .await
            .unwrap();
        // From a second connection, the first having gone back.
        let mut other = begin(&store).await;
        other.query("SELECT 1", &[]).await.unwrap();
        transaction.commit().await.unwrap();
        let ended = other
            .query("SELECT pg_terminate_backend($1)", &own[0])
            .await
            .unwrap();
        assert_eq!(ended, vec![vec![SqlValue::Bool(true)]]);
        for id in 2..=4 {
            assert_eq!(read_last(&store, id).await, note(id));
        }
        other.rollback().await.unwrap();
    });
}

/// The name of an extension's type is asked for once the rows have come,
/// after the transaction has ended.
#[test]
fn a_last_read_of_a_type_only_the_database_knows_reads_the_same() {
    let Some((runtime, store, _)) = fresh("last_typed", Reaches::Server) else {
        return;
    };
    runtime.block_on(async {
        store
            .batch_outside_transaction(
                "CREATE EXTENSION IF NOT EXISTS vector; CREATE TABLE meanings (meaning vector(2)); INSERT INTO meanings VALUES ('[1,2]')",
            )
            .await
            .unwrap();
        for _ in 0..3 {
            let mut transaction = begin_reading(&store).await;
            transaction.last();
            let read = transaction.query("SELECT meaning FROM meanings", &[]).await;
            let vector = SqlValue::Vector(vec![1f32.to_bits(), 2f32.to_bits()]);
            assert_eq!(read, Ok(vec![vec![vector]]));
            transaction.commit().await.unwrap();
        }
    });
}

#[test]
fn a_last_read_refused_gives_its_error_and_leaves_the_connection_sound() {
    let Some((runtime, store, _)) = fresh("last_refused", Reaches::Server) else {
        return;
    };
    runtime.block_on(async {
        let refusal = StoreError::Statement("22012: a value the server can't take".into());
        let mut transaction = begin_reading(&store).await;
        transaction.last();
        let read = transaction.query("SELECT 1 / 0", &[]).await;
        assert_eq!(read, Err(refusal.clone()));
        assert_eq!(transaction.commit().await, Err(refusal));
        assert_eq!(left_open(&store).await, SqlValue::Int8(0));
        assert_eq!(read_last(&store, 2).await, note(2));
    });
}

/// [`read`], its statement said to be the last.
async fn read_last(store: &Postgres, id: i32) -> Vec<Row> {
    let mut transaction = begin_reading(store).await;
    transaction.last();
    let rows = transaction.query(BY_ID, &[SqlValue::Int4(id)]).await;
    transaction.commit().await.unwrap();
    rows.unwrap()
}

/// A second read would see another state of the store than the first, so
/// it is refused rather than run in a transaction of its own.
#[test]
fn nothing_runs_after_a_transactions_last_read() {
    let Some((runtime, store, seen)) = fresh("after_last", Reaches::Server) else {
        return;
    };
    runtime.block_on(async {
        let mut transaction = begin_reading(&store).await;
        transaction.last();
        transaction.query("SELECT 1", &[]).await.unwrap();
        seen.trips();
        let after = transaction.query(BY_ID, &[SqlValue::Int4(1)]).await;
        assert!(matches!(after, Err(StoreError::Fault(_))), "{after:?}");
        let each = transaction
            .query_each(&[reading(BY_ID, vec![SqlValue::Int4(1)])])
            .await;
        assert!(matches!(each[..], [Err(StoreError::Fault(_))]), "{each:?}");
        assert_eq!(seen.trips(), 0);
        transaction.rollback().await.unwrap();
        // Several sent together aren't one statement: all of them run.
        let two = [1, 2].map(|id| reading(BY_ID, vec![SqlValue::Int4(id)]));
        let mut transaction = begin_reading(&store).await;
        transaction.last();
        let each = transaction.query_each(&two).await;
        assert_eq!(each, vec![Ok(note(1)), Ok(note(2))]);
        transaction.commit().await.unwrap();
    });
}

/// What a transaction that may write did is kept only once its caller
/// commits it, whatever it was told.
#[test]
fn a_transaction_that_may_write_waits_for_its_commit() {
    let Some((runtime, store, _)) = fresh("last_write", Reaches::Server) else {
        return;
    };
    runtime.block_on(async {
        let mut transaction = begin(&store).await;
        transaction.last();
        transaction
            .query(
                "UPDATE notes SET body = 'gone' WHERE id = 1 RETURNING id",
                &[],
            )
            .await
            .unwrap();
        transaction.rollback().await.unwrap();
        assert_eq!(read(&store, 1).await, note(1));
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
