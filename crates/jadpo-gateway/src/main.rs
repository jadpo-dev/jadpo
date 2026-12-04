//! `jadpo-gateway --through <way out> <container>=<host>[,<host>...] ...`
//! runs the gateway, and `jadpo-gateway --from <gateway> <container>=...`
//! its way out (see the library), as the image in `deploy/gateway/` runs
//! them. The gateway answers DNS on port 53 and takes TCP 80 and 443; the
//! way out takes the gateway's connections on port 8080. Each listens on
//! every address its container has and stops only when the container
//! does.

use std::net::{Ipv4Addr, TcpListener, UdpSocket};
use std::process::ExitCode;
use std::sync::Arc;

use jadpo_gateway::grants::Grants;
use jadpo_gateway::{Gateway, System, Through, WAY_OUT_PORT};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (role, other, rest) = match args.as_slice() {
        [flag, other, rest @ ..] if flag == "--through" || flag == "--from" => {
            (flag.as_str(), other.clone(), rest)
        }
        _ => {
            eprintln!(
                "jadpo-gateway: start it with `--through <way out's container>` or `--from <gateway's container>`, then `<container>=<host>[,<host>...]` for each service"
            );
            return ExitCode::from(2);
        }
    };
    let grants = match Grants::parse(rest) {
        Ok(grants) => grants,
        Err(message) => {
            eprintln!("jadpo-gateway: {message}");
            return ExitCode::from(2);
        }
    };
    let hosts: Vec<&str> = grants.hosts().into_iter().collect();
    eprintln!(
        "jadpo-gateway: {} {} for {} service{}",
        if role == "--through" {
            "passing"
        } else {
            "the way out to"
        },
        hosts.join(", "),
        grants.services(),
        if grants.services() == 1 { "" } else { "s" }
    );
    let say = Box::new(|line: &str| eprintln!("jadpo-gateway: {line}"));
    if role == "--from" {
        let gateway = Gateway::new(grants, Box::new(System), Box::new(System), say);
        return match TcpListener::bind((Ipv4Addr::UNSPECIFIED, WAY_OUT_PORT)) {
            Ok(listener) => {
                gateway.way_out(&listener, &other);
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("jadpo-gateway: it can't listen on port {WAY_OUT_PORT}: {error}");
                ExitCode::from(1)
            }
        };
    }
    let gateway = Gateway::new(
        grants,
        Box::new(System),
        Box::new(Through::container(&other)),
        say,
    );
    let bound = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 53)).and_then(|dns| {
        Ok((
            dns,
            TcpListener::bind((Ipv4Addr::UNSPECIFIED, 80))?,
            TcpListener::bind((Ipv4Addr::UNSPECIFIED, 443))?,
        ))
    });
    let (dns, http, https) = match bound {
        Ok(bound) => bound,
        Err(error) => {
            eprintln!("jadpo-gateway: it can't listen on ports 53, 80 and 443: {error}");
            return ExitCode::from(1);
        }
    };
    let mut threads = Vec::new();
    for (listener, port) in [(http, 80), (https, 443)] {
        let gateway = Arc::clone(&gateway);
        threads.push(std::thread::spawn(move || gateway.pass(&listener, port)));
    }
    gateway.answer_dns(&dns);
    for thread in threads {
        let _ = thread.join();
    }
    ExitCode::SUCCESS
}
