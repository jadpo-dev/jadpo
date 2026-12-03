# `documents.pdf_in_route`

A route's action renders a PDF, directly or through an action it calls, which only a subscriber may.

## Why Jadpo refuses it

`documents.pdf` sends a document's HTML to an outside service and waits
for the PDF. That is slow work, and a provider allows only so
many renders at once (`max_concurrent:`), so a route that renders keeps
its client waiting, may run past its deadline, and makes clients queue
behind each other when many ask at once. Jadpo follows every route's
action through the actions, functions and queries it calls, and refuses
each `documents.pdf` it reaches. A subscriber renders instead, after the
route has answered.

## What it looks like

```jadpo check project=e-documents-pdf-in-route file=app.jadpo hidden
application {
    display_name: "Acme"
    connections: {
        pdfs: {
            package: AcmePdf.v1
            credential: config.pdf_key
            host: config.pdf_host
            paper: "a4"
        }
    }
    documents: {
        connection: pdfs
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

```jadpo check project=e-documents-pdf-in-route file=config.jadpo hidden
config {
    pdf_host: Url {
        default: "https://pdf.invalid"
    }
    pdf_key: Text {
        secret: true
    }
}
```

```jadpo check project=e-documents-pdf-in-route file=policy.jadpo hidden
use billing

policy {
    actions: {
        billing.receipt_pdf: [Access.public]
    }
}
```

```jadpo check project=e-documents-pdf-in-route file=shared/providers/acme_pdf/v1/package.jadpo hidden
/// Acme PDF: a hosted API that turns HTML into a PDF, as the `documents`
/// capability.
package AcmePdf.v1 {
    licence: Licence.apache_2_0
    jadpo: "1.0"
}
```

```jadpo check project=e-documents-pdf-in-route file=shared/providers/acme_pdf/v1/provider.jadpo hidden
/// Acme PDF's API, each request carrying the account's API key as a
/// bearer credential. The connection gives its address in `host:` and the
/// paper each PDF is printed on in `paper:`.
provider {
    protocol: Protocol.json_http
    credential: CredentialScheme.bearer
    error_code: "error"
    max_concurrent: 2
    settings: {
        paper: Text
    }
}
```

```jadpo check project=e-documents-pdf-in-route file=shared/providers/acme_pdf/v1/resources/pdfs.jadpo hidden
public resource pdfs {
    render: {
        method: HttpMethod.post
        path: "/v1/pdfs"
        input: RenderRequest
        output: RenderedPdf
        changes: false
        failures: []
        source: PackageSource.written
    }
}
```

```jadpo check project=e-documents-pdf-in-route file=shared/providers/acme_pdf/v1/types/render_request.jadpo hidden
/// HTML to print, and the paper to print it on.
public type RenderRequest = Object {
    html: Text {
        personal: PersonalData.identifying
    }
    paper: Text {
        personal: none
    }
}
```

```jadpo check project=e-documents-pdf-in-route file=shared/providers/acme_pdf/v1/types/rendered_pdf.jadpo hidden
/// The PDF printed, its bytes in Base64.
public type RenderedPdf = Object {
    pdf: Bytes
}
```

```jadpo check project=e-documents-pdf-in-route file=shared/providers/acme_pdf/v1/provides/documents.jadpo hidden
/// Prints each document's HTML as one PDF on the connection's paper, the
/// PDF's bytes read from the answer.
provide documents {
    pdf: {
        call: pdfs.render
        input: {
            html: document.html
            paper: settings.paper
        }
        pdf: response.pdf
    }
}
```

```jadpo check project=e-documents-pdf-in-route file=domains/billing/types/receipt_number.jadpo hidden
/// A receipt's number.
type ReceiptNumber = Text {
    max_length: 20
}
```

```jadpo check project=e-documents-pdf-in-route file=domains/billing/types/receipt_asked.jadpo hidden
use billing/types { ReceiptNumber }

/// Which receipt to print.
type ReceiptAsked = Input {
    number: ReceiptNumber
}
```

```jadpo check project=e-documents-pdf-in-route file=domains/billing/types/receipt_file.jadpo hidden
/// A receipt's PDF.
type ReceiptFile = Output {
    pdf: Bytes
}
```

```jadpo check project=e-documents-pdf-in-route file=domains/billing/documents/receipt_document.jadpo hidden
use billing/types { ReceiptNumber }

