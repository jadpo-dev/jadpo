# `page.maps_invalid`

The map service an app names isn't one its pages can draw a map from.

## Why Jadpo refuses it

`maps:` in `app.jadpo` names the service the maps on the app's pages come from
([Your own map service](../language/22-pages.md#your-own-map-service)). Its
addresses go into what each page lets a browser fetch. So each has to be a plain
`https://` address on a host of its own, with nothing in it that could let in more
than it says.

Whoever makes a map asks for their name on it, so a service needs a `credit:`.

## What it looks like

```jadpo check project=e-page-maps-invalid file=shared/translations/en_gb.jadpo hidden
translations {
    maps: {
        credit: {
            maker: "© Example Maps"
        }
    }
}
```

app.jadpo:

```jadpo check project=e-page-maps-invalid file=app.jadpo expect=page.maps_invalid
application {
    maps: {
        light: "http://maps.example.com/styles/light"
        credit: {
            maker: "https://maps.example.com/about"
        }
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

```text output
error: `light:` isn't an address a map can come from
 --> app.jadpo:3:16
  |
3 |         light: "http://maps.example.com/styles/light"
  |                ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ not a whole `https://` address
  reason: It is part of what the page sends each visitor, so it is written in the source: `https://`, the service's own host in lower case, and a path of letters, digits and `/?&=%+:@~._-`.
  next: Write `light: "https://maps.example.com/styles/light"` with the address of the service's style (agent)
  rule: page.maps_invalid
  help: https://jadpo.dev/docs/errors/page.maps_invalid

check failed: 1 error, 2 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If an address isn't a plain `https://` one, or `light:` is missing**, write the
whole address the service gives you. It can't read a setting, have a name and
password in it, or end in a `#`:

```jadpo check project=e-page-maps-invalid-fixed file=shared/translations/en_gb.jadpo hidden
translations {
    maps: {
        credit: {
            maker: "© Example Maps"
        }
    }
}
```

```jadpo check project=e-page-maps-invalid-fixed file=app.jadpo
application {
    maps: {
        light: "https://maps.example.com/styles/light"
        credit: {
            maker: "https://maps.example.com/about"
        }
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

The app's maps are now drawn in that style.

**If `sites:` holds something that isn't a site**, leave only `https://` and the
host. It takes no path and no `*`, so name each host:

```jadpo check project=e-page-maps-invalid-sites file=shared/translations/en_gb.jadpo hidden
translations {
    maps: {
        credit: {
            maker: "© Example Maps"
        }
    }
}
```

```jadpo check project=e-page-maps-invalid-sites file=app.jadpo
application {
    maps: {
        light: "https://maps.example.com/styles/light"
        sites: ["https://tiles.example.com"]
        credit: {
            maker: "https://maps.example.com/about"
        }
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

A page with a map may now fetch from that site too.

**If there is no `credit:`**, add a link for whoever made the maps, as above. What
it says goes in `shared/translations/en_gb.jadpo`:

```jadpo check project=e-page-maps-invalid-credit file=app.jadpo hidden
application {
    maps: {
        light: "https://maps.example.com/styles/light"
        credit: {
            maker: "https://maps.example.com/about"
        }
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

```jadpo check project=e-page-maps-invalid-credit file=shared/translations/en_gb.jadpo
translations {
    maps: {
        credit: {
            maker: "© Example Maps"
        }
    }
}
```

Each map now names them.

## Related

- [Your own map service](../language/22-pages.md#your-own-map-service)
- [Tell people about the map service](../language/22-pages.md#tell-people-about-the-map-service)
- [Words](../language/22-pages.md#words)
