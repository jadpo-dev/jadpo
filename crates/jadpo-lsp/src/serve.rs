//! The server's loop. Messages are answered in the order they come on this
//! thread, and the project is checked on another once every message that
//! has come is read. An edit stops the check that is running, since its
//! answer would be out of date, and the next one starts from what it had
//! worked out.
//!
//! A hover or a definition reads the graph, so one that comes while the
//! check is building it waits for that part and not for the rest; a rename
//! checks the project here first, sharing what the other thread works out.
//! The few requests that need every error (a code action, a query's SQL, a
//! typed hole's hover) wait for the check instead ([`Server::waits`]). One
//! still waiting when the project is edited is answered `ContentModified`,
//! as the protocol has it, and the editor asks again. However the loop
//! ends, a bug of Jadpo's own included, every request is answered first.

use std::panic::AssertUnwindSafe;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use lsp_server::{Connection, ErrorCode, Message, Request, RequestId, Response};
use lsp_types::notification::{Cancel, Exit, Notification as _};
use lsp_types::request::{Request as _, Shutdown};

use crate::checking::Checked;
use crate::server::Server;

/// The stack a check runs on: the main thread's on the platforms Jadpo
/// builds for, and as much again.
const STACK_BYTES: usize = 16 * 1024 * 1024;

/// How long the editor has to say `exit` after `shutdown`.
const EXIT: Duration = Duration::from_secs(30);

/// What the loop waits for.
enum Event {
    Message(Message),
    /// The editor has gone.
    Closed,
    /// The check that was running ended: with what it found, stopped by an
    /// edit, or with a panic, which is the server's own.
    Checked(std::thread::Result<Option<Checked>>),
}

/// Serves one editor over `connection` until it asks to exit.
pub fn serve(connection: &Connection, cwd: &Path) -> Result<(), String> {
    let (id, params) = connection
        .initialize_start()
        .map_err(|error| error.to_string())?;
    let params: lsp_types::InitializeParams =
        serde_json::from_value(params).map_err(|error| error.to_string())?;
    let (server, result) = Server::initialize(&params, cwd);
    let result = serde_json::to_value(result).map_err(|error| error.to_string())?;
    // Waits for the editor's `initialized`.
    connection
        .initialize_finish(id, result)
        .map_err(|error| error.to_string())?;
    let (events, queue) = channel();
    let reading = events.clone();
    let messages = connection.receiver.clone();
    std::thread::Builder::new()
        .name("jadpo-lsp-messages".into())
        .spawn(move || {
            for message in messages {
                if reading.send(Event::Message(message)).is_err() {
                    return;
                }
            }
            let _ = reading.send(Event::Closed);
        })
        .map_err(|error| error.to_string())?;
    Loop::new(connection, server, events).serve(&queue)
}

struct Loop<'a> {
    connection: &'a Connection,
    server: Server,
    /// Where a check says how it ended.
    events: Sender<Event>,
    /// The check running now.
    checking: Option<JoinHandle<()>>,
    /// The requests waiting for a check.
    waiting: Vec<Request>,
    /// The request being answered now.
    answering: Option<RequestId>,
}

