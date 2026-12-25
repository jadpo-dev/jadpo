# `policy.channel_ungranted`

A channel lets nobody subscribe: its key's record's `read:` grants, or its line under `channels:`, let no caller in, or a channel without a key has no line.

## Why Jadpo refuses it

A socket hears a channel only when policy lets its caller in. A channel
keyed by an entity's `id` lets in whoever may read that record; one
without a key has no record to ask, so it needs a line under `channels:`
in `policy.jadpo` saying who may subscribe. Who may hear the app's
messages is the app owner's decision, so Jadpo won't pick one, and a
channel nobody may hear would send to no one.

## What it looks like

```jadpo check project=e-channel-ungranted file=app.jadpo hidden
application {}
```

```jadpo check project=e-channel-ungranted file=domains/devices/types/announcement.jadpo hidden
/// Something every screen shows.
type Announcement = Output {
    text: Text
}
```

domains/devices/channels/announcements.jadpo:

```jadpo check project=e-channel-ungranted file=domains/devices/channels/announcements.jadpo expect=policy.channel_ungranted
use devices/types { Announcement }

/// What every screen shows.
type Announcements = Channel {
    message: Announcement
}
```

```text output
error: Nobody may subscribe to `devices.Announcements`
 --> domains/devices/channels/announcements.jadpo:4:6
  |
4 | type Announcements = Channel {
  |      ^^^^^^^^^^^^^ no key and no line
  reason: A channel without a key names no record whose readers may hear it, so who may subscribe is its line under `channels:` in `policy.jadpo`, and it has none.
  next: Add `devices.Announcements: [Access.authenticated]`, or the roles that may hear it, under `channels:` in `policy.jadpo` (human)
  rule: policy.channel_ungranted
  help: https://jadpo.dev/docs/errors/policy.channel_ungranted

check failed: 1 error, 3 files
```

`(human)` at the end of the `next:` line tells your coding agent to stop
and ask you which fix you want, because the choice is yours to make: it
decides who hears the announcements.

## How to fix it

**If anyone may hear it**, list the channel under `channels:` in
`policy.jadpo`, with who may subscribe:

```jadpo fragment
policy {
    channels: {
        devices.Announcements: [Access.public]
    }
}
```

```jadpo check project=e-channel-ungranted-fixed file=policy.jadpo hidden
use devices

policy {
    channels: {
        devices.Announcements: [Access.public]
    }
}
```

```jadpo check project=e-channel-ungranted-fixed file=domains/devices/channels/announcements.jadpo hidden
use devices/types { Announcement }

/// What every screen shows.
type Announcements = Channel {
    message: Announcement
}
```

```jadpo check project=e-channel-ungranted-fixed file=app.jadpo hidden
application {}
```

```jadpo check project=e-channel-ungranted-fixed file=domains/devices/types/announcement.jadpo hidden
/// Something every screen shows.
type Announcement = Output {
    text: Text
}
```

A socket on a route that subscribes to it now opens for any caller, and
hears every announcement.

Any entry a policy line takes can stand there in place of
`Access.public`, such as `Access.authenticated` for callers who are
signed in, or a role.

## Related

- [Who may subscribe to a channel](../language/09-policy.md#who-may-subscribe-to-a-channel)
- [Channels](../language/12-jobs-and-events.md#channels)
