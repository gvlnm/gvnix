//! A stand-in for your application: a tiny HTTP server, standard library only.
//! GET /health answers 200 "ok" while /data/down does not exist, 503 when it does.
//! Every request is appended to /data/requests.log (so the data volume has something in it).
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;

fn main() {
    let listener = TcpListener::bind("0.0.0.0:8080").expect("bind :8080");
    eprintln!("demo-web: listening on :8080");
    for stream in listener.incoming().flatten() {
        let mut reader = BufReader::new(&stream);
        let mut request = String::new();
        if reader.read_line(&mut request).is_err() {
            continue;
        }
        let path = request.split_whitespace().nth(1).unwrap_or("/").to_string();
        let (status, body) = match path.as_str() {
            "/health" if Path::new("/data/down").exists() => ("503 Service Unavailable", "down\n"),
            "/health" => ("200 OK", "ok\n"),
            _ => ("200 OK", "hello from demo-web\n"),
        };
        if let Ok(mut log) = std::fs::OpenOptions::new().create(true).append(true).open("/data/requests.log") {
            let _ = writeln!(log, "{} {}", status.split(' ').next().unwrap_or(""), path);
        }
        let mut out = &stream;
        let _ = write!(
            out,
            "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
    }
}
