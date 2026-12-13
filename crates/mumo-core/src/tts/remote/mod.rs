mod bouyomi;
mod gemini;
mod http;

pub(super) use bouyomi::send_bouyomi;

#[cfg(any(windows, test))]
use reqwest::Url;
use serde::Deserialize;
use serde_json::Value;
#[cfg(any(windows, test))]
use serde_json::json;

use crate::tts::engine::Engine;
#[cfg(any(windows, test))]
use crate::tts::Request;
use crate::tts::{Connection, Voice};

use bouyomi::{bouyomi_address, connect_bouyomi};
use gemini::GEMINI_VOICES;
#[cfg(any(windows, test))]
use gemini::{GEMINI_ENDPOINT, gemini_audio, gemini_request};
use http::{JSON_LIMIT, LIST_TIMEOUT, bearer, client, endpoint, response_json};
#[cfg(any(windows, test))]
use http::{AUDIO_LIMIT, SYNTH_TIMEOUT, bounded, checked};

#[derive(Deserialize)]
struct VoxSpeaker {
    #[serde(alias = "speakerName")]
    name: String,
    #[serde(default, alias = "speakerUuid")]
    speaker_uuid: String,
    styles: Vec<VoxStyle>,
}

#[derive(Deserialize)]
struct VoxStyle {
    #[serde(alias = "styleId")]
    id: i64,
    #[serde(alias = "styleName")]
    name: String,
    #[serde(rename = "type", default)]
    kind: Option<String>,
}

fn vox_voices(speakers: Vec<VoxSpeaker>, coeiroink: bool) -> Vec<Voice> {
    let mut voices = Vec::new();
    for speaker in speakers {
        if coeiroink && (speaker.speaker_uuid.is_empty() || speaker.speaker_uuid.contains(':')) {
            continue;
        }
        for style in speaker.styles {
            if style.kind.as_deref().is_some_and(|kind| kind != "talk") {
                continue;
            }
            voices.push(Voice {
                id: if coeiroink {
                    format!("{}:{}", speaker.speaker_uuid, style.id)
                } else {
                    style.id.to_string()
                },
                label: format!("{}（{}）", speaker.name, style.name),
                language: Some("ja".into()),
            });
        }
    }
    voices
}

fn compatible_voices(value: &Value) -> Result<Vec<Voice>, String> {
    let entries = value
        .as_array()
        .or_else(|| value.get("data").and_then(Value::as_array))
        .or_else(|| value.get("voices").and_then(Value::as_array))
        .ok_or("接続先は音声一覧の取得に対応していません。音声 ID を入力してください。")?;
    Ok(entries
        .iter()
        .filter_map(|entry| {
            let id = entry
                .as_str()
                .or_else(|| entry["id"].as_str())
                .or_else(|| entry["voice_id"].as_str())?;
            if id.is_empty() {
                return None;
            }
            Some(Voice {
                id: id.into(),
                label: entry["name"].as_str().unwrap_or(id).into(),
                language: None,
            })
        })
        .collect())
}

pub fn gemini_voices() -> Vec<Voice> {
    GEMINI_VOICES
        .iter()
        .map(|name| Voice {
            id: (*name).into(),
            label: (*name).into(),
            language: None,
        })
        .collect()
}

pub(super) async fn list_voices(
    connection: &Connection,
    key: Option<&str>,
) -> Result<Vec<Voice>, String> {
    match connection.kind {
        Engine::Gemini => Ok(gemini_voices()),
        Engine::Bouyomi => {
            let address = bouyomi_address(connection)?;
            let _ = connect_bouyomi(&address).await?;
            Ok(Vec::new())
        }
        Engine::Voicevox | Engine::Coeiroink => {
            let coeiroink = connection.kind == Engine::Coeiroink;
            let parts: &[&str] = if coeiroink {
                &["v1", "speakers"]
            } else {
                &["speakers"]
            };
            let url = endpoint(connection, parts)?;
            let request = client(&url, LIST_TIMEOUT)?.get(url);
            Ok(vox_voices(
                response_json(request, JSON_LIMIT).await?,
                coeiroink,
            ))
        }
        Engine::SpeechApi => {
            let url = endpoint(connection, &["audio", "voices"])?;
            let request = bearer(client(&url, LIST_TIMEOUT)?.get(url), key);
            compatible_voices(&response_json(request, JSON_LIMIT).await?)
        }
        _ => Err("読み上げエンジンを確認できませんでした。".into()),
    }
}

