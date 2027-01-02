//! The I/O workers own sockets only. Vault access and user decisions stay on the foreground.
// @see docs/specs/300-local-access/spec.md [FR-3]
// @see docs/specs/300-local-access/design.md [DES-WIRE]

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use oxidevault_access::protocol::{self, Code, Incoming, Reply, Request, ResultBody};
use oxidevault_access::transport::{LocalListener, awaiting_reply};

type Peers = Arc<Mutex<BTreeMap<u64, UnixStream>>>;
pub(super) type Delivery = (u64, Reply);

pub(super) struct Route {
    pub connection: u64,
    pub id: String,
    peer: UnixStream,
    tx: mpsc::SyncSender<Delivery>,
}

impl Route {
    /// Project confirmation has already been acknowledged; a readiness poll may be buffered.
    pub(super) fn peer_connected(&self) -> bool {
        oxidevault_access::transport::is_connected(&self.peer)
    }
    pub(super) fn connected(&self) -> bool {
        awaiting_reply(&self.peer)
    }
    pub(super) fn send(&self, generation: u64, result: Result<ResultBody, Code>) -> bool {
        let reply = match result {
            Ok(body) => Reply::success(&self.id, body),
            Err(code) => Reply::failure(&self.id, code),
        };
        reply.is_ok_and(|r| self.tx.try_send((generation, r)).is_ok())
    }
    // @see docs/specs/310-project-bindings/spec.md [FR-2]
    // @see docs/specs/310-project-bindings/design.md [DES-ADD]
    // @see docs/specs/320-approvals/spec.md [FR-5]
    // @see docs/specs/320-approvals/design.md [DES-LIMIT]
    /// Refuse with a code that states how long to wait, such as `declined`.
    pub(super) fn send_wait(&self, generation: u64, code: Code, retry_after_s: u32) -> bool {
        Reply::retry(&self.id, code, retry_after_s).is_ok_and(|r| self.tx.try_send((generation, r)).is_ok())
    }
}

pub(super) enum Message {
    Request(Route, Request),
    Closed(u64),
}

/// Connections served at once.
pub(super) const CONNECTIONS: usize = 16;
// @see docs/specs/300-local-access/spec.md [FR-3]
// @see docs/specs/300-local-access/design.md [DES-WIRE]
/// The most of them that one pairing may hold, so the others can still connect.
pub(super) const CONNECTIONS_EACH: usize = 4;

