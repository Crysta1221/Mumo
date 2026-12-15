use super::voicevox;
use crate::tts::engine::{Address, Catalog, EngineSettings, EngineSpec, preset};
#[cfg(any(windows, test))]
use {
    super::http::{AUDIO_LIMIT, SYNTH_TIMEOUT, bounded, checked, client, endpoint},
    crate::tts::{Request, engine::Audio},
    serde_json::json,
};

const DEFAULT_URL: &str = "http://127.0.0.1:50032";

pub(in crate::tts) const SPEC: EngineSpec = EngineSpec {
    voices: Catalog::Remote(|connection, _| {
        Box::pin(voicevox::voices(connection, &["v1", "speakers"], true))
    }),
    #[cfg(any(windows, test))]
    synthesize: Some(|request, _| Box::pin(synthesize(request))),
    ..EngineSpec::new(EngineSettings {
        default_url: Some(DEFAULT_URL),
        address: Some(Address::LocalHttp),
        ..EngineSettings::new(
            "COEIROINK v2",
            &[preset("COEIROINK v2", Some(DEFAULT_URL), None)],
        )
    })
};

#[cfg(any(windows, test))]
async fn synthesize(request: &Request) -> Result<Audio, String> {
    let connection = &request.connection;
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
    Ok((bounded(checked(post).await?, AUDIO_LIMIT).await?, 1.0))
}
