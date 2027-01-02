# `page.phone_app_invalid`

The app's `phone_apps:` can't be made into an app for a phone as it is written.

## Why Jadpo refuses it

`phone_apps:` in `app.jadpo` says what a phone knows your app by
([An app for Android](../language/22-pages.md#an-app-for-android)). A phone refuses
an app whose `application_id:` isn't a name it takes, and one nobody can sign in to
is no use to your customers. Jadpo says so now, and not once the app is in the Play
Store, where its `application_id:` can never change.

## What it looks like

app.jadpo:

```jadpo check project=e-page-phone-app-invalid file=app.jadpo expect=page.phone_app_invalid
application {
    display_name: "Leaf"
    phone_apps: {
        android: {
            application_id: "Leaf Shop"
        }
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

```text output
error: `application_id:` isn't a name Android takes
 --> app.jadpo:5:29
  |
5 |             application_id: "Leaf Shop"
  |                             ^^^^^^^^^^^ not like `com.leaf.shop`
  reason: A phone and the Play Store tell your app from every other by it, and it can never change once the app is published. It is a name only you would use, usually your web address backwards: parts of lower-case letters, digits and `_`, each starting with a letter, with dots between.
  next: Write `application_id: "com.leaf.shop"` with your own web address backwards (agent)
  rule: page.phone_app_invalid
  help: https://jadpo.dev/docs/errors/page.phone_app_invalid

check failed: 1 error, 1 file
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If `application_id:` is refused**, write your web address backwards, then a name
for the app. For `leaf.com`:

```jadpo check project=e-page-phone-app-invalid-fixed file=app.jadpo
application {
    display_name: "Leaf"
    phone_apps: {
        android: {
            application_id: "com.leaf.shop"
        }
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

A word Java or Kotlin keeps for itself, such as `new` or `in`, can't be one of its
parts.

**If it is about `certificates:`**, list the SHA-256 of each certificate the app is
signed with, once each. It is 32 pairs of digits and letters from A to F, with colons
between:

```jadpo fragment
            certificates: [
                "14:6D:E9:83:C5:73:06:50:D8:EE:B9:95:2F:34:FC:64:16:A0:83:42:E6:1D:BE:A8:8A:04:96:B2:3F:CF:44:E5"
            ]
```

```jadpo check project=e-page-phone-app-invalid-certificates file=app.jadpo hidden
application {
    display_name: "Leaf"
    phone_apps: {
        android: {
            application_id: "com.leaf.shop"
            certificates: [
                "14:6D:E9:83:C5:73:06:50:D8:EE:B9:95:2F:34:FC:64:16:A0:83:42:E6:1D:BE:A8:8A:04:96:B2:3F:CF:44:E5"
            ]
        }
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

The Play Console shows it under app signing, and `./gradlew signingReport` prints the
one your own machine signs with. A SHA-1, which is shorter, isn't enough
([Opening links in the app](../language/22-pages.md#opening-links-in-the-app)).

**If the app needs a name**, add `display_name:`:

```jadpo fragment
application {
    display_name: "Leaf"
}
```

```jadpo check project=e-page-phone-app-invalid-named file=app.jadpo hidden
application {
    display_name: "Leaf"
    phone_apps: {
        android: {
            application_id: "com.leaf.shop"
        }
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

It goes under the app's icon.

**If nobody could sign in from the app**, let it sign people in by the code in an
email. In `authentication.jadpo`, add `api_token: {}` beside `browser_session:`, and
`magic_link:` under `sign_in:`:

```jadpo fragment
    api_token: {}
    sign_in: {
        magic_link: {
            link: "/sign-in/confirm"
        }
    }
```

```jadpo check project=e-page-phone-app-invalid-sign-in file=authentication.jadpo hidden
use accounts/entities { Member }

authentication {
    browser_session: {
        cookie: "leaf_session"
        origin: config.site
    }
    api_token: {}
    sign_in: {
        magic_link: {
            link: "/sign-in/confirm"
        }
    }
}

principal {
    user: {
        subject: Member.email
    }
}
```

```jadpo check project=e-page-phone-app-invalid-sign-in file=app.jadpo hidden
application {
    display_name: "Leaf"
    connections: {
        mail: {
            driver: Driver.smtp
            host: config.smtp_host
        }
    }
    email: {
        connection: mail
        from: config.sender
    }
    phone_apps: {
        android: {
            application_id: "com.leaf.shop"
        }
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

```jadpo check project=e-page-phone-app-invalid-sign-in file=config.jadpo hidden
config {
    sender: Email {
        default: "hello@example.com"
    }
    site: Url {
        default: "http://localhost:3000"
    }
    smtp_host: Hostname {
        default: "smtp.example.com"
    }
}
```

```jadpo check project=e-page-phone-app-invalid-sign-in file=domains/accounts/entities/member.jadpo hidden migrate=initial
entity Member {
    id: Uuid
    email: Email {
        unique: true
    }
}
```

The app then asks for an email address, and for the code sent to it
([Signing in from an app](../language/22-pages.md#signing-in-from-an-app)).

**If it is `ios:`**, take it out, and leave `android:`:

```jadpo fragment
application {
    phone_apps: {
        android: {
            application_id: "com.leaf.shop"
        }
    }
}
```

```jadpo check project=e-page-phone-app-invalid-ios file=app.jadpo hidden
application {
    display_name: "Leaf"
    phone_apps: {
        android: {
            application_id: "com.leaf.shop"
        }
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

Jadpo makes no app for iPhones yet.

## Related

- [An app for Android](../language/22-pages.md#an-app-for-android)
- [Signing in from an app](../language/22-pages.md#signing-in-from-an-app)
- [`jadpo pages android`](../language/14-tooling.md#jadpo-pages-android)
