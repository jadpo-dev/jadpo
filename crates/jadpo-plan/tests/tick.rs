//! How often an app's tick comes, which a native server's timer, `jadpo
//! dev` and the cron `jadpo build` writes into a Worker's Wrangler file all
//! follow (area 12, "The tick"; jadpo-dev/jadpo#768): every minute while
//! the tick has work that can't wait (deliveries, batch runs, queues,
//! polls, grants to revoke), and otherwise only as often as the app's
//! schedules are due and its hourly cleanup, so an app whose database
//! suspends when idle isn't asked something every minute.

use jadpo_db::{Database, File, Layout, Project};
use jadpo_plan::Plan;

const APP: &str = "application {\n    connections: {\n        main: {\n            driver: Driver.postgres\n            url: config.database_url\n        }\n    }\n}\n";
const CONFIG: &str = "config {\n    database_url: PostgresUrl\n}\n";
const NOTE_TEXT: &str = "type NoteText = Text {\n    max_length: 200\n}\n";
const NOTE: &str = "use cafe/types { NoteText }\n\nentity Note {\n    id: Uuid\n    words: NoteText\n\n    policy: {\n        create: [Access.public]\n        read: [Access.public, Access.system]\n    }\n}\n";
const TIDY: &str = "action tidy() -> Unit {\n    assert 1 == 1\n}\n";
const EVERY_15M: &str = "use cafe/actions { tidy }\n\n/// Tidies up every quarter of an hour.\nschedule tidy_up {\n    every: 15m\n    run: tidy()\n}\n";
const NOTED: &str = "use cafe/types { NoteText }\n\n/// A note was added.\ntype NoteAdded = Event {\n    words: NoteText\n}\n";
const ADD_NOTE: &str = "use cafe/entities { Note }\nuse cafe/events { NoteAdded }\nuse cafe/types { NoteText }\n\naction add_note(words: NoteText) -> Unit {\n    var note: Note = Note.create {\n        set: {\n            words: words\n        }\n    }\n    emit NoteAdded {\n        words: note.words\n    }\n}\n";
const PIN_NOTE: &str = "use cafe/types { NoteText }\n\naction pin_note(pinned: NoteText) -> Unit {\n    assert pinned == pinned\n}\n";
const PIN_IT: &str = "use cafe/actions { pin_note }\nuse cafe/events { NoteAdded }\n\n/// Pins each note up.\nsubscriber pin_it {\n    on: NoteAdded\n    run: pin_note(event.words)\n}\n";

/// The project of `files`, checked: what blocks a run fails the test, but
/// for the migrations these projects don't keep.
fn checked(db: &Database, files: &[(&str, &str)]) -> Project {
    let inputs: Vec<File> = files
        .iter()
        .map(|(path, text)| File::new(db, path.to_string(), text.to_string()))
        .collect();
    let project = Project::new(
        db,
        inputs,
        Vec::new(),
        Layout::Project,
        Default::default(),
        Vec::new(),
    );
    let problems: Vec<String> = jadpo_check::check(db, project)
        .iter()
        .filter(|diagnostic| jadpo_check::blocks_running(diagnostic))
        .map(|diagnostic| format!("{}: {}", diagnostic.rule.id, diagnostic.message))
        .filter(|problem| !problem.starts_with("migration."))
        .collect();
    assert!(problems.is_empty(), "{problems:#?}");
    project
}

/// How often the tick of the app of `files` comes, in milliseconds, and
/// whether it ticks at all.
fn tick(files: &[(&str, &str)]) -> (bool, u64) {
    let db = Database::default();
    let project = checked(&db, files);
    let plan = Plan::build(&db, project);
    let schedules = plan.schedules();
    (schedules.ticks(), schedules.tick_every_ms())
}

/// The issue's own case: a database and a schedule every 15 minutes, and
/// nothing to deliver, so the tick comes every 15 minutes, on the
/// quarter hours, rather than every minute.
#[test]
fn a_schedule_every_15_minutes_and_a_database_tick_every_15_minutes() {
    let (ticks, every) = tick(&[
        ("app.jadpo", APP),
        ("config.jadpo", CONFIG),
        ("domains/cafe/types/note_text.jadpo", NOTE_TEXT),
        ("domains/cafe/entities/note.jadpo", NOTE),
        ("domains/cafe/actions/tidy.jadpo", TIDY),
        ("domains/cafe/schedules/tidy_up.jadpo", EVERY_15M),
    ]);
    assert!(ticks);
    assert_eq!(every, 15 * 60_000);
}

/// A subscriber's deliveries are retried on the tick's sweep, the first
/// after half a minute at most, so its app ticks every minute, however
/// seldom its schedules are due.
#[test]
fn an_app_with_deliveries_ticks_every_minute() {
    let (ticks, every) = tick(&[
        ("app.jadpo", APP),
        ("config.jadpo", CONFIG),
        ("domains/cafe/types/note_text.jadpo", NOTE_TEXT),
        ("domains/cafe/entities/note.jadpo", NOTE),
        ("domains/cafe/events/note_added.jadpo", NOTED),
        ("domains/cafe/actions/add_note.jadpo", ADD_NOTE),
        ("domains/cafe/actions/pin_note.jadpo", PIN_NOTE),
        ("domains/cafe/subscribers/pin_it.jadpo", PIN_IT),
        ("domains/cafe/actions/tidy.jadpo", TIDY),
        ("domains/cafe/schedules/tidy_up.jadpo", EVERY_15M),
    ]);
    assert!(ticks);
    assert_eq!(every, 60_000);
}

/// An app with a database and no schedule still has its cleanup to do,
/// which runs at most once an hour, so it ticks once an hour.
#[test]
fn an_app_with_no_schedules_ticks_each_hour() {
    let (ticks, every) = tick(&[
        ("app.jadpo", APP),
        ("config.jadpo", CONFIG),
        ("domains/cafe/types/note_text.jadpo", NOTE_TEXT),
        ("domains/cafe/entities/note.jadpo", NOTE),
    ]);
    assert!(ticks);
    assert_eq!(every, 60 * 60_000);
}

/// Several schedules tick as often as each is due on its grid: 45 minutes
/// and an hour, every 15 minutes; and one under a minute, as often as it
/// is due.
#[test]
fn several_schedules_tick_on_a_period_each_one_falls_on() {
    let schedule = |every: &str| {
        format!(
            "use cafe/actions {{ tidy }}\n\n/// Tidies up.\nschedule tidy_{every} {{\n    every: {every}\n    run: tidy()\n}}\n"
        )
    };
    let (forty_five, hour, half_minute) = (schedule("45m"), schedule("1h"), schedule("30s"));
    let base = [
        ("app.jadpo", APP),
        ("config.jadpo", CONFIG),
        ("domains/cafe/types/note_text.jadpo", NOTE_TEXT),
        ("domains/cafe/entities/note.jadpo", NOTE),
        ("domains/cafe/actions/tidy.jadpo", TIDY),
    ];
    let mut files = base.to_vec();
    files.push(("domains/cafe/schedules/tidy_45m.jadpo", &forty_five));
    files.push(("domains/cafe/schedules/tidy_1h.jadpo", &hour));
    assert_eq!(tick(&files).1, 15 * 60_000);
    files.push(("domains/cafe/schedules/tidy_30s.jadpo", &half_minute));
    assert_eq!(tick(&files).1, 30_000);
}