/// A receipt as the customer keeps it.
type ReceiptDocument = Document {
    number: ReceiptNumber
}
```

```jadpo check project=e-documents-pdf-in-route file=domains/billing/documents/receipt_document.html hidden
<h1>Receipt {{ number }}</h1>
```

```jadpo check project=e-documents-pdf-in-route file=domains/billing/failures/receipt_not_rendered.jadpo hidden
/// The PDF service didn't render a receipt in time.
type ReceiptNotRendered = Failure {
    kind: FailureKind.unavailable
    message: "The receipt couldn't be printed yet."
}
```

```jadpo check project=e-documents-pdf-in-route file=domains/billing/translations/en_gb.jadpo hidden
translations {
    receipt_not_rendered: "The receipt couldn't be printed yet."
}
```

`domains/billing/routes/receipts.jadpo` prints a receipt while the customer waits:

```jadpo check project=e-documents-pdf-in-route file=domains/billing/routes/receipts.jadpo
use billing/types { ReceiptAsked, ReceiptFile }
use billing/actions { receipt_pdf }

/// Where customers print their receipts.
routes Receipts {
    prefix: /receipts

    /// A receipt's PDF.
    POST /print {
        authentication: RouteAuthentication.none
        input: ReceiptAsked
        output: ReceiptFile
        status: SuccessStatus.ok
        run: receipt_pdf(input.number)
    }
}
```

`domains/billing/actions/receipt_pdf.jadpo`, the action it runs, renders the receipt:

```jadpo check project=e-documents-pdf-in-route file=domains/billing/actions/receipt_pdf.jadpo expect=documents.pdf_in_route
use billing/types { ReceiptFile, ReceiptNumber }
use billing/failures { ReceiptNotRendered }
use billing/documents { ReceiptDocument }

/// A receipt's PDF, printed while the customer waits.
action receipt_pdf(number: ReceiptNumber) fails ReceiptNotRendered -> ReceiptFile {
    var pdf: Bytes = attempt documents.pdf(
        ReceiptDocument {
            number: number
        },
        locale: Locale.en_gb
    ) {
        timed_out: ReceiptNotRendered
    }
    return ReceiptFile {
        pdf: pdf
    }
}
```

```text output
error: `documents.pdf` is reached from route `POST /receipts/print`
 --> domains/billing/actions/receipt_pdf.jadpo:7:30
  |
