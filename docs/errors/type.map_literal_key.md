# `type.map_literal_key`

A map literal's key is a variable, a parameter, a constant or a call, when each key is written out as a literal or an enum variant.

## Why Jadpo refuses it

A map literal, `["rye": 450]`, is a fixed table written in the code. So
each of its keys is written out: a literal of the key type, such as
`"rye"`, or an enum variant, such as `Region.islands`. Every key is then
known while compiling, and two entries for one key are an error, rather
than one silently replacing the other when the code runs. A name as a
key could also be read two ways: `[loaf: 3]` looks like the text
`"loaf"`.

## What it looks like

A parameter as a key:

```jadpo check project=e-map-literal-key-page expect=type.map_literal_key
type Loaf = Text {
    min_length: 1
}

type Stock = Int {
    min: 0
}

function first_delivery(loaf: Loaf) -> Map<Loaf, Stock> {
    return ["rye": 12, loaf: 3]
}
```

```text output
error: `loaf` can't be a map literal's key
 --> main.jadpo:10:24
   |
10 |     return ["rye": 12, loaf: 3]
   |                        ^^^^ not a literal or a variant
  reason: A map literal's keys are written out, each a literal of the key type or an enum variant, so every key is known while compiling and none can repeat another. Written as a key, `loaf` could be read as the text `"loaf"`.
  next: Add this entry with `map.with` instead (agent)
  fix:
    10 - return ["rye": 12, loaf: 3]
    10 + return map.with(["rye": 12], loaf, 3)
  rule: type.map_literal_key
  help: https://jadpo.dev/docs/errors/type.map_literal_key

check failed: 1 error, 1 file

next: jadpo fix  fixes this error for you, then checks again
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the key is only known while the code runs**, start from the entries
that are written out. Then add it with `map.with`, which is what the
edit writes:

```jadpo check project=e-map-literal-key-fix-1
type Loaf = Text {
    min_length: 1
}

type Stock = Int {
    min: 0
}

function first_delivery(loaf: Loaf) -> Map<Loaf, Stock> {
    return map.with(["rye": 12], loaf, 3)
}
```

`map.with` replaces an entry whose key is already there, so when `loaf` is
`"rye"` the delivery holds 3 of it.

**If the key is always the same value**, write that value out:

```jadpo check project=e-map-literal-key-fix-2
type Loaf = Text {
    min_length: 1
}

type Stock = Int {
    min: 0
}

function first_delivery() -> Map<Loaf, Stock> {
    return ["rye": 12, "spelt": 3]
}
```

`first_delivery` now takes no loaf, and always holds 12 rye and 3 spelt.

## Related

- [A map literal](../language/02-values-and-types.md#a-map-literal)
- [Maps](../language/19-standard-library.md#maps)
