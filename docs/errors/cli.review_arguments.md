# `cli.review_arguments`

A `jadpo review` command names no pull request, or one no remote of this repository has an address for.

## Why Jadpo refuses it

`jadpo review` reviews one pull request, which it fetches from a remote of the repository you run it in. It takes the pull request's number, or its address when it is on a remote other than `origin`, and never fetches from an address you haven't added.

## What it looks like

Something other than a pull request is named:

```jadpo check project=e-review-arguments file=app.jadpo hidden
application {
    jadpo: "X.Y"
}
```

```sh run project=e-review-arguments expect=cli.review_arguments
jadpo review lending
```

```text output
error: `lending` isn't a pull request
  reason: `jadpo review` takes a pull request's number, or its address on the git host.
  next: Give its number, such as `jadpo review 41` (agent)
  rule: cli.review_arguments
  help: https://jadpo.dev/docs/errors/cli.review_arguments
```

`(agent)` at the end of the `next:` line means your coding agent can make the fix itself.

A pull request's address is on no remote of this repository:

```text
error: No remote of this repository is `github.com/acme/library`
  reason: A pull request is fetched from a remote you have added, never from an address alone.
  next: Run it in a clone of that repository, or add it with `git remote add` (agent)
  rule: cli.review_arguments
  help: https://jadpo.dev/docs/errors/cli.review_arguments
```

The same rule refuses a project that isn't in a git repository, and a `--base` the remote has no branch for.

## How to fix it

**If the pull request is on `origin`**, give its number:

```sh
jadpo review 41
```

The page opens in your browser.

**If it is on another remote**, such as the repository your clone is a fork of, add that remote once and give the address:

```sh
git remote add upstream https://github.com/acme/library.git
jadpo review https://github.com/acme/library/pull/41
```

The pull request is fetched from `upstream`.

## Related

- [Reviewing a pull request](../language/17-debugging-and-review.md#reviewing-a-pull-request)
- [`jadpo review`](../language/14-tooling.md#jadpo-review)
