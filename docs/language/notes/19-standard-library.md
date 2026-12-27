---
title: Standard library, design notes
area: 19
---

# Standard library: design notes

Why [Standard library](../19-standard-library.md) is the way it is: the decisions behind it, how it fits the rest of the language and what it carried to other areas. An app author reads the area page, not this one.

## Consistency with the rest of the language

- **Area 1:** `list`, `set`, `map`, `range`, `text`, `markup`, `money`,
  `units`, `bytes`, `hash`, `encoding`, `crypto`, `random`, `json`, `csv`, `tsv`,
  `json_lines`, `colour`, `media`, `web`, `semver`, `geo`, `ai` and
  `locale` are reserved namespaces; fields and named arguments keep every
  word (`note.text`, `set:`). It is `units` rather than `quantity`, since
  areas 1 and 4 name variables `quantity`.
- **Area 2:** the standard types, `EncryptionKey` and `PasswordCheck` are
  built-in names; `for` and maps as "Language gaps" says.
- **Area 3:** inline functions may take two parameters for standard
  operations; `any`, `all`, `find`, `min_by`, `max_by`, `sort_by` and
  `group_by` take inline functions. Text order is `sort_by` with a text
  key. No user-defined operators stands beside area 3's generics rule,
  and the `%` literal beside its remainder operator.
- **Area 4:** decoding failures are conditions mapped by name, as area
  10's `dst:` is, and overflow stays a defect.
- **Areas 5 and 6:** `Money`'s two columns; aggregate queries (area 6);
  one-step updates as area 6 has them.
- **Area 10:** a secret stays unreadable, with the `key:` of `crypto`
  among the compiler's places; `random` is generated like `clock`;
  `{price, number, currency}` is among the placeholder styles; the time
  types' format is `text.format`.
- **Area 15:** encrypted fields with one application key; per-person keys
  stay out; data sent to a model is listed in its report.
- **Packages:** money, countries, languages and phone numbers are built
  in, not packages; the file formats' operations live here, and area 12
  points to them.
- **Compiler design** (`docs/compiler-runtime.md`, the standard library):
  the operation table has `never_empty`, `never_negative`,
  `at_most_length_of`, literal-only `scale:` and `fill:`, conditions no
  option settles (`malformed`, `mismatch`, `unreadable`,
  `currency_mismatch`, `too_many_places`), a `sort_by` key limited to
  ordered kinds, actions-only operations, and a SQL form per operation.

## Shared vocabulary types

Some types are needed by nearly every package and app, and each would
otherwise invent its own. Geospatial libraries disagree on whether a
point is `[lat, lng]` or `[lng, lat]`, and payment libraries on whether
ten pounds is `10.00`, `"10.00"` or `1000`. When the language owns the
type, every package and every app uses the same one, and that whole class
of bug goes away. So the standard library defines a type wherever two
packages would otherwise each define their own, even when the heavy
operations on it live in a package or on another page.

- **Each one is defined once.** It has one construction that validates
  it, one shape on the wire and one shape in storage. Nothing else may
  give it a second.
- **Ambiguity is designed out.** Fields are named, never positional:
  `Point { latitude: ...  longitude: ... }`, never a pair. An axis order
  appears only in a conversion whose name says it: `geo.from_lng_lat(list)`,
  `geo.from_lat_lng(list)`, `geo.from_geojson`.
- **The types are global names.** Every standard type is a global name,
  as `Email` and `Instant` are, so you write `PostalAddress`, never
  something like `geo.Point`. Only the functions live in namespaces
  (`geo.`, `money.`, `list.`).
- **Your app names its own types for their purpose.** Don't declare your
  own `Address`. Name a type for what it is for and what it holds:
  `DeliveryStop { address: PostalAddress }`, `BillingContact`.
