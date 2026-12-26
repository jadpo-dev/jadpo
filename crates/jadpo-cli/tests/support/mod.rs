//! Shared by the CLI's snapshot tests.

pub mod cli;
pub mod fake_engine;
pub mod fake_hooks;
pub mod fake_hq;
pub mod fake_product;
pub mod fake_provider;
pub mod fake_s3;
pub mod fake_smtp;
pub mod fake_sqs;
pub mod probes;
pub mod rust_dist;
pub mod socket;

/// A port nothing listens on, held for as long as the returned socket is
/// kept: bound but never told to listen, so a connection to it is refused
/// and no other process can be given the port meanwhile.
pub fn unlistened_port() -> (tokio::net::TcpSocket, u16) {
    let socket = tokio::net::TcpSocket::new_v4().expect("a socket");
    socket
        .bind("127.0.0.1:0".parse().expect("an address"))
        .expect("a port");
    let port = socket.local_addr().expect("its address").port();
    (socket, port)
}

/// A slow machine adds the run's duration to the footer (` in 0.1 s`);
/// snapshots compare the output without it. Rich output ends the footer
/// with a colour reset, so escape sequences after the time are kept and
/// looked past.
pub fn without_run_time(text: &str) -> String {
    text.split_inclusive('\n')
        .map(|line| {
            let (body, end) = line
                .strip_suffix('\n')
                .map_or((line, ""), |body| (body, "\n"));
            let (body, escapes) = trailing_escapes(body);
            match body.rsplit_once(" in ") {
                Some((before, time))
                    if time
                        .strip_suffix(" s")
                        .is_some_and(|secs| secs.parse::<f64>().is_ok()) =>
                {
                    format!("{before}{escapes}{end}")
                }
                _ => line.to_string(),
            }
        })
        .collect()
}

/// `text` without the SGR escape sequences (`\x1b[…m`) it ends with, and
/// those sequences.
fn trailing_escapes(text: &str) -> (&str, &str) {
    let mut body = text;
    while body.ends_with('m') {
        match body.rfind('\x1b') {
            Some(start)
                if body[start + 1..body.len() - 1]
                    .strip_prefix('[')
                    .is_some_and(|codes| codes.chars().all(|c| c.is_ascii_digit() || c == ';')) =>
            {
                body = &body[..start];
            }
            _ => break,
        }
    }
    (body, &text[body.len()..])
}

#[test]
fn the_run_time_goes_in_every_mode() {
    assert_eq!(
        without_run_time("tested: 2 passed, 2 pure tests in 0.1 s\n"),
        "tested: 2 passed, 2 pure tests\n"
    );
    assert_eq!(
        without_run_time("\x1b[2m · 2 pure tests in 12.3 s\x1b[0m\n"),
        "\x1b[2m · 2 pure tests\x1b[0m\n"
    );
    assert_eq!(without_run_time("kept in 3 boxes\n"), "kept in 3 boxes\n");
}