pub(super) struct Server {
    pub inbox: mpsc::Receiver<Message>,
    generation: Arc<RwLock<u64>>,
    peers: Peers,
    stop: Arc<std::sync::atomic::AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Server {
    pub(super) fn start(root: &Path) -> io::Result<Self> {
        use std::sync::atomic::{AtomicBool, Ordering};
        let listener = LocalListener::bind(root)?;
        listener.set_nonblocking(true)?;
        let (tx, inbox) = mpsc::sync_channel(32);
        let generation = Arc::new(RwLock::new(1));
        let stop = Arc::new(AtomicBool::new(false));
        let peers: Peers = Arc::default();
        let flag = stop.clone();
        let active = peers.clone();
        let gate = generation.clone();
        let worker = thread::Builder::new()
            .name("oxidevault-local-listener".into())
            .spawn(move || {
                let mut next_id = 0u64;
                while !flag.load(Ordering::Acquire) {
                    let stream = match listener.accept() {
                        Ok(s) => s,
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(10));
                            continue;
                        }
                        Err(_) => {
                            thread::sleep(Duration::from_millis(20));
                            continue;
                        }
                    };
                    let Some(id) = next_id.checked_add(1) else { break };
                    next_id = id;
                    let Ok(copy) = stream.try_clone() else { continue };
                    let Ok(mut slots) = active.lock() else { break };
                    if slots.len() >= CONNECTIONS {
                        continue;
                    }
                    slots.insert(id, copy);
                    drop(slots);
                    let replies = tx.clone();
                    let epochs = gate.clone();
                    let connected = active.clone();
                    let _ = thread::Builder::new()
                        .name("oxidevault-local-client".into())
                        .spawn(move || {
                            conversation(id, stream, &replies, &epochs);
                            if let Ok(mut map) = connected.lock() {
                                map.remove(&id);
                            }
                            let _ = replies.try_send(Message::Closed(id));
                        })
                        .inspect_err(|_| {
                            if let Ok(mut map) = active.lock() {
                                map.remove(&id);
                            }
                        });
                }
            })?;
        Ok(Self {
            inbox,
            generation,
            peers,
            stop,
            worker: Some(worker),
        })
    }

    /// Whether the worker of this connection is still running. Its end is also sent as
    /// [`Message::Closed`], but that message is dropped when the inbox is full.
    pub(super) fn serving(&self, connection: u64) -> bool {
        self.peers.lock().is_ok_and(|peers| peers.contains_key(&connection))
    }

    pub(super) fn generation(&self) -> Arc<RwLock<u64>> {
        self.generation.clone()
    }

    pub(super) fn epoch(&self) -> u64 {
        self.generation.read().map_or(0, |v| *v)
    }
    pub(super) fn invalidate(&self) {
        if let Ok(mut v) = self.generation.write() {
            *v = v.saturating_add(1);
        }
        if let Ok(peers) = self.peers.lock() {
            for socket in peers.values() {
                let _ = socket.shutdown(Shutdown::Both);
            }
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        self.invalidate();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// How long a new connection may take to deliver its first complete request. Every client
/// sends one as soon as it connects, so a connection that stays silent gives its slot back.
const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(5);
/// Maximum time for an authenticated client or an admitted pairing exchange to send a frame.
const IDLE_TIMEOUT: Duration = Duration::from_secs(125);

/// Reads that must all finish before one instant, however slowly the bytes arrive.
struct Until<'a> {
    stream: &'a UnixStream,
    end: Instant,
}

impl Read for Until<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.stream.set_read_timeout(Some(left))?;
        (&mut &*self.stream).read(buf)
    }
}

