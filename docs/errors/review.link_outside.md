# `review.link_outside`

A pull request's `jadpo.lock` links a package to a folder outside the pull request, which its review would read.

## Why Jadpo refuses it

`jadpo package link` makes a project read a package from a folder on the same machine, and `jadpo.lock` keeps where. In a pull request that line was written by somebody else, and the folder it names is on your machine. The report would read whatever Jadpo source is there and show it as part of the change.

So the lock is read first, and a link that leads out of the pull request stops the review before anything else is. A link to a folder inside the repository is fine.

## What it looks like

```text
error: Pull request 7 links a package to a folder outside it
  reason: Its `jadpo.lock` has `package Secret.v1 link ../../../../secret`. The report would read that folder on this machine, which is no part of the pull request, so nothing was read.
  next: Ask whoever opened it to run `jadpo package unlink` and push the lock; CI refuses a link too (human)
  rule: review.link_outside
  help: https://jadpo.dev/docs/errors/review.link_outside
```

`(human)` at the end of the `next:` line tells your coding agent to stop
and ask you which fix you want, because the choice is yours to make.

## How to fix it

**If the link was left in by mistake**, which is the usual reason, ask whoever opened the pull request to remove it and push the lock:

```sh
jadpo package unlink secret
```

The lock then names a release of the package, and `jadpo review` writes the report. If you don't know who opened it, read the change on the git host before running anything of it.

## Related

- [Reviewing a pull request](../language/17-debugging-and-review.md#reviewing-a-pull-request)
- [`jadpo review`](../language/14-tooling.md#jadpo-review)
