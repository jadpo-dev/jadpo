//! The key a connection agrees with a server: the hybrid post-quantum
//! exchange, X25519MLKEM768, where the server offers it, and a classical
//! group where it doesn't. Each test's server is on this machine, with a
//! certificate the test makes, and the client is the configuration every
//! connection a deployable makes is secured with (`tls::trusting`, the
//! same as `tls::config` but for whom it trusts).

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use jadpo_host_native::tls;
use rustls::NamedGroup;
use rustls::crypto::SupportedKxGroup;
use rustls::crypto::aws_lc_rs::kx_group;

use crate::authority::Authority;

/// The group a handshake with a server offering only `groups` agrees on,
/// or the error it fails with.
fn agreed(groups: &[&'static dyn SupportedKxGroup]) -> Result<NamedGroup, String> {
    let authority = Authority::signing("tls.example.test");
    let server = authority.server_offering(groups);
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port on this machine");
    let port = listener.local_addr().expect("its address").port();
    let serving = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("a connection");
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let connection = rustls::ServerConnection::new(server).expect("a server connection");
        let mut tls = rustls::StreamOwned::new(connection, stream);
        let mut byte = [0u8; 1];
        if tls.read_exact(&mut byte).is_ok() {
            let _ = tls.write_all(&byte);
            let _ = tls.flush();
        }
    });
    let config = tls::trusting(&authority.root).expect("a configuration");
    let name = rustls::pki_types::ServerName::try_from("tls.example.test").expect("a name");
    let connection = rustls::ClientConnection::new(config, name).expect("a client connection");
    let stream = TcpStream::connect(("127.0.0.1", port)).expect("the server");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("a timeout");
    let mut tls = rustls::StreamOwned::new(connection, stream);
    let mut echoed = [0u8; 1];
    let outcome = tls
        .write_all(b"!")
        .and_then(|()| tls.read_exact(&mut echoed))
        .map_err(|error| error.to_string())
        .and_then(|()| {
            tls.conn
                .negotiated_key_exchange_group()
                .map(|group| group.name())
                .ok_or_else(|| "no group agreed".to_string())
        });
    drop(tls);
    let _ = serving.join();
    outcome
}

#[test]
fn a_server_offering_only_the_hybrid_exchange_agrees_it() {
    assert_eq!(
        agreed(&[kx_group::X25519MLKEM768]),
        Ok(NamedGroup::X25519MLKEM768)
    );
}

#[test]
fn a_server_offering_both_agrees_the_hybrid_exchange() {
    assert_eq!(
        agreed(&[
            kx_group::X25519,
            kx_group::SECP256R1,
            kx_group::X25519MLKEM768
        ]),
        Ok(NamedGroup::X25519MLKEM768)
    );
}

#[test]
fn a_server_without_it_falls_back_to_a_classical_group() {
    assert_eq!(agreed(&[kx_group::X25519]), Ok(NamedGroup::X25519));
    assert_eq!(agreed(&[kx_group::SECP256R1]), Ok(NamedGroup::secp256r1));
}
