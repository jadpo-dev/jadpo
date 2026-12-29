# `policy.output_field_unproved`

A query or action lets a caller see a field's value, directly or through what it decides, though not every caller may read that field.

## Why Jadpo refuses it

A field's own `policy:` can narrow who may read it, below who may read
its record. An output type has one shape for everyone, so everyone who may
run a query or action gets every field it sends. If some of them may not
read one of those fields, the output would show it to them.

Who may read a value is proved from the grants alone, not from the data.
An output isn't the only way a field's value reaches a caller. It can go
through a copy, a condition, a value or failure it decides, a record it
finds, or what a write stores for others to read later. Jadpo checks
each of these like an output, so a field's `policy:` can't be got round.

Only a person can let people read what a field keeps from them, by
changing its `policy:` or by approving one copy of it in an acceptance.

## What it looks like

main.jadpo:

```jadpo check project=e-output-field-unproved expect=policy.output_field_unproved
type Handle = Text {
    max_length: 40
}

entity User {
    id: Uuid
    handle: Handle {
        unique: true
    }
}

principal {
    user: {
        subject: User.handle
    }
}

type NoteText = Text {
    max_length: 200
}

entity Note {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.cascade
    }
    reviewer_id: User.id {
        on_delete: OnDelete.cascade
    }
    text: NoteText
    appraisal: NoteText {
        policy: {
            read: [reviewer_id]
        }
    }

    policy: {
        read: [owner_id, reviewer_id]
    }
}

type NoteView = Output {
    pick: [Note.id, Note.text, Note.appraisal]
}

query find_note(note_id: Note.id) fails NoteNotFound -> NoteView {
    from: Note
    where: Note.id == note_id
    missing: NoteNotFound
}
```

```text output
error: `find_note` sends `Note.appraisal`, which not every caller may read
 --> main.jadpo:46:57
   |
46 | query find_note(note_id: Note.id) fails NoteNotFound -> NoteView {
   |                                                         ^^^^^^^^ carries `appraisal`
  reason: Anyone `Note`'s `read:` lets in may call `find_note`, the user `owner_id` points at among them, and only the user `reviewer_id` points at may read `appraisal`. An output has one shape for everyone, so a field some callers may not read can't be in it.
  next: Return an output without `appraisal` from `find_note` (agent)
  rule: policy.output_field_unproved
  help: https://jadpo.dev/docs/errors/policy.output_field_unproved

check failed: 1 error, 1 file
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

A note's owner may call `find_note`, since `Note`'s `read:` names
`owner_id`, but only its reviewer may read the appraisal.

A value copied through a variable or another type keeps its field's
rules. So the same appraisal, built into an output by an action, is
refused there:

```jadpo check project=e-output-field-copied expect=policy.output_field_unproved
type Handle = Text {
    max_length: 40
}

entity User {
    id: Uuid
    handle: Handle {
        unique: true
    }
}

principal {
    user: {
        subject: User.handle
    }
}

type NoteText = Text {
    max_length: 200
}

entity Note {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.cascade
    }
    reviewer_id: User.id {
        on_delete: OnDelete.cascade
    }
    text: NoteText
    appraisal: NoteText {
        policy: {
            read: [reviewer_id]
        }
    }

    policy: {
        read: [owner_id, reviewer_id]
    }
}

type Assessment = Object {
    appraisal: Note.appraisal
}

type NoteView = Output {
    pick: [Note.id, Note.appraisal]
}

action show_note(note_id: Note.id) fails NoteNotFound -> NoteView {
    var note: Note = attempt Note.get(note_id)
    var assessment: Assessment = Assessment {
        appraisal: note.appraisal
    }
    return NoteView {
        id: note.id
        appraisal: assessment.appraisal
    }
}
```

```text output
error: `NoteView.appraisal` carries `Note.appraisal`, which not every caller of `show_note` may read
 --> main.jadpo:57:20
   |
57 |         appraisal: assessment.appraisal
   |                    ^^^^^^^^^^^^^^^^^^^^ from `Note.appraisal`
  reason: `show_note` reaches the `Note` it comes from for anyone its grants let in, the user `owner_id` points at among them, and only the user `reviewer_id` points at may read `appraisal`. What a caller is sent has one shape for everyone, and a value passed through a variable or another type keeps its field's rules.
  next: Leave `appraisal` out of `NoteView` (agent)
  rule: policy.output_field_unproved
  help: https://jadpo.dev/docs/errors/policy.output_field_unproved

check failed: 1 error, 1 file
```

A condition shows the field it tests. So a list of the notes whose
appraisal is "Excellent" is refused to their owners, who may not read it:

```jadpo check project=e-condition-field-unproved expect=policy.output_field_unproved
type Handle = Text {
    max_length: 40
}

entity User {
    id: Uuid
    handle: Handle {
        unique: true
    }
}

principal {
    user: {
        subject: User.handle
    }
}

type NoteText = Text {
    max_length: 200
}

entity Note {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.cascade
    }
    reviewer_id: User.id {
        on_delete: OnDelete.cascade
    }
    text: NoteText
    appraisal: NoteText {
        policy: {
            read: [reviewer_id]
        }
    }

    policy: {
        read: [owner_id, reviewer_id]
    }
}

type NoteView = Output {
    pick: [Note.id, Note.text]
}

query praised_notes() -> List<NoteView> {
    from: Note
    where: Note.appraisal == "Excellent"
    order: [Note.text asc]
    limit: 50
}
```

```text output
error: `praised_notes` filters on `Note.appraisal`, which not every caller may read
 --> main.jadpo:48:12
   |
48 |     where: Note.appraisal == "Excellent"
   |            ^^^^^^^^^^^^^^ tests `appraisal`
  reason: Anyone `Note`'s `read:` lets in may see the records `praised_notes` reads, the user `owner_id` points at among them, and only the user `reviewer_id` points at may read `appraisal`. Which records pass a condition shows each one's `appraisal`, so a query filters and orders only on fields every caller may read.
  next: Remove the condition on `Note.appraisal`, or test a field every caller may read (agent)
  rule: policy.output_field_unproved
  help: https://jadpo.dev/docs/errors/policy.output_field_unproved

check failed: 1 error, 1 file
```

A grant's `when:` shows the field it tests in the same way. Here,
whoever may read a note can tell from that whether it is a draft ([An
entry that holds only while the record says
so](../language/09-policy.md#an-entry-that-holds-only-while-the-record-says-so)).
So a `when:` tests only fields that everyone the record's `read:` lets
in may read:

```jadpo check project=e-grant-condition-unproved expect=policy.output_field_unproved
type Handle = Text {
    max_length: 40
}

entity User {
    id: Uuid
    handle: Handle {
        unique: true
    }
}

principal {
    user: {
        subject: User.handle
    }
}

type NoteText = Text {
    max_length: 200
}

entity Note {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.cascade
    }
    text: NoteText
    draft: Bool {
        policy: {
            read: [owner_id]
        }
    }

    policy: {
        create: [owner_id]
        read: [owner_id, Access.authenticated(when: draft == false)]
    }
}
```

```text output
error: `when: draft == false` tests `Note.draft`, which not every caller may read
 --> main.jadpo:36:26
   |
36 |         read: [owner_id, Access.authenticated(when: draft == false)]
   |                          ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ tests `draft`
  reason: Anyone `Note`'s `read:` lets in may read its records, anyone signed in while `draft == false` among them, and only the user `owner_id` points at may read `draft`. A grant's `when:` decides who reaches which records, which shows each one's `draft`, so it tests only fields every reader may read, as `visible:` does.
  next: Test a field every reader may read, or give `draft`'s `read:` everyone `Note`'s `read:` names (agent)
  rule: policy.output_field_unproved
  help: https://jadpo.dev/docs/errors/policy.output_field_unproved

check failed: 1 error, 1 file
```

A value made under a condition shows what the condition tests. So a
verdict built from constants is refused when the `if` deciding it tests
the appraisal:

```jadpo check project=e-output-field-decided expect=policy.output_field_unproved
type Handle = Text {
    max_length: 40
}

