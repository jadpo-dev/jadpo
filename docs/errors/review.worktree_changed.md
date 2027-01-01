# `review.worktree_changed`

The worktree an earlier `jadpo review` of this pull request made holds edits or commits made since.

## Why Jadpo refuses it

Each review of a pull request replaces the worktree of the one before, so that it shows the pull request as it is now. You may have edited a file there, or committed something, and replacing the worktree would lose that.

## What it looks like

```text
error: The worktree of an earlier review has changes in it
  reason: `/home/ada/.cache/jadpo/reviews/4ad6645a212e/41/library` holds edits or commits made since, which a new review would remove.
  next: Keep what you want of them, run `git worktree remove --force '/home/ada/.cache/jadpo/reviews/4ad6645a212e/41/library'`, then run the command again (human)
  rule: review.worktree_changed
  help: https://jadpo.dev/docs/errors/review.worktree_changed
```

`(human)` at the end of the `next:` line tells your coding agent to stop
and ask you which fix you want, because the choice is yours to make.

## How to fix it

**If you don't need the changes**, remove the worktree and review again:

```sh
git worktree remove --force '/home/ada/.cache/jadpo/reviews/4ad6645a212e/41/library'
jadpo review 41
```

The pull request is checked out afresh.

**If you want to keep them**, save them as a patch first:

```sh
git -C /home/ada/.cache/jadpo/reviews/4ad6645a212e/41/library diff > suggestions.patch
```

`git apply suggestions.patch` puts them on a branch of your own. Don't commit
in the worktree: a git hook your repository keeps in its own folder would be
the pull request's version of it.

## Related

- [Reviewing a pull request](../language/17-debugging-and-review.md#reviewing-a-pull-request)
- [`jadpo review`](../language/14-tooling.md#jadpo-review)
