//! The I/O workers own sockets only. Vault access and user decisions stay on the foreground.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::thread;
use std::time::Duration;

use oxidevault_access::protocol::{self, Code, Reply, Request, ResultBody};
use oxidevault_access::transport::{LocalListener, awaiting_reply};

type Peers = Arc<Mutex<BTreeMap<u64, UnixStream>>>;
type Delivery = (u64, Reply);

pub(super) struct Route {
    pub connection: u64,
    pub id: String,
    peer: UnixStream,
    tx: mpsc::SyncSender<Delivery>,
}

impl Route {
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
}

pub(super) enum Message {
    Request(Route, Request),
    Closed(u64),
}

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
                    if slots.len() >= 16 {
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

fn conversation(id: u64, mut stream: UnixStream, inbox: &mpsc::SyncSender<Message>, generation: &RwLock<u64>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(125)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(200)));
    let mut seen = BTreeSet::new();
    while seen.len() < 128 {
        let Ok(request) = protocol::read_request(&mut stream) else {
            break;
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
        if inbox.try_send(Message::Request(route, request)).is_err() {
            break;
        }
        let Ok((expected, reply)) = rx.recv_timeout(Duration::from_secs(125)) else {
            break;
        };
        let Ok(current) = generation.read() else { break };
        if *current != expected || !awaiting_reply(&stream) || protocol::write_reply(&mut stream, &reply).is_err() {
            break;
        }
    }
}