entity User {
    id: Uuid
    handle: Handle {
        unique: true
    }
}

principal {
    user: {
        subject: User.handle
    }
}

type NoteText = Text {
    max_length: 200
}

entity Note {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.cascade
    }
    reviewer_id: User.id {
        on_delete: OnDelete.cascade
    }
    text: NoteText
    appraisal: NoteText {
        policy: {
            read: [reviewer_id]
        }
    }

    policy: {
        read: [owner_id, reviewer_id]
    }
}

type Laurel = Output {
    praised: Bool
}

action judge_note(note_id: Note.id) fails NoteNotFound -> Laurel {
    var note: Note = attempt Note.get(note_id)
    if (note.appraisal == "Excellent") {
        return Laurel {
            praised: true
        }
    }
    return Laurel {
        praised: false
    }
}
```

```text output
error: `Laurel.praised` carries `Note.appraisal`, which not every caller of `judge_note` may read
 --> main.jadpo:50:22
   |
50 |             praised: true
   |                      ^^^^ decided by `Note.appraisal`
  reason: `judge_note` reaches the `Note` it comes from for anyone its grants let in, the user `owner_id` points at among them, and only the user `reviewer_id` points at may read `appraisal`. Which value is sent shows what decided it, so a value made under an `if`, a `match` or a loop, or kept by a filter, keeps the rules of the fields they test.
  next: Decide `praised` by what every caller of `judge_note` may read (agent)
  rule: policy.output_field_unproved
  help: https://jadpo.dev/docs/errors/policy.output_field_unproved

check failed: 1 error, 1 file
```

A failure raised on such a condition shows what it tests in the same way:

```jadpo check project=e-failure-decided expect=policy.output_field_unproved
type Handle = Text {
    max_length: 40
}

entity User {
    id: Uuid
    handle: Handle {
        unique: true
    }
}

principal {
    user: {
        subject: User.handle
    }
}

type NoteText = Text {
    max_length: 200
}

entity Note {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.cascade
    }
    reviewer_id: User.id {
        on_delete: OnDelete.cascade
    }
    text: NoteText
    appraisal: NoteText {
        policy: {
            read: [reviewer_id]
        }
    }

    policy: {
        read: [owner_id, reviewer_id]
    }
}

type NoteView = Output {
    pick: [Note.id, Note.text]
}

type NotPraised = Failure {
    kind: FailureKind.conflict
    message: "Only a praised note can be pinned."
}

action pin_note(note_id: Note.id) fails NoteNotFound, NotPraised -> NoteView {
    var note: Note = attempt Note.get(note_id)
    if (note.appraisal != "Excellent") {
        reject NotPraised
    }
    return NoteView {
        id: note.id
        text: note.text
    }
}
```

```text output
error: `pin_note` raises `NotPraised` on a condition that tests `Note.appraisal`, which not every caller may read
 --> main.jadpo:54:9
   |
54 |         reject NotPraised
   |         ^^^^^^^^^^^^^^^^^ decided by `Note.appraisal`
  reason: `pin_note` reaches the `Note` it comes from for anyone its grants let in, the user `owner_id` points at among them, and only the user `reviewer_id` points at may read `appraisal`. Whether `NotPraised` is raised shows what the condition tested, so a failure is raised only on what every caller may read.
  next: Test a field every caller may read, or raise `NotPraised` only where callers who may read `appraisal` reach (agent)
  rule: policy.output_field_unproved
  help: https://jadpo.dev/docs/errors/policy.output_field_unproved

check failed: 1 error, 1 file
```

Which record a `get` finds shows the value it is given. So a citation
only the reviewer may know can't be used to find its record for the
note's owner:

```jadpo check project=e-lookup-field-unproved expect=policy.output_field_unproved
type Handle = Text {
    max_length: 40
}

entity User {
    id: Uuid
    handle: Handle {
        unique: true
    }
}

principal {
    user: {
        subject: User.handle
    }
}

type NoteText = Text {
    max_length: 200
}

entity Citation {
    id: Uuid
    title: NoteText

    policy: {
        read: [Access.authenticated]
    }
}

entity Note {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.cascade
    }
    reviewer_id: User.id {
        on_delete: OnDelete.cascade
    }
    citation_id: Citation.id {
        on_delete: OnDelete.restricted
        policy: {
            read: [reviewer_id]
        }
    }
    text: NoteText

    policy: {
        read: [owner_id, reviewer_id]
    }
}

type CitationView = Output {
    pick: [Citation.id, Citation.title]
}

action note_citation(note_id: Note.id) fails NoteNotFound, CitationNotFound -> CitationView {
    var note: Note = attempt Note.get(note_id)
    var citation: Citation = attempt Citation.get(note.citation_id)
    return CitationView {
        id: citation.id
        title: citation.title
    }
}
```

```text output
error: `note_citation` finds a `Citation` by `Note.citation_id`, which not every caller may read
 --> main.jadpo:58:51
   |
58 |     var citation: Citation = attempt Citation.get(note.citation_id)
   |                                                   ^^^^^^^^^^^^^^^^ from `Note.citation_id`
  reason: `note_citation` reaches the `Note` it comes from for anyone its grants let in, the user `owner_id` points at among them, and only the user `reviewer_id` points at may read `citation_id`. Whether a `Citation` is found by it, and what it holds, shows what `citation_id` holds, so a value used to find a record keeps its field's rules, as one sent in an output does.
  next: Find it by a value every caller of `note_citation` may read (agent)
  rule: policy.output_field_unproved
  help: https://jadpo.dev/docs/errors/policy.output_field_unproved

check failed: 1 error, 1 file
```

An include shows the reference it follows in the same way:

```jadpo check project=e-include-reference-unproved expect=policy.output_field_unproved
type Handle = Text {
    max_length: 40
}

entity User {
    id: Uuid
    handle: Handle {
        unique: true
    }
}

principal {
    user: {
        subject: User.handle
    }
}

type NoteText = Text {
    max_length: 200
}

entity Citation {
    id: Uuid
    title: NoteText

    policy: {
        read: [Access.authenticated]
    }
}

entity Note {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.cascade
    }
    reviewer_id: User.id {
        on_delete: OnDelete.cascade
    }
    citation_id: Citation.id {
        on_delete: OnDelete.restricted
        policy: {
            read: [reviewer_id]
        }
    }
    text: NoteText

    policy: {
        read: [owner_id, reviewer_id]
    }
}

type CitationView = Output {
    pick: [Citation.id, Citation.title]
}

type NoteWithCitation = Output {
    pick: [Note.id, Note.text]
    citation: CitationView
}

query note_with_citation(note_id: Note.id) fails NoteNotFound -> NoteWithCitation {
    from: Note
    where: Note.id == note_id
    missing: NoteNotFound
    include: {
        citation: Note.citation_id
    }
}
```

```text output
error: `note_with_citation` includes the `Citation` each `Note` refers to through `citation_id`, which not every caller may read
 --> main.jadpo:66:9
   |
66 |         citation: Note.citation_id
   |         ^^^^^^^^ through `citation_id`
  reason: Anyone `Note`'s `read:` lets in may see the records `note_with_citation` reads, the user `owner_id` points at among them, and only the user `reviewer_id` points at may read `citation_id`. Which record an include reads shows the reference it follows, so a query includes only through references every caller may read.
  next: Remove the include, or give `Note.citation_id`'s `read:` everyone who may read a `Note` (agent)
  rule: policy.output_field_unproved
  help: https://jadpo.dev/docs/errors/policy.output_field_unproved

check failed: 1 error, 1 file
```

A caller may change a record they may not read. So the record an update
gives back is proved against its entity's `read:`:

```jadpo check project=e-update-record-unproved expect=policy.output_field_unproved
type Handle = Text {
    max_length: 40
}

entity User {
    id: Uuid
    handle: Handle {
        unique: true
    }
}

principal {
    user: {
        subject: User.handle
    }
}

type NoteText = Text {
    max_length: 200
}

entity Note {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.cascade
    }
    editor_id: User.id {
        on_delete: OnDelete.cascade
    }
    text: NoteText
    summary: NoteText

    policy: {
        read: [owner_id]
        update: [owner_id, editor_id]
    }
}