#[cfg(any(windows, test))]
pub(super) async fn synthesize(
    request: &Request,
    key: Option<&str>,
) -> Result<(Vec<u8>, f32), String> {
    let connection = &request.connection;
    let (post, playback_rate) = match connection.kind {
        Engine::Voicevox => {
            let speaker: i64 = request
                .voice_id
                .parse()
                .map_err(|_| "音声 ID が正しくありません。")?;
            let speaker = speaker.to_string();
            let mut query_url = endpoint(connection, &["audio_query"])?;
            query_url
                .query_pairs_mut()
                .append_pair("speaker", &speaker)
                .append_pair("text", &request.text);
            let client = client(&query_url, SYNTH_TIMEOUT)?;
            let body: Value = response_json(client.post(query_url), JSON_LIMIT).await?;
            let mut url = endpoint(connection, &["synthesis"])?;
            url.query_pairs_mut().append_pair("speaker", &speaker);
            let post = client.post(url).json(&body);
            (post, request.rate)
        }
        Engine::Coeiroink => {
            let (speaker, style) = request
                .voice_id
                .split_once(':')
                .ok_or("音声 ID が正しくありません。")?;
            let style: i64 = style
                .parse()
                .map_err(|_| "音声スタイル ID が正しくありません。")?;
            let url = endpoint(connection, &["v1", "synthesis"])?;
            let post = client(&url, SYNTH_TIMEOUT)?.post(url).json(&json!({
                "speakerUuid": speaker, "styleId": style, "text": request.text,
                "speedScale": request.rate, "volumeScale": 1, "pitchScale": 0, "intonationScale": 1,
                "prePhonemeLength": 0, "postPhonemeLength": 0, "outputSamplingRate": 44100,
                "sampledIntervalValue": 0, "adjustedF0": [], "processingAlgorithm": "coeiroink",
                "prosodyDetail": [],
            }));
            (post, 1.0)
        }
        Engine::SpeechApi => {
            let url = endpoint(connection, &["audio", "speech"])?;
            let model = connection
                .model
                .as_deref()
                .filter(|model| !model.is_empty())
                .ok_or("読み上げモデルを設定してください。")?;
            let post = bearer(client(&url, SYNTH_TIMEOUT)?.post(url), key).json(&json!({
                "model": model, "voice": request.voice_id, "input": request.text,
                "response_format": "wav", "speed": request.rate,
            }));
            (post, 1.0)
        }
        Engine::Gemini => {
            let key = key.ok_or("Gemini の API キーを設定してください。")?;
            let url = Url::parse(GEMINI_ENDPOINT).expect("valid Gemini URL");
            let post = client(&url, SYNTH_TIMEOUT)?
                .post(url)
                .header("x-goog-api-key", key)
                .json(&gemini_request(request));
            let response = response_json(post, (AUDIO_LIMIT * 4 / 3) + JSON_LIMIT).await?;
            return Ok((gemini_audio(&response)?, request.rate));
        }
        _ => return Err("読み上げエンジンを確認できませんでした。".into()),
    };
    let bytes = bounded(checked(post).await?, AUDIO_LIMIT).await?;
    Ok((bytes, playback_rate))
}

#[cfg(test)]
mod tests {
    use super::bouyomi::bouyomi_packet;
    use super::*;
    use crate::test_http::{Response, serve};

    fn connection(kind: Engine, url: Option<&str>) -> Connection {
        Connection {
            id: "test".into(),
            name: "Test".into(),
            kind,
            url: url.map(str::to_owned),
            model: None,
            executable: None,
        }
    }

    fn request(connection: Connection, voice_id: &str) -> Request {
        Request {
            gemini_provider_id: None,
            id: "test-job".into(),
            connection,
            voice_id: voice_id.into(),
            text: "こんにちは & {name}".into(),
            language: "ja".into(),
            rate: 1.2,
        }
    }

