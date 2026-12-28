# Back up and restore
<!-- topic: guide-back-up-and-restore -->

By the end of this guide you'll have backed up your app's database, restored
it into an empty one and started the app on that. It's the practice run to do
before you need it. A deployed app keeps its records in PostgreSQL, and nothing
Jadpo does replaces a backup of it.

You need an app that is deployed, such as the book catalogue in
[Deploy to your own server](10-deploy-natively.md), and `pg_dump` and
`pg_restore`, which come with PostgreSQL. Their version must be the same
as your server's or newer.

## Decide how much you can lose

A backup holds what was committed when it was taken. One a night means a
bad day can lose a day's records. Most companies that host PostgreSQL also
keep its write-ahead log and can restore to any minute in the last few
days, often called point-in-time recovery. Turn that on if you have it,
and still take a dump now and then and keep it with another company: a
closed account or a stolen password takes the host's own backups too.

## Take a backup

The app can go on serving meanwhile.

```sh
(set -a; . ~/books-app.env; pg_dump --format=custom --file books.dump --dbname "$DATABASE_URL")
```

| Line | What it does |
|---|---|
| `set -a; . ~/books-app.env;` | Reads the database's address from the same settings file the app does, so you type no password. |
| `--format=custom` | Writes the kind of file `pg_restore` reads. |
| `--file books.dump` | Names the file. |
| `--dbname "$DATABASE_URL"` | Says which database to back up. |

The brackets round the command keep the settings out of the rest of your
terminal session.

The file holds every record, the runtime's own tables and the list of
migrations applied. It is as private as the database: keep it encrypted,
where only the people who may read the database can.

## Keep what the database doesn't hold

Four things aren't in the dump:

- **The settings.** Every variable `jadpo build` lists under `settings:`,
  in your secret store. An app with
  [encrypted fields](../language/15-personal-data.md#encrypted-fields)
  can't read them back without its key, and nobody can recover a lost one.
- **The files people uploaded.** They are in the file store, an S3 bucket
  or a folder. Turn on the bucket's versioning, or copy the folder.
- **The erasure log**, when your app keeps one. It stays in a store of
  its own, away from the backups, so that restoring an old backup can't
  bring back someone who asked to be erased.
- **The program.** Keep the commit each release was built from. A program
  starts only on a database with exactly the migrations it was built
  with, so a backup needs the build that was running when it was taken, or
  a newer one once `jadpo migrate apply` has run.

## Restore it

Restore into a new, empty database, never over the one that went wrong,
which you may still need to look at:

```sh
createdb --host localhost --port 5433 --username postgres books_restored
pg_restore --no-owner --exit-on-error --single-transaction --dbname postgres://postgres@localhost:5433/books_restored books.dump
```

| Line | What it does |
|---|---|
| `createdb --host localhost --port 5433 --username postgres books_restored` | Makes the empty database. |
| `--no-owner` | Makes everything belong to the user you restore as, so the original database's users needn't exist here. |
| `--exit-on-error --single-transaction` | Restores everything or, at the first error, nothing. |
| `--dbname postgres://postgres@localhost:5433/books_restored` | Says which database to restore into. |

Copy your settings
file to `~/books-restored.env` and change its `DATABASE_URL` to the new
address, then see where the restored database stands:

```sh
(set -a; . ~/books-restored.env; jadpo migrate status)
```

A migration listed as pending came after the backup: `jadpo migrate apply`
with the same settings applies it.

## Before you start the app

Starting the app sends what the backup was still waiting to send. An event
committed just before the backup and delivered just after it is
undelivered in the restored database, so its email or webhook goes a
second time. Two things follow:

- **On a practice run**, give the app test settings for its email, payment
  and other providers, or it writes to real people.
- **After a real loss**, look at what is waiting with
  [`jadpo deliveries`](../language/12-jobs-and-events.md#what-an-operator-sees)
  first.

Then start it on the restored database, and read back a record you know:

```sh
(set -a; . ~/books-restored.env; build/target/app/app)
```

An app with an erasure log erases everyone in it again before it serves,
and one missing the key its encrypted fields were sealed with stops and
says so ([What a restore needs](../language/15-personal-data.md#what-a-restore-needs)).

## Practise it

Do this once before anyone depends on the app and again every few months,
and write down how long it took. A backup nobody has restored is a guess.

## Read more

[Deploy to your own server](10-deploy-natively.md),
[Encrypted fields](../language/15-personal-data.md#encrypted-fields) and
[What a restore needs](../language/15-personal-data.md#what-a-restore-needs).