type SummaryView = Output {
    pick: [Note.id, Note.summary]
}

action edit_note(note_id: Note.id, revised: NoteText) fails NoteNotFound -> SummaryView {
    var note: Note = attempt Note.update(note_id) {
        set: {
            text: revised
        }
    }
    return SummaryView {
        id: note.id
        summary: note.summary
    }
}
```

```text output
error: `SummaryView.summary` carries `Note.summary`, which not every caller of `edit_note` may read
 --> main.jadpo:51:18
   |
51 |         summary: note.summary
   |                  ^^^^^^^^^^^^ from `Note.summary`
  reason: `edit_note` reaches the `Note` it comes from for anyone its grants let in, the user `editor_id` points at among them, and only the user `owner_id` points at may read `summary`. What a caller is sent has one shape for everyone, and a value passed through a variable or another type keeps its field's rules.
  next: Leave `summary` out of `SummaryView` (agent)
  rule: policy.output_field_unproved
  help: https://jadpo.dev/docs/errors/policy.output_field_unproved

check failed: 1 error, 1 file
```

What a write stores is read later, from any request, by everyone who may
read the field it is stored in. So a value is stored only where all of
them may read it. Here the reviewer copies the appraisal into the
summary, which the note's owner may read too:

```jadpo check project=e-stored-field-unproved expect=policy.output_field_unproved
type Handle = Text {
    max_length: 40
}

entity User {
    id: Uuid
    handle: Handle {
        unique: true
    }
}

principal {
    user: {
        subject: User.handle
    }
}

type NoteText = Text {
    max_length: 200
}

entity Note {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.cascade
    }
    reviewer_id: User.id {
        on_delete: OnDelete.cascade
    }
    summary: NoteText
    appraisal: NoteText {
        policy: {
            read: [reviewer_id]
        }
    }

    policy: {
        read: [owner_id, reviewer_id]
        update: [reviewer_id]
    }
}

action publish_appraisal(note_id: Note.id) fails NoteNotFound -> Note {
    var note: Note = attempt Note.get(note_id)
    return Note.update(note) {
        set: {
            summary: note.appraisal
        }
    }
}
```

```text output
error: `publish_appraisal` stores `Note.appraisal` in `Note.summary`, which not everyone who may read `summary` may read
 --> main.jadpo:47:22
   |
47 |             summary: note.appraisal
   |                      ^^^^^^^^^^^^^^ from `Note.appraisal`
  reason: Everyone who may read `Note.summary`, the user `owner_id` points at among them, reads what is stored there, from any request. The cause is the record: nothing here shows they may read the `Note` `appraisal` is read from, and of that `Note` only the user `reviewer_id` points at may read it.
  next: Leave `Note.appraisal` out of `Note.summary`, or store it in a field only those who may read `Note.appraisal` may read (agent)
  rule: policy.output_field_unproved
  help: https://jadpo.dev/docs/errors/policy.output_field_unproved

check failed: 1 error, 1 file
```

Some copies stay allowed, because the same callers may read both places:

- A copy between fields the same callers read. Here the reviewer's
  draft, which only the reviewer may read, becomes the appraisal, which
  only the reviewer may read too.
- A copy into a record that refers to the one it came from, or into one
  of the same tenant, when everyone who may read the field may read the
  value there.
- A copy into a new record whose user field the write sets from the
  caller, such as a duplicate of the caller's own todo. That field lets
  in only the caller, who read the value ([Copying a record the caller
  owns](../language/09-policy.md#copying-a-record-the-caller-owns)). A
  copy whose owner comes from the request is refused, and the error says
  to set the owner from the caller.

The first of these looks like this:

```jadpo check project=stored-field-same-readers
type Handle = Text {
    max_length: 40
}

entity User {
    id: Uuid
    handle: Handle {
        unique: true
    }
}

principal {
    user: {
        subject: User.handle
    }
}

type NoteText = Text {
    max_length: 200
}

entity Note {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.cascade
    }
    reviewer_id: User.id {
        on_delete: OnDelete.cascade
    }
    summary: NoteText
    draft: NoteText {
        policy: {
            read: [reviewer_id]
        }
    }
    appraisal: NoteText {
        policy: {
            read: [reviewer_id]
        }
    }

    policy: {
        read: [owner_id, reviewer_id]
        update: [reviewer_id]
    }
}

action finish_review(note_id: Note.id) fails NoteNotFound -> Note {
    var note: Note = attempt Note.get(note_id)
    return Note.update(note) {
        set: {
            appraisal: note.draft
        }
    }
}
```

A subscriber's action stores what its event carries, and the event
carries what every `emit` of it put there. Here two actions share a
note, and one of them puts its appraisal in the event, which only the
reviewer may read. The subscriber then posts a bulletin that anyone
signed in may read:

```jadpo check project=e-event-stored-unproved expect=policy.output_field_unproved
type Handle = Text {
    max_length: 40
}

entity User {
    id: Uuid
    handle: Handle {
        unique: true
    }
}

principal {
    user: {
        subject: User.handle
    }
}

type NoteText = Text {
    max_length: 200
}

entity Note {
    id: Uuid
    reviewer_id: User.id {
        on_delete: OnDelete.cascade
    }
    circulated: Bool
    summary: NoteText
    appraisal: NoteText {
        policy: {
            read: [reviewer_id]
        }
    }

    policy: {
        read: [Access.authenticated]
        update: [reviewer_id]
    }
}

entity Bulletin {
    id: Uuid
    blurb: NoteText

    policy: {
        create: [Access.system]
        read: [Access.authenticated]
    }
}

type NoteCirculated = Event {
    note_id: Note.id
    blurb: NoteText
}

action circulate_summary(note_id: Note.id) fails NoteNotFound -> Unit {
    var note: Note = attempt Note.update(note_id) {
        set: {
            circulated: true
        }
    }
    emit NoteCirculated {
        note_id: note.id
        blurb: note.summary
    }
}

action circulate_appraisal(note_id: Note.id) fails NoteNotFound -> Unit {
    var note: Note = attempt Note.update(note_id) {
        set: {
            circulated: true
        }
    }
    emit NoteCirculated {
        note_id: note.id
        blurb: note.appraisal
    }
}

action post_bulletin(blurb: NoteText) -> Unit {
    var bulletin: Bulletin = Bulletin.create {
        set: {
            blurb: blurb
        }
    }
    assert bulletin.blurb == blurb
}

subscriber post_circulated {
    on: NoteCirculated
    run: post_bulletin(event.blurb)
}
```

```text output
error: `post_circulated` passes `Note.appraisal` to `post_bulletin`, which stores it in `Bulletin.blurb`, though not everyone who may read `blurb` may read it
 --> main.jadpo:91:24
   |
91 |     run: post_bulletin(event.blurb)
   |                        ^^^^^^^^^^^ an `emit` filled this from `Note.appraisal`
  reason: `post_bulletin` stores what it is given here in `Bulletin.blurb`. Anyone signed in may read `Bulletin.blurb` but not `Note.appraisal`, which only the user `reviewer_id` points at may read. The cause is the role: no `Note` lets anyone signed in read its `appraisal`, whatever the record or its tenant, and everyone who may read `Bulletin.blurb` reads what is stored there, from any request. An event carries what each `emit` of it put there away from the record it came from, so its subscriber stores it only where everyone who may read it may read `appraisal` of any `Note`.
  next: Ask your user the question below; otherwise leave `Note.appraisal` out of `Bulletin.blurb` (human)
  rule: policy.output_field_unproved
  help: https://jadpo.dev/docs/errors/policy.output_field_unproved

decision: 1 error only your user can clear
  ask: May anyone signed in read what `Note.appraisal` holds once it is stored in `Bulletin.blurb`?
  accept:
    "Note.appraisal -> Bulletin.blurb": PolicyChange.field_copied
  next: Stop and ask this, saying what it allows and for whom; a general go-ahead isn't agreement. If they agree, `jadpo acceptance new <purpose>` writes the entry once the rest checks, or write it in a file in `acceptances/`, with their own words as its `///` reason (human)