    #[tokio::test]
    async fn voicevox_query_is_relayed_unchanged_and_preserves_its_path_prefix() {
        let query = json!({"speedScale": 1.0, "accent_phrases": [], "engineExtension": true});
        let audio = b"RIFF\x24\0\0\0WAVE";
        let (base, server) = serve(vec![
            Response {
                status: "200 OK",
                content_type: "application/json",
                extra_headers: String::new(),
                body: query.to_string().into_bytes(),
            },
            Response {
                status: "200 OK",
                content_type: "audio/wav",
                extra_headers: String::new(),
                body: audio.to_vec(),
            },
        ])
        .await;
        let connection = connection(Engine::Voicevox, Some(&format!("{base}/engine/")));
        let (wave, rate) = synthesize(&request(connection, "2"), None).await.unwrap();
        assert_eq!(wave, audio);
        assert_eq!(rate, 1.2);
        let requests = server.await.unwrap();
        assert!(
            requests[0]
                .head
                .starts_with("POST /engine/audio_query?speaker=2&text=")
        );
        assert!(requests[0].head.contains("%26"));
        assert!(
            requests[1]
                .head
                .starts_with("POST /engine/synthesis?speaker=2 ")
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&requests[1].body).unwrap(),
            query
        );
    }

    #[tokio::test]
    async fn speech_api_lists_irodori_voices_and_passes_its_bearer_and_speed() {
        let (base, server) = serve(vec![
            Response {
                status: "200 OK",
                content_type: "application/json",
                extra_headers: String::new(),
                body: json!({"voices": [{"voice_id": "alice"}]})
                    .to_string()
                    .into_bytes(),
            },
            Response {
                status: "401 Unauthorized",
                content_type: "application/json",
                extra_headers: String::new(),
                body: b"{}".to_vec(),
            },
        ])
        .await;
        let mut connection = connection(Engine::SpeechApi, Some(&format!("{base}/v1")));
        connection.model = Some("irodori-tts".into());
        assert_eq!(
            list_voices(&connection, Some("test-key")).await.unwrap()[0].id,
            "alice"
        );
        let error = synthesize(&request(connection, "alice"), Some("test-key"))
            .await
            .unwrap_err();
        assert!(error.contains("401"));
        assert!(!error.contains("test-key"));
        let requests = server.await.unwrap();
        assert!(requests[0].head.starts_with("GET /v1/audio/voices "));
        assert!(requests[1].head.starts_with("POST /v1/audio/speech "));
        assert!(
            requests[1]
                .head
                .to_ascii_lowercase()
                .contains("authorization: bearer test-key")
        );
        let body: Value = serde_json::from_slice(&requests[1].body).unwrap();
        assert_eq!(body["voice"], "alice");
        assert_eq!(body["response_format"], "wav");
        assert!((body["speed"].as_f64().unwrap() - 1.2).abs() < 0.0001);
    }

    #[test]
    fn keeps_https_prefix_and_limits_unencrypted_connections_to_loopback() {
        let remote = connection(Engine::SpeechApi, Some("https://example.test:8443/tts/v1/"));
        assert_eq!(
            endpoint(&remote, &["audio", "speech"]).unwrap().as_str(),
            "https://example.test:8443/tts/v1/audio/speech"
        );
        for url in [
            "http://192.168.1.2",
            "http://127.0.0.1.example.test",
            "https://user@example.test",
            "http://localhost?q=x",
        ] {
            assert!(endpoint(&connection(Engine::Voicevox, Some(url)), &["speakers"]).is_err());
        }
        assert!(
            endpoint(
                &connection(Engine::Voicevox, Some("http://[::1]:50021")),
                &["speakers"]
            )
            .is_ok()
        );
    }

    #[test]
    fn uses_compound_coeiroink_ids_and_skips_singing_styles() {
        let speakers = serde_json::from_value(json!([{
            "speakerName": "Speaker", "speakerUuid": "speaker",
            "styles": [{"styleName": "Normal", "styleId": 0}, {"name": "Song", "id": 1, "type": "sing"}]
        }])).unwrap();
        let voices = vox_voices(speakers, true);
        assert_eq!(voices.len(), 1);
        assert_eq!(voices[0].id, "speaker:0");
    }

    #[test]
    fn gemini_request_uses_the_selected_model_voice_and_text_without_storage() {
        let mut req = request(connection(Engine::Gemini, None), "Kore");
        assert_eq!(
            gemini_request(&req)["model"],
            crate::tts::DEFAULT_GEMINI_MODEL
        );
        req.connection.model = Some("gemini-3.8-flash-lite-tts".into());
        let body = gemini_request(&req);
        assert_eq!(body["model"], "gemini-3.8-flash-lite-tts");
        assert_eq!(body["input"][0]["content"][0]["text"], req.text);
        assert_eq!(
            body["generation_config"]["speech_config"][0]["voice"],
            "Kore"
        );
        assert_eq!(body["response_format"]["mime_type"], "audio/wav");
        assert_eq!(body["store"], false);
    }

    #[test]
    fn extracts_last_audio_block_from_gemini_model_output() {
        let payload = json!({"steps": [
            {"type": "user_input", "content": [{"type": "audio", "data": "wrong"}]},
            {"type": "model_output", "content": [{"type": "audio", "data": "YQ=="}, {"type": "audio", "data": "Yg=="}]},
        ]});
        assert_eq!(gemini_audio(&payload).unwrap(), b"b");
        assert!(gemini_audio(&json!({"steps": []})).is_err());
    }

    #[test]
    fn bouyomi_packet_uses_little_endian_byte_length() {
        let text = "こんにちは";
        let packet = bouyomi_packet(text, 1.2);
        assert_eq!(&packet[..11], &[1, 0, 120, 0, 255, 255, 255, 255, 0, 0, 0]);
        assert_eq!(&packet[11..15], &(text.len() as u32).to_le_bytes());
        assert_eq!(&packet[15..], text.as_bytes());
        assert!(
            bouyomi_address(&connection(
                Engine::Bouyomi,
                Some("tcp://example.test:50001")
            ))
            .is_err()
        );
    }
}
