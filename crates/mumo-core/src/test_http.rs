use std::time::Duration;

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::JoinHandle,
    time::timeout,
};

pub struct Response {
    pub status: &'static str,
    pub content_type: &'static str,
    /// Extra header lines such as `Location: /path`, each ending with `\r\n`.
    pub extra_headers: String,
    pub body: Vec<u8>,
}

impl Response {
    /// A plain JSON response, the common case in tests.
    pub fn json(status: &'static str, body: impl serde::Serialize) -> Self {
        Self {
            status,
            content_type: "application/json",
            extra_headers: String::new(),
            body: serde_json::to_vec(&body).expect("test response body"),
        }
    }

    /// A redirect response with a `Location` header.
    pub fn redirect(status: &'static str, location: impl Into<String>) -> Self {
        Self {
            status,
            content_type: "text/plain",
            extra_headers: format!("Location: {}\r\n", location.into()),
            body: Vec::new(),
        }
    }
}

pub struct Request {
    pub head: String,
    pub body: Vec<u8>,
}

pub async fn serve(responses: Vec<Response>) -> (String, JoinHandle<Vec<Request>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let mut requests = Vec::new();
        for response in responses {
            let (mut stream, _) = timeout(Duration::from_secs(8), listener.accept())
                .await
                .expect("expected a request")
                .unwrap();
            requests.push(
                timeout(Duration::from_secs(5), read_request(&mut stream))
                    .await
                    .expect("expected a complete request"),
            );
            let headers = format!(
                "HTTP/1.1 {}\r\nContent-Length: {}\r\nContent-Type: {}\r\n{}Connection: close\r\n\r\n",
                response.status,
                response.body.len(),
                response.content_type,
                response.extra_headers,
            );
            stream.write_all(headers.as_bytes()).await.unwrap();
            stream.write_all(&response.body).await.unwrap();
            stream.shutdown().await.unwrap();
        }
        requests
    });
    (url, server)
}

async fn read_request(stream: &mut TcpStream) -> Request {
    let mut bytes = Vec::new();
    let mut block = [0; 2048];
    loop {
        let length = stream.read(&mut block).await.unwrap();
        assert!(length > 0, "connection closed before its request");
        bytes.extend_from_slice(&block[..length]);
        let Some(end) = bytes.windows(4).position(|part| part == b"\r\n\r\n") else {
            continue;
        };
        let head = std::str::from_utf8(&bytes[..end]).unwrap();
        let body_length = head
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(key, _)| key.eq_ignore_ascii_case("content-length"))
            .map(|(_, value)| value.trim().parse::<usize>().unwrap())
            .unwrap_or(0);
        if bytes.len() >= end + 4 + body_length {
            return Request {
                head: head.into(),
                body: bytes[end + 4..end + 4 + body_length].to_vec(),
            };
        }
    }
}