check failed: 1 error, 1 file
```

With only the summary in the event, which anyone signed in may read, the
bulletin may hold it.

A value an event carries has left its record, which may change before
the delivery. So Jadpo checks it as a value from any record of its
entity. When the event's tenant field came from the same record, it
checks it as one from a record of that tenant, since the subscriber is
limited to that tenant
([Subscribers](../language/12-jobs-and-events.md#subscribers)):

```jadpo check project=event-stored-allowed
type Handle = Text {
    max_length: 40
}

entity User {
    id: Uuid
    handle: Handle {
        unique: true
    }
}

principal {
    user: {
        subject: User.handle
    }
}

type NoteText = Text {
    max_length: 200
}

entity Note {
    id: Uuid
    reviewer_id: User.id {
        on_delete: OnDelete.cascade
    }
    circulated: Bool
    summary: NoteText
    appraisal: NoteText {
        policy: {
            read: [reviewer_id]
        }
    }

    policy: {
        read: [Access.authenticated]
        update: [reviewer_id]
    }
}

entity Bulletin {
    id: Uuid
    blurb: NoteText

    policy: {
        create: [Access.system]
        read: [Access.authenticated]
    }
}

type NoteCirculated = Event {
    note_id: Note.id
    blurb: NoteText
}

action circulate_summary(note_id: Note.id) fails NoteNotFound -> Unit {
    var note: Note = attempt Note.update(note_id) {
        set: {
            circulated: true
        }
    }
    emit NoteCirculated {
        note_id: note.id
        blurb: note.summary
    }
}

action post_bulletin(blurb: NoteText) -> Unit {
    var bulletin: Bulletin = Bulletin.create {
        set: {
            blurb: blurb
        }
    }
    assert bulletin.blurb == blurb
}

subscriber post_circulated {
    on: NoteCirculated
    run: post_bulletin(event.blurb)
}
```

A webhook's reply action runs as the system, which finds every record
its grants name, and its reply goes back to whoever sent the webhook. So
a reply that counts or tests for records only the system may read shows
whether they are there, and so does whether it fails. Each is proved as
an output to `Access.public`:

```jadpo check project=e-reply-shows-records file=app.jadpo hidden
use support

application {
    connections: {
        phone: {
            package: AcmeVoice.v1
            domains: [support]
            credential: config.phone_key
            host: config.phone_address
            webhooks: {
                secret: config.phone_auth_token
                replies: {
                    incoming_call: support.answer_call
                }
            }
        }
    }
}
```

```jadpo check project=e-reply-shows-records file=config.jadpo hidden
config {
    phone_address: Url
    phone_auth_token: Text {
        secret: true
    }
    phone_key: Text {
        secret: true
    }
}
```

```jadpo check project=e-reply-shows-records file=shared/providers/acme_voice/v1/package.jadpo hidden
/// Acme Voice's calls API.
package AcmeVoice.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=e-reply-shows-records file=shared/providers/acme_voice/v1/provider.jadpo hidden
/// Acme Voice's API, which signs its webhooks as Twilio does.
provider {
    protocol: Protocol.json_http
    credential: CredentialScheme.bearer
    webhooks: {
        check: SignatureScheme.twilio
        event_id: "CallSid"
        event_type: "CallStatus"
    }
}
```

```jadpo check project=e-reply-shows-records file=shared/providers/acme_voice/v1/types/call_reply.jadpo hidden
/// What a caller hears.
public type CallReply = Object {
    spoken: Text
    hang_up: Bool {
        wire_name: "hangUp"
    }
}
```

```jadpo check project=e-reply-shows-records file=shared/providers/acme_voice/v1/events/incoming_call.jadpo hidden
/// A call is ringing, and waits to be told what to do.
public type IncomingCall = Event {
    wire_name: "ringing"
    reply: CallReply
    occurred_at: Instant
    call_sid: Text {
        wire_name: "CallSid"
    }
    from: Text {
        wire_name: "From"
    }
}
```

```jadpo check project=e-reply-shows-records file=domains/support/entities/phone_log.jadpo hidden
/// A call the desk answered.
entity PhoneLog {
    id: Uuid
    call_sid: Text
    caller: Text
    rang_at: Instant

    policy: {
        create: [Access.system]
        read: [Access.system]
    }
}
```

```jadpo check project=e-reply-shows-records file=domains/support/queries/recent_calls.jadpo hidden
use support/entities { PhoneLog }

/// The last calls the desk answered.
query recent_calls() -> List<PhoneLog> {
    from: PhoneLog
    order: [PhoneLog.rang_at desc]
    limit: 10
}
```

```jadpo check project=e-reply-shows-records file=domains/support/types/call_count.jadpo hidden
/// How many calls the desk answered.
type CallCount = Int {
    min: 0
}
```

```jadpo check project=e-reply-shows-records file=domains/support/actions/count_calls.jadpo hidden
use support/types { CallCount }
use support/queries { recent_calls }

/// How many of the last calls the desk answered.
action count_calls() -> CallCount {
    return CallCount(list.count(recent_calls()))
}
```

```jadpo check project=e-reply-shows-records file=domains/support/actions/answer_call.jadpo migrate=initial hidden
use shared/providers/acme_voice

/// Answers a call Acme Voice rings through.
action answer_call(event: AcmeVoice.IncomingCall) -> AcmeVoice.CallReply {
    return AcmeVoice.CallReply {
        spoken: "Thanks for calling."
        hang_up: false
    }
}
```

domains/support/actions/answer_call.jadpo:

```jadpo check project=e-reply-shows-records file=domains/support/actions/answer_call.jadpo expect=policy.output_field_unproved
use support/entities { PhoneLog }
use support/queries { recent_calls }
use shared/providers/acme_voice

/// Answers a call Acme Voice rings through, welcoming a caller back.
action answer_call(event: AcmeVoice.IncomingCall) -> AcmeVoice.CallReply {
    var earlier: List<PhoneLog> = recent_calls()
    var mut said: Text = "Thanks for calling."
    if (list.count(earlier) > 0) {
        said = "Welcome back."
    }
    return AcmeVoice.CallReply {
        spoken: said
        hang_up: false
    }
}
```

```text output
error: `answer_call`'s reply shows whether a `PhoneLog` is there, which not everyone may read
 --> domains/support/actions/answer_call.jadpo:12:12
   |
