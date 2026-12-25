# `matter.remove_unreachable`

A device couldn't be reached to take it off the fabric, and `jadpo matter remove` wasn't told to forget it.

## Why Jadpo refuses it

Taking a device off the fabric needs the device's help: it deletes the
certificate Jadpo issued it, and from then on it answers nothing signed
by the fabric. A device that is switched off, out of range or broken
can't be told, and keeps that certificate, so Jadpo keeps its record
too, rather than forget a device that may still answer to your fabric.
Forgetting it anyway is your call, since only resetting the device takes
the certificate off it.

## What it looks like

A lamp unplugged before it was removed:

```text
$ jadpo matter remove "Desk lamp"
error: `Desk lamp` didn't answer, so it still holds your fabric
  reason: A device told to forget the fabric must answer; one that can't be reached keeps your certificate, so its record is kept too.
  next: Bring it back on the network and run `jadpo matter remove 4c1e77a0` again, or `jadpo matter remove 4c1e77a0 --forget` to delete its record anyway (human)
  rule: matter.remove_unreachable
  help: https://jadpo.dev/docs/errors/matter.remove_unreachable
```

`(human)` at the end of the `next:` line tells your coding agent to stop
and ask you which fix you want, because the choice is yours to make: a
forgotten device keeps your fabric's certificate until it is reset.

## How to fix it

**If the device can come back**, plug it in or bring it in range, and
remove it again:

```sh
jadpo matter remove 4c1e77a0
```

Once the device answers, it forgets your fabric, its record is deleted
and `Matter.DeviceRemoved` says `removed`.

**If it is gone for good**, forget it. Jadpo asks first, unless `--yes`
answers for you:

```sh
jadpo matter remove 4c1e77a0 --forget
```

Its record is deleted and `Matter.DeviceRemoved` says `forgotten`. Reset
the device, if you still have it, to take the certificate off it. A
call from your app, `home.devices.remove(device_id, forget: true)`, does
the same.

## Related

- [Removing a device](../language/11-integrations.md#removing-a-device)
- [`jadpo matter`](../language/14-tooling.md#jadpo-matter)
