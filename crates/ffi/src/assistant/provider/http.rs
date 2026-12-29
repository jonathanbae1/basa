//! One HTTP request that can be stopped while it waits for the server or reads its reply.
//!
//! The request runs on a thread of its own and hands the reply over as it arrives, so what is made of it happens on the
//! caller's thread. Stopping shuts the connection down, which ends a blocked read or write at once. A connection that is
//! still being made cannot be interrupted; it ends by its own time limit and then fails before anything is sent.

use std::io::{ErrorKind, Read};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How much of one reply is read. No answer comes near it.
const BODY_LIMIT: usize = 16 << 20;
/// How long a stopped request is waited for before it is left to end by itself.
const END_LIMIT: Duration = Duration::from_millis(500);

pub(super) struct Request {
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    /// A request with a body is a POST, one without a GET.
    pub body: Option<String>,
}

/// Why there is no whole reply.
pub(super) enum Broken<E> {
    Stopped,
    /// No reply came.
    Unreached(ureq::Error),
    /// The connection ended in the middle of the reply.
    Cut,
    /// The reply did not end within the time the agent allows.
    Late,
    TooLong,
    /// The reader of the reply gave up.
    Refused(E),
}

enum Part {
    Status(u16),
    Bytes(Vec<u8>),
    End,
    Unreached(ureq::Error),
    Cut,
    Late,
}

fn work(agent: &ureq::Agent, request: Request, out: &SyncSender<Part>) {
    let reply = if let Some(body) = request.body {
        let mut post = agent.post(&request.url);
        for (name, value) in request.headers {
            post = post.header(name, value);
        }
        post.send(body.as_bytes())
    } else {
        let mut get = agent.get(&request.url);
        for (name, value) in request.headers {
            get = get.header(name, value);
        }
        get.call()
    };
    // a send fails only when nobody waits for the reply any more
    let reply = match reply {
        Ok(reply) => reply,
        Err(error) => {
            let _ = out.send(Part::Unreached(error));
            return;
        }
    };
    if out.send(Part::Status(reply.status().as_u16())).is_err() {
        return;
    }
    let mut body = reply.into_body().into_reader();
    let mut buffer = [0; 16 << 10];
    let last = loop {
        match body.read(&mut buffer) {
            Ok(0) => break Part::End,
            Ok(read) => {
                if out.send(Part::Bytes(buffer[..read].to_vec())).is_err() {
                    return;
                }
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => {
                let cause = error
                    .get_ref()
                    .and_then(|cause| cause.downcast_ref::<ureq::Error>());
                break if matches!(cause, Some(ureq::Error::Timeout(_))) {
                    Part::Late
                } else {
                    Part::Cut
                };
            }
        }
    };
    let _ = out.send(last);
}

/// The thread of a request. Dropping this ends the request.
struct Running {
    agent: Option<ureq::Agent>,
    parts: Option<Receiver<Part>>,
    thread: Option<JoinHandle<()>>,
}

impl Running {
    fn start(agent: ureq::Agent, request: Request) -> Running {
        let (send, parts) = mpsc::sync_channel(32);
        let worker = agent.clone();
        Running {
            agent: Some(agent),
            parts: Some(parts),
            thread: Some(std::thread::spawn(move || work(&worker, request, &send))),
        }
    }

    /// Shuts the connection down and waits for the thread. False when it is still connecting and was left to end by
    /// itself, which it does without sending anything.
    fn end(&mut self) -> bool {
        // first nobody waits, so the thread is not held up handing over what it has
        self.parts = None;
        if let Some(agent) = self.agent.take() {
            agent.shutdown();
        }
        let Some(thread) = self.thread.take() else {
            return true;
        };
        let start = Instant::now();
        while !thread.is_finished() && start.elapsed() < END_LIMIT {
            std::thread::sleep(Duration::from_millis(5));
        }
        thread.is_finished() && thread.join().is_ok()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.end();
    }
}

/// Sends `request` and gives each piece of the reply to `read`, with its status. `agent` serves this request only, as
/// stopping shuts it down. `stop` is asked several times a second.
pub(super) fn exchange<E>(
    agent: ureq::Agent,
    request: Request,
    stop: &dyn Fn() -> bool,
    mut read: impl FnMut(u16, &[u8]) -> Result<(), E>,
) -> Result<u16, Broken<E>> {
    if stop() {
        return Err(Broken::Stopped);
    }
    let running = Running::start(agent, request);
    let Some(parts) = &running.parts else {
        return Err(Broken::Cut);
    };
    let mut status = 0;
    let mut length = 0;
    loop {
        let part = parts.recv_timeout(Duration::from_millis(50));
        // a reply that came with the stop is not used
        if stop() {
            return Err(Broken::Stopped);
        }
        match part {
            Ok(Part::Status(code)) => status = code,
            Ok(Part::Bytes(bytes)) => {
                length += bytes.len();
                if length > BODY_LIMIT {
                    return Err(Broken::TooLong);
                }
                read(status, &bytes).map_err(Broken::Refused)?;
            }
            Ok(Part::End) => return Ok(status),
            Ok(Part::Unreached(error)) => return Err(Broken::Unreached(error)),
            Ok(Part::Cut) | Err(RecvTimeoutError::Disconnected) => return Err(Broken::Cut),
            Ok(Part::Late) => return Err(Broken::Late),
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn ending_a_request_leaves_no_thread_reading() {
        for reply in ["", "HTTP/1.1 200 OK\r\ncontent-length: 100\r\n\r\nhalf"] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/", listener.local_addr().unwrap());
            let request = Request {
                url,
                headers: Vec::new(),
                body: None,
            };
            let mut running = Running::start(ureq::agent(), request);
            let (mut stream, _) = listener.accept().unwrap();
            // the request is here, so the thread now waits for the reply
            let _ = stream.read(&mut [0; 1024]).unwrap();
            stream.write_all(reply.as_bytes()).unwrap();
            if !reply.is_empty() {
                let parts = running.parts.as_ref().unwrap();
                let wait = Duration::from_secs(5);
                assert!(matches!(parts.recv_timeout(wait), Ok(Part::Status(200))));
                assert!(matches!(parts.recv_timeout(wait), Ok(Part::Bytes(_))));
            }
            assert!(running.end(), "{reply:?}");
        }
    }
}
