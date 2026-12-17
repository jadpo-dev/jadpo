# `search.reindex_failed`

An entity's index couldn't be rebuilt in its engine, because nothing sets the engine's settings, the database or the engine can't be reached, or the engine refused a record.

## Why Jadpo refuses it

`jadpo search reindex <Entity>` sends each record's document to the
search engine through the app's own connection, with that connection's
address and credential, read as `jadpo dev` reads them. Without them,
the only thing it could send is a stand-in key to a guessed address, so
it sends nothing.

When the database can't be read, or the engine refuses a record or can't
be reached, it stops there and says how many records it sent. Sending a
record's document again changes nothing, so the reindex can always be
run again from the start; it never empties the index.

Jadpo won't set a credential or pick a database for you: which engine
and which database it reaches may be production's, and only you know
which is right.

## What it looks like

A shop whose product names are kept in an index at Acme Search, through
the app's own package for it:

```jadpo check project=e-search-reindex-failed file=app.jadpo hidden
application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
        products_index: {
            package: AcmeSearch.v1
            domains: [shop]
            credential: config.search_token
            host: config.search_host
            index: "products"
        }
    }
}
```

```jadpo check project=e-search-reindex-failed file=config.jadpo hidden
config {
    database_url: PostgresUrl
    search_host: Url
    search_token: Text {
        secret: true
    }
}
```

```jadpo check project=e-search-reindex-failed file=shared/providers/acme_search/v1/package.jadpo hidden
/// Acme Search: an entity's words kept in an Acme index, as the `search`
/// capability.
package AcmeSearch.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=e-search-reindex-failed file=shared/providers/acme_search/v1/provider.jadpo hidden
/// Acme's search API, each request carrying a bearer token. The
/// connection gives its address in `host:` and the index in `index:`.
provider {
    protocol: Protocol.json_http
    credential: CredentialScheme.bearer
    settings: {
        index: Text
    }
}
```

```jadpo check project=e-search-reindex-failed file=shared/providers/acme_search/v1/resources/documents.jadpo hidden
public resource documents {
    put: {
        method: HttpMethod.put
        path: "/indexes/{index}/documents/{id}"
        input: PutDocument
        output: DocumentResult
        changes: true
        idempotent: true
        failures: []
        source: PackageSource.written
    }
    delete: {
        method: HttpMethod.delete
        path: "/indexes/{index}/documents/{id}"
        input: DeleteDocument
        output: DocumentResult
        changes: true
        idempotent: true
        failures: [NotFound]
        source: PackageSource.written
    }
    search: {
        method: HttpMethod.post
        path: "/indexes/{index}/search"
        input: SearchRequest
        output: SearchResponse
        changes: false
        failures: []
        source: PackageSource.written
    }
}
```

```jadpo check project=e-search-reindex-failed file=shared/providers/acme_search/v1/provides/search.jadpo hidden
/// Keeps each record as one document by its id, takes one out, and
/// searches by words with each filter an exact match.
provide search {
    upsert: {
        call: documents.put
        input: {
            index: settings.index
            id: record.id
            fields: record.document
        }
    }
    remove: {
        call: documents.delete
        input: {
            index: settings.index
            id: record.id
        }
        gone: [not_found]
    }
    find: {
        call: documents.search
        input: {
            index: settings.index
            q: search.phrase
            filters: search.filters
            limit: search.limit
            offset: search.offset
        }
        hits: response.hits
        id: item.id
    }
}
```

```jadpo check project=e-search-reindex-failed file=shared/providers/acme_search/v1/failures/not_found.jadpo hidden
/// The index holds no document with that id.
public type NotFound = Failure {
    kind: FailureKind.not_found
    message: "The index holds no such document."
    wire_status: 404
}
```

```jadpo check project=e-search-reindex-failed file=shared/providers/acme_search/v1/types/put_document.jadpo hidden
/// A document kept as it is now, by its id.
public type PutDocument = Object {
    index: Text {
        personal: none
    }
    id: Text {
        personal: none
    }
    fields: Map<Text, Text?> {
        personal: PersonalData.identifying
    }
}
```

```jadpo check project=e-search-reindex-failed file=shared/providers/acme_search/v1/types/delete_document.jadpo hidden
/// A document taken out of the index by its id.
public type DeleteDocument = Object {
    index: Text {
        personal: none
    }
    id: Text {
        personal: none
    }
}
```

