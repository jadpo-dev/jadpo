//! Events published through a package (area 12, "Publishing events
//! outward"; area 11, "How a package provides a capability"; chunk J5b):
//! `publishing:` may name a connection to a package that provides
//! `publishing`, whose `provides/publishing.jadpo` maps the capability's
//! one operation, `publish:`, onto one of its own as data. An input field
//! is given a part of the event (`event.id`, `event.type`,
//! `event.message`), a setting the package declares, a value written
//! there, or a nested block for an object, or for the one item of a list
//! of objects. `event.message` is sent somewhere, to a text field as its
//! JSON or to a `Bytes` field as that JSON's bytes.

use crate::support;

use jadpo_db::Layout;

const HOME: &str = "shared/providers/acme_queue/v1";

const CONFIG: &str = "config {\n    queue_key_id: Text\n    queue_secret: Text {\n        secret: true\n    }\n    queue_endpoint: Url\n    queue_url: Text\n}\n";

const PACKED: &str = "/// A parcel was packed.\npublic type ParcelPacked = Event {\n    wire_name: \"parcel.packed\"\n    label: Text {\n        max_length: 40\n    }\n}\n";

const PARCEL: &str = "/// A parcel.\nentity Parcel {\n    id: Uuid\n    label: Text {\n        max_length: 40\n    }\n\n    policy: {\n        create: [Access.system]\n        read: [Access.system]\n    }\n}\n";

const PROVIDER: &str = "/// Acme Queue's JSON API, signed as AWS signs.\nprovider {\n    protocol: Protocol.aws_json\n    credential: CredentialScheme.aws_sigv4\n    aws: {\n        service: \"queue\"\n        target: \"AcmeQueue\"\n    }\n    error_code: \"__type\"\n    settings: {\n        queue_url: Text\n    }\n}\n";

const RESOURCE: &str = "public resource messages {\n    send_message: {\n        method: HttpMethod.post\n        path: \"/\"\n        input: SendRequest\n        output: Sent\n        changes: true\n        source: PackageSource.written\n    }\n    count: {\n        method: HttpMethod.post\n        path: \"/\"\n        input: CountRequest\n        changes: false\n        source: PackageSource.written\n    }\n}\n";

const SEND_REQUEST: &str = "/// One message to send.\npublic type SendRequest = Object {\n    queue_url: Text {\n        wire_name: \"QueueUrl\"\n        personal: none\n    }\n    message_body: Text {\n        wire_name: \"MessageBody\"\n        personal: none\n    }\n    deduplication_id: Text? {\n        wire_name: \"MessageDeduplicationId\"\n        personal: none\n    }\n    delay: Int? {\n        wire_name: \"DelaySeconds\"\n        personal: none\n    }\n}\n";

const MAPPING: &str = "/// Sends each event as one message.\nprovide publishing {\n    publish: {\n        call: messages.send_message\n        input: {\n            queue_url: settings.queue_url\n            message_body: event.message\n            deduplication_id: event.id\n        }\n    }\n}\n";

/// The app's connection to the queue.
const CONNECTION: &str = "        partner_queue: {\n            package: AcmeQueue.v1\n            credential: {\n                key_id: config.queue_key_id\n                secret: config.queue_secret\n            }\n            host: config.queue_endpoint\n            queue_url: config.queue_url\n        }\n";

const PUBLISHING: &str = "    publishing: {\n        partner_queue: {\n            events: [ParcelPacked]\n        }\n    }\n";

struct Project<'a> {
    connection: &'a str,
    publishing: &'a str,
    receiving: &'a str,
    mapping: Option<&'a str>,
    send_request: &'a str,
    receive: bool,
    extra: &'a [(&'a str, &'a str)],
}

const PROJECT: Project<'static> = Project {
    connection: CONNECTION,
    publishing: PUBLISHING,
    receiving: "",
    mapping: Some(MAPPING),
    send_request: SEND_REQUEST,
    receive: false,
    extra: &[],
};

