use std::{
    collections::HashMap,
    io::{self, BufRead, BufReader, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

pub(crate) enum Body {
    Complete(Vec<u8>),
    Gated {
        first: Vec<u8>,
        rest: Vec<u8>,
        reached: SyncSender<()>,
        release: Receiver<()>,
    },
}

pub(crate) struct Server {
    address: SocketAddr,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<io::Result<()>>>,
    requests: Receiver<String>,
}

impl Server {
    pub(crate) fn new(routes: impl FnOnce(&str) -> HashMap<String, Body>) -> io::Result<Self> {
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
        let address = listener.local_addr()?;
        let routes = routes(&format!("http://{address}"));
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let (sent, requests) = mpsc::channel();
        let worker = thread::spawn(move || {
            loop {
                let (mut stream, _) = listener.accept()?;
                if stopped.load(Ordering::Acquire) {
                    break;
                }
                stream.set_read_timeout(Some(Duration::from_secs(10)))?;
                stream.set_write_timeout(Some(Duration::from_secs(10)))?;
                let mut reader = BufReader::new(&stream);
                let mut request = String::new();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line)? == 0 || line == "\r\n" {
                        break;
                    }
                    request.push_str(&line);
                }
                let path = request.split_whitespace().nth(1).unwrap_or("").to_owned();
                let _ = sent.send(request);
                if let Some(body) = routes.get(&path) {
                    if let Err(error) = respond(&mut stream, body)
                        && !matches!(
                            error.kind(),
                            io::ErrorKind::BrokenPipe
                                | io::ErrorKind::ConnectionReset
                                | io::ErrorKind::ConnectionAborted
                        )
                    {
                        return Err(error);
                    }
                } else {
                    stream.write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    )?;
                }
            }
            Ok(())
        });
        Ok(Self {
            address,
            stop,
            worker: Some(worker),
            requests,
        })
    }

    pub(crate) fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.address)
    }
    pub(crate) fn request(&self) -> Result<String, mpsc::RecvTimeoutError> {
        self.requests.recv_timeout(Duration::from_secs(10))
    }
    pub(crate) fn has_request(&self) -> bool {
        self.requests.try_recv().is_ok()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = TcpStream::connect(self.address);
        if let Some(worker) = self.worker.take() {
            match worker.join() {
                Ok(Ok(())) => (),
                Ok(Err(error)) => tracing::error!(%error, "Local update server failed"),
                Err(panic) => tracing::error!(?panic, "Local update server stopped unexpectedly"),
            }
        }
    }
}

fn respond(stream: &mut TcpStream, body: &Body) -> io::Result<()> {
    let length = match body {
        Body::Complete(bytes) => bytes.len(),
        Body::Gated { first, rest, .. } => first.len() + rest.len(),
    };
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
    )?;
    match body {
        Body::Complete(bytes) => stream.write_all(bytes)?,
        Body::Gated {
            first,
            rest,
            reached,
            release,
        } => {
            stream.write_all(first)?;
            stream.flush()?;
            let _ = reached.send(());
            let _ = release.recv_timeout(Duration::from_secs(40));
            stream.write_all(rest)?;
        }
    }
    stream.flush()
}
