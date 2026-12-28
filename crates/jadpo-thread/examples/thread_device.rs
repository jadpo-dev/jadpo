//! The Thread radio of a test's Matter device (chunk MT13), in a process of
//! its own, since OpenThread's state is one a process:
//!
//! ```text
//! thread_device <serial device>
//! ```
//!
//! Its input is the port of this machine the device's Matter is at, the
//! dataset of the network to join in hexadecimal, then a service to register
//! on each line, as jadpo-matter's `examples/virtual_device.rs` writes them.
//! It carries the device's messages until its input ends.

use std::io::BufRead as _;
use std::path::PathBuf;

use jadpo_thread::testing::{Service, Task, run};
use serde_json::Value;

fn main() {
    let device = PathBuf::from(std::env::args_os().nth(1).expect("the radio's device"));
    let next = || {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).expect("a line");
        line.trim().to_string()
    };
    let port = next().parse().expect("a port");
    let dataset = next();
    let dataset: Vec<u8> = (0..dataset.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&dataset[at..at + 2], 16).expect("hexadecimal"))
        .collect();
    let (send, tasks) = async_channel::unbounded();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let _ = send.send_blocking(Task::Register(service(&line).expect("a service")));
        }
        std::process::exit(0);
    });
    let why = run(&device, &dataset, port, &tasks, &|said| {
        eprintln!("thread_device: {said}");
    });
    eprintln!("thread_device: {why}");
    std::process::exit(1);
}

fn service(line: &str) -> Option<Service> {
    let read: Value = serde_json::from_str(line).ok()?;
    let texts = |of: &Value| -> Option<Vec<String>> {
        let all = of.as_array()?.iter();
        all.map(|text| Some(text.as_str()?.to_string())).collect()
    };
    let pairs = read["text"].as_array()?.iter().map(|pair| {
        let [key, value] = texts(pair)?.try_into().ok()?;
        Some((key, value))
    });
    Some(Service {
        instance: read["instance"].as_str()?.to_string(),
        kind: read["kind"].as_str()?.to_string(),
        subtypes: texts(&read["subtypes"])?,
        text: pairs.collect::<Option<_>>()?,
    })
}
