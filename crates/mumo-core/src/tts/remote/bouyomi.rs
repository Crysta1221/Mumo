use tokio::{io::AsyncWriteExt, net::TcpStream, time::timeout};

use crate::tts::{Connection, Request};

use super::http::{LIST_TIMEOUT, loopback, parse_url};

pub(super) fn bouyomi_address(connection: &Connection) -> Result<(String, u16), String> {
    let url = parse_url(connection.url.as_deref().unwrap_or("tcp://127.0.0.1:50001"))?;
    if url.scheme() != "tcp" || !loopback(&url) || !matches!(url.path(), "" | "/") {
        return Err("棒読みちゃんには同じ PC の TCP ポートを指定してください。".into());
    }
    Ok((
        url.host_str()
            .unwrap_or_default()
            .trim_matches(['[', ']'])
            .into(),
        url.port().unwrap_or(50001),
    ))
}

pub(super) async fn connect_bouyomi(address: &(String, u16)) -> Result<TcpStream, String> {
    timeout(
        LIST_TIMEOUT,
        TcpStream::connect((address.0.as_str(), address.1)),
    )
    .await
    .map_err(|_| "棒読みちゃんとの接続がタイムアウトしました。")?
    .map_err(|_| {
        "棒読みちゃんに接続できませんでした。本体と TCP 連携の設定を確認してください。".into()
    })
}

pub(super) fn bouyomi_packet(text: &str, rate: f32) -> Vec<u8> {
    let mut packet = Vec::with_capacity(15 + text.len());
    let speed = (rate * 100.0).round() as i16;
    packet.extend_from_slice(&1_i16.to_le_bytes());
    packet.extend_from_slice(&speed.to_le_bytes());
    packet.extend_from_slice(&(-1_i16).to_le_bytes());
    packet.extend_from_slice(&(-1_i16).to_le_bytes());
    packet.extend_from_slice(&0_i16.to_le_bytes());
    packet.push(0);
    packet.extend_from_slice(&(text.len() as u32).to_le_bytes());
    packet.extend_from_slice(text.as_bytes());
    packet
}

pub(crate) async fn send_bouyomi(request: &Request) -> Result<(), String> {
    let address = bouyomi_address(&request.connection)?;
    let mut stream = connect_bouyomi(&address).await?;
    let packet = bouyomi_packet(&request.text, request.rate);
    timeout(LIST_TIMEOUT, stream.write_all(&packet))
        .await
        .map_err(|_| "棒読みちゃんへの送信がタイムアウトしました。")?
        .map_err(|_| "棒読みちゃんにテキストを送信できませんでした。".into())
}
