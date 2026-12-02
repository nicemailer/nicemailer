//! A fake HTTP server for the tests of the providers reached over HTTP: it
//! answers each connection with the next canned answer, and keeps each
//! request as it came (request line, headers, body), so that a test checks
//! what would have left the Mac. Plain HTTP on 127.0.0.1: the providers are
//! given its address as their base URL. Nothing goes to the network.

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// One request as the server received it.
#[derive(Debug, Clone, Default)]
pub struct Received {
    /// `POST /v1/messages HTTP/1.1`
    pub line: String,
    /// Header names in lower case.
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Received {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    pub fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.body).unwrap()
    }
}

/// A canned answer.
#[derive(Clone)]
pub enum Answer {
    /// A status, headers and a body, sent at once.
    Whole { status: u16, headers: Vec<(String, String)>, body: String },
    /// A 200 whose body is written in pieces with a pause between them: a
    /// stream in progress, to cancel or to time out.
    Slow { content_type: String, pieces: Vec<String>, pause: Duration },
}

impl Answer {
    pub fn json(status: u16, body: &str) -> Answer {
        Answer::Whole { status, headers: vec![("content-type".into(), "application/json".into())], body: body.into() }
    }

    pub fn sse(lines: &[&str]) -> Answer {
        let body = lines.iter().map(|l| format!("{l}\n")).collect::<String>();
        Answer::Whole { status: 200, headers: vec![("content-type".into(), "text/event-stream".into())], body }
    }

    pub fn ndjson(lines: &[&str]) -> Answer {
        let body = lines.iter().map(|l| format!("{l}\n")).collect::<String>();
        Answer::Whole { status: 200, headers: vec![("content-type".into(), "application/x-ndjson".into())], body }
    }

    pub fn with_header(mut self, k: &str, v: &str) -> Answer {
        if let Answer::Whole { headers, .. } = &mut self {
            headers.push((k.into(), v.into()));
        }
        self
    }
}

pub struct FakeServer {
    pub url: String,
    pub received: Arc<Mutex<Vec<Received>>>,
    /// Whether the client closed a slow answer before its end.
    pub closed_early: Arc<Mutex<bool>>,
}

impl FakeServer {
    /// Serves `answers`, one per connection, in order.
    pub fn start(answers: Vec<Answer>) -> FakeServer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let received = Arc::new(Mutex::new(Vec::new()));
        let closed_early = Arc::new(Mutex::new(false));
        let (r, c) = (received.clone(), closed_early.clone());
        std::thread::spawn(move || {
            for answer in answers {
                let Ok((stream, _)) = listener.accept() else { return };
                serve(stream, answer, &r, &c);
            }
        });
        FakeServer { url, received, closed_early }
    }

    pub fn requests(&self) -> Vec<Received> {
        self.received.lock().unwrap().clone()
    }
}

fn serve(stream: TcpStream, answer: Answer, received: &Mutex<Vec<Received>>, closed_early: &Mutex<bool>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut req = Received::default();
    reader.read_line(&mut req.line).unwrap();
    req.line = req.line.trim_end().to_string();
    let mut length = 0;
    loop {
        let mut h = String::new();
        reader.read_line(&mut h).unwrap();
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        let (k, v) = h.split_once(':').unwrap();
        let (k, v) = (k.trim().to_lowercase(), v.trim().to_string());
        if k == "content-length" {
            length = v.parse().unwrap();
        }
        req.headers.push((k, v));
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    req.body = String::from_utf8(body).unwrap();
    received.lock().unwrap().push(req);

    let mut out = stream;
    match answer {
        Answer::Whole { status, headers, body } => {
            let mut head = format!("HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n", body.len());
            for (k, v) in headers {
                head.push_str(&format!("{k}: {v}\r\n"));
            }
            head.push_str("\r\n");
            let _ = out.write_all(head.as_bytes());
            let _ = out.write_all(body.as_bytes());
        }
        Answer::Slow { content_type, pieces, pause } => {
            // Chunked: the length is not known in advance, as a stream.
            let head = format!("HTTP/1.1 200 OK\r\ncontent-type: {content_type}\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n");
            let _ = out.write_all(head.as_bytes());
            for p in pieces {
                let chunk = format!("{:x}\r\n{p}\r\n", p.len());
                if out.write_all(chunk.as_bytes()).and_then(|_| out.flush()).is_err() {
                    *closed_early.lock().unwrap() = true;
                    return;
                }
                std::thread::sleep(pause);
            }
            let _ = out.write_all(b"0\r\n\r\n");
        }
    }
    let _ = out.flush();
}