12 |     return AcmeVoice.CallReply {
   |            ^^^^^^^^^^^^^^^^^^^^^ decided by whether a `PhoneLog` is there
  reason: A webhook's reply action answers whoever sent the webhook, with its reply or a failure, so each is an output to `Access.public`, and only schedules and subscribers may read a `PhoneLog`. Which reply is sent shows whether the records it counted or tested are there, since the action runs as the system and finds every one.
  next: Decide the reply without counting or testing for a `PhoneLog` (agent)
  rule: policy.output_field_unproved
  help: https://jadpo.dev/docs/errors/policy.output_field_unproved

check failed: 1 error, 11 files
```

A value read through a query's `Output` is still the field it picks.
Here only staff may read a saved answer, a `Macro`, and every member of
the workspace reads a `Reply`, viewers too. Copying the macro's text into
a reply, read through `macro_by_id`'s `MacroView`, shows viewers what only
staff may read:

```jadpo check project=e-copy-unproved file=app.jadpo hidden
use desk/entities { User }

application {}

principal {
    user: {
        subject: User.handle
    }
}
```

```jadpo check project=e-copy-unproved file=authentication.jadpo hidden
authentication {
    api_token: {}
}
```

```jadpo check project=e-copy-unproved file=policy.jadpo hidden
use desk/entities { Workspace }

policy {
    tenant: Workspace
}
```

```jadpo check project=e-copy-unproved file=domains/desk/types/role.jadpo hidden
/// What a member may do.
type Role = Enum {
    owner
    agent
    viewer
}
```

```jadpo check project=e-copy-unproved file=domains/desk/types/message_body.jadpo hidden
/// A message's text.
type MessageBody = Text {
    max_length: 500
}
```

```jadpo check project=e-copy-unproved file=domains/desk/entities/user.jadpo hidden
use desk/types { MessageBody }

/// Someone who signs in.
entity User {
    id: Uuid
    handle: MessageBody {
        unique: true
    }

    policy: {
        read: [id]
        tenant: Tenancy.shared
    }
}
```

```jadpo check project=e-copy-unproved file=domains/desk/entities/workspace.jadpo hidden
use desk/types { MessageBody, Role }

/// A customer of the desk, which every other record belongs to.
entity Workspace {
    id: Uuid
    name: MessageBody

    policy: {
        read: [Role.owner, Role.agent, Role.viewer]
    }
}
```

```jadpo check project=e-copy-unproved file=domains/desk/entities/membership.jadpo hidden
use desk/entities { User, Workspace }
use desk/types { Role }

/// A person's role in a workspace.
entity Membership {
    id: Uuid
    workspace_id: Workspace.id {
        on_delete: OnDelete.cascade
    }
    user_id: User.id {
        on_delete: OnDelete.cascade
    }
    role: Role

    membership: {
        scope: workspace_id
        member: user_id
        role: role
    }

    policy: {
        read: [Role.owner, user_id]
    }
}
```

```jadpo check project=e-copy-unproved file=domains/desk/entities/macro.jadpo hidden
use desk/entities { Workspace }
use desk/types { MessageBody, Role }

/// A saved answer staff reuse.
entity Macro {
    id: Uuid
    workspace_id: Workspace.id {
        on_delete: OnDelete.cascade
    }
    body: MessageBody

    policy: {
        create: [Role.owner]
        read: [Role.owner, Role.agent]
    }
}
```

```jadpo check project=e-copy-unproved file=domains/desk/entities/reply.jadpo hidden
use desk/entities { Workspace }
use desk/types { MessageBody, Role }

/// A message to the customer, which every member reads.
entity Reply {
    id: Uuid
    workspace_id: Workspace.id {
        on_delete: OnDelete.cascade
    }
    body: MessageBody

    policy: {
        create: [Role.owner, Role.agent]
        read: [Role.owner, Role.agent, Role.viewer]
    }
}
```

```jadpo check project=e-copy-unproved file=domains/desk/types/macro_view.jadpo hidden
use desk/entities { Macro }

/// A saved answer.
type MacroView = Output {
    pick: [Macro.id, Macro.body]
}
```

```jadpo check project=e-copy-unproved file=domains/desk/queries/macro_by_id.jadpo migrate=initial hidden
use desk/entities { Macro, MacroNotFound }
use desk/types { MacroView }

/// One saved answer.
query macro_by_id(macro_id: Macro.id) fails MacroNotFound -> MacroView {
    from: Macro
    where: Macro.id == macro_id
    missing: MacroNotFound
}
```

domains/desk/actions/reply_with_macro.jadpo:

```jadpo check project=e-copy-unproved file=domains/desk/actions/reply_with_macro.jadpo expect=policy.output_field_unproved
use desk/entities { Macro, MacroNotFound, Reply, Workspace, WorkspaceNotFound }
use desk/types { MacroView }
use desk/queries { macro_by_id }

/// Answers the customer with a saved answer's text.
action reply_with_macro(
    workspace_id: Workspace.id,
    macro_id: Macro.id
) fails MacroNotFound, WorkspaceNotFound -> Reply {
    var saved: MacroView = attempt macro_by_id(macro_id)
    return attempt Reply.create {
        set: {
            workspace_id: workspace_id
            body: saved.body
        }
    }
}
```

```text output
error: `reply_with_macro` stores `Macro.body` in `Reply.body`, which not everyone who may read `body` may read
 --> domains/desk/actions/reply_with_macro.jadpo:14:19
   |
14 |             body: saved.body
   |                   ^^^^^^^^^^ from `Macro.body`
  reason: `Role.viewer` may read `Reply.body` but not `Macro.body`, which only `Role.owner` and `Role.agent` may read. The cause is the role: no `Macro` lets `Role.viewer` read its `body`, whatever the record or its tenant, and everyone who may read `Reply.body` reads what is stored there, from any request.
  next: Ask your user the question below; otherwise leave `Macro.body` out of `Reply.body` (human)
  rule: policy.output_field_unproved
  help: https://jadpo.dev/docs/errors/policy.output_field_unproved

decision: 1 error only your user can clear
  ask: May `Role.viewer` read what `Macro.body` holds once it is stored in `Reply.body`?
  accept:
    "desk.Macro.body -> desk.Reply.body": PolicyChange.field_copied
  next: Stop and ask this, saying what it allows and for whom; a general go-ahead isn't agreement. If they agree, `jadpo acceptance new <purpose>` writes the entry once the rest checks, or write it in a file in `acceptances/`, with their own words as its `///` reason (human)

check failed: 1 error, 13 files
```

The reason names the reader who may not read the source field, and why.
It is one of these:

- their role, as here, which no record or tenant changes
- the tenant, when they hold the right role but nothing shows the copy
  stays in the source's tenant
- the record, when a reference of the target lets in someone else

`(human)` at the end of the `next:` line tells your coding agent to stop and ask you which fix you want, because the choice is yours to make.

A value passed to another action is checked where it is passed, against
the record that action changes. `summarise` changes the note whose `id`
it is given. `from.appraisal` came from another note, whose reviewer may
not be this one's:

```jadpo check project=e-output-field-passed expect=policy.output_field_unproved
type Handle = Text {
    max_length: 40
}

entity User {
    id: Uuid
    handle: Handle {
        unique: true
    }
}

principal {
    user: {
        subject: User.handle
    }
}

type NoteText = Text {
    max_length: 200
}

entity Note {
    id: Uuid
    reviewer_id: User.id {
        on_delete: OnDelete.cascade
    }
    appraisal: NoteText {
        policy: {
            read: [reviewer_id]
        }
    }
    summary: NoteText {
        policy: {
            read: [reviewer_id]
        }
    }

    policy: {
        read: [Access.authenticated]
        update: [reviewer_id]
    }
}

action summarise(note_id: Note.id, summary: NoteText) fails NoteNotFound -> Unit {
    var note: Note = attempt Note.get(note_id)
    var summarised: Note = Note.update(note) {
        set: {
            summary: summary
        }
    }
    assert summarised.summary == summary
}

action summarise_from(note_id: Note.id, from_id: Note.id) fails NoteNotFound -> Unit {
    var from: Note = attempt Note.get(from_id)
    attempt summarise(note_id, from.appraisal)
}
```

```text output
error: `summarise_from` passes `Note.appraisal` to `summarise`, which stores it in `Note.summary`, though not everyone who may read `summary` may read it
 --> main.jadpo:56:32
   |
56 |     attempt summarise(note_id, from.appraisal)
   |                                ^^^^^^^^^^^^^^ from `Note.appraisal`
  reason: `summarise` stores what it is given here in `Note.summary` of the `Note` it changes, and nothing here shows that is the `Note` `appraisal` was read from. Another `Note` has other readers, and only the user `reviewer_id` points at may read it, so it is stored only in the record it came from.
  next: Pass `summarise` the `id` of the `Note` `appraisal` was read from, which proves it changes that record, or pass only what everyone who may read `Note.summary` may read (agent)
  rule: policy.output_field_unproved
  help: https://jadpo.dev/docs/errors/policy.output_field_unproved

check failed: 1 error, 1 file
```

Here the appraisal is passed beside the `id` of the note it was read
from. It stays in that note, which only its reviewer may read, as a copy
within one body does:

```jadpo check project=e-output-field-passed-same
type Handle = Text {
    max_length: 40
}

entity User {
    id: Uuid
    handle: Handle {
        unique: true
    }
}

principal {
    user: {
        subject: User.handle
    }
}

type NoteText = Text {
    max_length: 200
}

entity Note {
    id: Uuid
    reviewer_id: User.id {
        on_delete: OnDelete.cascade
    }
    appraisal: NoteText {
        policy: {
            read: [reviewer_id]
        }
    }
    summary: NoteText {
        policy: {
            read: [reviewer_id]
        }
    }

    policy: {
        read: [Access.authenticated]
        update: [reviewer_id]
    }
}

action summarise(note_id: Note.id, summary: NoteText) fails NoteNotFound -> Unit {
    var note: Note = attempt Note.get(note_id)
    var summarised: Note = Note.update(note) {
        set: {
            summary: summary
        }
    }
    assert summarised.summary == summary
}

action summarise_from(note_id: Note.id) fails NoteNotFound -> Unit {
    var note: Note = attempt Note.get(note_id)
    attempt summarise(note.id, note.appraisal)
}
```

A [channel](../language/12-jobs-and-events.md#channels)'s message
reaches everyone who may subscribe at its key. Here anyone signed in may
hear a lamp's commands, and only the lamp's hub may read its pairing
code:

```jadpo check project=e-output-field-channel file=app.jadpo hidden
use devices/entities { Hub }

application {}

principal {
    service: {
        subject: Hub.name
    }
}
```

```jadpo check project=e-output-field-channel file=authentication.jadpo hidden
authentication {
    service_key: {}
}
```

```jadpo check project=e-output-field-channel file=policy.jadpo hidden
use devices

policy {
    channels: {
        devices.LampCommands: [Access.authenticated]
    }
}
```

```jadpo check project=e-output-field-channel file=domains/devices/types/hub_name.jadpo hidden
/// What a hub is called.
type HubName = Text {
    min_length: 1
    max_length: 60
}
```

```jadpo check project=e-output-field-channel file=domains/devices/types/pairing_code.jadpo hidden
/// The code a lamp pairs with.
type PairingCode = Text {
    min_length: 8
    max_length: 8
}
```

```jadpo check project=e-output-field-channel file=domains/devices/entities/hub.jadpo hidden
use devices/types { HubName }

/// A home's hub, which signs in with its key.
entity Hub {
    id: Uuid
    name: HubName {
        unique: true
    }

    policy: {
        create: [Access.public]
        read: [id]
    }
}
```

```jadpo check project=e-output-field-channel file=domains/devices/entities/lamp.jadpo hidden
use devices/entities { Hub }
use devices/types { PairingCode }

/// A lamp, whether it should be on, and the code only its hub may read.
entity Lamp {
    id: Uuid
    hub_id: Hub.id {
        on_delete: OnDelete.cascade
    }
    wanted_on: Bool
    pairing_code: PairingCode {
        policy: {
            read: [hub_id]
        }
    }

    policy: {
        create: [hub_id]
        read: [Access.authenticated]
        update: [hub_id]
    }
}
```

```jadpo check project=e-output-field-channel file=domains/devices/types/lamp_command.jadpo hidden
use devices/types { PairingCode }

/// What a lamp is told to do.
type LampCommand = Output {
    on: Bool
    code: PairingCode
}
```

```jadpo check project=e-output-field-channel file=domains/devices/channels/lamp_commands.jadpo hidden
use devices/entities { Lamp }
use devices/types { LampCommand }

/// The commands sent to one lamp.
type LampCommands = Channel {
    key: Lamp.id
    message: LampCommand
}
```

```jadpo check project=e-output-field-channel file=domains/devices/actions/switch_off.jadpo hidden migrate=initial
use devices/entities { Lamp, LampNotFound }
use devices/types { LampCommand }
use devices/channels { LampCommands }

/// Turns a lamp off, and tells the lamp to forget its code.
action switch_off(lamp_id: Lamp.id) fails LampNotFound -> Unit {
    var lamp: Lamp = attempt Lamp.update(lamp_id) {
        set: {
            wanted_on: false
        }
    }
    LampCommands.send(
        lamp.id,
        LampCommand {
            on: lamp.wanted_on
            code: "00000000"
        }
    )
}
```

domains/devices/actions/switch_on.jadpo:

```jadpo check project=e-output-field-channel file=domains/devices/actions/switch_on.jadpo expect=policy.output_field_unproved
use devices/entities { Lamp, LampNotFound }
use devices/types { LampCommand }
use devices/channels { LampCommands }

/// Turns a lamp on, and tells the lamp with its code.
action switch_on(lamp_id: Lamp.id) fails LampNotFound -> Unit {
    var lamp: Lamp = attempt Lamp.update(lamp_id) {
        set: {
            wanted_on: true
        }
    }
    LampCommands.send(
        lamp.id,
        LampCommand {
            on: lamp.wanted_on
            code: lamp.pairing_code
        }
    )
}
```

```text output
error: `switch_on` sends `Lamp.pairing_code` to `LampCommands`, which not everyone who may subscribe may read
 --> domains/devices/actions/switch_on.jadpo:16:19
   |
16 |             code: lamp.pairing_code
   |                   ^^^^^^^^^^^^^^^^^ from `Lamp.pairing_code`
  reason: Anyone signed in may subscribe to `LampCommands` at a `Lamp` but not read `Lamp.pairing_code`, which only the service `hub_id` points at may read. No `Lamp` lets anyone signed in read its `pairing_code`, whatever the record or its tenant. A channel's message has one shape for every subscriber, as an output has for every caller, so it carries only what each of them may read.
  next: Leave `Lamp.pairing_code` out of the `LampCommand` sent to `LampCommands`, or send it on a channel only those who may read it may subscribe to (agent)
  rule: policy.output_field_unproved
  help: https://jadpo.dev/docs/errors/policy.output_field_unproved

check failed: 1 error, 11 files
```

## How to fix it

The question is whether everyone who may run `find_note` should see the
appraisal. Each further case above is fixed the same way, by what its
`next:` line says: send, test, find by or store only what every caller
may read.

**If the callers who may not read the field don't need it**, leave it
out of the output:

```jadpo fragment
type NoteView = Output {
    pick: [Note.id, Note.text]
}
```

```jadpo check project=e-output-field-unproved-narrower hidden
type Handle = Text {
    max_length: 40
}

entity User {
    id: Uuid
    handle: Handle {
        unique: true
    }
}

principal {
    user: {
        subject: User.handle
    }
}

type NoteText = Text {
    max_length: 200
}

entity Note {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.cascade
    }
    reviewer_id: User.id {
        on_delete: OnDelete.cascade
    }
    text: NoteText
    appraisal: NoteText {
        policy: {
            read: [reviewer_id]
        }
    }

    policy: {
        read: [owner_id, reviewer_id]
    }
}