- **A standard type's name can't be reused.** Declaring a type with a
  standard type's name is the error `type.standard_clash`
  ([A release that adds a standard type](../19-standard-library.md#a-release-that-adds-a-standard-type)),
  as reusing any built-in name is an error
  ([Values and types](../02-values-and-types.md)). So the shape check only
  has to catch equivalents under other names.
- **Packages and apps use them.** When a package's public types, or your
  app's own code, declare their own equivalent of a standard type, the
  compiler reports the error `type.standard_exists`, pointing at the
  standard type ([Packages use the standard types](../19-standard-library.md#packages-use-the-standard-types)).
  You can decline it with a reason. It is an error rather than a warning
  because Jadpo has no warnings
  ([Keeping code as it is, with a reason](../01-project-layout-and-modules.md#keeping-code-as-it-is-with-a-reason)).

## Decisions

| Topic | Decision |
|---|---|
| What a route can leak | A secret arrives in a request's body and goes out in no answer, however a route answers. A route's answer was already `Output`-only, and it has no way to set a header, a cookie or a redirect; a request refused for a bad value names the field and rule without it, and logs, spans, `jadpo why`, idempotency records (written secrets as their kind alone), the OpenAPI document (no examples) and a streamed answer were already free of one. New: `route.secret_outside_body`, a secret in a path placeholder, a query string or a header; and a webhook's `reply:` refused as an answer is. All seven kinds (Richard, 2026-11-08) |
| A `Password` sent to a provider | A call of a provider's operation whose input holds a `Password`, however deep, is `type.password_sent_to_provider`, a security rule in the declinable catalogue whose decline needs an acceptance (`PolicyChange.password_sent_to_provider_declined`), for an LDAP or Active Directory bind, checking against an old system in a migration, or setting a first password at an identity provider. `Password` only: a key or a token is made to be handed on and replaced on its own, a password is a person's and signs them in everywhere (Richard, 2026-11-08) |
| A `Matter.SetupCode` sent to a provider (decided by Richard, 2026-12-27) | `type.setup_code_sent_to_provider`, wherever a `Password` would be refused, and not declinable: whoever holds the code can pair the device and control it, and no provider needs it to do its work |
| Secrets on a provider's wire | Decided 2026-11-11, Richard accepting the recommendation of 2026-11-08: the runtime wrote every secret value to a provider's wire as `<redacted Kind>`, so forwarding one reached the provider as the placeholder and the signed-off cases above could never have worked. It now writes a secret as itself on that wire alone, and shows it redacted in the development call log and a step's fingerprint. A provider's own answer holding a secret still shows as the provider sent it in `jadpo calls` in development; flagged, since that text is the provider's |
| Who answers for a package's password | Decided 2026-11-11, Richard accepting the recommendation of 2026-11-08: the finding is at the app's call, of the operation or of a public package action that sends on a `Password` it is given, and never in the package. The person who answers for the app's users' passwords is the app's, so a package can't sign for the apps that install it; a package describing such an operation passes `jadpo package check`; the type shows in its surface |
| Which secrets may come in a header | Decided 2026-11-11, Richard accepting the recommendation of 2026-11-08: `BearerToken` (RFC 6750), `Jwt` and `ApiKey`, credentials sent on every request; not `Password`, `TotpSecret`, `SecretText` or `OneTimeCode`, typed once into a form |
| A webhook's reply | Decided 2026-11-11, Richard accepting the recommendation of 2026-11-08: `type.secret_exposed` for every secret, as an `Output` is, not declinable. A reply is an answer to whoever sent the webhook and is kept to answer a repeat; no case needs one |
| `names.registry_part` | Decided 2026-11-07 (Richard): a name in code as the registry writes it, by the registry's own rule (`ScopedName::of_code` calls the same function), so an app and the registry never disagree; `names` is reserved as every standard namespace is, so a variable, parameter or function called `names` is now `semantic.standard_namespace_reserved` (the error pages' and the compiler's own tests that used one were renamed). Decided 2026-11-11, Richard accepting the recommendation: it gives `Text` and never fails, as `text.slug` doesn't, rather than refusing a result the registry wouldn't take, since which names the registry takes is its own check and an app comparing names needs the part either way |
| Shared vocabulary types | The standard library defines a type wherever two packages would otherwise each invent their own, even when the heavy operations live in a package or another area; each has one construction that validates, one wire shape and one storage shape; positional pairs are designed out by named fields, and an axis order exists only in a conversion that names it (`geo.from_lng_lat`) |
| Standard types are global, in one flat set | Every standard type is a global name, with no split between core types and types inside namespaces; functions stay in namespaces. Apps name their own types for purpose and shape (`DeliveryStop { address: PostalAddress }`, `BillingContact`), never re-declaring a standard one |
| The standard types | 247 adopted types in 18 groups (table under "The standard types"), and the parts and kinds they name; units folded into their quantity type, roles into the general type, duplicates merged, formats and application entities out; country-specific identifiers are global types; gender and sex at birth stay out; a quantity is stored in its SI base unit, with the unit chosen at construction and display |
| A standard type's parts are standard types | Each part or kind a standard type names (`IdentityDocumentKind`, `InterestRateBasis`, `ContentRatingScheme`, `RichTextBlock`, `RichTextSpan`, `RichTextMark`, `ClothingSizeSystem`, `ShoeSizeSystem`, `RouteOfAdministration`, `ChatRole`) is a standard type too, so it is read, sent and stored by its code |
| Every standard type meets one contract | Every standard type has a library with the same baseline: construction and validation from its parts and from text with failures named by rule; formatting for people as `PresentationText`, through the locale where it matters; a canonical text form where one exists; one JSON shape and one storage shape; `==`, and order where the type is ordered; conversions at named edges. Some groups add extras |
| The contract, generated | Each standard type is a stub declaration in `crates/jadpo-check/std/` plus a data entry (canonical text grammar, JSON shape, storage columns, CLDR format key and options, order, conversions) and at most one named validator where data can't say it (IBAN's mod-97, Luhn, ISBN and NHS check digits, E.164's metadata); one implementation of each baseline operation reads the data in the operation table, the interpreter and the runtime, and one harness tests every type: valid and invalid examples per rule, and the round trip through text, JSON and storage. Calls are `text.parse(raw, as: T)`, `text.format(value, locale:)` and `text.from(value)` over every type; the time types' format is `text.format`, with a habit error whose edit writes it; `format_relative` stays in `temporal` |
| Precise names | A standard type's name is (a) the defining standard's term, qualified until unambiguous, else (b) the noun qualified by what it holds, and (c) never a bare word an app plausibly uses for something else, except a generic container; `Point` and `Length` are the exceptions; built-in names older than the rule keep their names |
| `type.standard_exists` | A type whose shape is a standard type's is the declinable error `type.standard_exists`, in packages' public types and app code alike; it stops `check` and the build until the type is swapped (in one step when not stored or on the wire, otherwise with its data migration through `ApiChange` and `DataChange` acceptances) or declined with area 1's `decline type.standard_exists: "<reason>"` line, which an agent or a person may write and `jadpo approval` lists |
| Distinctive shapes only | The shape check matches only distinctive shapes: at least two fields, at least one domain field name (not `name`, `value`, `id`, `code`, `type`, `text`), field types lining up, no extra fields; single values never match by shape |
| A release adding a standard type | Never a silent break: `check` reports each clash with the new type and its release (`type.standard_clash`), fixed by swapping or renaming; `jadpo fix` applies the chosen fix through the editor's code; release notes list added names |
| A swap under stored data (2026-11-14, chunk Q7, the obvious recommendation) | The swap's data migration needs no decision: a field whose old column held an object of the app's as JSON, and whose type is now a standard object every one of whose required parts that object's recorded fields give, by the shape `type.standard_exists` matches (or by the part's own name for a standard type with no shape), is filled in Jadpo from the old column, each part read from the member the swap renamed by the part's own text reader, then kept and checked by the field's rules, as a backfill in Jadpo is. It is read from the snapshots, so a swap made by hand and then `jadpo migrate new` converts the same way. A value that doesn't convert stops the migration at its record, as a faulting backfill does, naming the rule and never the value; a `backfill:` written replaces the conversion. Not converted until chunk Q19: a swapped type inside a value kept as JSON and one held in a column of its own (a clash on a `Text`). Not converted: a part the standard type requires but the object hadn't (a three-channel colour's alpha). Reversible: a later chunk converts more |
| The rest of a swap under stored data (decided by Richard, who accepted Claude's recommendation, 2026-12-03; chunk Q19) | **Inside a value kept as JSON.** Where the shape the snapshot before records holds an application's object and the shape now holds, at the same place, a standard object whose parts that object's recorded fields give (as for a swap of the whole value), walked through options, lists, sets, maps' values, objects' members and enums' variants by their stored names, the migration rewrites the field's stored values in place, in batches, with no decision: each such object converted as Q7 converts one and written by the standard type's codec, then the whole value read by the field's type now, as a request's body is, and kept by the field's rules. A value its type already reads is left as it is. A value that doesn't convert stops the run at its record, naming the type, the rule and where, never the value; its batch rolls back, so nothing is half converted, and the run carries on once the record is put right. One swapped type per value: two different swaps inside one value, or a type that holds itself on the way to one, are checked and refused while one doesn't read, as before. **Held as text.** A field moving to new columns whose old column held text, and whose type now is a standard type with a text form, is filled from each stored text read whole by that type's own reader, with no decision; it is read from the snapshots, which record no type's name, so a field changed by hand from text to such a type converts the same way. An old column holding anything else (a number) still asks for its `backfill:`. A `backfill:` written replaces either conversion. Rejected: asking for a `backfill:` for text, which can't be written without a construction that may fail; converting only after recording the old type's name in snapshots, which would change every snapshot. Reversible |
| What a swap under stored data writes (2026-11-14, chunk Q7, the obvious recommendation) | `jadpo fix <name> swap` also writes the records the swap puts out of date (those up to date before) and, when the swap changes the schema and the project needed no migration before, the migration `jadpo migrate new swap_<name>` would write. `acceptance.missing` is left for a person and doesn't count as an error the fix adds; the fix then names `jadpo acceptance new swap_<name>`. Where a migration was already due the fix writes none, and that `jadpo migrate new` converts the swapped fields too. The editor's quick fix is unavailable for a swap that changes stored data, since only the command writes the migration. Reversible |
| A new required amount of money, as built (decided by Richard, who accepted Claude's recommendation, 2026-12-02; chunk Q18) | A new required money field takes a computed backfill, worked out in Jadpo, since it is held in two columns, and filling both from arrays of their own before either is made required, as Q3b's conversion to money does; each amount is kept by the field's type as code keeps it, `*` and `/` rounding to a whole minor unit by the type's `rounding:`. A number written alone is refused with the way to write one, and `jadpo migrate new` suggests `CakePrice(money.from_minor(0, Currency.gbp))` where the type fixes its currency: the amount nearest zero its bounds (in minor units) allow, wrapped in the named type. Where the type leaves the currency open nothing is suggested, since only the records' own currency would be right. Rejected: a SQL form filling the two columns by `UPDATE`, which would need the runtime's limit of 2^53 - 1 minor units and its rounding written in SQL for a migration that runs once; a money literal for backfills only, which the language has nowhere else. |
| Changing a standard type's encoding | A Jadpo release changes how a standard type is sent, stored or written as text only together with a reader for the old form and a release note; a golden file per type, built from its examples, pins every form so a change can't pass unnoticed |
| Every boundary through the contract | No standard type loses its currency, unit or precision on the way into or out of a program: every boundary encodes a standard type only through its contract's JSON, storage and text shapes, as the table under "Every boundary through the contract" lists; every object and choice is stored in named columns; fault text never carries a value; one reader per text form, and map keys as canonical text; JSON-held values stored as their contract's JSON; one JSON encoder and one OpenAPI schema per type, read from its entry; every SQL literal the value the storage codec binds, a parameter wherever the statement takes one |
| One namespace per type | `list.`, `set.` and `map.`, with a habit error for `collection.` |
| Reserved namespaces | Every standard namespace is reserved; fields and named arguments keep every word |
| List operations | No push or pop; `last`, `at`, `min_by`, `max_by`, `append`, `flatten` and `group_by` |
| Cutting from either end | `keep_first`, `keep_last`, `drop_first`, `drop_last` on text and lists, `n` never negative and proved so; `slice` for the middle; no negative positions |
| Sets and maps | The seven `set` and ten `map` operations, returning new values; `for` walks a set in area 2's canonical order; maps walked through `map.keys`; `[]` is an empty map where one is expected; no dynamic keys on records |
| `at_most_length_of` | Recorded for `trim`, `slice`, `keep_*` and `drop_*` only |
| Code points | Text is counted and cut in Unicode code points; graphemes left out |
| Slugs and text order | `text.slug` is ASCII-only; text sorts in code points unless `locale:` says otherwise |
| `Rounding.down` | `Rounding` has `down`, toward zero, with SQL form `trunc`; `floor`, `ceiling` and `half_down` stay out |
| Maths on `Decimal` | The eight operations, correctly rounded to a named scale, the same on every target; no `Float` |
| `Money` and the operator table | Minor units with the ISO 4217 exponent, stored as a `bigint` and a currency column; `money.from_minor` and `money.of` (failing `too_many_places`); arithmetic through the standard operator table, functions only for `allocate`, `split` and `convert`; a currency mismatch a compile error where both types fix it, else `currency_mismatch` under `attempt`, needing no arm inside an `if` comparing currencies; a `rounding:` setting, `half_even` by default; `/` by an `Int` refused as `type.money_split`; wire `{"amount": 1050, "currency": "GBP"}`; `text.format` in code and `{price, number, currency}` and `{n, number, percent}` in messages; `20%` a `Percentage`, remainder keeping its spaced `%`, `20%3` an error; no user-defined operators |
| Quantities | Always made with a unit; inside a program no unit; a bare number where a quantity is expected is `type.unit_required`, never declinable; the product and quotient table, `==` across units, any other mix an error; wire `{ "value": "2.5", "unit": "kg" }`; case-sensitive suffixed literals as tabled under "Suffixed literals", `m` staying minutes and metres written `5metre`, the longest suffix winning, a near-miss by case an error; a `Mass` held to the microgram |
| `Colour` | `red`, `green`, `blue`, `alpha`, each 0 to 255, in sRGB, written `#rrggbb` or `#rrggbbaa`; extras `colour.from_hsl`, `from_oklch`, `mix`, `with_lightness` and `contrast` (WCAG 2), all giving sRGB; CMYK a package |
| JSON in memory | `json.read(text, as:)` and `json.write(value)`, one name per direction beside the batch forms; `mismatch` carries the first problem's path and rule; no dynamic JSON value; CSV file-only |
| Data formats | The `csv`, `tsv`, `json_lines` and `json` file operations work through batches (area 12) and are tabled on this page, one shape per namespace with the in-memory `json` forms |
| Validating mid-program | Construction is the way, nothing new for values or records; rules across an object's fields are area 2's |
| Closed value sets are enums | A closed, authority-published, rarely changing list is a built-in enum (those marked "(enum)", `CountrySubdivision` included); large or fast-changing lists stay text with a `pattern:`; variants are the code in lower case with `_` (`Country.gb`), `all` taking a trailing `_`, as `true`, `false` or `none` would (area 2, "Names from reserved words"); text becomes an enum at a boundary and by `text.parse` mid-program, ignoring case; other code systems through `form: CodeForm.alpha3`; `text.format` gives the CLDR name and `.all` lists every variant of an enum without data; no matching of names; retired codes stay readable, and writing one is the declinable error `type.variant_retired` |
| `HttpMethod`'s variants | The five a route is written with (`get`, `post`, `put`, `patch`, `delete`), its codes RFC 9110's tokens |
| A digest is `Bytes` | `hash.sha256` gives `Bytes`, written as text by `encoding` |
| `crypto` | Ten operations with no algorithm choices: XChaCha20-Poly1305 with a required `context:`, Argon2id with `PasswordCheck.correct_outdated`, HMAC-SHA-256 checked in constant time, Ed25519, JWT and TOTP checks; keys are opaque settings written `key: config.<name>`, a compiler-owned place; `crypto.public_key` gives a `PrivateKey` setting's public half |
| A `PasswordHash` never leaves the server | It is stored as its PHC string, but refused in an `Output`, a request's `Input`, a failure's fields and `json.write` and `json.read`, as `type.password_hash_exposed` or `type.mismatch` |
| JWTs | `crypto.verify_jwt` verifies EdDSA, RS256 and ES256, verification only, each key's own algorithm, and HS256 under a shared secret given as `secret:`; `as:` decodes the claims into an application's `Object`, a field named for a registered claim filled with the value checked; a `Jwt` is a secret value |
| Encrypted fields | An `encrypted: true` field setting, specified in area 15, with one application key, kept out of indexes, unique rules, filters, ordering, search and logs; per-person keys stay out |
| Restoring what is sealed (2026-11-29, decided by Richard, who accepted Claude's recommendation; chunk O5) | The keys a restore needs, the field encryption key among them, are held in a different secret store from the backups, so a stolen backup can't be decrypted and a restore can still replay erasures; a restore is given them as `FIELD_ENCRYPTION_KEY` and `_PREVIOUS`, and a start that finds a sealed value under a key it wasn't given doesn't serve. Recorded in full in area 15's notes, "What a backup service reads, and what a restore needs" |
| Randomness | A generated `random` namespace, actions only, seeded per test, recorded for replay, with `random.token` and `random.code` |
| No gates or bits | No logic gates beyond `and`, `or`, `not` (`!=` is exclusive or); no bitwise operations |
| SQL forms | Used by computed backfills and by aggregate queries, each tested against the runtime |
| Geospatial and AI | Each its own area, [20](../20-geospatial.md) and [21](../21-ai.md); this page holds their types |
| A chat message is sensitive personal data | `ChatMessage` is personal data whatever field holds it, in area 15's sensitive `health` category, the most protective that fits free text |
| `TokenUsage` keeps no total | Its `input`, `output` and optional `cached`; the total is `input + output`, worked out where needed, and a `total` member is refused |
| Generated scopes narrow `OAuthScope` | Area 9's enum of an application's declared scopes narrows the standard `OAuthScope` to them, a closed subset, rather than reusing the name |
| A key's `key_ops` | Read and held as `Set<Text>`, not refused: RFC 7517 §4.3 allows it and WebCrypto always writes it. A key whose `key_ops` leaves out `"verify"` checks no signature (Richard, 2026-10-30) |
| Lists Jadpo doesn't ship | Decided by Richard, who accepted Claude's recommendation, 2026-11-29: Jadpo ships no list its owner licenses. `IataAirport`, `IcaoAirport`, `IataAirline`, `Icd10Code` and `UnLocode` are checked by their published form only, never for membership, and `BankAccount` doesn't run the UK modulus check, which needs Vocalink's tables. Two reasons. Licence cost and terms: IATA and ICAO sell their lists, WHO doesn't allow ICD-10 to be redistributed in software without its permission, Vocalink publishes its tables with all rights reserved, and UNECE's terms don't say whether UN/LOCODE may be redistributed; a licence for an open-source compiler would cost money and bind every app built with it. And keeping the compiler free of third-party data, which each release would otherwise have to track as the lists change. An app that needs membership gets it from a library package that ships the list, whose author holds the licence: the existing package mechanism, a function taking the standard type and failing when the list hasn't the code (area 19, "Checking a code against its list"). Not a capability, since a capability is a job Jadpo does itself (area 11, "Capabilities"), and no hook on the standard type, which would be a second mechanism |
| A UK postcode's parts | In the standard library, not a package: seven `postal` operations on a `PostalCode`, one per part as `money.minor` and `money.currency` are, each giving `Text` (`sub_district` `Text?`) and failing `not_uk_format` outside Royal Mail's format, since a `PostalCode` holds no country; a postcode written out in the format needs no arm. The format's shape only, not Royal Mail's list of areas, which `text.parse` with `country:` keeps; `GIR 0AA` and `BFPO` numbers have no parts; no `0`/`O` or `1`/`I` correction, which would widen what `text.parse` accepts (Richard, 2026-11-07) |
| Text operations from the held-out runs | Richard accepted the recommendation, 2026-11-23 (chunk 10.3): `text` gains `normalise(value, form:)` with `NormalForm.nfc` and `NormalForm.nfkc`; `index_of` and `last_index_of`, `Int?` in code points from 0, `none` when absent, `""` at 0 and last at the length, so `slice` cuts from the position; `trim_start`, `trim_end` and `pad_end`, mirroring `trim` and `pad_start`; `truncate(value, length)`, the name agents reach for, which ends a cut text in `…` counted inside `length`, so it is never longer than `length` or than the text, and `""` at 0; and `equals_ignoring_case` and `contains_ignoring_case`. Agents in 10.2 wrote each by hand, or reached for one that wasn't there. An `ellipsis:` option and grapheme-aware cutting were left out, one way each |
| SQL forms of the new text operations | Richard accepted the recommendation, 2026-11-23: a form where one is exact and an index can hold it: `ltrim` and `rtrim` with the `White_Space` characters, `rpad` as `pad_start`'s `lpad`, `truncate` as a `CASE` with `left`, `index_of` as `strpos` less one, `NULLIF` giving `NULL` for `none`, and `last_index_of` through `reverse`. None for `normalise`, since PostgreSQL's `normalize` follows the Unicode release PostgreSQL was built with, not the runtime's pinned one; and none for the two that ignore case, since PostgreSQL 16's case mapping follows the collation. `index_of` and `last_index_of` may give `none`, so a query's condition doesn't compare them |
| What ignoring case means | Richard accepted the recommendation, 2026-11-23: Unicode's simple case folding (CaseFolding.txt's `C` and `S` entries), one code point for one, in every locale, through the pinned ICU4X release: `É` matches `é`, the three sigmas match, `ß` doesn't match `ss`. Full folding was weighed and left out: it changes length, so a query's pattern can't stand for it code point by code point, and code and query would part. PostgreSQL's `ILIKE` was weighed and left out: its lowering follows the database's collation, and under `"C"` changes ASCII letters only, so `É` wouldn't match `é` |
| Which HMAC `verify_totp` uses | Decided by Richard, who accepted Claude's recommendation, 2026-11-27: HMAC-SHA-1 by default, RFC 6238's default and the one authenticator apps make, with SHA-256 and SHA-512 selectable through `algorithm:`. SHA-1 is permitted only inside the TOTP HMAC, which doesn't rest on SHA-1's broken collision resistance, and stays unavailable as a general hash. Tested against RFC 6238 Appendix B's codes for all three |
| How `verify_totp` is called | Chosen in chunk P10 (2026-11-28), Claude's recommendation, for Richard's review: `crypto.verify_totp(code, secret, algorithm:, digits:)`, `algorithm:` a built-in enum `TotpAlgorithm` (`sha1`, `sha256`, `sha512`) as `NormalForm` is, and `digits:` 6 to 8, proved as `random.code`'s `length` is, 6 when left out. A code of another length never holds, rather than its length choosing the digits, so a code's last six digits can't sign in where codes are eight. 30-second steps from the Unix epoch (RFC 6238's `X` and `T0`), one step either side, all three compared in constant time; it reads the clock, so only actions call it |
| HS256's shared secret | Chosen in chunk P10 (2026-11-28), Claude's recommendation, for Richard's review: `crypto.verify_jwt(token, secret:)`, a `SecretText` in place of `keys:`, one of the two (`type.argument_count` for both or neither). A shared secret comes from the issuer, so it is a secret value typed once and kept sealed, as a `TotpSecret` is, not a key held as data, which only `crypto.new_key` makes and nothing can share. Its UTF-8 is the HMAC key, as a `SigningKey`'s text is; under 32 bytes it checks no token (RFC 7518 §3.2); it checks HS256 alone, and a `kid` narrows nothing |
| More age-rating bodies (chunk L2a) | Decided by Richard, who accepted Claude's recommendation, 2026-11-30: `ContentRatingScheme` adds the three bodies the page named, each with its categories as it publishes them: `usk` (`USK`), Germany's for games, 0, 6, 12, 16, 18 (Jugendschutzgesetz §14(2)); `acb` (`ACB`), Australia's Classification Board, G, PG, M, MA 15+, R 18+, X 18+, RC (Classification (Publications, Films and Computer Games) Act 1995; classification.gov.au), written with the space the Act and the Board write, so `ACB MA15+` is refused and the rating's pattern gains an age after a space; and `us_tv` (`US-TV`), the TV Parental Guidelines' six ratings TV-Y to TV-MA. The guidelines' body has no short name, so the code is Apple's iTunes rating code's (`us-tv`), whose variant name it gives; their content descriptors (`FV`, `D`, `L`, `S`, `V`) are left out, as the BBFC's content advice is, so `TV-Y7-FV` is refused. FSK and CERO weren't asked for and wait |
| More size systems (chunk L2a) | Decided by Richard, who accepted Claude's recommendation, 2026-11-30: `ClothingSizeSystem` adds `fr`, `it`, `jp` (JIS L 4005) and `au`, whose labels fit the existing size pattern, so no rule is added; `EU` stays Germany's numbering, which France and Italy differ from. `ShoeSizeSystem` adds `jp`, JIS S 5037's foot length in centimetres in 5 mm steps, which the whole-or-half pattern already holds. Mondopoint (ISO 9407:2019) is left out: its length in millimetres (`270`, in 5 mm or 7.5 mm steps) would need a rule across the parts to keep `UK 270` out, and that rule's arm would be a new failure every existing `text.parse(raw, as: ShoeSize)` would have to handle; it waits for an application that needs it, with China's sizes (GB/T 1335) |
| More symbologies (chunk L2a) | Decided by Richard, who accepted Claude's recommendation, 2026-11-30: `Barcode` adds `code39` (ISO/IEC 16388:2007), its 43 characters without the start and stop `*` or Full ASCII's pairs, 1 to 80 as Code 128 is, since the standard sets no length; `data_matrix` (ISO/IEC 16022:2006, ECC 200), ISO 8859-1, its default interpretation, up to 1,556 characters, a 144 × 144 symbol's Base 256 capacity; `pdf417` (ISO/IEC 15438:2015), printable ASCII up to 1,108 characters, its byte compaction capacity at the lowest error correction, ASCII because every 8-bit default agrees on it while the default set its Annex B names for byte compaction couldn't be checked here, and because the cases that carry it, IATA Resolution 792's boarding pass (whose example, `M1DESMARAIS/LUC …`, is the tests'), and AAMVA's driving licence, are ASCII; and `aztec` (ISO/IEC 24778:2008), ISO 8859-1 up to 1,914 characters, a 32-layer symbol's byte capacity. Each is a pattern on its data, no new standard type. EAN-8, UPC-E and ITF-14 are left out: each is a GTIN with a GS1 check digit that only a standard type's validator checks, and adding `Ean8` and `Gtin14` as types is a larger change than the page asked for |
| Legacy encodings in the file readers (chunk L2b) | Decided by Richard, who accepted Claude's recommendation, 2026-11-30: a CSV file declares nothing of its encoding in its bytes, and a `File` holds no charset, so the reader is told: every reader (`csv.read`, `tsv.read`, `json_lines.read`, `json.read`'s file form) takes an optional `encoding:`, a built-in enum `TextEncoding`, a value saved with the run as a writer's `format:` is, so it may come from a record (a supplier's system) and a run reads its whole file in one encoding. Without it a file is UTF-8. Each variant is the WHATWG Encoding Standard's encoding of that name (encoding.spec.whatwg.org, its index-*.txt tables and decoders), decoded by encoding_rs, Firefox's implementation of it, without replacement: a byte the encoding doesn't map, a lead byte with no trail, or a NUL stops the run named by its line and the standard's name for the encoding ("line 3 of its file isn't windows-1253 text"), never U+FFFD. A byte-order mark, UTF-8's or UTF-16's, wins over `encoding:`, as the standard's decode has a mark win over a label. The seventeen are what spreadsheets and older systems export in: Excel on Windows writes CSV in the system's ANSI code page, so `windows_1252` (the standard's reading of ISO-8859-1, Latin-1 and ASCII too, so no `iso_8859_1` alias), `windows_1250`, `windows_1251`, `windows_1253` to `windows_1258` and `windows_874`, and in East Asia `shift_jis` (code page 932), `gb18030` (936, GBK whole), `big5` (950) and `euc_kr` (949); Excel for Mac before 2016 wrote `macintosh`; Unix systems `iso_8859_15` and `euc_jp`. Left out: the DOS code pages Excel's "CSV (MS-DOS)" writes (437, 850), which the standard doesn't define; UTF-16 without a mark, which the page reads only with one; ISO-2022-JP, a stateful encoding no spreadsheet writes; and the standard's other single-byte encodings (ISO-8859-2 to -16 but 15, KOI8, IBM866, x-mac-cyrillic), each one more variant to add when an application needs it |
| A calendar file's writer (chunk L2c) | Decided by Richard, who accepted Claude's recommendation, 2026-11-30: a calendar file is written by the standard library, not a package, as `icalendar.write(events, stamp:)`, a pure call giving the file's `Bytes` in UTF-8, since an invite is one event and a feed a few hundred, which a route sends whole. `events` is a map of `CalendarEvent`s keyed by a type built on `Uuid` (`Map<BookingId, CalendarEvent>`), each event under the app's own identity for it, its `UID`: a map keeps each `UID` once, as RFC 5545 needs, and its canonical order makes the same events give the same bytes, with no new standard type to pair an identity, a time and an event. `UID` is the `Uuid` alone, as RFC 7986 5.3 recommends. One `stamp:` for the file, every event's `DTSTAMP`, to the second: without `METHOD` it is when the store last revised the events, which the app's latest `updated_at` or `clock.now` gives, as published calendars write it. No `METHOD`, `ORGANIZER` or `ATTENDEE`: the file is a published calendar that calendars import, not an iTIP scheduling message. `PRODID` is `-//Jadpo//Jadpo//EN` in every release, so a release doesn't change a file's bytes. An empty map is a calendar with no events, which a feed with nothing in it serves and calendars read, though RFC 5545's grammar asks for one component. Lines end with CRLF and are folded at 75 octets, between characters; a continuation line holds 74 after its space. Its tests are RFC 5545's folding and New York observances, and the file read back by ical-rs, a dev-dependency |
| A calendar file's zones (chunk L2c) | Decided by Richard, who accepted Claude's recommendation, 2026-11-30: each zone a timed event is in gets a `VTIMEZONE`, as RFC 5545 3.2.19 requires of every `TZID`, from the time zone database Jadpo bundles: one observance for the offset in effect when the zone's first event starts and one for each change of its clocks until its last event ends, each a `STANDARD` or `DAYLIGHT` with its own `DTSTART` and no `RDATE` or `RRULE`, which every reader takes. A recurrence runs to its last occurrence's end, and one that never ends through 2037: the common calendars know a zone by its IANA name and use their own rules for it, so the `VTIMEZONE` serves the rest, and rules derived from the database's footer would need every zone's irregular ones (Israel's, Morocco's) written as RFC 5545 rules. A zone whose clocks never change, UTC, has one observance from 1970 |
| A phone number's country and kind (chunk T10) | Decided by Richard, 2026-12-11: three operations, `phones.calling_code`, `phones.region` and `phones.kind`, not fields on the value, since the standard library groups its operations under a prefix (`money.currency`, `postal.outward_code`) and a `phone` prefix would reserve a name apps give variables and parameters (`semantic.standard_namespace_reserved`), the plural as `names` is. The kind and region come from libphonenumber v9.0.41's metadata, the release the numbers are checked by: chunk T10 added each region's number type names to `phones_data`, which 5.5l2 had dropped, leaving every pattern as it was |
| A number with no country (chunk T10) | Decided by Richard, 2026-12-11: `phones.region` gives `Country?`, `none` for a non-geographic number (`+800`, libphonenumber's `001`). Ascension's and Tristan da Cunha's numbers, libphonenumber's `AC` and `TA`, are `Country.sh`, the ISO 3166-1 country they belong to; Kosovo's, `XK`, is `none`, since `Country` has no variant for it |
| `PhoneKind`'s variants (chunk T10) | Decided by Richard, 2026-12-11: libphonenumber's number types in snake case, its UAN spelled out as `universal_access`. `fixed_line_or_mobile` is matched strictly: `kinds: [PhoneKind.mobile]` doesn't take it, so a type for US mobiles lists it, since libphonenumber can't tell a US mobile from a fixed line. |
| A type added between releases (chunk T10) | A standard type added since the last release names the release that will ship it, the next minor one, since adding a type is a feature: `PhoneKind` is 0.8.0. It is the first type added after the first release, and encoding 2's row names it, as the first encoding to write it |
| Narrowing a `PhoneNumber` (chunk T10) | Decided by Richard, 2026-12-11: `countries:` and `kinds:` narrow a type as a `Money` type's `currency:` does. A literal is checked while compiling; a value read while the program runs fails the type's `invalid_value` naming the rule and never the number; `UkPhone(number)` from a wider number takes `attempt` with `countries:` and `kinds:` arms, which only the number's own type listing no more proves, not a condition on `phones.region`. No territory is implied, so a Jersey number needs `Country.je`. An empty list, a value twice and a country with no phone data are `type.setting_value`, a value a narrower type adds is `type.constraint_loosened`, and OpenAPI says them in the field's description |
| Pointing to the right name (chunk F7) | Decided by Richard, 2026-12-12: the library keeps one name for each operation and adds no alias, so `list.length(items)` stays an error; it says which operation does the same, from a short list of names other languages use for `list`, `set`, `map` and `text` operations, kept in `jadpo_std::other_names` beside the library and holding only names real code in those languages uses. A name on it is never callable, and a test holds every entry to the library: the operation exists and the written name doesn't. The rule is `semantic.unknown_callee`, the one a call through a namespace by a name it lacks already had, so the close-spelling hint and this one are one error; its edit writes the operation's name where that makes the call right and is left out where the operation takes more (`list.sort_by` takes the key), and a name that differs only in case or underscores is the operation itself. A bare name several namespaces answer to (`length`: `text.length`, `geo.length`, and `list.count` in other languages) stays `semantic.standard_operation_qualification`, and the type checker, which alone knows the first value's type, points it at the operation that fits (a list, set, map, text or geometry), naming each where the type isn't known; resolution's own report, which reads no types, is replaced there |
| Matter types (decided by Richard, 2026-12-24, with the built-in Matter controller: a device's values mapped straight into the native types; the details chosen by Claude) | Generated from the data model of the Matter version the pinned controller follows, under a `Matter.` namespace, `Matter.<Cluster>.<Type>`, as a package's types are namespaced, since `Thermostat`, `Device` and `OnOff` are names an app uses and an unprefixed standard type raises `type.standard_clash` on adding; `Matter` is reserved. Temperatures to `Temperature`, temperature deltas to `TemperatureDifference`, percentages to `Percentage`, times to `Duration`, SI-unit measurements to their quantity, bitmaps to `Set` of an enum, nullable or absent attributes to `?`, a null with a meaning to a variant (`StartUpOnOff.previous`), and every enum an `other: { value: Int }` variant so a newer device's value is never a failure. Stage one, decided by Richard the same day ("make sure it supports common devices: plug sockets and thermostats and TRVs"), follows Matter 1.6, the version rs-matter follows, and covers lights, plug sockets (On/Off and Dimmable Plug-in Unit), metering plugs (Electrical Sensor, with Electrical Power and Energy Measurement and Power Topology), thermostats and radiator valves (Thermostat, with Thermostat User Interface Configuration), temperature and humidity sensors, and Power Source for batteries; more clusters a cluster at a time. Checked against the 1.3 to 1.6.1 data model files: no version has a device type for a radiator valve, so a valve is a heating-only Thermostat, and the pages say so rather than inventing one; Matter 1.4 added the Presets and Matter Schedule features, which are read and made active but not edited, since editing takes an atomic write; the old weekly schedule was deprecated in 1.5 and is gone by 1.5.1; `PIHeatingDemand`, the nearest thing to a valve's opening, is deprecated since 1.5.1, so attributes an earlier version defined and a later one deprecates stay as optional fields, read from devices that send them. 1.6's thermostat suggestions and events (partly provisional) are left out. A value newly named moves out of `other` and breaks a closed `match` by design, listed in the release notes. Alternative: unprefixed standard types (refused: clashes, and a cluster added would break apps) |

## The opening topics to SQL forms

The reasons behind some of [Standard library](../19-standard-library.md)'s
rules, and how the compiler and runtime build them.

- **One flat, global set of types.** Every standard type is a global name
  (`PostalAddress`, never `geo.Point` beside a global `Email`), since two
  tiers of type would be one more thing to remember, and apps should look
  alike. An app that can't declare its own `Address` names its types for
  their purpose and shape, and that forced explicitness is the point.
- **The contract, as data.** Each standard type is a stub in
  `crates/jadpo-check/std/standard.jadpo` and a data entry in
  `jadpo-std`'s `standard` module, which the three operations, JSON,
  storage and `<` read, and one harness runs every type through. An entry
  (`StandardType`) holds what the type holds, its `TextForm`, its `Json`
  shape, its storage columns, its `FormatKey` and the options it takes,
  whether it is ordered, its named `Validator`, the shape
  `type.standard_exists` matches and the examples the harness reads; a
  stub whose base is its own name is a type built into the language, and a
  test holds the stubs and the entries to each other. An entry may take a
  type argument (`Range<T>`, whose examples name the type they hold), be a
  choice of other types (`Discount`, an enum with data, area 2, whose
  variants' fields are its entry's), be built on a built-in type with
  bounds of its own (`TaxRate`), or be a named collection (`RichText` a
  list, `LocalisedText` a map). Each entry has its `signals`, the data
  `jadpo suggest` finds hand-rolled uses of the type by, beside its shape
  (area 14, "Suggestions").
- **Rules across a type's parts are checks in `jadpo-std`**
  (`standard::across`), not conditions written in Jadpo: a postal code by
  its country and a document's number by its kind and country read tables
  no operator can, and making them standard operations a rule may call
  would add names to the language. The simple orderings are checks too,
  so there is one way. Each has one implementation, which the checker
  reads a literal by and the runtime runs on every value made. The
  checker doesn't hold the contract's text readers, which is why text
  written where such a type goes is refused.
- **Every boundary is held to the contract by tests.** Storage, requests
  and responses, OpenAPI, `json.read` and `json.write`, settings, query
  strings, paths and headers, `text.parse` and `text.from`, and SQL
  literals are each held to the contract by a test made from every
  standard type's entry. Each event type is numbered in the plan's JSON
  table for the outbox (area 5).
- **The storage layout** is named by each entry's columns, and
  `jadpo_std::standard::storage::layout` says from the type's parts alone
  what each column holds, a test holding the two together.
- **One storage codec for compound values.** `jadpo-value`'s
  `standard::to_parts` and `from_parts` turn every compound value into
  its columns and back from the layout, and the plan reads any compound
  field through them.
- **JSON-held values** (`RichText`, `RichTextBlock`, `LocalisedText`):
  the plan numbers each such field's type in the JSON table beside
  `json.read`'s; a column reads it and a write's parameter writes it.
- **A stored range that holds nothing.** Proving a stored range non-empty
  at compile time would be a language change, and the language doesn't
  make it.
- **One reader per text form** is `jadpo_value::standard::builtin_text`,
  which `text.parse`, a JSON string, a path, a query string, a header, a
  setting and a map's key all use.
- **One JSON encoder.** The JSON reader and writer and OpenAPI name no
  standard type a built-in type holds, which a test made from the entries
  holds them to, and the per-type harness reads every type through the
  codecs the plan's own builder makes.
- **SQL literals.** The encoder of a parameter is
  `jadpo_std::standard::storage::bind`, with the `SqlValue` it makes; the
  runtime's `to_sql` calls it, and the compiler makes every literal in SQL
  with it, after decoding the literal for its field exactly as the plan
  decodes a body's (`jadpo_std::constant::literal`).
- **Golden files.** A golden file writes each storage column's value as
  `jadpo_sql::literal` writes it into a statement. The release's encoding
  is `jadpo_std::standard::ENCODING`. A passkey is stored as
  `WebAuthnCredential`'s contract JSON through the plan's JSON table (area
  8, "Encodings of signed parts and passkeys"; now on area 5's "Encodings
  in system tables"). The table of encodings each release writes is held
  to the golden files by a test.
- **Changing a form on purpose.** Each standard type's golden file is in
  `crates/jadpo-interp/tests/goldens/standard/`, made by the codecs a
  program gets; a test fails when any form changes. Changing a form on
  purpose takes four steps: raise the encoding; read the old form
  wherever it is kept, chosen by the encoding the row or token records;
  add the encoding's row to the page's table, naming each type whose forms
  it changed; then `JADPO_BLESS=1 cargo test -p jadpo-interp --test
  integration standard_goldens::`, which rewrites a changed file only past
  the encoding it records. A new type, or a new example, needs only the
  last step.
- **Fixes.** `type.standard_clash` and `jadpo fix` with the editor's "Swap
  for the standard ..." quick fix both go through `jadpo_check::fixes`,
  which also brings up to date the records a swap changes; the swap's
  migration is `jadpo-cli`'s, through `migrate new`'s writer, and its
  conversion `Decide::swapped` (with `swapped_inside` for a value kept as JSON) and the runner's `swapped` and `swapped_inside`;
  the rename is `jadpo fix`'s, through the same code. A general `jadpo
  rename` is area 14's, after the first build.
- **Releases of standard types.** Each data entry carries its `release`.
  The table of names each release adds is held to the data entries by a
  test until releases have notes of their own.
- **Moved operations** are listed in `MOVED` and `MOVED_NAMESPACES` in
  `jadpo-std`.
- **Pinned reference data.** Unicode data, CLDR formats and ISO lists are
  the versions pinned in `jadpo-value`.
- **The operation table's facts.** The table's `never_zero` gained
  `never_empty` and `never_negative` with this area, and
  `at_most_length_of` was new here; `rounding:`, `dst:`, `invalid_day:`
  and `list.count`'s `at_least: 0` came before it.
- **The operator table** generalises area 10's rule for time (`Instant -
  Instant` gives a `Duration`), and area 3's rules for numbers and `+` on
  text stand. No user-defined operators stands beside area 3's rule that
  keeps generics to the standard library, for the same reason.
- **SQL forms are rendered in one place,** `jadpo_sql::form::operation`,
  in the SQL leaf, from each argument's SQL expression and how it is held.
- **How SQL forms are tested.** A test holds `trim`'s list to every
  character Rust calls white space. The test reads every form in a
  session with the time zone `Pacific/Chatham`, dates day first, the SQL
  standard's intervals and `standard_conforming_strings` off. It runs
  each operation with a form in the runtime and as its form, on the same
  columns a backfill reads, written through the storage codec, and
  compares what each gives as the codec binds it or as the runtime reads
  it back, places and widths included; an input the runtime stops on must
  fail the statement. It covers every rounding mode on halves either side
  of zero, the largest and smallest whole numbers in each column width,
  decimals of 38 digits, every white space character, four-byte
  characters and combining marks, open and held range ends, every pair of
  days across a leap February and thousands of pairs from the year 0 to
  9999, and IPv4-mapped IPv6 addresses. A test holds the tables' SQL form
  column and the renderer to the same operations; computed backfills use
  them, and aggregate queries' time buckets use `temporal.year`,
  `temporal.month` and `temporal.day` of a date (area 6).

## Why lists, sets, maps, ranges and numbers are as they are

Moved here from the area page's "Lists", "Sets", "Maps", "Ranges" and
"Numbers" topics, which now state only the rules.

- **No negative positions.** In JavaScript `slice(-2)` counts from the
  end, `substring(-2)` treats it as 0 and `substr(-2)` counts from the end
  again, and an off-by-one that goes negative silently reads from the
  other end instead of failing. Jadpo's `keep_*` and `drop_*` cut from a
  named end, and a count that might be negative doesn't compile.
- **No `reduce` or `fold`.** A `for` with a `var mut` is the one way to
  accumulate, and reads more plainly in review; `sum` covers the common
  case.
- **No sort with a comparator.** `sort_by` and `reverse` express every
  order a key can, and a comparator that isn't consistent gives different
  orders on different targets.
- **No `items[i]`.** Besides needing a failure arm or a defect for an
  index out of range, the syntax would suggest the list can be assigned
  into, which it can't.
- **An empty `sum`.** The checker fills an implicit `zero` of the items'
  representation (`Param::implicit`), so an empty list gives `0` or
  `0.00` as its type says.
- **Set operations don't wait for `for`.** Each is one operation in the
  runtime. `filter`, `any`, `all` and `map` on a set stay out until a
  scenario needs one; `for` covers them meanwhile.
- **Records have no dynamic keys, on purpose.** `record[name]` would give
  a value of no single type, lose the field type that keeps identifiers
  apart, and hide which field policy and personal-data marks apply to.
- **Where `Range<T>` is implemented.** The range operations' stubs are
  `crates/jadpo-check/std/range.jadpo`; `Range<T>`'s entry is
  `Holds::Range`, `TextForm::Range` and `FormatKey::Range`, with ranges of
  dates as its examples, `Examples::of`.
- **Maths on `Decimal`, not a `Float`.** A float's `sin` differs between
  platforms' maths libraries, and has `NaN`. Geospatial distance and
  statistics (a standard deviation) are what need these operations, and
  the language has no `Float`, so each result is correctly rounded by
  Jadpo's own decimal code and is the same on every target.
- **`Rounding` has four modes.** `floor`, `ceiling` and `half_down` stay
  out until amounts below zero need them.
- **A rate the wrong way round is `type.mismatch`.** Where the checker
  knows both currencies, `money.convert` with a rate from another
  currency reuses `type.mismatch` rather than adding a rule.

## Money operations to calendar events

Why and how the topics from [Money operations](../19-standard-library.md#money-operations)
to [Calendar events](../19-standard-library.md#calendar-events) work as they do.

- **Money's canonical text,** `GBP 10.50`, is how JSR 354 and Joda-Money
  write an amount.
- **Money's formatter** is ICU4X's currency formatter
  (`icu_experimental`), already pinned; the currencies' display names
  come through `icu_provider`.
- **`Discount` and `UnitPrice` were the first standard types that are a
  choice of other types.** Each is declared as a stub `= Enum { ... }`
  whose variants carry fields, each written as the built-in type its part
  is built on.
- **`UnitPrice`'s four kinds** are the ones the Price Marking Order 2004
  (Schedule 1) prices goods by. It is a choice by kind because a field
  holding a quantity of any kind isn't a type the language has.
- **More off than the price leaves nothing,** never less, as Stripe
  applies a coupon.
- **`BasisPoints` is shown with `bp`** in every locale because CLDR's only
  name for it is the per-myriad sign.
- **The calendar types** from `LocalTime` to `CalendarPeriod` are records
  of their parts in the contract (`Holds::Object`), each field a whole
  number with a range (`Part::Whole`) or another standard type, and their
  JSON is the canonical text (`Codec::Standard`). `Year` is a record of
  one `year` because a standard type built on `Int` with rules of its own
  would need declarations the project doesn't have.
- **`RecurrenceRule` and `OpeningHours`** are held as text
  (`Holds::Text`). A rule's expansion is in
  `jadpo_std::standard::recurrence`, which the checker and the runtime
  share, and RFC 5545's examples are its tests.
- **A recurrence's start must be its first occurrence** because RFC 5545
  leaves any other start undefined and calendars disagree about it:
  libical counts the start anyway, while `python-dateutil` and `rrule.js`
  don't.

### UK modulus checking

A UK account number also has to fit its sort code, by the modulus check
Vocalink publishes for Pay.UK's schemes ("Validating account numbers: UK
modulus checking", version 9.10, 5 September 2026). The check needs
Vocalink's weight table and sort code substitution table, `valacdos.txt`
and `scsubtab.txt`, published under "© Vocalink Limited 2026. All rights
reserved", which says the information may be used only for the purpose it
was provided for, with no licence to redistribute it. Jadpo ships no list
its owner licenses (Decisions, "Lists Jadpo doesn't ship"), so a
`BankAccount` takes any sort code and account number that are each well
formed, as the specification (§2.2.1) presumes valid a sort code its
table doesn't cover. No part of the tables is in the repository, and its
test values are Vocalink's published test cases, cited by number. A
package that ships the tables under its author's licence does the check
in Jadpo, as any library package's function does.

### The published forms the unlisted codes are checked by

Each type whose list isn't shipped checks the form its standard
publishes, cited here rather than the list:

- **`IataAirport`**: IATA Resolution 763's location identifiers, three
  letters.
- **`IcaoAirport`**: ICAO Doc 7910's location indicators, four letters.
- **`IataAirline`**: IATA Resolution 762's two-character designators,
  letters or a letter and a digit either way round, never two digits.
- **`Icd10Code`**: WHO's ICD-10 Volume 2 writes a category as a letter
  followed by digits, a subcategory's digit after a dot; ICD-10-CM's
  Official Guidelines for Coding and Reporting (FY 2027, Section I.A.2,
  "Format and Structure") make every category three characters, each a
  letter or a digit, and a code 3 to 7, with the placeholder `X`
  (Section I.A.4). The pattern is both: a letter and a digit, as every
  category of both is written, then a digit or a letter (ICD-10-CM's
  `C4A`, `M1A`, `O9A`, `Z3A`), and after the dot up to four letters or
  digits. The dot is part of the canonical text, as the classification
  prints it, so `I219` is refused. A code needing a seventh character is
  invalid without it in ICD-10-CM, but only the tabular list says which,
  so that isn't checked.
- **`UnLocode`**: UNECE Recommendation 16, a country's ISO 3166-1
  alpha-2 code and three letters or the digits 2 to 9. The country must
  be current, read from `Country`'s list, which is ISO's and is shipped.
- **`BankAccount.uk`**: a six-digit sort code and an eight-digit account
  number, the form Vocalink's specification checks.

An invalid literal of one of these types says that only its form is
checked (`jadpo_std::standard::UNSHIPPED_LISTS`).

## Text, text formats, hashing and signed tokens

Moved here from the area page's "Text", "Text formats", "Hashing and
cryptography" and "Signed tokens" topics.

### Text

- **Left out by design:** iterating characters, since every job the
  scenarios found (slugs, masks, previews, case) is an operation, and
  character loops are where combining marks break. `trim_start`,
  `trim_end` and `pad_end` were left out too until 10.2's held-out runs
  found agents reaching for them (Decisions, above).
- **Code points, not graphemes:** text is counted as `max_length` counts
  it and as PostgreSQL's `char_length` and Python do; graphemes are left
  out.

### Text formats

- **The sanitiser** is ammonia 4.2.4 (MIT or Apache-2.0). Beyond the
  three rules the page names (no scripts, no event handlers, links only
  to `https:` and `mailto:`), its policy is the most conservative choice.
  Ammonia brings Servo's `cssparser` and `dtoa-short` (MPL-2.0,
  file-level copyleft), accepted since they are unmodified, their source
  is available and they serve only the `style` attributes the policy
  drops.
- **Markdown** is rendered by pulldown-cmark 0.13.4 (MIT).
- **`RichText`** takes Portable Text's flat shape with its default
  schema because it is the most conservative documented shape.
- **An `InstantRange`'s `format`** joins its two ends by ` – `, CLDR's
  English interval fallback, until interval patterns are needed.

### Hashing and cryptography

- The eight operations (`encrypt`, `decrypt`, `hash_password`,
  `verify_password`, `hmac`, `verify_hmac`, `sign`, `verify_signature`)
  are in `jadpo-value`'s `crypto` module, with `public_key` beside them,
  on crates pinned exactly: `chacha20poly1305` 0.11.0, `argon2` 0.6.0,
  `hmac` 0.13.0 over `sha2` 0.11.1, and `ed25519-dalek` 3.0.0 with its
  precomputed tables.
- `verify_totp` is beside them: HOTP's dynamic truncation over `hmac`
  with `sha1` 0.11.0, already pinned for Twilio's webhook signatures, or
  `sha2`'s SHA-256 and SHA-512. A key held as data reaches `sign`,
  `public_key` and `hmac` as a setting's does, through the one entry point
  both executors run, which RFC 8032's and RFC 4231's answers are checked
  through.

### Signed tokens

- `crypto.verify_jwt` and `crypto.read_certificate` are in
  `jadpo-value`'s `jwt` module. RS256 and ES256 are on `rsa` 0.9.10 and
  `p256` 0.14.0 with its `ecdsa` feature, pinned exactly, both without
  `std`, so neither reads randomness and both build for wasm32.
- HS256 under a shared secret is `crypto`'s HMAC-SHA-256, compared in
  constant time, so it adds no crate.
- Both only verify: RUSTSEC-2023-0071 (Marvin), open against every `rsa`
  release, leaks a private key through the timing of decryption and
  signing, which nothing here does with RSA.

## Secrets, randomness, encodings and data formats

Behind the area page's "Secret values", "Security records", "Randomness", "Encodings" and `json` topics.

- **How secret values are built.** The seven secret values' entries read
  them from text and JSON and never write, show or store them
  (`TextForm::Secret`, `Json::Secret`, `FormatKey::Redacted`,
  `Storage::Never`). The runtime holds one as `jadpo-value`'s
  `Value::Secret`, with the standard type it is. It is built wherever a
  value of a type built on one is: a construction, a request's or
  `json.read`'s JSON, `text.parse`, a setting, and a literal in a test,
  which the plan keeps as `Constant::Secret`, its text printed
  `Hidden(..)`. `Display` writes it `<redacted ApiKey>` and `Debug` writes
  `Secret(ApiKey, redacted)`. A JSON writer that reached one anyway writes
  that text, and storage refuses it. The bytes for credentials are drawn
  through `Ctx::secret_random_bytes`, which keeps them off the tape.
- **How Security records is built.** `Hash`, `Hmac` and `EncryptedValue`
  are each built on `Bytes` (`Holds::Bytes`), and the proof that each is
  built from its own call is `security::made_by`. `WebAuthnCredential`'s
  parts are shaped to `webauthn-rs`'s stored `Passkey`, a `Credential`
  (its `CredentialV5`), so its tests build one from the other part by
  part (`jadpo-runtime`'s `tests/webauthn_reference.rs`), the reference
  filling in what isn't held as it loads one. Checking an answer runs on
  `webauthn-rs` 0.5.5, whose stored `Credential` is 0.5.2's. A `Bytes`
  part of a standard object is bounded by its length through
  `Part::Bounded`. A `Certificate`'s canonical text and JSON are its PEM
  (`TextForm::Pem`), read by `jadpo-value`'s `certificate` module on
  Rusticata's `x509-parser` 0.16.0 (pure Rust, built for wasm32), used
  without its `verify` feature, so with no `ring`. It is shown through
  `FormatKey::FirstPart`, which passes over empty text.
- **How Randomness is built.** `random` is declared and typed as the
  standard namespaces are (the stub `random.jadpo`), so its calls are
  checked as theirs are. What makes it generated is the operation
  table's `Op::reads_generator`, which the checker reads for
  `type.random_context` and each executor for the bytes it hands the
  operation. The native host reads the generator through `getrandom`
  0.4.3. `jadpo-value` never reads randomness itself, so it builds for
  wasm32 with no generator of its own.
- **How Encodings is built.** `hash.sha256` is RustCrypto's `sha2`, pure
  Rust on every target, tested against NIST's FIPS 180-4 examples
  natively and under WebAssembly.
- **How `json` is built.** `json.read` reads through the request body's
  codec, `jadpo-plan`'s `JsonTable`, numbered per call as the route
  table's are.
- **`random.token` is in `random`, not `crypto`,** because the test
  seed is: `random` is what a test seeds.
- **No base32 operation.** No scenario needs base32 but TOTP, whose
  `TotpSecret` reads its own Base32, which `crypto.verify_totp` decodes.
- **No compression operation.** gzip is allowed only inside the file
  readers (the batch helpers), with `max_unpacked_size:`.
- **No dynamic JSON value.** No scenario needs a JSON value of no type: a
  payload whose shape isn't known is kept as `Text` and passed on.
- **`DecodeProblem` added no error code.** A failure that declares
  `problem: DecodeProblem` is checked with the existing
  `failure.duplicate_context_field`, `failure.missing_context_field` and
  `type.not_record`.

## Geospatial and AI on pages of their own

[Geospatial](../20-geospatial.md) has its own page because new stored
types, PostGIS, query predicates and indexes touch areas 2, 5 and 6. The
standard library's page keeps only the 17 types themselves.

AI models are provider packages (area 11). What makes them first class in
typed applications is a set of standard pieces Jadpo itself does, as a
capability: Jadpo renders the prompt from a checked file and decodes the
answer into a type, as it renders an email and hands it to a sender.
Training models is left out because it needs GPUs, datasets and long
jobs, none of which an application request does, so a package or an
outside service trains, and the app calls the result.

## Gates and bits

No logic gate beyond `and`, `or` and `not` is added, since any other is a
one-line function. Bitwise operations on `Int` and `Bytes` (and, or, xor,
not, shifts) are left out: flags are a `Set` of an enum, which a reviewer
can read, and the one scenario with bit-packed data, device payloads,
decodes them in the provider package that knows the format.

## Scenario coverage

Nine scenario applications, listed below the matrix, were used to find what
the standard library needs. The coverage matrix follows; each gap is fixed
on the area page or left out with a reason.

● covered on this page or by another area; blank: not needed.

| Group | Shop | Bookings | Delivery | Property | SaaS | CMS | IoT | Admin | AI |
|---|---|---|---|---|---|---|---|---|---|
| `list` | ● | ● | ● | | ● | ● | ● | ● | ● |
| `set` | | ● | | ● | ● | ● | ● | ● | |
| `map` | | | | | ● | | ● | | |
| Cutting either end | | | ● | ● | | ● | | ● | ● |
| `integer`, `decimal` | ● | | | ● | ● | | ● | | |
| `Decimal` maths | | | ● | ● | | | ● | | |
| `Money` | ● | | | ● | ● | | | | |
| `text` | ● | | | ● | | ● | | ● | ● |
| `hash`, `encoding` | ● | ● | ● | | ● | | | | |
| `crypto` | | | | | ● | | ● | | |
| `random` | ● | ● | ● | | | | | | |
| `json` in memory | | | | | ● | | | ● | ● |
| File formats | ● | | ● | ● | | ● | ● | ● | |
| `temporal` | | ● | ● | | ● | | ● | | |
| Construction | ● | ● | ● | ● | ● | ● | ● | ● | ● |
| Cross-field rules | | ● | | | ● | | | | |
| Aggregate queries | | | | | ● | | ● | ● | |
| Geospatial | | | ● | ● | | | | | |
| AI | | | | | | | | | ● |

**What covers each need the scenarios found:** human-readable
references, `random.code`; money in a currency known only while running,
`Money` with proof by condition; searching sets, `set.*`; grouping and
the latest per key, `list.group_by` and `list.last`; spread and distance,
`Decimal` maths; JSON in memory, `json.read` and `json.write`; locale
order for editors, `locale:` on `sort_by`; cross-field rules, aggregate
queries and keys held as data, the language changes below; calendar
invites and feeds, `icalendar.write`; geospatial and AI, areas 20 and
21. Left out with a reason: bits (device packages).

### The nine scenario applications

Nine kinds of application Jadpo is meant for, what each does, and the
operations it uses. Use these tables to find the operation for a job;
each operation is described in its section of the
[area page](../19-standard-library.md), or on the page linked beside it.

**1. Online shop**

| Does | Needs |
|---|---|
| Basket total and a 10% discount | `money.sum`, `total * 90%` |
| Discount spread across the lines for the receipt | `money.allocate` |
| Product page address from its title | `text.slug` |
| Order reference read out on the phone | `random.code` |
| Products by price, highest first | `list.sort_by`, `list.reverse`; `order:` in a query |
| Product feed for a marketplace | `csv.write` |
| Image cache key | `hash.sha256`, `encoding.to_hex` |

**2. Appointment bookings**

| Does | Needs |
|---|---|
| Slots in the clinic's zone | `temporal.resolve`, `temporal.day_bounds` |
| Free slots: all slots without booked ones | `set.difference` |
| Earliest free slot | `list.min_by` |
| Cancel link in the confirmation email | `random.token`, `encoding.to_url_component` |
| Reminder a day before | `temporal.add_days` |
| A booking ends after it starts | A rule across fields ([Rules across fields](../02-values-and-types.md#rules-across-fields)) |
| Calendar invite file | `icalendar.write` |

**3. Delivery and logistics**

| Does | Needs |
|---|---|
| Driver's next stop and the rest | `list.first`, `list.drop_first` |
| Estimated arrival | `Instant + Duration` ([Arithmetic and comparison](../10-configuration-and-time.md#arithmetic-and-comparison)) |
| Is the address inside the zone, distance to depot | [Geospatial](../20-geospatial.md) |
| Tracking code | `random.code` |
| Carrier manifest import | `csv.read` |
| Proof-of-delivery photo fingerprint | `hash.sha256` |
| Parcels by weight band | `list.group_by` |

**4. Property listings**

| Does | Needs |
|---|---|
| Asking price shown in the visitor's locale | `text.format` |
| Price per square metre | `price / units.in(floor_area, AreaUnit.square_metre, ...)`: `Money` by a `Decimal` |
| Listing address | `text.slug` |
| Description preview | `text.trim`, `text.keep_first` |
| Features filter | `set.contains`, `set.intersection` |
| Map search in the visible area | [Geospatial](../20-geospatial.md) |
| Portal feed import | `json.read` as a batch |

**5. SaaS with subscriptions and billing**

| Does | Needs |
|---|---|
| Plan prices per customer's currency | `Money` with a currency known while running |
| Proration for a mid-month change | `price * (days_left / days_in_month)`, the type's rounding |
| Invoice total of lines | `money.sum` |
| Signed webhooks to customers | `crypto.hmac`, `json.write` |
| Customers' third-party tokens kept safe | `crypto.encrypt`, encrypted fields |
| Features per plan | `set.contains` |
| Usage per day | `map.get`, `map.with`; monthly totals by an aggregate query ([Counts, sums and groups](../06-reads-and-writes.md#counts-sums-and-groups)) |

**6. CMS with CSV imports and exports**

| Does | Needs |
|---|---|
| Import articles from a spreadsheet | `csv.read`, construction per row |
| Export for editors | `csv.write` with `CsvFormat.spreadsheet` |
| Tags typed by hand, tidied | `text.trim`, `text.lower`, `set.with` |
| Excerpt and word count | `text.keep_first`, `text.split`, `list.filter`, `list.count` |
| Articles in a locale's alphabetical order | `list.sort_by` with `locale:` |
| Rich text kept safe | `Html`, made safe by its construction |

**7. IoT telemetry**

| Does | Needs |
|---|---|
| Readings arriving in bulk | `json_lines.read` |
| Average, spread and extremes per window | `list.sum`, `decimal.divide`, `decimal.sqrt`, `list.min_by`, `list.max_by` |
| Drop repeated messages | `set.contains`, `list.distinct` |
| Latest reading per device | `list.group_by`, `list.last` |
| Hourly charts over months | Aggregate queries ([Counts, sums and groups](../06-reads-and-writes.md#counts-sums-and-groups)) |
| Each device signs its messages with its own key | `crypto.new_key`, and `crypto.sign` with a key-type field as its `key:` ([A key is never a value](../19-standard-library.md#a-key-is-never-a-value)) |
| Bit-packed payloads | The device's provider package ([Logic and bits](../19-standard-library.md#logic-and-bits)) |

**8. Internal admin tool**

| Does | Needs |
|---|---|
| Bulk actions on selected records | `Set<Uuid>`, `set.difference` |
| Email shown masked | `text.keep_first`, `text.keep_last` |
| Export of a filtered list | `csv.write` |
| A record's raw JSON for support | `json.write` |
| Counts by status | Aggregate queries ([Counts, sums and groups](../06-reads-and-writes.md#counts-sums-and-groups)) |
| Roles | `set.contains` |
| Two-factor codes | `crypto.verify_totp` against a sealed `TotpSecret`; passkeys or a provider ([Ways to sign in](../08-identity.md#ways-to-sign-in)) |

**9. Support assistant with retrieval (AI)**

| Does | Needs |
|---|---|
| Embed help articles and find the closest | `Vector`, pgvector query ([Embeddings and search](../21-ai.md#embeddings-and-search)) |
| Answer as a typed reply with sources | `ai.generate(..., as:)` ([Typed output](../21-ai.md#typed-output)) |
| Show the answer as it is written | `ai.stream` ([Streaming from a model](../21-ai.md#streaming-from-a-model)) |
| Keep within a monthly budget | AI limits ([Budgets](../21-ai.md#budgets)) |
| Strip personal data before sending | `text.replace`; the [personal-data report](../15-personal-data.md#the-personal-data-report) |
| Chunk articles into passages | `text.split`, `list.keep_first` |

## Language gaps this page depends on

Some operations on the [area page](../19-standard-library.md) rely on parts of
the language that other pages describe: `for` over a set, `[]` as an empty map, inline functions
of two values, maths on `Decimal`, secrets used only as a `crypto` key,
`random`, `locale:` on sorting and case, `text.format` and `text.parse`,
aggregate queries, rules across fields, normalised text, and `Money`. The table
below lists each one, the page it lives on and the operations it makes possible.

Nothing is left out because the language can't do it: each gap is
either left out by design (with its reason, above and in the next table)
or closed by a language change, with the operations it unblocks on this
page.

| Gap | Fix | Owning area | Unblocks |
|---|---|---|---|
| Walking sets and maps | `for` takes a `Set`, in area 2's canonical order; maps through `map.keys` | 2, 3 | Walking sets and maps |
| A map literal | `[]` where a map is expected, and its entries written out as `["key": value]` (area 2, decided 2026-11-29 and built in chunk Q13); a key known only while the program runs is added with `map.with` | 2 | Building maps, a lookup table as a constant |
| Inline functions of two values | Two parameters, `(a, b) -> ...`, for standard operations only (area 3) | 3 | `list.zip_with`, `map.filter`, `map.map_values` |
| Maths without a `Float` | Maths on `Decimal` with `scale:` and `rounding:`, deterministic everywhere; still no `Float` | 2 | 8 `decimal` operations; geospatial distance |
| Using a secret without reading it | Opaque key settings, used only as a `crypto` call's `key:` | 10 | `crypto` |
| Keys held as data (per device, per person) | A key-type field, kept sealed, or a `var` holding `crypto.new_key`, usable only as `key:`; built. "Code never makes a key" narrowed to "code never builds a key from a value it can see" (Richard, 2026-11-01). `crypto.verify_totp` and HS256 are built on it (chunk P10) | 10, 15 | Per-device signatures, `crypto.verify_totp`, `crypto.verify_jwt` with a shared secret (HS256), storing a `TotpSecret` or a `SecretText` |
| Randomness | Generated `random`, actions only, seeded in tests, recorded for replay | 10, 13, 17 | `random.*`, `encrypt`, `hash_password` |
| Locale order and case | `locale:` on `list.sort_by`, `text.lower` and `text.upper`, through ICU4X's collator and case mapping (two more crates of the pinned ICU4X) | 10 | Locale sorting and case |
| Values formatted for people in code | The contract's `text.format`, giving `PresentationText`, for every standard type | 10 | Showing numbers, money, quantities and addresses in code |
| Parsing from text | The contract's `text.parse(raw, as: T)`, canonical forms only | 2 | Text from a person or a file cell |
| Queries that compute | Aggregate queries: `count`, `sum`, `min`, `max`, `average`, grouped by a field or a time bucket, using operations with SQL forms | 6 | Reports, dashboards, usage totals |
| Rules across fields | Named rules on an object type (`rule ends_after_start: ends > starts`), proved or attempted like any rule | 2 | Bookings, date ranges, price bands |
| Normalised text from outside | NFC applied as text is decoded at a boundary | 2, 7 | Equal text comparing equal |
| Money as a language type | Built-in `Money` and `Currency` | 2 | `money` |
| Geospatial types | [Area 20](../20-geospatial.md) | 20 | Geospatial |
| AI pieces | [Area 21](../21-ai.md) | 21 | AI |

### Left out by design

| Left out | Why | Instead |
|---|---|---|
| Generic functions in your own code | Area 3 leaves them out: no type-parameter errors for agents to fight | The standard library stays generic |
| `reduce`, `fold` | A second way to accumulate | `for` with `var mut`; `list.sum` |
| Comparators | A key expresses every order, and an inconsistent comparator differs by target | `sort_by`, `reverse` |
| `items[i]` | Out of range needs an arm or a defect | `list.at` gives `T?` |
| Regular expressions as calls | A pattern is a type's rule, in linear time | `pattern:` and construction (area 2) |
| Graphemes | They'd disagree with `max_length` and PostgreSQL, and change with each Unicode version | Code points |
| Dynamic keys on records | A field is its own type and carries its own policy and marks | `Map` |
| A dynamic JSON value | No scenario needs one | `json.read(..., as:)`; `Text` to pass on |
| CSV in memory | One way to read rows | `csv.read` through a store |
| MD5 and SHA-1 as hashes | Broken | A package (area 11); SHA-1 is used only inside `crypto.verify_totp`'s HMAC |
| Bitwise operations | Flags read better as a set; device formats belong in their package | `Set<Enum>` |
| Fetching exchange rates | Outside data with a time and a source | A provider package; `money.convert` applies a rate the app holds |
| Gender, sex at birth | Contested, and personal data | The app's own type, marked sensitive (area 15) |
| CMYK and print colour | Needs a colour profile | A package on the standard `Colour` |
| Training models | Needs GPUs, datasets and long jobs | A package or an outside service |
| Aliases (`size` for `count`) | One obvious name each | The table's name |

## How the five languages compare


What TypeScript, Rust, Go, Elixir and Python do for the same jobs, and the
choice each row led to. Rust's and Go's numbers are for their standard
libraries only.

| Job | TypeScript | Rust | Go | Elixir | Python | Jadpo |
|---|---|---|---|---|---|---|
| Text length | UTF-16 units | bytes (`len`) | bytes (`len`) | graphemes | code points | code points, as `max_length` |
| Cutting from the end | `slice(-2)`, but `substring(-2)` is from the start | byte ranges | `s[len(s)-2:]` | `String.slice(s, -2..-1)` | `s[-2:]` | `keep_last(x, 2)`, no negatives |
| Rounding a number | `Math.round`, ties toward +∞ | `round`, ties away from zero | `math.Round`, ties away from zero | `Float.round`, ties up | `round`, ties to even | named every time, `rounding:` |
| Exact decimals | none | none | none | library | `decimal` | built in, with `scale` |
| Money | libraries disagree on shape | crates | libraries | `Money` library | libraries | built in, minor units and currency |
| Sorting | in place; default compares as strings | `sort_by_key` | `slices.SortFunc` | `Enum.sort_by` | `sorted(key=)` | `list.sort_by(items, key)`, a new list |
| Set operations | `union` etc. new in 2024 | `HashSet` methods | none | `MapSet` | operators | `set.union` etc. |
| SHA-256 | `crypto.subtle`, asynchronous | none | `crypto/sha256` | `:crypto.hash` | `hashlib` | `hash.sha256`, pure |
| Password hashing | libraries | crates | `x/crypto` | libraries | libraries | `crypto.hash_password`, Argon2id fixed |

What carried over: Go's and Elixir's namespaces by subject (`strings`,
`MapSet`), which read like Jadpo's; Python's code-point length; Python's
`decimal`, whose context names its rounding; Stripe's minor units. What
didn't: TypeScript's string-comparing default sort and asynchronous
hashing, negative positions, Rust's and Go's byte lengths, and the aliases
and second ways every one of them has.
