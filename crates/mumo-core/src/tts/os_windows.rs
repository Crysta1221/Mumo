//! Built-in Windows voices, including OneCore voices absent from the SAPI5 registry.

use windows::{
    Media::SpeechSynthesis::{SpeechSynthesizer, VoiceInformation},
    Storage::Streams::DataReader,
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    core::{HSTRING, Result as WinResult},
};

use super::Voice;

struct Apartment;

impl Apartment {
    fn enter() -> WinResult<Self> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

// Audio output can leave pooled threads in an STA. WinRT speech needs an MTA.
async fn run_mta<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("mumo-windows-speech".into())
        .spawn(move || {
            let result = Apartment::enter()
                .map_err(|e| e.to_string())
                .and_then(|_apartment| work());
            let _ = tx.send(result);
        })
        .map_err(|e| format!("Windows の読み上げを開始できませんでした: {e}"))?;
    rx.await
        .map_err(|_| "Windows の読み上げが中断されました。")?
}

fn installed() -> WinResult<Vec<(VoiceInformation, Voice)>> {
    let mut voices = Vec::new();
    let collection = SpeechSynthesizer::AllVoices()?;
    for index in 0..collection.Size()? {
        let native = collection.GetAt(index)?;
        let voice = Voice {
            id: native.Id()?.to_string_lossy(),
            label: native.DisplayName()?.to_string_lossy(),
            language: Some(native.Language()?.to_string_lossy()),
        };
        voices.push((native, voice));
    }
    Ok(voices)
}

pub(super) async fn voices() -> Result<Vec<Voice>, String> {
    run_mta(|| {
        installed()
            .map(|voices| voices.into_iter().map(|(_, voice)| voice).collect())
            .map_err(|e| format!("Windows の音声一覧を取得できませんでした: {e}"))
    })
    .await
}

pub(super) async fn synthesize(
    text: String,
    saved: String,
    language: String,
    rate: f32,
) -> Result<Vec<u8>, String> {
    run_mta(move || synthesize_on_mta(&text, &saved, &language, rate)).await
}

fn synthesize_on_mta(
    text: &str,
    saved: &str,
    language: &str,
    rate: f32,
) -> Result<Vec<u8>, String> {
    let result = (|| -> WinResult<Vec<u8>> {
        let synth = SpeechSynthesizer::new()?;
        let voices = installed()?;
        let (native, _) = voices
            .iter()
            .filter_map(|entry| {
                let voice = &entry.1;
                let rank = super::voice_language_rank(language, voice.language.as_deref()?)?;
                let preferred =
                    voice.id.eq_ignore_ascii_case(saved) || voice.label.eq_ignore_ascii_case(saved);
                Some(((!preferred, rank), entry))
            })
            .min_by_key(|(rank, _)| *rank)
            .map(|(_, entry)| entry)
            .ok_or_else(|| {
                windows::core::Error::new(
                    windows::Win32::Foundation::E_FAIL,
                    "この言語に対応した音声が見つかりません",
                )
            })?;
        synth.SetVoice(native)?;
        synth.Options()?.SetSpeakingRate(f64::from(rate))?;
        let stream = synth
            .SynthesizeTextToStreamAsync(&HSTRING::from(text))?
            .join()?;
        let size = stream.Size()?;
        if size > 64 * 1024 * 1024 {
            return Err(windows::core::Error::new(
                windows::Win32::Foundation::E_FAIL,
                "音声のサイズが上限を超えました。",
            ));
        }
        let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
        let count = reader.LoadAsync(size as u32)?.join()?;
        if u64::from(count) != size {
            return Err(windows::core::Error::new(
                windows::Win32::Foundation::E_FAIL,
                "音声データが途中で終了しました。",
            ));
        }
        let mut bytes = vec![0; count as usize];
        reader.ReadBytes(&mut bytes)?;
        Ok(bytes)
    })();
    result.map_err(|e| format!("Windows の音声を合成できませんでした: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn speech_uses_an_mta_even_when_the_caller_is_sta() {
        use windows::Win32::System::WinRT::RO_INIT_SINGLETHREADED;

        unsafe { RoInitialize(RO_INIT_SINGLETHREADED).unwrap() };
        let _sta = Apartment;
        run_mta(|| {
            let _mta = Apartment::enter().map_err(|e| e.to_string())?;
            Ok(())
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    #[ignore = "requires installed Windows speech voices"]
    async fn installed_windows_voice_returns_wav_audio() {
        let voices = voices().await.unwrap();
        assert!(!voices.is_empty());
        for (index, voice) in voices.into_iter().enumerate() {
            let language = voice.language.unwrap_or_default();
            if index != 0 && !language.starts_with("ja") && !language.starts_with("en") {
                continue;
            }
            println!("Synthesizing {language}");
            let audio = synthesize("Mumo".into(), voice.id, language, 1.0)
                .await
                .unwrap();
            assert!(audio.len() > 44);
            assert_eq!(&audio[..4], b"RIFF");
            assert_eq!(&audio[8..12], b"WAVE");
        }
    }
}