type NoteView = Output {
    pick: [Note.id, Note.text]
}

query find_note(note_id: Note.id) fails NoteNotFound -> NoteView {
    from: Note
    where: Note.id == note_id
    missing: NoteNotFound
}
```

`find_note` sends a note's `id` and `text` to everyone `Note`'s `read:`
lets in, owners and reviewers alike, and the appraisal stays the
reviewer's.

**If those who may not read the field should see the copy**, it is the
app owner's decision. Ask them, and once they agree, add an acceptance
naming that field flow, with their words as its reason
([Acceptances](../language/18-records-and-manifest.md#acceptances)).
For the macro copied into a reply above:

```jadpo check project=e-copy-accepted file=app.jadpo hidden
use desk/entities { User }

application {}

principal {
    user: {
        subject: User.handle
    }
}
```

```jadpo check project=e-copy-accepted file=authentication.jadpo hidden
authentication {
    api_token: {}
}
```

```jadpo check project=e-copy-accepted file=policy.jadpo hidden
use desk/entities { Workspace }

policy {
    tenant: Workspace
}
```

```jadpo check project=e-copy-accepted file=domains/desk/types/role.jadpo hidden
/// What a member may do.
type Role = Enum {
    owner
    agent
    viewer
}
```

```jadpo check project=e-copy-accepted file=domains/desk/types/message_body.jadpo hidden
/// A message's text.
type MessageBody = Text {
    max_length: 500
}
```

```jadpo check project=e-copy-accepted file=domains/desk/entities/user.jadpo hidden
use desk/types { MessageBody }

/// Someone who signs in.
entity User {
    id: Uuid
    handle: MessageBody {
        unique: true
    }

    policy: {
        read: [id]
        tenant: Tenancy.shared
    }
}
```

```jadpo check project=e-copy-accepted file=domains/desk/entities/workspace.jadpo hidden
use desk/types { MessageBody, Role }

