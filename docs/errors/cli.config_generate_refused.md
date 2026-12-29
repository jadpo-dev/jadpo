# `cli.config_generate_refused`

A new key would be written where a person could read it, by `jadpo config generate`, or `--generate` would replace a key already set.

## Why Jadpo refuses it

Nobody needs to see a key, and losing or leaking one can't be undone. So
`jadpo config generate` writes a key only into a pipe. On a terminal or
inside a JSON document, it would stay in the scrollback or a coding
agent's context.

`jadpo config set <field> --generate` won't replace a key that is
already set, because everything the old key sealed would be unreadable,
for good. It won't replace a Thread network's dataset either. The
dataset holds that network's key, and the devices on the network would
stay on the old one, out of the new one's reach.

The Thread and Matter commands follow the same rules.
`jadpo thread dataset fetch` and `jadpo matter fabric new` never write
over a value that is set, and write to `--stdout` only into a pipe.
`jadpo matter fabric rotate` does replace its setting, since every
device answers both the old one and the new. It refuses only when the
environment sets the value, because the new one would go unused.

## What it looks like

A project that seals with `field_encryption_key`, whose key is already in
`.env.local`:

```jadpo check project=e-config-generate file=app.jadpo hidden
application {}
```

```jadpo check project=e-config-generate file=config.jadpo hidden
config {
    field_encryption_key: EncryptionKey
}
```

```sh run project=e-config-generate expect=cli.config_generate_refused
jadpo config set field_encryption_key --generate
jadpo config set field_encryption_key --generate
```

```text output
error: `FIELD_ENCRYPTION_KEY` already has a value, so `--generate` leaves it alone
  reason: Replacing a key leaves every value sealed with it unreadable, for good, and no backup brings them back without the old key.
  next: To rotate it, move its value to `FIELD_ENCRYPTION_KEY_PREVIOUS` in `.env.local`, remove `FIELD_ENCRYPTION_KEY`, and run this again; to start again with no data, delete the line yourself (human)
  rule: cli.config_generate_refused
  help: https://jadpo.dev/docs/errors/cli.config_generate_refused
```

`(human)` at the end of the `next:` line tells your coding agent to stop and
ask you which fix you want, because the choice is yours to make: it decides
whether what the key sealed is kept.

At a terminal, `jadpo config generate` is refused the same way:

```sh run project=e-config-generate tty expect=cli.config_generate_refused
jadpo config generate field_encryption_key
```

```text output
error: `jadpo config generate` writes a key, and this is a terminal
  reason: A key on a screen reaches scrollback, screen shares and a coding agent's context, and losing or leaking this one can't be undone, so the command writes it only into a pipe.
  next: Pipe it into your secret manager, `jadpo config generate field_encryption_key | wrangler secret put <VARIABLE>`, or run `jadpo config set field_encryption_key --generate` to keep it in `.env.local` (human)
  rule: cli.config_generate_refused
  help: https://jadpo.dev/docs/errors/cli.config_generate_refused
```

## How to fix it

**If you are rotating the key**, move its value to
`FIELD_ENCRYPTION_KEY_PREVIOUS` in `.env.local`, remove `FIELD_ENCRYPTION_KEY`,
and run this again:

```sh
jadpo config set field_encryption_key --generate
```

The app then reads both until nothing needs the old one
([Rotating the key](../language/15-personal-data.md#rotating-the-key)).

**If you want a new Thread network** in place of the one a
`Matter.ThreadDataset` setting holds, first move the old value somewhere
safe. Then remove the line from `.env.local` and run the command again:

```sh
jadpo config set home_thread_dataset --generate
```

Pair each device again to move it to the new network.

**If you want the dataset a border router has now**, after its network's
key or channel changed, move the old value and remove its line in the
same way. Then fetch the dataset with a new one-time code:

```sh
jadpo thread dataset fetch home_thread_dataset
```

`.env.local` then holds the network's dataset as it is now.

**If you want a key for somewhere else**, pipe it there:

```sh
jadpo config generate field_encryption_key | wrangler secret put FIELD_ENCRYPTION_KEY
```

The key goes straight into your secret manager, and nothing on this machine
holds it.

## Related

- [Setting a value: `jadpo config set`](../language/10-configuration-and-time.md#setting-a-value-jadpo-config-set)
- [What can't be undone](../language/15-personal-data.md#what-cant-be-undone)
- [Thread networks](../language/11-integrations.md#thread-networks)
