# `review.fetch_failed`

The pull request `jadpo review` names couldn't be fetched, or its remote has none of that number.

## Why Jadpo refuses it

`jadpo review` reads a pull request from git, from the refs the git host keeps for it under `refs/pull/`. When git can't read the remote, or the remote has no pull request of that number, there is nothing to review.

## What it looks like

```text
error: Pull request 99 couldn't be fetched
  reason: `origin` has no pull request 99.
  next: Check the number, or give the pull request's address if it is on another remote (agent)
  rule: review.fetch_failed
  help: https://jadpo.dev/docs/errors/review.fetch_failed
```

`(agent)` at the end of the `next:` line means your coding agent can make the fix itself.

When git itself failed, the reason is what git said.

## How to fix it

**If the remote has no pull request of that number**, check the number. An issue has a number too, and isn't a pull request. A pull request on another remote is named by its address:

```sh
jadpo review https://github.com/acme/library/pull/41
```

**If git couldn't read the remote**, see whether git can without Jadpo:

```sh
git fetch origin
```

`jadpo review` signs in as git does, so once that works, so does the review.

**If your git host isn't GitHub**, it may not keep pull requests under `refs/pull/`. GitLab, for one, keeps merge requests elsewhere. Check out the branch yourself and run `jadpo approval`, which writes the same page.

## Related

- [Reviewing a pull request](../language/17-debugging-and-review.md#reviewing-a-pull-request)
- [`jadpo review`](../language/14-tooling.md#jadpo-review)
