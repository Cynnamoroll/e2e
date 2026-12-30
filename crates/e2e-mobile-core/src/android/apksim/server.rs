//! This driver's own server, which runs inside the app as its instrumentation, as it does on a device that refuses
//! `app_process`. It says what accessibility says of the screen. The engine's own `dump-views` reads the views instead, which
//! have no place for what an app tells accessibility alone, such as the `testID` of React Native.

use super::socket::{connected, dial, ended, read_some, write_all};
use crate::android::protocol::{self, Arguments, Operation, Reader, Refusal, Reply, Tree};
use crate::android::tree::interpret;
use crate::call::Call;
use crate::types::{DriverErrorCode, DriverFailure, Outcome};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::Path;

/// The one connection the server takes. The app ends when it closes.
pub struct Server {
    stream: UnixStream,
    /// The part of the replies that arrived and was not used.
    inbox: Vec<u8>,
    requests: u32,
    /// The request whose call gave up on its reply. The server is at it still, and takes no other before it is done.
    unanswered: Option<u32>,
}

impl Server {
    /// `None` while nothing listens at the path.
    pub fn connect(path: &Path, call: &Call) -> Outcome<Option<Self>> {
        let Ok(stream) = dial(path) else { return Ok(None) };
        Ok(connected(&stream, call)?.ok().map(|()| Self { stream, inbox: Vec::new(), requests: 0, unanswered: None }))
    }

    /// Runs one operation, and answers with its bytes.
    pub fn request(&mut self, operation: Operation, arguments: &Arguments, call: &Call) -> Outcome<Vec<u8>> {
        self.attempt(operation, arguments, call)?.map_err(|(_, failure)| failure)
    }

    /// Runs one operation, and keeps a refusal of the server apart from a failure to reach it.
    pub fn attempt(&mut self, operation: Operation, arguments: &Arguments, call: &Call) -> Outcome<Result<Vec<u8>, (Refusal, DriverFailure)>> {
        if let Some(id) = self.unanswered {
            self.receive(id, call)?;
            self.unanswered = None;
        }
        self.requests = self.requests.wrapping_add(1);
        let id = self.requests;
        let reads = matches!(operation, Operation::Hello | Operation::Tree | Operation::Keyboard);
        let request = protocol::request(id, operation, arguments);
        let mut unsent = request.as_slice();
        if let Err(failure) = write_all(&mut self.stream, &mut unsent, call) {
            if unsent.len() == request.len() {
                return Err(failure);
            }
            // The server would read the next request as the rest of this one. It ends the app when its connection closes.
            let _ = self.stream.shutdown(Shutdown::Both);
            return Err(failure.with_hint("the app got only a part of the request, so it was ended: open it again"));
        }
        let reply = self.receive(id, call).map_err(|failure| {
            if failure.code != DriverErrorCode::AppNotOpen {
                self.unanswered = Some(id);
            }
            // The server may have done what it was asked before the answer was lost.
            if reads { failure } else { failure.delivered() }
        })?;
        Ok(reply.outcome.map_err(|(refusal, message)| {
            let failure = DriverFailure::new(refusal.code(), format!("{}: {message}", call.label()));
            (refusal, if reply.delivered { failure.delivered() } else { failure })
        }))
    }

    fn receive(&mut self, id: u32, call: &Call) -> Outcome<Reply> {
        loop {
            while let Some((reply, length)) = protocol::reply(&self.inbox)? {
                self.inbox.drain(..length);
                if reply.id == id {
                    return Ok(reply);
                }
            }
            if read_some(&mut self.stream, &mut self.inbox, call)? == 0 {
                return Err(ended(call));
            }
        }
    }

    /// Waits until the server serves, which it does once the app has done starting.
    pub fn greet(&mut self, call: &Call) -> Outcome<()> {
        let answer = self.request(Operation::Hello, &Arguments::default(), call)?;
        Reader::new(&answer).hello().map(drop)
    }

    pub fn tree(&mut self, call: &Call) -> Outcome<Tree> {
        /// The server can stop at a depth, or after some children of a node.
        const NO_LIMIT: i32 = -1;
        let answer = self.request(Operation::Tree, &Arguments::default().int(NO_LIMIT).int(NO_LIMIT).flag(false), call)?;
        Reader::new(&answer).tree().map(interpret)
    }
}
