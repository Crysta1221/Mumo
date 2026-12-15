use serde::Deserialize;
#[cfg(any(windows, test))]
use serde_json::Value;

#[cfg(any(windows, test))]
use super::http::{AUDIO_LIMIT, SYNTH_TIMEOUT, bounded, checked};
use super::http::{JSON_LIMIT, LIST_TIMEOUT, client, endpoint, response_json};
use crate::tts::engine::{Address, Catalog, EngineSettings, EngineSpec, preset};
use crate::tts::{Connection, Voice};
#[cfg(any(windows, test))]
use crate::tts::{Request, engine::Audio};

const DEFAULT_URL: &str = "http://127.0.0.1:50021";

pub(in crate::tts) const SPEC: EngineSpec = EngineSpec {
    voices: Catalog::Remote(|connection, _| Box::pin(voices(connection, &["speakers"], false))),
    #[cfg(any(windows, test))]
    synthesize: Some(|request, _| Box::pin(synthesize(request))),
    ..EngineSpec::new(EngineSettings {
        default_url: Some(DEFAULT_URL),
        address: Some(Address::Http),
        always_show_label: true,
        ..EngineSettings::new(
            "VOICEVOX 互換",
            &[
                preset("VOICEVOX", Some(DEFAULT_URL), None),
                preset("VOICEVOX Nemo", Some("http://127.0.0.1:50121"), None),
                preset("AivisSpeech", Some("http://127.0.0.1:10101"), None),
                preset("SHAREVOX", Some("http://127.0.0.1:50025"), None),
                preset("LMROID", Some("http://127.0.0.1:50073"), None),
                preset("ITVOICE", Some("http://127.0.0.1:49540"), None),
            ],
        )
    })
};

#[derive(Deserialize)]
pub(super) struct VoxSpeaker {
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

pub(super) fn vox_voices(speakers: Vec<VoxSpeaker>, coeiroink: bool) -> Vec<Voice> {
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

pub(super) async fn voices(
    connection: &Connection,
    path: &[&str],
    coeiroink: bool,
) -> Result<Vec<Voice>, String> {
    let url = endpoint(connection, path)?;
    let request = client(&url, LIST_TIMEOUT)?.get(url);
    Ok(vox_voices(
        response_json(request, JSON_LIMIT).await?,
        coeiroink,
    ))
}

#[cfg(any(windows, test))]
async fn synthesize(request: &Request) -> Result<Audio, String> {
    let connection = &request.connection;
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
    Ok((
        bounded(checked(post).await?, AUDIO_LIMIT).await?,
        request.rate,
    ))
}