fn package(project: &Project<'_>) -> Vec<(String, String)> {
    let mut out = vec![
        (
            format!("{HOME}/package.jadpo"),
            "/// Acme Queue.\npackage AcmeQueue.v1 {\n    licence: Licence.proprietary\n    jadpo: \"1.0\"\n}\n".to_string(),
        ),
        (format!("{HOME}/provider.jadpo"), PROVIDER.to_string()),
        (format!("{HOME}/resources/messages.jadpo"), RESOURCE.to_string()),
        (
            format!("{HOME}/types/send_request.jadpo"),
            project.send_request.to_string(),
        ),
        (
            format!("{HOME}/types/sent.jadpo"),
            "/// What a send gives.\npublic type Sent = Object {\n    message_id: Text {\n        wire_name: \"MessageId\"\n    }\n}\n".to_string(),
        ),
        (
            format!("{HOME}/types/count_request.jadpo"),
            "/// What to count.\npublic type CountRequest = Object {\n    queue_url: Text {\n        wire_name: \"QueueUrl\"\n        personal: none\n    }\n    count: Int {\n        personal: none\n    }\n}\n".to_string(),
        ),
    ];
    if let Some(mapping) = project.mapping {
        out.push((
            format!("{HOME}/provides/publishing.jadpo"),
            mapping.to_string(),
        ));
    }
    if project.receive {
        out.push((
            format!("{HOME}/resources/inbox.jadpo"),
            "public resource inbox {\n    receive_message: {\n        method: HttpMethod.post\n        path: \"/\"\n        input: CountRequest\n        output: Received\n        changes: false\n        source: PackageSource.written\n    }\n    delete_message: {\n        method: HttpMethod.post\n        path: \"/\"\n        input: CountRequest\n        changes: true\n        idempotent: true\n        source: PackageSource.written\n    }\n}\n".to_string(),
        ));
        out.push((
            format!("{HOME}/types/received.jadpo"),
            "/// What a receive gives.\npublic type Received = Object {\n    messages: List<Queued>? {\n        wire_name: \"Messages\"\n    }\n}\n".to_string(),
        ));
        out.push((
            format!("{HOME}/types/queued.jadpo"),
            "/// One message.\npublic type Queued = Object {\n    body: Text {\n        wire_name: \"Body\"\n    }\n    handle: Text {\n        wire_name: \"Handle\"\n    }\n}\n".to_string(),
        ));
        out.push((
            format!("{HOME}/provides/receiving.jadpo"),
            "/// Reads ten at a time.\nprovide receiving {\n    receive: {\n        call: inbox.receive_message\n        input: {\n            queue_url: settings.queue_url\n            count: 10\n        }\n        messages: response.messages\n        body: item.body\n        handle: item.handle\n    }\n    acknowledge: {\n        call: inbox.delete_message\n        input: {\n            queue_url: settings.queue_url\n            count: 1\n        }\n    }\n}\n".to_string(),
        ));
    }
    out
}

/// Each problem as `path rule: message`, but for unused declarations,
/// migrations and records, which these projects don't keep.
fn problems(project: &Project<'_>) -> Vec<String> {
    let app = format!(
        "use dispatch/events {{ ParcelPacked }}\n\napplication {{\n    connections: {{\n        main: {{\n            driver: Driver.postgres\n        }}\n{}    }}\n    events: {{\n        store: main\n    }}\n{}{}}}\n",
        project.connection, project.publishing, project.receiving
    );
    let mut files = vec![
        ("app.jadpo".to_string(), app),
        ("config.jadpo".to_string(), CONFIG.to_string()),
        (
            "domains/dispatch/events/parcel_packed.jadpo".to_string(),
            PACKED.to_string(),
        ),
        (
            "domains/dispatch/entities/parcel.jadpo".to_string(),
            PARCEL.to_string(),
        ),
    ];
    files.extend(package(project));
    files.extend(
        project
            .extra
            .iter()
            .map(|(path, text)| (path.to_string(), text.to_string())),
    );
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    support::problems(Layout::Project, &files)
        .into_iter()
        .filter(|problem| {
            !["import.unused", "layout.unused_declaration"]
                .iter()
                .any(|rule| problem.contains(&format!(" {rule}:")))
                && !problem.contains(" migration.")
                && !problem.contains(" record.")
        })
        .collect()
}

#[test]
fn an_event_published_through_a_package_checks() {
    assert_eq!(problems(&PROJECT), Vec::<String>::new());
}

#[test]
fn a_package_that_doesnt_provide_publishing_cant_publish() {
    assert_eq!(
        problems(&Project {
            mapping: None,
            ..PROJECT
        }),
        ["app.jadpo publishing.invalid: `AcmeQueue.v1` doesn't provide `publishing`"]
    );
}