/// A customer of the desk, which every other record belongs to.
entity Workspace {
    id: Uuid
    name: MessageBody

    policy: {
        read: [Role.owner, Role.agent, Role.viewer]
    }
}
```

```jadpo check project=e-copy-accepted file=domains/desk/entities/membership.jadpo hidden
use desk/entities { User, Workspace }
use desk/types { Role }

/// A person's role in a workspace.
entity Membership {
    id: Uuid
    workspace_id: Workspace.id {
        on_delete: OnDelete.cascade
    }
    user_id: User.id {
        on_delete: OnDelete.cascade
    }
    role: Role

    membership: {
        scope: workspace_id
        member: user_id
        role: role
    }

    policy: {
        read: [Role.owner, user_id]
    }
}
```

```jadpo check project=e-copy-accepted file=domains/desk/entities/macro.jadpo hidden
use desk/entities { Workspace }
use desk/types { MessageBody, Role }

/// A saved answer staff reuse.
entity Macro {
    id: Uuid
    workspace_id: Workspace.id {
        on_delete: OnDelete.cascade
    }
    body: MessageBody

    policy: {
        create: [Role.owner]
        read: [Role.owner, Role.agent]
    }
}
```

```jadpo check project=e-copy-accepted file=domains/desk/entities/reply.jadpo hidden
use desk/entities { Workspace }
use desk/types { MessageBody, Role }

/// A message to the customer, which every member reads.
entity Reply {
    id: Uuid
    workspace_id: Workspace.id {
        on_delete: OnDelete.cascade
    }
    body: MessageBody

    policy: {
        create: [Role.owner, Role.agent]
        read: [Role.owner, Role.agent, Role.viewer]
    }
}
```

```jadpo check project=e-copy-accepted file=domains/desk/types/macro_view.jadpo hidden
use desk/entities { Macro }

/// A saved answer.
type MacroView = Output {
    pick: [Macro.id, Macro.body]
}
```

```jadpo check project=e-copy-accepted file=domains/desk/queries/macro_by_id.jadpo migrate=initial hidden
use desk/entities { Macro, MacroNotFound }
use desk/types { MacroView }

/// One saved answer.
query macro_by_id(macro_id: Macro.id) fails MacroNotFound -> MacroView {
    from: Macro
    where: Macro.id == macro_id
    missing: MacroNotFound
}
```

```jadpo check project=e-copy-accepted file=domains/desk/actions/reply_with_macro.jadpo hidden
use desk/entities { Macro, MacroNotFound, Reply, Workspace, WorkspaceNotFound }
use desk/types { MacroView }
use desk/queries { macro_by_id }

/// Answers the customer with a saved answer's text.
action reply_with_macro(
    workspace_id: Workspace.id,
    macro_id: Macro.id
) fails MacroNotFound, WorkspaceNotFound -> Reply {
    var saved: MacroView = attempt macro_by_id(macro_id)
    return attempt Reply.create {
        set: {
            workspace_id: workspace_id
            body: saved.body
        }
    }
}
```

`acceptances/20261125T1000_send_macros_in_replies.jadpo`:

```jadpo check project=e-copy-accepted file=acceptances/20261125T1000_send_macros_in_replies.jadpo
/// Sam Okafor (support lead), in chat on 2026-11-25: "Viewers may read a macro's text once an agent has sent it as a reply."
acceptance {
    changes: {
        "desk.Macro.body -> desk.Reply.body": PolicyChange.field_copied
    }
}
```

The copy now checks, from `reply_with_macro` or any other action, and
`access.jadpo_record` keeps it as a `copy` line. Viewers still may not
read the macros themselves. The approval covers this one flow: the
macro's text stored in any other field is refused as before.

**If the field only chose which record's `id` is stored**, it is a
lookup, not a copy, and needs no acceptance. A viewer may read a
ticket's `customer_id` but not a customer's `email`. Matching the
sender's address against `email` to choose that `id` shows a viewer only
which existing customer was chosen, and they read that `id` anyway:

```jadpo check project=e-lookup-not-copy file=app.jadpo hidden
use desk/entities { User }

application {}

principal {
    user: {
        subject: User.handle
    }
}
```

```jadpo check project=e-lookup-not-copy file=authentication.jadpo hidden
authentication {
    api_token: {}
}
```

```jadpo check project=e-lookup-not-copy file=policy.jadpo hidden
use desk/entities { Workspace }

policy {
    tenant: Workspace
}
```

```jadpo check project=e-lookup-not-copy file=domains/desk/types/role.jadpo hidden
/// What a member may do.
type Role = Enum {
    owner
    agent
    viewer
}
```

```jadpo check project=e-lookup-not-copy file=domains/desk/types/message_body.jadpo hidden
/// A message's text.
type MessageBody = Text {
    max_length: 500
}
```

```jadpo check project=e-lookup-not-copy file=domains/desk/entities/user.jadpo hidden
use desk/types { MessageBody }

/// Someone who signs in.
entity User {
    id: Uuid
    handle: MessageBody {
        unique: true
    }

    policy: {
        read: [id]
        tenant: Tenancy.shared
    }
}
```

```jadpo check project=e-lookup-not-copy file=domains/desk/entities/workspace.jadpo hidden
use desk/types { MessageBody, Role }

/// A customer of the desk, which every other record belongs to.
entity Workspace {
    id: Uuid
    name: MessageBody

    policy: {
        read: [Role.owner, Role.agent, Role.viewer]
    }
}
```

```jadpo check project=e-lookup-not-copy file=domains/desk/entities/membership.jadpo hidden
use desk/entities { User, Workspace }
use desk/types { Role }

/// A person's role in a workspace.
entity Membership {
    id: Uuid
    workspace_id: Workspace.id {
        on_delete: OnDelete.cascade
    }
    user_id: User.id {
        on_delete: OnDelete.cascade
    }
    role: Role

    membership: {
        scope: workspace_id
        member: user_id
        role: role
    }

    policy: {
        read: [Role.owner, user_id]
    }
}
```

```jadpo check project=e-lookup-not-copy file=domains/desk/entities/customer.jadpo hidden
use desk/entities { Workspace }
use desk/types { MessageBody, Role }

/// Someone who writes to the desk, whom only staff see.
entity Customer {
    id: Uuid
    workspace_id: Workspace.id {
        on_delete: OnDelete.cascade
    }
    email: MessageBody

    policy: {
        create: [Role.owner, Role.agent]
        read: [Role.owner, Role.agent]
    }
}
```

```jadpo check project=e-lookup-not-copy file=domains/desk/entities/ticket.jadpo hidden
use desk/entities { Customer, Workspace }
use desk/types { MessageBody, Role }

/// A request for help, which every member reads, its customer by `id`.
entity Ticket {
    id: Uuid
    workspace_id: Workspace.id {
        on_delete: OnDelete.cascade
    }
    customer_id: Customer.id? {
        on_delete: OnDelete.cleared
    }
    subject: MessageBody

    policy: {
        create: [Role.owner, Role.agent]
        read: [Role.owner, Role.agent, Role.viewer]
    }
}
```

```jadpo check project=e-lookup-not-copy file=domains/desk/queries/workspace_customers.jadpo migrate=initial hidden
use desk/entities { Customer, Workspace }

/// A workspace's customers.
query workspace_customers(workspace_id: Workspace.id) -> List<Customer> {
    from: Customer
    where: Customer.workspace_id == workspace_id
    order: [Customer.id asc]
    limit: every
}
```

```jadpo check project=e-lookup-not-copy file=domains/desk/actions/ticket_from_email.jadpo
use desk/entities { Customer, CustomerNotFound, Ticket, Workspace, WorkspaceNotFound }
use desk/types { MessageBody }
use desk/queries { workspace_customers }