// @see docs/specs/300-local-access/spec.md [FR-3]
// @see docs/specs/300-local-access/design.md [DES-WIRE]
fn conversation(id: u64, mut stream: UnixStream, inbox: &mpsc::SyncSender<Message>, generation: &RwLock<u64>) {
    let _ = stream.set_write_timeout(Some(Duration::from_millis(200)));
    let mut seen = BTreeSet::new();
    let mut admitted = false;
    let enrollment_deadline = Instant::now() + FIRST_FRAME_TIMEOUT;
    while seen.len() < 128 {
        let deadline = if admitted {
            Instant::now() + IDLE_TIMEOUT
        } else {
            enrollment_deadline
        };
        let incoming = protocol::read_incoming(&mut Until {
            stream: &stream,
            end: deadline,
        });
        let request = match incoming {
            Ok(Incoming::Request(request)) => request,
            Ok(Incoming::UnsupportedVersion { id, version }) => {
                // Name the reason before closing, so an older client can ask for an update.
                let _ = protocol::write_unsupported_version(&mut stream, &id, version);
                break;
            }
            Err(_) => break,
        };
        if !seen.insert(request.id().to_owned()) {
            if let Ok(reply) = Reply::failure(request.id(), Code::Replay) {
                let _ = protocol::write_reply(&mut stream, &reply);
            }
            break;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let Ok(peer) = stream.try_clone() else { break };
        let route = Route {
            connection: id,
            id: request.id().into(),
            peer,
            tx,
        };
        let authenticates = matches!(request.operation(), protocol::Operation::Authenticate { .. });
        if inbox.try_send(Message::Request(route, request)).is_err() {
            break;
        }
        let wait = if admitted {
            IDLE_TIMEOUT
        } else {
            enrollment_deadline.saturating_duration_since(Instant::now())
        };
        let Ok((expected, reply)) = rx.recv_timeout(wait) else {
            break;
        };
        let Ok(current) = generation.read() else { break };
        if *current != expected || !awaiting_reply(&stream) || protocol::write_reply(&mut stream, &reply).is_err() {
            break;
        }
        // A pairing that already holds its share gives this slot back at once.
        if authenticates && matches!(reply.outcome(), protocol::Outcome::Failure(Code::Busy)) {
            break;
        }
        if !admitted {
            // `Session` is the version 4 answer to `authenticate`.
            admitted = matches!(
                reply.outcome(),
                protocol::Outcome::Success(
                    ResultBody::Authenticated | ResultBody::Session { .. } | ResultBody::PairCode { .. }
                )
            );
        }
    }
}

// Only the broker tests build routes this way, and they exist only where local access can be enabled.
#[cfg(test)]
#[cfg(all(target_os = "macos", target_arch = "aarch64", debug_assertions))]
impl Route {
    /// A route over a socket pair. Keep the returned client end open while the request is live.
    pub(super) fn for_test(connection: u64, id: &str) -> (Self, UnixStream, mpsc::Receiver<Delivery>) {
        let (client, peer) = UnixStream::pair().expect("socket pair");
        let (tx, replies) = mpsc::sync_channel(4);
        (
            Self {
                connection,
                id: id.into(),
                peer,
                tx,
            },
            client,
            replies,
        )
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    #[test]
    fn an_older_client_is_told_its_version_is_unsupported_and_reaches_no_handler() {
        let (mut client, broker) = UnixStream::pair().expect("socket pair");
        let (tx, inbox) = mpsc::sync_channel(1);
        let payload = br#"{"v":2,"id":"old-1","op":"check_bindings","project":"/synthetic/project"}"#;
        client
            .write_all(&u32::try_from(payload.len()).expect("short frame").to_le_bytes())
            .expect("prefix");
        client.write_all(payload).expect("request");
        conversation(7, broker, &tx, &RwLock::new(1));
        assert!(inbox.try_recv().is_err(), "the request must not be dispatched");
        let mut reply = Vec::new();
        client.read_to_end(&mut reply).expect("reply then close");
        assert_eq!(
            &reply[4..],
            br#"{"v":2,"id":"old-1","ok":false,"code":"unsupported_version"}"#
        );
    }

    #[test]
    fn a_first_request_that_does_not_arrive_in_time_ends_the_connection() {
        // Bytes that trickle in, each inside a per-read timeout, still meet one deadline.
        let (mut client, broker) = UnixStream::pair().expect("socket pair");
        let mut slow = Until {
            stream: &broker,
            end: Instant::now() + Duration::from_millis(150),
        };
        let started = Instant::now();
        let feeder = thread::spawn(move || {
            for _ in 0..40 {
                if client.write_all(&[0]).is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
        });
        let mut frame = [0u8; 64];
        let error = slow.read_exact(&mut frame).expect_err("deadline");
        assert!(matches!(
            error.kind(),
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
        ));
        assert!(started.elapsed() < Duration::from_millis(700));
        drop(broker);
        feeder.join().expect("feeder");

        // A silent connection is dropped after the first-frame time and dispatches nothing.
        let (client, broker) = UnixStream::pair().expect("socket pair");
        let (tx, inbox) = mpsc::sync_channel(1);
        let started = Instant::now();
        conversation(8, broker, &tx, &RwLock::new(1));
        let waited = started.elapsed();
        assert!(waited >= FIRST_FRAME_TIMEOUT && waited < FIRST_FRAME_TIMEOUT + Duration::from_secs(3));
        assert!(inbox.try_recv().is_err());
        drop(client);
    }

    #[test]
    fn an_unpaired_reply_is_still_subject_to_the_original_enrollment_deadline() {
        let (mut client, broker) = UnixStream::pair().expect("socket pair");
        let (tx, inbox) = mpsc::sync_channel(1);
        let worker = thread::spawn(move || conversation(9, broker, &tx, &RwLock::new(1)));
        let request = Request::new(
            "r1",
            protocol::Operation::PairBegin {
                pairing_use: None,
                role: protocol::Role::Terminal,
                label: None,
            },
        )
        .unwrap();
        protocol::write_request(&mut client, &request).unwrap();
        let Message::Request(route, _) = inbox.recv_timeout(FIRST_FRAME_TIMEOUT).unwrap() else {
            panic!("request")
        };
        assert!(route.send(1, Err(Code::Unpaired)));
        drop(route);
        client
            .set_read_timeout(Some(FIRST_FRAME_TIMEOUT + Duration::from_secs(2)))
            .unwrap();
        let mut reply = Vec::new();
        client.read_to_end(&mut reply).expect("refusal followed by EOF");
        assert!(matches!(
            protocol::read_reply(&mut reply.as_slice()).unwrap().outcome(),
            protocol::Outcome::Failure(Code::Unpaired)
        ));
        worker.join().unwrap();
    }

    // @see docs/specs/310-project-bindings/spec.md [FR-2]
    // @see docs/specs/310-project-bindings/design.md [DES-ADD]
    /// A `declined` refusal carries its wait. A code that states no wait is never sent
    /// through this path, so a client cannot receive a wait it does not expect.
    #[test]
    fn a_wait_is_sent_with_its_seconds() {
        let (_client, peer) = UnixStream::pair().expect("socket pair");
        let (tx, replies) = mpsc::sync_channel(2);
        let route = Route {
            connection: 1,
            id: "r1".into(),
            peer,
            tx,
        };
        assert!(route.send_wait(3, Code::Declined, 20));
        let (generation, reply) = replies.try_recv().expect("reply");
        assert_eq!((generation, reply.retry_after_s()), (3, Some(20)));
        assert!(matches!(reply.outcome(), protocol::Outcome::Failure(Code::Declined)));
        assert!(!route.send_wait(3, Code::Denied, 20));
        assert!(!route.send_wait(3, Code::Declined, 0));
        assert!(replies.try_recv().is_err());
    }

    #[test]
    fn only_an_admitted_pairing_exchange_gets_the_longer_deadline() {
        admitted_after(
            protocol::Operation::PairBegin {
                pairing_use: None,
                role: protocol::Role::Terminal,
                label: None,
            },
            ResultBody::PairCode { code: "472593".into() },
        );
    }

    /// The version 4 answer to `authenticate` admits the connection as the earlier one did.
    #[test]
    fn a_session_answer_admits_the_connection() {
        admitted_after(
            protocol::Operation::Authenticate {
                role: protocol::Role::Terminal,
                bearer: protocol::Bearer::new("ab".repeat(32)).expect("bearer"),
                build: "synthetic-build".into(),
            },
            ResultBody::Session {
                build: "0.0.0-synthetic".into(),
            },
        );
    }

    /// Answer `operation` with `answer`, then check that the worker waits for the next frame
    /// with the longer deadline of an admitted connection.
    fn admitted_after(operation: protocol::Operation, answer: ResultBody) {
        let (mut client, broker) = UnixStream::pair().expect("socket pair");
        let (tx, inbox) = mpsc::sync_channel(1);
        let observed = broker.try_clone().expect("clone");
        let worker = thread::spawn(move || conversation(9, broker, &tx, &RwLock::new(1)));
        let request = Request::new("r1", operation).expect("request");
        protocol::write_request(&mut client, &request).expect("write");
        let Ok(Message::Request(route, _)) = inbox.recv_timeout(Duration::from_secs(5)) else {
            panic!("the first request is dispatched");
        };
        assert!(route.send(1, Ok(answer)));
        let mut reply = [0u8; 4];
        client.read_exact(&mut reply).expect("reply");
        // The worker is back in its read, now with the idle timeout.
        let end = Instant::now() + Duration::from_secs(5);
        while !observed
            .read_timeout()
            .expect("timeout")
            .is_some_and(|timeout| timeout > FIRST_FRAME_TIMEOUT)
        {
            assert!(Instant::now() < end, "the idle timeout was not set");
            thread::sleep(Duration::from_millis(5));
        }
        drop(client);
        worker.join().expect("worker");
    }
}