impl<'a> Loop<'a> {
    fn new(connection: &'a Connection, server: Server, events: Sender<Event>) -> Loop<'a> {
        Loop {
            connection,
            server,
            events,
            checking: None,
            waiting: Vec::new(),
            answering: None,
        }
    }

    /// Runs until the editor asks to exit or goes. A panic, in a check or
    /// here, ends the server as it always has, once what the editor still
    /// waits for is answered.
    fn serve(mut self, queue: &Receiver<Event>) -> Result<(), String> {
        let ended = std::panic::catch_unwind(AssertUnwindSafe(|| self.run(queue)));
        if ended.is_err() {
            let _ = self.refuse(ErrorCode::InternalError, "jadpo lsp hit a bug of its own");
        }
        self.stop();
        ended.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    }

    fn run(&mut self, queue: &Receiver<Event>) -> Result<(), String> {
        self.send(self.server.started())?;
        loop {
            // Check once every message that has come is read, not after
            // each key.
            let event = match queue.try_recv() {
                Ok(event) => event,
                Err(TryRecvError::Empty) => {
                    self.check()?;
                    match queue.recv() {
                        Ok(event) => event,
                        Err(_) => return Ok(()),
                    }
                }
                Err(TryRecvError::Disconnected) => return Ok(()),
            };
            match event {
                Event::Closed => return Ok(()),
                Event::Checked(ended) => self.checked(ended)?,
                Event::Message(Message::Request(request)) if request.method == Shutdown::METHOD => {
                    self.refuse(ErrorCode::RequestCanceled, "jadpo lsp is stopping")?;
                    self.send(vec![Message::Response(Response::new_ok(request.id, ()))])?;
                    return exited(queue);
                }
                Event::Message(Message::Request(request)) if self.server.waits(&request) => {
                    self.waiting.push(request);
                    // One is running or due, and if neither, is now.
                    self.server.dirty |= self.checking.is_none();
                }
                Event::Message(Message::Notification(cancel))
                    if cancel.method == Cancel::METHOD =>
                {
                    self.cancel(&cancel.params["id"])?;
                }
                Event::Message(message) => {
                    let version = self.server.version;
                    self.handle(message)?;
                    if self.server.version != version {
                        self.refuse(
                            ErrorCode::ContentModified,
                            "the project was edited before this was answered",
                        )?;
                    }
                }
            }
        }
    }

    /// Starts the check the project needs, unless one is running, whose
    /// end starts it.
    fn check(&mut self) -> Result<(), String> {
        if self.checking.is_some() {
            return Ok(());
        }
        let Some(check) = self.server.next_check() else {
            return Ok(());
        };
        let events = self.events.clone();
        let thread = std::thread::Builder::new()
            .name("jadpo-lsp-check".into())
            .stack_size(STACK_BYTES)
            .spawn(move || {
                let ended = std::panic::catch_unwind(AssertUnwindSafe(|| check.run()));
                let _ = events.send(Event::Checked(ended));
            })
            .map_err(|error| error.to_string())?;
        self.checking = Some(thread);
        Ok(())
    }

    /// Takes the end of the check that was running.
    fn checked(&mut self, ended: std::thread::Result<Option<Checked>>) -> Result<(), String> {
        self.checking = None;
        let found = match ended {
            Ok(found) => found,
            // As it would have ended on this thread.
            Err(panic) => std::panic::resume_unwind(panic),
        };
        match found.filter(|checked| checked.version == self.server.version) {
            Some(checked) => {
                let messages = self.server.publish(checked);
                self.send(messages)?;
                while !self.waiting.is_empty() {
                    let request = self.waiting.remove(0);
                    self.handle(Message::Request(request))?;
                }
            }
            // Stopped, or of a version edited since.
            None => self.server.dirty = true,
        }
        Ok(())
    }

    /// Handles one message and sends what it gives.
    fn handle(&mut self, message: Message) -> Result<(), String> {
        if let Message::Request(request) = &message {
            self.answering = Some(request.id.clone());
        }
        let answers = self.server.handle(message);
        self.answering = None;
        self.send(answers)
    }

    /// Answers every request not yet answered with why it won't be.
    fn refuse(&mut self, code: ErrorCode, why: &str) -> Result<(), String> {
        let refused = (self.answering.take().into_iter())
            .chain(self.waiting.drain(..).map(|request| request.id))
            .map(|id| refusal(id, code, why))
            .collect();
        self.send(refused)
    }

    /// The editor no longer wants the request `id`, if it is waiting.
    fn cancel(&mut self, id: &serde_json::Value) -> Result<(), String> {
        let Ok(id) = serde_json::from_value::<RequestId>(id.clone()) else {
            return Ok(());
        };
        let Some(at) = self.waiting.iter().position(|request| request.id == id) else {
            return Ok(());
        };
        let request = self.waiting.remove(at);
        self.send(vec![refusal(
            request.id,
            ErrorCode::RequestCanceled,
            "the editor cancelled this",
        )])
    }

    fn send(&self, messages: Vec<Message>) -> Result<(), String> {
        for message in messages {
            self.connection
                .sender
                .send(message)
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    /// Stops the check that is running and waits for its thread.
    fn stop(&mut self) {
        if let Some(thread) = self.checking.take() {
            if let Some(loaded) = self.server.loaded_mut() {
                loaded.stop_snapshots();
            }
            let _ = thread.join();
        }
    }
}

fn refusal(id: RequestId, code: ErrorCode, why: &str) -> Message {
    Message::Response(Response::new_err(id, code as i32, why.to_string()))
}

/// Waits for `exit`, the one message the protocol allows after `shutdown`.
fn exited(queue: &Receiver<Event>) -> Result<(), String> {
    let until = std::time::Instant::now() + EXIT;
    loop {
        let left = until.saturating_duration_since(std::time::Instant::now());
        match queue.recv_timeout(left) {
            Ok(Event::Checked(_)) => {}
            Ok(Event::Message(Message::Notification(exit))) if exit.method == Exit::METHOD => {
                return Ok(());
            }
            Ok(Event::Message(message)) => {
                return Err(format!("unexpected message during shutdown: {message:?}"));
            }
            Ok(Event::Closed) => {
                return Err("the editor went without saying `exit`".to_string());
            }
            Err(_) => return Err("timed out waiting for exit notification".to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Encoding;

    /// The answers in what the server sent, each a request's id and its
    /// error's code.
    fn answers(editor: &Connection) -> Vec<(RequestId, Option<i32>)> {
        editor
            .receiver
            .try_iter()
            .filter_map(|message| match message {
                Message::Response(response) => Some((
                    response.id,
                    response.response_result.err().map(|error| error.code),
                )),
                _ => None,
            })
            .collect()
    }

    fn actions(id: i32) -> Event {
        Event::Message(Message::Request(Request::new(
            RequestId::from(id),
            "textDocument/codeAction".to_string(),
            serde_json::json!({
                "textDocument": { "uri": "file:///project/app.jadpo" },
                "range": {
                    "start": { "line": 0, "character": 0 },
                    "end": { "line": 0, "character": 0 },
                },
                "context": { "diagnostics": [] },
            }),
        )))
    }

    fn server() -> Server {
        let files = jadpo_db::FileSet::of([("app.jadpo", "application {}\n")]);
        let loaded = jadpo_db::load_files("/project".into(), &files);
        Server::new(Some(loaded), Encoding::Utf16)
    }

    /// Everything here is in the queue before the loop starts, so no check
    /// of its own starts first.
    #[test]
    fn requests_waiting_for_a_check_that_panics_are_answered() {
        let (connection, editor) = Connection::memory();
        let (events, queue) = channel();
        for event in [
            actions(1),
            actions(2),
            Event::Checked(Err(Box::new("a bug in a rule"))),
        ] {
            events.send(event).expect("queued");
        }
        let serving = Loop::new(&connection, server(), events);
        let ended = std::panic::catch_unwind(AssertUnwindSafe(|| serving.serve(&queue)));
        let panic = ended.expect_err("the server ends as the check did");
        assert_eq!(panic.downcast_ref(), Some(&"a bug in a rule"));
        let code = Some(ErrorCode::InternalError as i32);
        assert_eq!(
            answers(&editor),
            [(RequestId::from(1), code), (RequestId::from(2), code)]
        );
    }

    #[test]
    fn requests_waiting_at_shutdown_are_answered_before_it() {
        let (connection, editor) = Connection::memory();
        let (events, queue) = channel();
        let shutdown = Request::new(RequestId::from(2), "shutdown".to_string(), ());
        let exit = lsp_server::Notification::new("exit".to_string(), ());
        for event in [
            actions(1),
            Event::Message(Message::Request(shutdown)),
            Event::Message(Message::Notification(exit)),
        ] {
            events.send(event).expect("queued");
        }
        let ended = Loop::new(&connection, server(), events).serve(&queue);
        assert_eq!(ended, Ok(()));
        let cancelled = Some(ErrorCode::RequestCanceled as i32);
        assert_eq!(
            answers(&editor),
            [(RequestId::from(1), cancelled), (RequestId::from(2), None)]
        );
    }
}
