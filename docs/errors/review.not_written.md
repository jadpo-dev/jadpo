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

**If the pull request's source has errors**, they are fixed on its branch. The page lists each one with its file and line, and so does this:

```sh
jadpo check
```

Once it passes and is pushed, `jadpo review` writes the report. Where the pull request also moves the project to another Jadpo line, the errors may come from that, since the base's release reads the source. Ask for the move in a pull request of its own.

**If the base's release writes no review page**, move the base branch to a later line first, in its `app.jadpo`:

```jadpo fragment
    jadpo: "X.Y"
```

```jadpo check project=e-review-not-written-fix file=app.jadpo hidden
application {
    jadpo: "X.Y"
}
```

Pull requests that leave the base after that have a page. Until then, and for a pull request that removes the project, read the change on the git host.

## Related

- [Reviewing a pull request](../language/17-debugging-and-review.md#reviewing-a-pull-request)
- [`jadpo review`](../language/14-tooling.md#jadpo-review)
