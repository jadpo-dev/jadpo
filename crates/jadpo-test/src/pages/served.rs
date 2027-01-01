//! The project's pages, served to one browser on this machine, with each of
//! the app's routes answering what a report says it did (chunk PG17).

use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use jadpo_interp::{Prepared, Program};
use jadpo_runtime::NoStore;
use jadpo_runtime::http::{Request, Response, StoodIn, Worker, serve_request};
use serde_json::Value;

use super::{Answer, Between, Replayed, Report, Step, what};
use crate::host::{Harness, Timer};

/// The most of one request that is read.
const MOST_REQUEST: usize = 2 * 1024 * 1024;

/// What the page is given for one thing it asks.
#[derive(Clone, Copy)]
enum Given {
    Answer(Option<usize>),
    Lost,
    /// It hadn't come when the page went wrong.
    Never,
}

/// The routes of the answer being drawn that haven't been called yet, and
/// those called that it has none of.
#[derive(Default)]
struct Left {
    routes: Vec<Value>,
    unanswered: Vec<String>,
}

/// Answers the browser until it is done with, and gives what it reported.
pub(super) fn serve(
    prepared: &Arc<Prepared>,
    listener: &TcpListener,
    report: &Report,
    between: &Between,
) -> Result<Replayed, String> {
    let runtime = jadpo_host_native::Runtime::new().map_err(|error| error.to_string())?;
    let program = Program::new(Arc::clone(prepared));
    let program = match crate::run::test_values(prepared) {
        Some(values) => program.with_config(&values),
        None => program,
    };
    let labels: Vec<String> = program
        .app()
        .table
        .routes
        .iter()
        .map(|route| route.label())
        .collect();
    let left: Rc<RefCell<Left>> = Rc::default();
    let opened = report.answers.first().cloned().flatten();
    let host = Harness::new(NoStore)
        .at(opened.as_ref().map_or(0, |answer| answer.at))
        .random_from(1);
    host.set_timer(300, Timer::Now);
    let host = {
        let left = Rc::clone(&left);
        host.standing_in(Box::new(move |route| {
            stands_in(&mut left.borrow_mut(), labels.get(route as usize)?)
        }))
    };
    let worker = Worker::default();
    let given = given(report);
    let answer = |request: &Request, with: Option<&Answer>| {
        if let Some(with) = with {
            host.set_now(with.at);
            left.borrow_mut().routes.clone_from(&with.routes);
        }
        let app = program.app();
        runtime.block_on(serve_request(&app, &program, &host, &worker, request))
    };

    listener
        .set_nonblocking(true)
        .map_err(|error| error.to_string())?;
    let mut reading: Vec<(TcpStream, Vec<u8>)> = Vec::new();
    // Asked for, and waiting until the report says it came.
    let mut waiting: Vec<(usize, TcpStream, Request)> = Vec::new();
    let mut order: VecDeque<usize> = given.order;
    let mut checks = given.checks;
    let mut last = 0;
    while !between.over.load(Ordering::SeqCst) {
        let mut idle = true;
        while let Ok((stream, _)) = listener.accept() {
            let _ = stream.set_nonblocking(true);
            reading.push((stream, Vec::new()));
            idle = false;
        }
        for (mut stream, mut held) in std::mem::take(&mut reading) {
            let request = match read(&mut stream, &mut held) {
                Reading::More => {
                    reading.push((stream, held));
                    continue;
                }
                Reading::Closed => continue,
                Reading::Whole(request) => request,
            };
            idle = false;
            let of_jadpo = request.path.starts_with("/_jadpo/");
            let socket = request
                .header("upgrade")
                .is_some_and(|to| to.eq_ignore_ascii_case("websocket"));
            // The page that is opened, and what its script asks for, which
            // says which open page it is from.
            let page = !of_jadpo && !socket && request.path != "/favicon.ico";
            if socket {
                // Each update it told the page of is a step of its own.
                write(
                    stream,
                    &Response {
                        status: 404,
                        ..Response::default()
                    },
                );
            } else if page && request.header("jadpo-check").is_some() {
                // One the report says nothing of is told nothing.
                let at = checks.pop_front().flatten();
                match at.and_then(|at| report.answers.get(at)?.as_ref()) {
                    Some(with) => write(stream, &answer(&request, Some(with))),
                    None => drop(stream),
                }
                between.checked.fetch_add(1, Ordering::SeqCst);
            } else if page && request.header("jadpo-seen").is_some() {
                let number = between.asked.fetch_add(1, Ordering::SeqCst);
                waiting.push((number, stream, *request));
            } else {
                let with = opened.as_ref().filter(|_| page);
                write(stream, &answer(&request, with));
                if request.path == "/_jadpo/report" {
                    between.reported.store(true, Ordering::SeqCst);
                }
            }
        }
        // One at a time, in the order they came, as far as the browser is.
        while between.answered.load(Ordering::SeqCst) < between.allowed.load(Ordering::SeqCst) {
            let next = order.front().copied();
            let ready = next.and_then(|next| waiting.iter().position(|(at, ..)| *at == next));
            let Some(ready) = ready else { break };
            order.pop_front();
            let (number, stream, request) = waiting.swap_remove(ready);
            idle = false;
            match given.each.get(number).copied().unwrap_or(Given::Never) {
                Given::Answer(at) => {
                    let at = at.filter(|at| report.answers.get(*at).is_some_and(Option::is_some));
                    last = at.unwrap_or(last);
                    let with = report.answers.get(last).and_then(Option::as_ref);
                    write(stream, &answer(&request, with));
                }
                Given::Lost | Given::Never => drop(stream),
            }
            between.answered.fetch_add(1, Ordering::SeqCst);
        }
        if idle {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    let faults = host
        .logged()
        .iter()
        .filter(|event| event["event"] == jadpo_runtime::recording::EVENT)
        .filter(|event| event.get("browser").is_some())
        .filter_map(|event| {
            Some((
                event["fingerprint"].as_str()?.to_string(),
                what(&event["page"]),
            ))
        })
        .collect();
    Ok(Replayed {
        faults,
        stopped: None,
        unanswered: left.take().unanswered,
    })
}

/// What `route` answered in `left`, the first of its answers there is.
fn stands_in(left: &mut Left, route: &str) -> Option<StoodIn> {
    let Some(at) = left.routes.iter().position(|held| held["route"] == route) else {
        if !left.unanswered.iter().any(|held| held == route) {
            left.unanswered.push(route.to_string());
        }
        return Some(StoodIn {
            status: 503,
            code: Some("unavailable".to_string()),
            body: b"{\"error\":{\"code\":\"unavailable\"}}".to_vec(),
            people: Vec::new(),
        });
    };
    let held = left.routes.remove(at);
    let status = held["status"].as_u64().and_then(|s| u16::try_from(s).ok());
    Some(StoodIn {
        status: status.filter(|s| (200..600).contains(s)).unwrap_or(503),
        code: held["code"].as_str().map(str::to_string),
        body: match &held["answer"] {
            Value::Null => Vec::new(),
            body => body.to_string().into_bytes(),
        },
        people: held["people"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|at| u32::try_from(at.as_u64()?).ok())
            .collect(),
    })
}

/// What each thing the page asks is given, by its place among them, and the
/// order they came in.
struct Order {
    each: Vec<Given>,
    order: VecDeque<usize>,
    /// The answer each check had, in order; `None` for one that never came.
    checks: VecDeque<Option<usize>>,
}

fn given(report: &Report) -> Order {
    let mut numbers = Vec::new();
    let mut each = Vec::new();
    let mut order = VecDeque::new();
    let mut checks: Vec<(u64, Option<usize>)> = Vec::new();
    for step in &report.steps {
        let (ask, given) = match step {
            Step::Asked(ask, how) => {
                if *how == "check" {
                    checks.push((*ask, None));
                } else {
                    numbers.push(*ask);
                    each.push(Given::Never);
                }
                continue;
            }
            Step::Arrived(ask, answer) => (ask, Given::Answer(*answer)),
            Step::Lost(ask) => (ask, Given::Lost),
            _ => continue,
        };
        if let Some((_, held)) = checks.iter_mut().find(|(held, _)| held == ask) {
            if let Given::Answer(answer) = given {
                *held = answer;
            }
            continue;
        }
        if let Some(at) = numbers.iter().position(|held| held == ask)
            && let Some(held) = each.get_mut(at)
        {
            *held = given;
            order.push_back(at);
        }
    }
    let checks = checks.into_iter().map(|(_, answer)| answer).collect();
    Order {
        each,
        order,
        checks,
    }
}

pub(super) enum Reading {
    More,
    Closed,
    Whole(Box<Request>),
}

/// Reads what has come of a request.
pub(super) fn read(stream: &mut TcpStream, held: &mut Vec<u8>) -> Reading {
    let mut bytes = [0u8; 16 * 1024];
    loop {
        match stream.read(&mut bytes) {
            Ok(0) => return Reading::Closed,
            Ok(count) => held.extend_from_slice(bytes.get(..count).unwrap_or_default()),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
            Err(_) => return Reading::Closed,
        }
        if held.len() > MOST_REQUEST {
            return Reading::Closed;
        }
    }
    let Some(end) = held.windows(4).position(|four| four == b"\r\n\r\n") else {
        return Reading::More;
    };
    let head = String::from_utf8_lossy(held.get(..end).unwrap_or_default()).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let (Some(method), Some(target)) = (first.next(), first.next()) else {
        return Reading::Closed;
    };
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_string()))
        .collect();
    let length = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .and_then(|(_, value)| value.parse::<usize>().ok())
        .unwrap_or(0);
    let body = held.get(end + 4..).unwrap_or_default();
    if body.len() < length {
        return Reading::More;
    }
    let (path, query) = target
        .split_once('?')
        .map_or((target, None), |(path, query)| (path, Some(query)));
    Reading::Whole(Box::new(Request {
        method: method.to_string(),
        path: path.to_string(),
        query: query.map(str::to_string),
        headers,
        body: body.get(..length).unwrap_or_default().to_vec(),
        address: Some("127.0.0.1".into()),
        ..Request::default()
    }))
}

pub(super) fn write(mut stream: TcpStream, response: &Response) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut head = format!("HTTP/1.1 {} -\r\n", response.status);
    for (name, value) in &response.headers {
        let own = ["content-length", "connection", "strict-transport-security"];
        if !own.iter().any(|held| name.eq_ignore_ascii_case(held)) {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
    }
    head.push_str(&format!(
        "content-length: {}\r\nconnection: close\r\n\r\n",
        response.body.len()
    ));
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&response.body);
    let _ = stream.flush();
}
