use super::*;
use std::time::Duration;
use tokio::net::TcpStream;

#[tokio::test]
async fn ignores_stalled_and_unrelated_connections_then_reads_split_callback() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let task = tokio::spawn(wait_with_limits(
        listener,
        "good",
        Duration::from_secs(3),
        Duration::from_millis(200),
    ));
    let _idle = TcpStream::connect(addr).await.unwrap();
    for query in ["state=bad&code=x", "state=good"] {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        stream
            .write_all(format!("GET /auth/callback?{query} HTTP/1.1\r\n\r\n").as_bytes())
            .await
            .unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).await.unwrap();
        assert!(reply.starts_with("HTTP/1.1 404"));
    }
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(b"GET /auth/callback?state=good&co")
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(10)).await;
    stream.write_all(b"de=y HTTP/1.1\r\n\r\n").await.unwrap();
    assert_eq!(task.await.unwrap().unwrap()["code"], "y");
}

#[tokio::test]
async fn total_timeout_bounds_a_stalled_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let _idle = TcpStream::connect(listener.local_addr().unwrap())
        .await
        .unwrap();
    let result = tokio::time::timeout(
        Duration::from_secs(1),
        wait_with_limits(
            listener,
            "good",
            Duration::from_millis(50),
            Duration::from_secs(5),
        ),
    )
    .await
    .unwrap();
    assert!(result.unwrap_err().contains("タイムアウト"));
}
