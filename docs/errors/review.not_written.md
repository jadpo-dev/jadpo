# `review.not_written`

No report could be written for a pull request: its source has errors, it removes the project, or its base's release writes no review page.

## Why Jadpo refuses it

The report compares two builds, so the pull request has to build. And the release that writes it is the one the base branch runs with, which has to be one that writes a review page: 0.10.0 or later.

## What it looks like

```text
error: No report could be written for pull request 13
  reason: Its source has 2 errors, the first: The entities have changed since the latest migration.
  next: Read them on the page, `/home/ada/.cache/jadpo/reviews/16bff9e289a3/13/library/build/review/approval.html`; `jadpo check` on its branch shows them in full (human)
  rule: review.not_written
  help: https://jadpo.dev/docs/errors/review.not_written
```

`(human)` at the end of the `next:` line tells your coding agent to stop
and ask you which fix you want, because the choice is yours to make.

## How to fix it

**If the pull request's source has errors**, its author fixes them. The page lists each one, with its file and line, and so does this on their branch:

```sh
jadpo check
```

**If the pull request moves the project to another Jadpo line**, the errors may come from that: the base's release reads the source, and may not know what a later one added. Ask for the move in a pull request of its own, and review the rest once that is merged.

**If the base's release writes no review page**, move the base branch to a later line first, or read the change on the git host.

**If the pull request removes the project**, there is nothing to report on. Read it on the git host.

## Related

- [Reviewing a pull request](../language/17-debugging-and-review.md#reviewing-a-pull-request)
- [`jadpo review`](../language/14-tooling.md#jadpo-review)
