# `test.page_replay_failed`

A page goes wrong again as a browser reported it, or the report can't be followed on the page as it is now.

## Why Jadpo refuses it

Each file in `tests/pages/` is a report of a page that went wrong in someone's
browser. `jadpo test` opens the page in Chrome, gives it the answers it had then
and does what was done to it. The test passes when nothing goes wrong.

It also fails when it can't do all of that, since it then shows nothing about
the page.

## What it looks like

```text
FAIL  TimeWork no longer goes wrong: RangeError in repairs.stopwatch, line 2
 --> tests/pages/time_work_4be1c02d.json:1

  page: `TimeWork` goes wrong again: RangeError in repairs.stopwatch, line 2
  reason: The page did this in someone's browser, and does it again on this source from what it was sent and what was done on it.
  next: Correct the page's component or its page, then run this test again (agent)

  rule: test.page_replay_failed
  rerun: jadpo test tests/pages/time_work_4be1c02d.json:1 --seed 1
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the page goes wrong again**, correct the component the message names, at the
line of its own file it gives, then run the test again:

```sh
jadpo test tests/pages/time_work_4be1c02d.json
```

The page does what it was asked and nothing goes wrong, so the test passes.

**If the report can't be followed**, the page has changed since: a button that was
pressed is gone, or the page calls a route the report has no answer of. Open the
page and check that it is right. Then remove the file, or write a new one from a
newer report:

```sh
jadpo test new --from-event production.log
```

The new file holds the page as it is now, and what was done to it.

**If the file isn't a report**, it was changed by hand. Remove it, or put it back as
it was:

```sh
git checkout tests/pages/time_work_4be1c02d.json
```

The test then follows the report that was kept.

## Related

- [Keeping a browser's report as a test](../language/17-debugging-and-review.md#keeping-a-browsers-report-as-a-test)
- [Page tests](../language/13-testing.md#page-tests)