7 |     var pdf: Bytes = attempt documents.pdf(
  |                              ^^^^^^^^^^^^^^ renders a PDF while a client waits
  reason: Rendering a PDF is slow work through an outside service, so it runs in a subscriber, never while a route's client waits: a slow render would hold the request past its deadline, and a provider's cap on renders at once would make clients queue.
  next: Have `receipt_pdf` emit an event, and render the PDF in a subscriber of it, keeping the bytes with `put`; the route answers `202` (agent)
  rule: documents.pdf_in_route
  help: https://jadpo.dev/docs/errors/documents.pdf_in_route

check failed: 1 error, 17 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the client can fetch the PDF once it is ready**, have the route's
action keep what was asked for and emit an event, and render the PDF in a
subscriber of it, keeping the bytes with `put`. The route answers `202
Accepted` with the receipt's id, and the customer downloads the PDF once
it is there.

```jadpo check project=e-documents-pdf-in-route-fix file=app.jadpo hidden
application {
    display_name: "Acme"
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
        receipts: {
            driver: Driver.disk
            path: "/var/lib/acme/receipts"
        }
        pdfs: {
            package: AcmePdf.v1
            credential: config.pdf_key
            host: config.pdf_host
            paper: "a4"
        }
    }
    documents: {
        connection: pdfs
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

```jadpo check project=e-documents-pdf-in-route-fix file=config.jadpo hidden
config {
    database_url: PostgresUrl
    pdf_host: Url {
        default: "https://pdf.invalid"
    }
    pdf_key: Text {
        secret: true
    }
}
```

```jadpo check project=e-documents-pdf-in-route-fix file=policy.jadpo hidden
use billing

policy {
    actions: {
        billing.request_receipt: [Access.public]
    }
}
```

```jadpo check project=e-documents-pdf-in-route-fix file=shared/providers/acme_pdf/v1/package.jadpo hidden
/// Acme PDF: a hosted API that turns HTML into a PDF, as the `documents`
/// capability.
package AcmePdf.v1 {
    licence: Licence.apache_2_0
    jadpo: "1.0"
}
```

```jadpo check project=e-documents-pdf-in-route-fix file=shared/providers/acme_pdf/v1/provider.jadpo hidden
/// Acme PDF's API, each request carrying the account's API key as a
/// bearer credential. The connection gives its address in `host:` and the
/// paper each PDF is printed on in `paper:`.
provider {
    protocol: Protocol.json_http
    credential: CredentialScheme.bearer
    error_code: "error"
    max_concurrent: 2
    settings: {
        paper: Text
    }
}
```

```jadpo check project=e-documents-pdf-in-route-fix file=shared/providers/acme_pdf/v1/resources/pdfs.jadpo hidden
public resource pdfs {
    render: {
        method: HttpMethod.post
        path: "/v1/pdfs"
        input: RenderRequest
        output: RenderedPdf
        changes: false
        failures: []
        source: PackageSource.written
    }
}
```

```jadpo check project=e-documents-pdf-in-route-fix file=shared/providers/acme_pdf/v1/types/render_request.jadpo hidden
/// HTML to print, and the paper to print it on.
public type RenderRequest = Object {
    html: Text {
        personal: PersonalData.identifying
    }
    paper: Text {
        personal: none
    }
}
```

```jadpo check project=e-documents-pdf-in-route-fix file=shared/providers/acme_pdf/v1/types/rendered_pdf.jadpo hidden
/// The PDF printed, its bytes in Base64.
public type RenderedPdf = Object {
    pdf: Bytes
}
```

```jadpo check project=e-documents-pdf-in-route-fix file=shared/providers/acme_pdf/v1/provides/documents.jadpo hidden
/// Prints each document's HTML as one PDF on the connection's paper, the
/// PDF's bytes read from the answer.
provide documents {
    pdf: {
        call: pdfs.render
        input: {
            html: document.html
            paper: settings.paper
        }
        pdf: response.pdf
    }
}
```

```jadpo check project=e-documents-pdf-in-route-fix file=domains/billing/types/receipt_number.jadpo hidden
/// A receipt's number.
type ReceiptNumber = Text {
    max_length: 20
}
```

```jadpo check project=e-documents-pdf-in-route-fix file=domains/billing/types/receipt_asked.jadpo hidden
use billing/types { ReceiptNumber }

/// Which receipt to print.
type ReceiptAsked = Input {
    number: ReceiptNumber
}
```

```jadpo check project=e-documents-pdf-in-route-fix file=domains/billing/documents/receipt_document.jadpo hidden
use billing/types { ReceiptNumber }

/// A receipt as the customer keeps it.
type ReceiptDocument = Document {
    number: ReceiptNumber
}
```

```jadpo check project=e-documents-pdf-in-route-fix file=domains/billing/documents/receipt_document.html hidden
<h1>Receipt {{ number }}</h1>
```

```jadpo check project=e-documents-pdf-in-route-fix file=domains/billing/failures/receipt_not_rendered.jadpo hidden
/// The PDF service didn't render a receipt in time.
type ReceiptNotRendered = Failure {
    kind: FailureKind.unavailable
    message: "The receipt couldn't be printed yet."
}
```

```jadpo check project=e-documents-pdf-in-route-fix file=domains/billing/failures/receipt_not_kept.jadpo hidden
/// The receipts store had no room for a receipt's PDF.
type ReceiptNotKept = Failure {
    kind: FailureKind.unavailable
    message: "There was no room to keep the receipt."
}
```

```jadpo check project=e-documents-pdf-in-route-fix file=domains/billing/translations/en_gb.jadpo hidden
translations {
    receipt_not_rendered: "The receipt couldn't be printed yet."
    receipt_not_kept: "There was no room to keep the receipt."
}
```

```jadpo check project=e-documents-pdf-in-route-fix file=domains/billing/entities/receipt.jadpo hidden
use billing/types { ReceiptNumber }

/// A receipt a customer asked for, and its PDF once printed.
entity Receipt {
    id: Uuid
    number: ReceiptNumber
    pdf: File? {
        store: receipts
        max_size: 5mb
        types: [FileType.pdf]
    }

    policy: {
        create: [Access.public]
        read: [Access.public, Access.system]
        update: [Access.system]
    }
}
```

```jadpo check project=e-documents-pdf-in-route-fix file=domains/billing/types/receipt_asked_for.jadpo hidden
use billing/entities { Receipt }

/// The receipt being printed, to download once it is.
type ReceiptAskedFor = Output {
    pick: [Receipt.id]
}
```

```jadpo check project=e-documents-pdf-in-route-fix file=domains/billing/events/receipt_requested.jadpo hidden
use billing/entities { Receipt }

/// A customer asked for a receipt.
type ReceiptRequested = Event {
    receipt_id: Receipt.id
}
```

```jadpo check project=e-documents-pdf-in-route-fix file=domains/billing/actions/print_receipt.jadpo hidden
use app { receipts }
use billing/entities { Receipt, ReceiptNotFound }
use billing/failures { ReceiptNotKept, ReceiptNotRendered }
use billing/documents { ReceiptDocument }

/// Prints a receipt to a PDF and keeps it on the receipt.
action print_receipt(
    receipt_id: Receipt.id
) fails ReceiptNotFound, ReceiptNotRendered, ReceiptNotKept -> Unit {
    var receipt: Receipt = attempt Receipt.get(receipt_id)
    var pdf: Bytes = attempt documents.pdf(
        ReceiptDocument {
            number: receipt.number
        },
        locale: Locale.en_gb
    ) {
        timed_out: ReceiptNotRendered
    }
    var file: File = attempt receipts.put(pdf, FileType.pdf) {
        storage_full: ReceiptNotKept
    }
    Receipt.update(receipt) {
        set: {
            pdf: file
        }
    }
}
```

`domains/billing/actions/request_receipt.jadpo` keeps the request and emits the event:

```jadpo check project=e-documents-pdf-in-route-fix file=domains/billing/actions/request_receipt.jadpo
use billing/entities { Receipt }
use billing/types { ReceiptAskedFor, ReceiptNumber }
use billing/events { ReceiptRequested }

/// Asks for a receipt; a subscriber prints it.
action request_receipt(number: ReceiptNumber) -> ReceiptAskedFor {
    var receipt: Receipt = Receipt.create {
        set: {
            number: number
            pdf: none
        }
    }
    emit ReceiptRequested {
        receipt_id: receipt.id
    }
    return ReceiptAskedFor {
        id: receipt.id
    }
}
```

`domains/billing/subscribers/print_requested.jadpo` prints it, through `print_receipt`, which renders the receipt and keeps the PDF on it:

```jadpo check project=e-documents-pdf-in-route-fix file=domains/billing/subscribers/print_requested.jadpo
use billing/actions { print_receipt }
use billing/events { ReceiptRequested }

/// Prints each receipt asked for.
subscriber print_requested {
    on: ReceiptRequested
    run: print_receipt(event.receipt_id)
}
```

`domains/billing/routes/receipts.jadpo` answers at once:

```jadpo check project=e-documents-pdf-in-route-fix file=domains/billing/routes/receipts.jadpo migrate=initial
use billing/types { ReceiptAsked, ReceiptAskedFor }
use billing/actions { request_receipt }

/// Where customers print their receipts.
routes Receipts {
    prefix: /receipts

    /// Asks for a receipt's PDF, printed in the background.
    POST /print {
        authentication: RouteAuthentication.none
        input: ReceiptAsked
        output: ReceiptAskedFor
        status: SuccessStatus.accepted
        run: request_receipt(input.number)
    }
}
```

The route now answers at once, and the receipt is printed after it, in
the subscriber, as many at a time as the provider allows.

## Related

- [Documents: PDFs](../language/16-built-in-services.md#pdfs)
- [How polls and `max_concurrent:` run](../language/11-integrations.md#how-polls-and-max_concurrent-run)
- [Subscribers](../language/12-jobs-and-events.md#subscribers)
