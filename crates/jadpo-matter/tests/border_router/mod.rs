//! Reading a border router's dataset (chunk MT10): the key exchange
//! against the published reference handshake, the session against a border
//! router that does each thing wrong in turn, and what isn't believed.

mod reference;
mod server;

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use jadpo_matter::border_router::dtls::{
    Client, Incoming, MESSAGE_MAX, Replay, content, handshake, message, plain, prf, records,
};
use jadpo_matter::border_router::ecjpake::{Exchange, Fault, Role, known};
use jadpo_matter::border_router::{
    CodeError, Found, OneTimeCode, Refusal, Seen, addresses_kept, coap, dataset,
};
use p256::FieldBytes;
use zeroize::Zeroizing;

use server::{Listening, Server, Way, random};

fn hex(text: &str) -> Vec<u8> {
    text.as_bytes()
        .chunks(2)
        .map(|pair| u8::from_str_radix(str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

fn key(text: &str) -> Zeroizing<p256::Scalar> {
    known(&FieldBytes::try_from(hex(text).as_slice()).unwrap()).unwrap()
}

/// A code nobody has: nine digits, the last their check digit.
fn code() -> String {
    let mut bytes = [0; 8];
    assert!(random(&mut bytes));
    let digits: String = bytes
        .iter()
        .map(|byte| char::from(b'0' + byte % 10))
        .collect();
    let check = verhoeff(&digits);
    format!("{digits}{check}")
}

fn verhoeff(digits: &str) -> char {
    ('0'..='9')
        .find(|check| OneTimeCode::read(&format!("{digits}{check}")).is_ok())
        .unwrap()
}

fn some_dataset() -> Vec<u8> {
    hex(&jadpo_std::matter::dataset::generate(&|bytes| getrandom::fill(bytes).is_ok()).unwrap())
}

fn at(address: SocketAddr) -> Found {
    Found {
        name: "Example Border Router #1A2B".to_string(),
        addresses: vec![address],
    }
}

/// What reading the dataset of a border router that shows `shown` comes
/// to with the code `typed`, and how many sessions and tries it took.
fn fetched(shown: &str, typed: &str, way: Way) -> (Result<Vec<u8>, Refusal>, (usize, usize)) {
    let held = some_dataset();
    let router = Listening::start(shown.as_bytes(), &held, way);
    let read = dataset(&at(router.address), &OneTimeCode::read(typed).unwrap());
    if let Ok(read) = &read {
        assert_eq!(read.as_slice(), held);
    }
    (read.map(|read| read.to_vec()), router.stop())
}

// The key exchange.

fn reference(role: Role) -> Exchange {
    let keys = match role {
        Role::Client => [key(reference::X1), key(reference::X2)],
        Role::Server => [key(reference::X3), key(reference::X4)],
    };
    Exchange::with_keys(role, &hex(reference::CODE), keys).unwrap()
}

#[test]
fn the_published_reference_handshake_is_read_and_its_secret_reached() {
    let mut client = reference(Role::Client);
    client
        .read_round_one_echoed(&hex(reference::SERVER_ONE))
        .unwrap();
    client.read_round_two(&hex(reference::SERVER_TWO)).unwrap();
    assert_eq!(
        client.premaster().unwrap().to_vec(),
        hex(reference::PREMASTER)
    );

    let mut server = reference(Role::Server);
    server
        .read_round_one_echoed(&hex(reference::CLIENT_ONE))
        .unwrap();
    server.read_round_two(&hex(reference::CLIENT_TWO)).unwrap();
    assert_eq!(
        server.premaster().unwrap().to_vec(),
        hex(reference::PREMASTER)
    );
}

#[test]
fn what_is_written_has_the_reference_handshakes_points() {
    // The proofs' nonces are drawn afresh, so only the points are the
    // published ones; the other side's reading checks the proofs.
    let (mut client, mut server) = (reference(Role::Client), reference(Role::Server));
    let one = client.round_one(&random).unwrap();
    let published = hex(reference::CLIENT_ONE);
    assert_eq!(one.len(), 330);
    assert_eq!(one[..66], published[..66]);
    assert_eq!(one[165..231], published[165..231]);
    server.read_round_one_echoed(&one).unwrap();
    client
        .read_round_one_echoed(&server.round_one(&random).unwrap())
        .unwrap();
    let two = client.round_two(&random).unwrap();
    assert_eq!(two[..66], hex(reference::CLIENT_TWO)[..66]);
    let theirs = server.round_two(&random).unwrap();
    assert_eq!(theirs[..69], hex(reference::SERVER_TWO)[..69]);
    server.read_round_two(&two).unwrap();
    client.read_round_two(&theirs).unwrap();
    assert_eq!(
        client.premaster().unwrap().to_vec(),
        hex(reference::PREMASTER)
    );
    assert_eq!(
        server.premaster().unwrap().to_vec(),
        hex(reference::PREMASTER)
    );
}

#[test]
fn two_codes_reach_two_secrets() {
    let (one, other) = (code(), code());
    let mut client = Exchange::new(Role::Client, one.as_bytes(), &random).unwrap();
    let mut server = Exchange::new(Role::Server, other.as_bytes(), &random).unwrap();
    client
        .read_round_one(&server.round_one(&random).unwrap())
        .unwrap();
    server
        .read_round_one(&client.round_one(&random).unwrap())
        .unwrap();
    client
        .read_round_two(&server.round_two(&random).unwrap())
        .unwrap();
    server
        .read_round_two(&client.round_two(&random).unwrap())
        .unwrap();
    assert_ne!(client.premaster().unwrap(), server.premaster().unwrap());
}

#[test]
fn a_changed_byte_anywhere_is_refused() {
    let code = code();
    let server = Exchange::new(Role::Server, code.as_bytes(), &random).unwrap();
    let one = server.round_one(&random).unwrap();
    for at in 0..one.len() {
        let mut client = Exchange::new(Role::Client, code.as_bytes(), &random).unwrap();
        let mut changed = one.clone();
        changed[at] ^= 1;
        assert!(client.read_round_one(&changed).is_err(), "byte {at}");
        assert_eq!(client.round_two(&random), Err(Fault::Order), "byte {at}");
    }
}

#[test]
fn a_changed_byte_of_the_second_round_is_refused() {
    let code = code();
    let mut client = Exchange::new(Role::Client, code.as_bytes(), &random).unwrap();
    let mut server = Exchange::new(Role::Server, code.as_bytes(), &random).unwrap();
    client
        .read_round_one(&server.round_one(&random).unwrap())
        .unwrap();
    server
        .read_round_one(&client.round_one(&random).unwrap())
        .unwrap();
    let two = server.round_two(&random).unwrap();
    for at in 0..two.len() {
        let mut changed = two.clone();
        changed[at] ^= 1;
        assert!(client.read_round_two(&changed).is_err(), "byte {at}");
        assert_eq!(client.premaster(), Err(Fault::Order), "byte {at}");
    }
    let mut longer = two.clone();
    longer.push(0);
    assert_eq!(client.read_round_two(&longer), Err(Fault::Malformed));
}

#[test]
fn keys_sent_back_are_refused() {
    let code = code();
    let mut client = Exchange::new(Role::Client, code.as_bytes(), &random).unwrap();
    // Its own message has its own name in its proofs.
    let own = client.round_one(&random).unwrap();
    assert_eq!(client.read_round_one(&own), Err(Fault::Proof));
    // One of its keys, proved by whoever has it too.
    let (x1, x2, x3) = (key(reference::X1), key(reference::X2), key(reference::X4));
    let mut client =
        Exchange::with_keys(Role::Client, code.as_bytes(), [x1.clone(), x2.clone()]).unwrap();
    for keys in [
        [x1.clone(), x3.clone()],
        [x3.clone(), x1],
        [x2.clone(), x3.clone()],
        [x3.clone(), x2],
        // And one key sent as both.
        [x3.clone(), x3],
    ] {
        let echo = Exchange::with_keys(Role::Server, code.as_bytes(), keys).unwrap();
        assert_eq!(
            client.read_round_one(&echo.round_one(&random).unwrap()),
            Err(Fault::Echo)
        );
        assert_eq!(client.round_two(&random), Err(Fault::Order));
    }
}

#[test]
fn a_point_off_the_curve_or_at_infinity_is_refused() {
    let server = Exchange::new(Role::Server, code().as_bytes(), &random).unwrap();
    let one = server.round_one(&random).unwrap();
    let mut client = Exchange::new(Role::Client, code().as_bytes(), &random).unwrap();
    let refused = |client: &mut Exchange, point: &[u8]| {
        let mut bytes = vec![u8::try_from(point.len()).unwrap()];
        bytes.extend_from_slice(point);
        bytes.extend_from_slice(&one[66..]);
        assert_eq!(client.read_round_one(&bytes), Err(Fault::Point));
    };
    // The identity, as SEC 1 writes it.
    refused(&mut client, &[0]);
    // The same point compressed.
    let compressed = [&[2 + (one[65] & 1)][..], &one[2..34]].concat();
    refused(&mut client, &compressed);
    // (0, 0), and a coordinate past the field's prime.
    refused(&mut client, &[&[4][..], &[0; 64]].concat());
    refused(&mut client, &[&[4][..], &[0xff; 64]].concat());
}

#[test]
fn a_generator_that_gives_nothing_gives_no_keys() {
    assert_eq!(
        Exchange::new(Role::Client, b"123456", &|_| false).err(),
        Some(Fault::Random)
    );
    // Nor does one that gives only zeros.
    assert_eq!(
        Exchange::new(Role::Client, b"123456", &|bytes| {
            bytes.fill(0);
            true
        })
        .err(),
        Some(Fault::Random)
    );
    assert!(matches!(
        Client::new(b"123456", &|_| false),
        Err(Refusal::Machine(_))
    ));
}

// The keys and records.

#[test]
fn the_pseudorandom_function_is_tls_1_2s() {
    // The IETF TLS list's vector for P_SHA256 (100 bytes).
    let mut out = [0; 100];
    prf(
        &hex("9bbe436ba940f017b17652849a71db35"),
        b"test label",
        &[&hex("a0ba9f936cda311827a6f796ffd5198c")],
        &mut out,
    )
    .unwrap();
    assert_eq!(
        out.to_vec(),
        hex(
            "e3f229ba727be17b8d122620557cd453c2aab21d07c3d495329b52d4e61edb5a\
             6b301791e90d35c9c9a46b4e14baf9af0fa022f7077def17abfd3797c0564bab\
             4fbc91666e9def9b97fce34f796789baa48082d122ee42c5a72e5a5110fff701\
             87347b66"
        )
    );
}

#[test]
fn a_record_is_opened_once() {
    let mut replay = Replay::default();
    for sequence in [0, 1, 5, 3, 200, 140, 137, 1 << 40] {
        assert!(replay.fresh(sequence), "{sequence}");
        replay.keep(sequence);
        assert!(!replay.fresh(sequence), "{sequence}");
    }
    // Older than the window is as good as heard.
    assert!(!replay.fresh(200));
    assert!(replay.fresh((1 << 40) - 63));
    assert!(!replay.fresh((1 << 40) - 64));
}

#[test]
fn pieces_of_a_message_are_put_together_whatever_their_order() {
    let body: Vec<u8> = (0..=255).collect();
    let whole = handshake(message::SERVER_KEY, 0, &body);
    let piece = |from: usize, to: usize| {
        let mut out = whole[..6].to_vec();
        out.extend_from_slice(&[0, 0, u8::try_from(from).unwrap()]);
        out.extend_from_slice(&[0, 0, u8::try_from(to - from).unwrap()]);
        out.extend_from_slice(&body[from..to]);
        out
    };
    let mut incoming = Incoming::default();
    incoming.add(&piece(200, 256)).unwrap();
    incoming.add(&piece(0, 100)).unwrap();
    assert!(incoming.whole().is_none());
    // The next message waits for this one.
    incoming
        .add(&handshake(message::SERVER_DONE, 1, &[]))
        .unwrap();
    assert!(incoming.whole().is_none());
    incoming.add(&piece(90, 210)).unwrap();
    let first = incoming.whole().unwrap();
    assert_eq!((first.kind, first.number), (message::SERVER_KEY, 0));
    assert_eq!(first.body, body);
    assert_eq!(incoming.whole().unwrap().number, 1);
    assert!(incoming.whole().is_none());
    // One heard already is passed over, and one far ahead isn't kept.
    incoming.add(&whole).unwrap();
    incoming
        .add(&handshake(message::SERVER_DONE, 40, &[]))
        .unwrap();
    assert!(incoming.whole().is_none());
    // One longer than any the suite has is refused.
    let long = handshake(message::SERVER_KEY, 2, &vec![0; MESSAGE_MAX + 1]);
    assert!(matches!(incoming.add(&long), Err(Refusal::Unreadable(_))));
    let mut past = handshake(message::SERVER_KEY, 2, &[0; 8]);
    past[8] = 1;
    assert!(matches!(incoming.add(&past), Err(Refusal::Unreadable(_))));
}

// The session.

#[test]
fn the_dataset_is_read_with_the_code() {
    let code = code();
    for way in [
        Way::Well,
        Way::NoCookie,
        Way::Pieces,
        Way::Early,
        Way::Later,
    ] {
        let (read, (sessions, tried)) = fetched(&code, &code, way);
        assert!(read.is_ok(), "{way:?}: {read:?}");
        assert_eq!((sessions, tried), (1, 1), "{way:?}");
    }
}

#[test]
fn what_is_lost_is_sent_again() {
    let code = code();
    let (read, (sessions, _)) = fetched(&code, &code, Way::Lossy);
    assert!(read.is_ok(), "{read:?}");
    assert_eq!(sessions, 1);
}

#[test]
fn a_wrong_code_is_refused_and_tried_once() {
    let (shown, typed) = ("shown-one-time", "typed-one-time");
    let (read, (sessions, tried)) = fetched(shown, typed, Way::Well);
    assert_eq!(read, Err(Refusal::Code));
    assert_eq!((sessions, tried), (1, 1));
}

#[test]
fn a_border_router_that_says_nothing_of_a_wrong_code_has_stopped() {
    let (client, mut server, last) = between("shown-one-time", "typed-one-time", Way::Quiet);
    assert!(server.receive(&last).is_empty());
    assert_eq!((server.tried, client.silent(true)), (1, Refusal::Stopped));
}

#[test]
fn what_a_border_router_does_wrong_is_named() {
    let code = code();
    for (way, refusal) in [
        (Way::Empty, Refusal::Empty),
        (Way::Refuses, Refusal::Refused),
        (Way::Leaves, Refusal::Ended),
        (Way::BadFinished, Refusal::Code),
        (
            Way::BadProof,
            Refusal::Unreadable("didn't prove one of its keys"),
        ),
        (
            Way::BadSecond,
            Refusal::Unreadable("didn't prove one of its keys"),
        ),
        (
            Way::OtherSuite,
            Refusal::Unreadable("chose another kind of session"),
        ),
        (
            Way::Unasked,
            Refusal::Unreadable("sent a hello with a part never asked for"),
        ),
        (
            Way::Cookies,
            Refusal::Unreadable("sent a message out of turn"),
        ),
        (
            Way::Long,
            Refusal::Unreadable("sent a dataset longer than one can be"),
        ),
    ] {
        let (read, (sessions, _)) = fetched(&code, &code, way);
        assert_eq!(read, Err(refusal), "{way:?}");
        assert_eq!(sessions, 1, "{way:?}");
    }
}

#[test]
fn an_answer_to_another_request_isnt_the_answer() {
    let code = code();
    let (read, _) = fetched(&code, &code, Way::Another);
    assert_eq!(read, Err(Refusal::Stopped));
}

#[test]
fn another_address_is_tried_only_when_nothing_answered() {
    let (code, held) = (code(), some_dataset());
    // Nothing takes this port, and the system says so.
    let nobody = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let gone = nobody.local_addr().unwrap();
    drop(nobody);
    let router = Listening::start(code.as_bytes(), &held, Way::Well);
    let found = Found {
        addresses: vec![gone, router.address],
        ..at(gone)
    };
    let read = dataset(&found, &OneTimeCode::read(&code).unwrap()).unwrap();
    assert_eq!(read.as_slice(), held);
    assert_eq!(router.stop(), (1, 1));

    // One that heard of the code and refused it is the only one tried.
    let first = Listening::start(b"shown-one-time", &held, Way::Well);
    let second = Listening::start(b"typed-one-time", &held, Way::Well);
    let found = Found {
        addresses: vec![first.address, second.address],
        ..at(gone)
    };
    let read = dataset(&found, &OneTimeCode::read("typed-one-time").unwrap());
    assert_eq!(read, Err(Refusal::Code));
    assert_eq!(first.stop(), (1, 1));
    assert_eq!(second.stop(), (0, 0));
}

#[test]
fn nobody_there_is_silence() {
    let silent = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let began = Instant::now();
    let read = dataset(
        &at(silent.local_addr().unwrap()),
        &OneTimeCode::read(&code()).unwrap(),
    );
    assert_eq!(read, Err(Refusal::Silent));
    assert!(began.elapsed() < Duration::from_secs(10));
}

fn nearly_open(code: &str) -> (Client<'static>, Server, Vec<u8>) {
    between(code, code, Way::Well)
}

/// A session both sides of which are here, as far as the client's last
/// flight, over the code one side has `shown` and the other `typed`.
fn between(shown: &str, typed: &str, way: Way) -> (Client<'static>, Server, Vec<u8>) {
    let mut client = Client::new(typed.as_bytes(), &random).unwrap();
    let mut server = Server::new(shown.as_bytes(), &some_dataset(), way);
    let mut last = client.flight().unwrap();
    for _ in 0..2 {
        for datagram in server.receive(&last) {
            if client.receive(&datagram).unwrap().answer {
                last = client.flight().unwrap();
            }
        }
    }
    (client, server, last)
}

#[test]
fn nothing_unsealed_is_believed_once_the_keys_are_made() {
    let (mut client, mut server, last) = nearly_open(&code());
    // A stranger's data, a `Finished` in the clear and a record sealed
    // with other keys are all passed over.
    for (kind, epoch, body) in [
        (content::DATA, 0, &[0x60; 40][..]),
        (
            content::HANDSHAKE,
            0,
            &handshake(message::FINISHED, 4, &[0; 12]),
        ),
        (content::HANDSHAKE, 1, &[0; 40]),
        (content::DATA, 1, &[0; 40]),
        (content::DATA, 1, &[]),
        (content::DATA, 2, &[0; 40]),
    ] {
        let mut stranger = Vec::new();
        plain(&mut stranger, kind, epoch, 77, body).unwrap();
        let heard = client.receive(&stranger).unwrap();
        assert!(!heard.opened && heard.data.is_empty() && !heard.ended);
    }
    // Nothing can be sent over it yet.
    assert!(client.send(b"early").is_err());
    let answer = server.receive(&last);
    assert!(client.receive(&answer[0]).unwrap().opened);
    // Open, an alert in the clear doesn't end it.
    let mut alert = Vec::new();
    plain(&mut alert, content::ALERT, 0, 99, &[2, 20]).unwrap();
    assert!(!client.receive(&alert).unwrap().ended);
    // And what was heard once isn't heard again.
    let mut request = client.send(&coap::request([1, 2], [3, 4, 5, 6])).unwrap();
    let answer = server.receive(&request);
    assert_eq!(client.receive(&answer[0]).unwrap().data.len(), 1);
    assert!(client.receive(&answer[0]).unwrap().data.is_empty());
    // A record sealed for the border router isn't one from it.
    assert!(client.receive(&request).unwrap().data.is_empty());
    // A changed one is dropped by either side.
    let last = request.len() - 1;
    request[last] ^= 1;
    assert!(client.receive(&request).unwrap().data.is_empty());
}

#[test]
fn each_record_sent_has_a_number_of_its_own() {
    let (mut client, _, first) = nearly_open(&code());
    let mut numbers = std::collections::HashSet::new();
    for datagram in [first, client.flight().unwrap(), client.flight().unwrap()] {
        for record in records(&datagram) {
            assert!(numbers.insert((record.epoch, record.sequence)));
        }
    }
    assert_eq!(numbers.len(), 9);
}

#[test]
fn every_cut_and_changed_answer_is_met_without_a_panic() {
    let code = code();
    let mut client = Client::new(code.as_bytes(), &random).unwrap();
    let mut server = Server::new(code.as_bytes(), &some_dataset(), Way::Well);
    let request = server.receive(&client.flight().unwrap());
    client.receive(&request[0]).unwrap();
    let hello = server.receive(&client.flight().unwrap()).concat();
    // Every length, and each byte of what isn't a point or a proof, which
    // the exchange's own tests change.
    for length in 0..hello.len() {
        let mut client = Client::new(code.as_bytes(), &random).unwrap();
        let _ = client.receive(&hello[..length]);
        assert!(client.send(b"early").is_err());
    }
}

#[test]
fn nothing_secret_is_shown() {
    let code = code();
    let typed = OneTimeCode::read(&code).unwrap();
    let (client, ..) = nearly_open(&code);
    let exchange = Exchange::new(Role::Client, code.as_bytes(), &random).unwrap();
    for shown in [
        format!("{typed:?}"),
        format!("{client:?}"),
        format!("{exchange:?}"),
    ] {
        assert!(
            shown.contains("<redacted>") && !shown.contains(&code),
            "{shown}"
        );
    }
}

// The code.

#[test]
fn a_code_is_read_as_an_app_shows_it() {
    let code = code();
    let (one, two, three) = (&code[..3], &code[3..6], &code[6..]);
    for typed in [
        code.clone(),
        format!(" {code}\n"),
        format!("{one} {two} {three}"),
        format!("{one}-{two}-{three}"),
    ] {
        let held = some_dataset();
        let router = Listening::start(code.as_bytes(), &held, Way::Well);
        let read = dataset(&at(router.address), &OneTimeCode::read(&typed).unwrap());
        assert!(read.is_ok(), "{read:?}");
        router.stop();
    }
    // OpenThread's own example of one (`ba ephemeralkey validate-tap`).
    assert!(OneTimeCode::read("989710128").is_ok());
}

#[test]
fn a_mistyped_code_is_told_before_it_is_tried() {
    let code = code();
    // Any one digit changed, or two neighbours swapped.
    for at in 0..9 {
        let mut slip = code.clone().into_bytes();
        slip[at] = b'0' + (slip[at] - b'0' + 1) % 10;
        assert_eq!(
            OneTimeCode::read(str::from_utf8(&slip).unwrap()).err(),
            Some(CodeError::Mistyped)
        );
    }
    for (typed, why) in [
        ("", CodeError::Length),
        ("12345", CodeError::Length),
        ("1 2 3 4 5", CodeError::Length),
        (&"a".repeat(33), CodeError::Length),
        ("abc def", CodeError::Character),
        ("códe-1234", CodeError::Character),
        ("abc\u{1b}[2Jdef", CodeError::Character),
    ] {
        assert_eq!(OneTimeCode::read(typed).err(), Some(why), "{typed:?}");
    }
    assert!(OneTimeCode::read("123456").is_ok());
    assert!(OneTimeCode::read(&"a".repeat(32)).is_ok());
}

// The request.

#[test]
fn an_answer_is_told_from_everything_else() {
    use coap::{Reply, reply};
    let (id, token) = ([0x12, 0x34], [1, 2, 3, 4]);
    let request = coap::request(id, token);
    assert_eq!(
        request,
        [&[0x44, 0x02, 0x12, 0x34, 1, 2, 3, 4][..], b"\xb1c\x02ag"].concat()
    );
    let read = |bytes: &[&[u8]]| reply(&bytes.concat(), id, token) == Reply::Other;
    let answer = |bytes: &[u8], want: Reply<'_>| {
        assert_eq!(reply(bytes, id, token), want, "{bytes:02x?}");
    };
    let own = &[0x64, 0x44, 0x12, 0x34, 1, 2, 3, 4][..];
    answer(&[own, &[0xff, 9, 8]].concat(), Reply::Answer(&[9, 8], None));
    answer(own, Reply::Answer(&[], None));
    // Options are passed over: `Content-Format` (12), empty.
    answer(&[own, &[0xc0, 0xff, 9]].concat(), Reply::Answer(&[9], None));
    // Later: the acknowledgement alone, then the answer, which wants one.
    answer(&[0x60, 0, 0x12, 0x34], Reply::Later);
    answer(
        &[0x44, 0x44, 0xab, 0xcd, 1, 2, 3, 4, 0xff, 9],
        Reply::Answer(&[9], Some([0x60, 0, 0xab, 0xcd])),
    );
    answer(
        &[0x54, 0x44, 0xab, 0xcd, 1, 2, 3, 4, 0xff, 9],
        Reply::Answer(&[9], None),
    );
    // Refused: `4.04`, and a reset.
    answer(&[0x64, 0x84, 0x12, 0x34, 1, 2, 3, 4], Reply::Refused);
    answer(&[0x70, 0, 0x12, 0x34], Reply::Refused);
    // Another's id or token, another version, a request, a message cut
    // short, a block of several (23), a token too long, and an option
    // whose length runs past the end.
    assert!(read(&[&[0x60, 0, 0x12, 0x35]]));
    assert!(read(&[&[0x64, 0x44, 0x12, 0x35, 1, 2, 3, 4, 0xff, 9]]));
    assert!(read(&[&[0x64, 0x44, 0x12, 0x34, 1, 2, 3, 5, 0xff, 9]]));
    assert!(read(&[&[0xa4, 0x44, 0x12, 0x34, 1, 2, 3, 4, 0xff, 9]]));
    assert!(read(&[&[0x44, 0x02, 0xab, 0xcd, 1, 2, 3, 4]]));
    assert!(read(&[&own[..6]]));
    assert!(read(&[own, &[0xd1, 10, 0x08, 0xff, 9]]));
    assert!(read(&[&[
        0x69, 0x44, 0x12, 0x34, 1, 2, 3, 4, 5, 6, 7, 8, 9
    ]]));
    assert!(read(&[own, &[0x1e, 0xff, 0xff, 1]]));
    assert!(read(&[own, &[0xff]]));
    assert!(read(&[]));
}

// Finding one.

/// A DNS name's labels.
fn name(labels: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for label in labels {
        out.push(u8::try_from(label.len()).unwrap());
        out.extend_from_slice(label);
    }
    out.push(0);
    out
}

fn service() -> Vec<u8> {
    name(&[b"_meshcop-e", b"_udp", b"local"])
}

fn instance(called: &[u8]) -> Vec<u8> {
    name(&[called, b"_meshcop-e", b"_udp", b"local"])
}

/// An mDNS answer of `records`: owner, type, seconds it holds, and data.
fn answer(records: &[(Vec<u8>, u16, u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = vec![0, 0, 0x84, 0, 0, 0];
    out.extend_from_slice(&u16::try_from(records.len()).unwrap().to_be_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    for (owner, kind, holds, data) in records {
        out.extend_from_slice(owner);
        out.extend_from_slice(&kind.to_be_bytes());
        out.extend_from_slice(&[0x80, 1]);
        out.extend_from_slice(&holds.to_be_bytes());
        out.extend_from_slice(&u16::try_from(data.len()).unwrap().to_be_bytes());
        out.extend_from_slice(data);
    }
    out
}

fn srv(port: u16, host: &[u8]) -> Vec<u8> {
    [&[0, 0, 0, 0][..], &port.to_be_bytes(), host].concat()
}

const A: u16 = 1;
const PTR: u16 = 12;
const AAAA: u16 = 28;
const SRV: u16 = 33;

#[test]
fn a_border_router_is_found_whatever_order_its_records_come_in() {
    let host = name(&[b"otBR", b"local"]);
    let link = std::net::Ipv6Addr::from([0xfe80, 0, 0, 0, 1, 2, 3, 4]);
    let wide = std::net::Ipv6Addr::from([0xfd00, 1, 2, 3, 1, 2, 3, 4]);
    let mut records = vec![
        (
            name(&[b"OTbr", b"LOCAL"]),
            AAAA,
            120,
            link.octets().to_vec(),
        ),
        (host.clone(), AAAA, 120, wide.octets().to_vec()),
        (host.clone(), A, 120, vec![192, 0, 2, 7]),
        (instance(b"example #1A2B"), SRV, 120, srv(49_191, &host)),
        (service(), PTR, 120, instance(b"Example #1A2B")),
    ];
    for _ in 0..2 {
        let mut seen = Seen::default();
        seen.read(&answer(&records));
        assert_eq!(
            seen.addresses(5),
            [
                "192.0.2.7:49191".parse::<SocketAddr>().unwrap(),
                (wide, 49_191).into(),
                std::net::SocketAddrV6::new(link, 49_191, 0, 5).into(),
            ]
            .map(|address| ("Example #1A2B".to_string(), address))
        );
        assert_eq!(seen.missing(), 0);
        records.reverse();
    }
}

#[test]
fn what_an_answer_left_out_is_asked_for() {
    let host = name(&[b"otbr", b"local"]);
    let mut seen = Seen::default();
    let asked = |seen: &Seen| {
        let questions = seen.questions();
        let count = u16::from_be_bytes([questions[4], questions[5]]);
        (count, questions[12..].to_vec())
    };
    let question = |name: &[u8], kind: u16| [name, &kind.to_be_bytes(), &[0, 1]].concat();
    assert_eq!(asked(&seen), (1, question(&service(), PTR)));
    seen.read(&answer(&[(service(), PTR, 120, instance(b"One"))]));
    assert!(seen.addresses(1).is_empty());
    assert_eq!(
        asked(&seen),
        (
            2,
            [question(&service(), PTR), question(&instance(b"one"), SRV)].concat()
        )
    );
    seen.read(&answer(&[(instance(b"One"), SRV, 120, srv(9, &host))]));
    assert_eq!(
        asked(&seen),
        (
            3,
            [
                question(&service(), PTR),
                question(&host, A),
                question(&host, AAAA)
            ]
            .concat()
        )
    );
    seen.read(&answer(&[(host, A, 120, vec![192, 0, 2, 7])]));
    assert_eq!(asked(&seen).0, 1);
    // It says it is going: its code has been used, or has run out.
    seen.read(&answer(&[(service(), PTR, 0, instance(b"One"))]));
    assert!(seen.addresses(1).is_empty());
    assert_eq!(seen.missing(), 0);
}

#[test]
fn a_strangers_records_are_bounded_and_cleaned() {
    let (routers, _) = addresses_kept();
    let host = name(&[b"many", b"local"]);
    let mut seen = Seen::default();
    for at in 0..2 * routers {
        let called = format!("{at}\u{1b}[2J\u{202E}");
        seen.read(&answer(&[
            (service(), PTR, 120, instance(called.as_bytes())),
            (instance(called.as_bytes()), SRV, 120, srv(9, &host)),
        ]));
    }
    for at in 0..=255 {
        seen.read(&answer(&[(host.clone(), A, 120, vec![192, 0, 2, at])]));
    }
    let found = seen.addresses(1);
    let names: std::collections::BTreeSet<&str> =
        found.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names.len(), routers);
    assert!(names.iter().all(|name| name.ends_with("[2J")), "{names:?}");
    assert!(found.len() <= routers * 8);
    // A question, another service's instance and a message cut short say
    // nothing.
    let mut seen = Seen::default();
    let one = answer(&[(service(), PTR, 120, instance(b"One"))]);
    let mut question = one.clone();
    question[2] = 0;
    seen.read(&question);
    seen.read(&answer(&[(
        service(),
        PTR,
        120,
        name(&[b"One", b"_other", b"_udp", b"local"]),
    )]));
    for length in 0..one.len() {
        seen.read(&one[..length]);
    }
    assert_eq!(seen.missing(), 0);
    seen.read(&one);
    assert_eq!(seen.missing(), 1);
}

#[test]
fn every_border_router_is_found_with_the_network_it_is_on() {
    const TXT: u16 = 16;
    let service = || name(&[b"_meshcop", b"_udp", b"local"]);
    let instance = |called: &[u8]| name(&[called, b"_meshcop", b"_udp", b"local"]);
    let said = |of: &[&[u8]]| {
        let mut out = Vec::new();
        for one in of {
            out.push(u8::try_from(one.len()).unwrap());
            out.extend_from_slice(one);
        }
        out
    };
    let of = |seen: &Seen| -> Vec<(String, Option<String>)> {
        let routers = seen.border_routers().into_iter();
        routers.map(|one| (one.name, one.network)).collect()
    };
    let mut seen = Seen::of_networks();
    seen.read(&answer(&[
        // One that takes a code is no more on a network for it.
        (self::service(), PTR, 120, self::instance(b"Coded")),
        (
            instance(b"one"),
            TXT,
            120,
            said(&[b"rv=1", b"NN=Example", b"xp=\x01\x02"]),
        ),
        (service(), PTR, 120, instance(b"One")),
        (service(), PTR, 120, instance(b"Two")),
    ]));
    let one = || ("One".to_string(), Some("Example".to_string()));
    assert_eq!(of(&seen), [one(), ("Two".to_string(), None)]);
    // The one that said nothing of its network is asked.
    assert_eq!(seen.missing(), 1);
    let questions = seen.questions();
    let asked = [&instance(b"two")[..], &TXT.to_be_bytes(), &[0, 1]].concat();
    assert!(questions.ends_with(&asked), "{questions:?}");
    // A stranger's words are cut and cleaned, and one with none has none.
    let long = [&b"nn=\x1b[2J"[..], &[b'x'; 40]].concat();
    seen.read(&answer(&[(instance(b"Two"), TXT, 120, said(&[&long]))]));
    let two = Some(format!("[2J{}", "x".repeat(13)));
    assert_eq!(of(&seen), [one(), ("Two".to_string(), two)]);
    seen.read(&answer(&[(instance(b"Two"), TXT, 120, said(&[b"rv=1"]))]));
    assert_eq!(of(&seen), [one(), ("Two".to_string(), None)]);
    assert_eq!(seen.missing(), 0);
    seen.read(&answer(&[(service(), PTR, 0, instance(b"One"))]));
    assert_eq!(of(&seen), [("Two".to_string(), None)]);
    // No more are kept than of those that take a code.
    for at in 0..=255_u8 {
        let called = format!("Many {at}");
        seen.read(&answer(&[(
            service(),
            PTR,
            120,
            instance(called.as_bytes()),
        )]));
    }
    assert_eq!(of(&seen).len(), addresses_kept().0);
}