```jadpo check project=e-search-reindex-failed file=shared/providers/acme_search/v1/types/document_result.jadpo hidden
/// What the index did with a document.
public type DocumentResult = Object {
    status: Text
}
```

```jadpo check project=e-search-reindex-failed file=shared/providers/acme_search/v1/types/search_request.jadpo hidden
/// A search of the index: the words typed, each filter, and which of
/// the best to give.
public type SearchRequest = Object {
    index: Text {
        personal: none
    }
    q: Text {
        personal: PersonalData.identifying
    }
    filters: Map<Text, Text> {
        personal: PersonalData.identifying
    }
    limit: Int {
        min: 0
        personal: none
    }
    offset: Int {
        min: 0
        personal: none
    }
}
```

```jadpo check project=e-search-reindex-failed file=shared/providers/acme_search/v1/types/search_response.jadpo hidden
/// What a search found, best first.
public type SearchResponse = Object {
    hits: List<SearchHit>
}
```

```jadpo check project=e-search-reindex-failed file=shared/providers/acme_search/v1/types/search_hit.jadpo hidden
/// A document a search found, by its id.
public type SearchHit = Object {
    id: Text
}
```

```jadpo check project=e-search-reindex-failed file=domains/shop/types/product_name.jadpo hidden
/// What a product is called.
type ProductName = Text {
    max_length: 120
}
```
domains/shop/entities/product.jadpo:

```jadpo check project=e-search-reindex-failed file=domains/shop/entities/product.jadpo migrate=initial
use shop/types { ProductName }

/// Something the shop sells, its name kept in Acme's index.
entity Product {
    id: Uuid
    name: ProductName

    policy: {
        read: [Access.public]
    }

    search: {
        fields: [name]
        language: SearchLanguage.english
        store: products_index
    }
}
```

Nothing sets the index's address or its key:

```sh run project=e-search-reindex-failed expect=search.reindex_failed
jadpo search reindex Product
```

```text output
error: `products_index` has nothing set for the engine
  reason: A reindex sends `Product`'s records through `products_index`, with its address and credential, and nothing sets `SEARCH_HOST` and `SEARCH_TOKEN`.
  next: Set `SEARCH_HOST` and `SEARCH_TOKEN` to the engine's, then run it again (human)
  rule: search.reindex_failed
  help: https://jadpo.dev/docs/errors/search.reindex_failed
```

`(human)` at the end of the `next:` line tells your coding agent to stop
and ask you which fix you want, because the choice is yours to make: the
key decides which account at the provider is reached, and it is a secret
only you hold.

A database whose server isn't running gives the same error, saying it
can't be reached. Here `DATABASE_URL` names a port where no server is
listening:

```sh run project=e-search-reindex-failed expect=search.reindex_failed
SEARCH_HOST=https://search.example.com SEARCH_TOKEN=token DATABASE_URL=postgresql://localhost:5499/shop jadpo search reindex Product
```

```text output
error: The database `main` can't be reached
  reason: Connecting to it failed, so no records of `Product` could be read.
  next: Check the database is running and its address is right, then run the command again (human)
  rule: search.reindex_failed
  help: https://jadpo.dev/docs/errors/search.reindex_failed
```

An engine that refuses a record, or doesn't answer, stops the reindex
the same way, saying how many records were sent before it did.

## How to fix it

**If nothing sets the engine's settings**, set them to the engine the
app uses, in the environment or, at a prompt, in `.env.local`, then run
it again:

```sh
jadpo config set search_host
jadpo config set search_token
jadpo search reindex Product
```

It sends each product's document to that index and says how many it
sent.

**If the database or the engine can't be reached**, start it, or check
its address and credential, then run the command again from the start:

```sh
jadpo search reindex Product
```

Records already sent are sent again, which changes nothing.

**If the address names another database than the one the records are
in**, name that one with `--url`:

```sh
jadpo search reindex Product --url "$PRODUCTION_DATABASE_URL"
```

The command reads that database's records instead.

## Related

- [`jadpo search reindex`](../language/14-tooling.md#jadpo-search-reindex)
- [An engine instead of PostgreSQL](../language/16-built-in-services.md#an-engine-instead-of-postgresql)
- [How a package provides a capability](../language/11-integrations.md#how-a-package-provides-a-capability)