/// Opens a ticket for the customer an email came from, if one has it.
action ticket_from_email(
    workspace_id: Workspace.id,
    sender: MessageBody,
    subject: MessageBody
) fails WorkspaceNotFound, CustomerNotFound -> Ticket {
    var customers: List<Customer> = workspace_customers(workspace_id)
    var found: Customer? = list.find(customers, c -> text.equals_ignoring_case(c.email, sender))
    var mut customer_id: Customer.id? = none
    match found {
        some(customer) -> {
            customer_id = customer.id
        }
        none -> {
            customer_id = none
        }
    }
    return attempt Ticket.create {
        set: {
            workspace_id: workspace_id
            customer_id: customer_id
            subject: subject
        }
    }
}
```

A comparison is a lookup when all of these hold:

- It compares the field by `==`, `!=` or `text.equals_ignoring_case`.
- The other value is made only of the action's parameters.
- The result only chooses an existing record's `id`, or which turn of a
  loop over those records chose it.
- Everyone who may run the action may read the field.

Anything else is still a copy a person approves ([What else shows a
field](../language/09-policy.md#what-else-shows-a-field)). Examples are
choosing by what the field holds
(`text.ends_with(c.email, "@vip.test")`), comparing it with a literal or
a constant, and storing the field's value itself. Storing the key where
the readers may read it too, such as the sender's address in the
ticket's `subject`, is another.

**If the field only decides whether the action goes ahead**, it is a
guard, one decision, not a copy into every field the action stores. Only
staff read a customer, and so whether one is blocked; every member reads
a ticket. A ticket opened past the guard holds the request's values and
the customer's `id`, none of them worked out from `blocked`, so it is
stored with no acceptance:

```jadpo check project=e-guard-one-decision file=app.jadpo hidden
use desk/entities { User }

application {}

principal {
    user: {
        subject: User.handle
    }
}
```

```jadpo check project=e-guard-one-decision file=authentication.jadpo hidden
authentication {
    api_token: {}
}
```

```jadpo check project=e-guard-one-decision file=policy.jadpo hidden
use desk/entities { Workspace }

policy {
    tenant: Workspace
}
```

```jadpo check project=e-guard-one-decision file=domains/desk/types/role.jadpo hidden
/// What a member may do.
type Role = Enum {
    owner
    agent
    viewer
}
```

```jadpo check project=e-guard-one-decision file=domains/desk/types/message_body.jadpo hidden
/// A message's text.
type MessageBody = Text {
    max_length: 500
}
```

```jadpo check project=e-guard-one-decision file=domains/desk/entities/user.jadpo hidden
use desk/types { MessageBody }

/// Someone who signs in.
entity User {
    id: Uuid
    handle: MessageBody {
        unique: true
    }

    policy: {
        read: [id]
        tenant: Tenancy.shared
    }
}
```

```jadpo check project=e-guard-one-decision file=domains/desk/entities/workspace.jadpo hidden
use desk/types { MessageBody, Role }

/// A customer of the desk, which every other record belongs to.
entity Workspace {
    id: Uuid
    name: MessageBody

    policy: {
        read: [Role.owner, Role.agent, Role.viewer]
    }
}
```

```jadpo check project=e-guard-one-decision file=domains/desk/entities/membership.jadpo hidden
use desk/entities { User, Workspace }
use desk/types { Role }

/// A person's role in a workspace.
entity Membership {
    id: Uuid
    workspace_id: Workspace.id {
        on_delete: OnDelete.cascade
    }
    user_id: User.id {
        on_delete: OnDelete.cascade
    }
    role: Role

    membership: {
        scope: workspace_id
        member: user_id
        role: role
    }

    policy: {
        read: [Role.owner, user_id]
    }
}
```

```jadpo check project=e-guard-one-decision file=domains/desk/entities/customer.jadpo hidden
use desk/entities { Workspace }
use desk/types { MessageBody, Role }

/// Someone who writes to the desk, whom only staff see, and whether
/// they may open tickets.
entity Customer {
    id: Uuid
    workspace_id: Workspace.id {
        on_delete: OnDelete.cascade
    }
    email: MessageBody
    blocked: Bool

    policy: {
        create: [Role.owner, Role.agent]
        read: [Role.owner, Role.agent]
    }
}
```

```jadpo check project=e-guard-one-decision file=domains/desk/entities/ticket.jadpo migrate=initial hidden
use desk/entities { Customer, Workspace }
use desk/types { MessageBody, Role }

/// A request for help, which every member reads, its customer by `id`.
entity Ticket {
    id: Uuid
    workspace_id: Workspace.id {
        on_delete: OnDelete.cascade
    }
    customer_id: Customer.id {
        on_delete: OnDelete.cascade
    }
    subject: MessageBody

    policy: {
        create: [Role.owner, Role.agent]
        read: [Role.owner, Role.agent, Role.viewer]
    }
}
```

```jadpo check project=e-guard-one-decision file=domains/desk/failures/customer_blocked.jadpo hidden
/// The customer may not open tickets.
type CustomerBlocked = Failure {
    kind: FailureKind.rejected
    message: "This customer can't open tickets."
}
```

```jadpo check project=e-guard-one-decision file=domains/desk/actions/open_ticket.jadpo
use desk/entities { Customer, CustomerNotFound, Ticket, Workspace, WorkspaceNotFound }
use desk/types { MessageBody }
use desk/failures { CustomerBlocked }

/// Opens a ticket for a customer who isn't blocked.
action open_ticket(
    workspace_id: Workspace.id,
    customer_id: Customer.id,
    subject: MessageBody
) fails CustomerNotFound, WorkspaceNotFound, CustomerBlocked -> Ticket {
    var customer: Customer = attempt Customer.get(customer_id)
    if (customer.blocked) {
        reject CustomerBlocked
    }
    return attempt Ticket.create {
        set: {
            workspace_id: workspace_id
            customer_id: customer.id
            subject: subject
        }
    }
}
```

What a guard shows is that it refused, to whoever gets the failure.
Everyone who reaches the customer here may read `blocked`, so that needs
nothing. When some callers may not, the one error is at the `reject`:
`open_ticket` raises `desk.CustomerBlocked` on a condition that tests
`Customer.blocked`. A person's one acceptance answers it, however many
fields the action stores: an entry
`"desk.Customer.blocked -> desk.CustomerBlocked": PolicyChange.field_copied`,
the field and the failure, with their words as its reason.

A value worked out from the field after the guard is still a copy. So is
one decided by an `if` that may `return`, which shows the caller a
different value. A guard on a secret, such as a `PasswordHash` checked
with `crypto.verify_password`, lets nothing past it, and no acceptance
allows its failure ([What else shows a
field](../language/09-policy.md#what-else-shows-a-field)).

**If everyone who may read a note should read its appraisal**, remove the
field's own `policy:`, so it follows `Note`'s grants:

```jadpo fragment
    text: NoteText
    appraisal: NoteText
```

```jadpo check project=e-output-field-unproved-widened hidden
type Handle = Text {
    max_length: 40
}

entity User {
    id: Uuid
    handle: Handle {
        unique: true
    }
}

principal {
    user: {
        subject: User.handle
    }
}

type NoteText = Text {
    max_length: 200
}

entity Note {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.cascade
    }
    reviewer_id: User.id {
        on_delete: OnDelete.cascade
    }
    text: NoteText
    appraisal: NoteText

    policy: {
        read: [owner_id, reviewer_id]
    }
}

type NoteView = Output {
    pick: [Note.id, Note.text, Note.appraisal]
}

query find_note(note_id: Note.id) fails NoteNotFound -> NoteView {
    from: Note
    where: Note.id == note_id
    missing: NoteNotFound
}
```

The note's owner may now read its appraisal, and `find_note` sends it to
them. Removing a field's restriction widens who may read it, so in an app
already on its default branch the change also needs a person's acceptance
([Protecting policy](../language/09-policy.md#protecting-policy)).

## Related

- [Outputs](../language/09-policy.md#outputs)
- [What else shows a field](../language/09-policy.md#what-else-shows-a-field)
- [Field restrictions](../language/09-policy.md#field-restrictions)
- [Webhook replies](../language/09-policy.md#webhook-replies)
- [Events](../language/09-policy.md#events)
- [Listing a query](../language/09-policy.md#listing-a-query)
- [Acceptances](../language/18-records-and-manifest.md#acceptances)