#[test]
fn a_queue_the_app_receives_through_a_package_isnt_published_to() {
    let receiving = "    receiving: {\n        partner_queue: {\n            id_at: \"id\"\n            events: [ParcelPacked]\n        }\n    }\n";
    assert_eq!(
        problems(&Project {
            receiving,
            receive: true,
            ..PROJECT
        }),
        [
            "app.jadpo publishing.invalid: `partner_queue` is a queue the app receives, so it can't publish to it"
        ]
    );
}

#[test]
fn a_publishing_mapping_is_checked_against_the_operation() {
    let mapped = |input: &str| {
        format!(
            "/// Sends each event.\nprovide publishing {{\n    publish: {{\n        call: messages.send_message\n        input: {{\n{input}        }}\n    }}\n}}\n"
        )
    };
    let path = format!("{HOME}/provides/publishing.jadpo");
    let cases: Vec<(String, String)> = vec![
        (
            "/// Sends each event.\nprovide publishing {\n    publish: {\n        call: messages.sned_message\n        input: {\n            queue_url: settings.queue_url\n            message_body: event.message\n        }\n    }\n}\n".to_string(),
            "`messages.sned_message` isn't one of the package's operations".to_string(),
        ),
        (
            "/// Sends each event.\nprovide publishing {\n    send: {\n        call: messages.send_message\n    }\n}\n".to_string(),
            "`provide publishing` has no operation `send:`".to_string(),
        ),
        (
            mapped("            queue_url: settings.queue_url\n            message_body: event.payload\n"),
            "`event.payload` isn't a value a mapping can give".to_string(),
        ),
        (
            mapped("            message_body: event.message\n"),
            "`messages.send_message`'s input field `queue_url` isn't mapped".to_string(),
        ),
        (
            mapped("            queue_url: settings.queue_url\n            message_body: event.type\n"),
            "`provide publishing` never sends `event.message`".to_string(),
        ),
        (
            mapped("            queue_url: settings.queue_url\n            message_body: event.message\n            delay: event.message\n"),
            "`delay` can't hold `event.message`".to_string(),
        ),
        (
            mapped("            queue_url: settings.queue_url\n            message_body: event.message\n            delay: event.id\n"),
            "`delay` can't hold `event.id`".to_string(),
        ),
        (
            mapped("            queue_url: settings.queue_url\n            message_body: event.message\n            delay: {\n                seconds: 1\n            }\n"),
            "`delay` isn't an object".to_string(),
        ),
        (
            mapped("            queue_url: settings.queue_url\n            message_body: event.message\n            colour: \"blue\"\n"),
            "`messages.send_message`'s input has no field `colour`".to_string(),
        ),
    ];
    for (mapping, message) in &cases {
        assert_eq!(
            problems(&Project {
                mapping: Some(mapping),
                ..PROJECT
            }),
            [format!("{path} package.provider_invalid: {message}")],
            "{mapping}"
        );
    }
    // A call inside a mapping is refused as computing, never read.
    let computed = mapped(
        "            queue_url: settings.queue_url\n            message_body: lower(event.message)\n",
    );
    let found = problems(&Project {
        mapping: Some(&computed),
        ..PROJECT
    });
    assert!(
        found
            .iter()
            .any(|problem| problem.contains("package.provider_invalid")),
        "{found:?}"
    );
}

/// Pub/Sub's `publish` takes a list of messages, each one's data as
/// Base64 bytes: a block given to a list of objects is its one item, and
/// `event.message` given to `Bytes` is sent as its JSON's bytes.
#[test]
fn a_list_of_one_message_and_bytes_are_mapped() {
    let request = "/// What to publish.\npublic type SendRequest = Object {\n    topic: Text {\n        personal: none\n    }\n    messages: List<TopicMessage> {\n        personal: none\n    }\n}\n";
    let message_type = "/// One message.\npublic type TopicMessage = Object {\n    data: Bytes {\n        personal: none\n    }\n    ordering_key: Text? {\n        wire_name: \"orderingKey\"\n        personal: none\n    }\n}\n";
    let mapping = "/// Publishes each event as one message.\nprovide publishing {\n    publish: {\n        call: messages.send_message\n        input: {\n            topic: settings.queue_url\n            messages: {\n                data: event.message\n                ordering_key: event.type\n            }\n        }\n    }\n}\n";
    let path = format!("{HOME}/types/topic_message.jadpo");
    assert_eq!(
        problems(&Project {
            send_request: request,
            mapping: Some(mapping),
            extra: &[(&path, message_type)],
            ..PROJECT
        }),
        Vec::<String>::new()
    );
}
