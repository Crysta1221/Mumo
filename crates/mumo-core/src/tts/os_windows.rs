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

fn installed() -> WinResult<Vec<(VoiceInformation, Voice)>> {
    let mut voices = Vec::new();
    let collection = SpeechSynthesizer::AllVoices()?;
    for index in 0..collection.Size()? {
        let native = collection.GetAt(index)?;
        let voice = Voice {
            id: native.Id()?.to_string(),
            label: native.DisplayName()?.to_string(),
            language: Some(native.Language()?.to_string()),
        };
        voices.push((native, voice));
    }
    Ok(voices)
}

pub(super) fn voices() -> Result<Vec<Voice>, String> {
    let _apartment = Apartment::enter().map_err(|e| e.to_string())?;
    installed()
        .map(|voices| voices.into_iter().map(|(_, voice)| voice).collect())
        .map_err(|e| format!("Windows の音声一覧を取得できませんでした: {e}"))
}

fn rank_language(requested: &str, candidate: &str) -> Option<u8> {
    fn primary(tag: &str) -> &str {
        match tag.split('-').next().unwrap_or("") {
            "tl" => "fil",
            "iw" => "he",
            "nb" | "nn" => "no",
            other => other,
        }
    }
    let requested = requested.replace('_', "-").to_ascii_lowercase();
    let candidate = candidate.replace('_', "-").to_ascii_lowercase();
    if requested.is_empty() || primary(&requested) != primary(&candidate) {
        return None;
    }
    if requested == candidate {
        return Some(0);
    }
    if primary(&requested) == "zh" {
        let traditional = |s: &str| {
            s.split('-')
                .any(|p| matches!(p, "hant" | "tw" | "hk" | "mo"))
        };
        if traditional(&requested) != traditional(&candidate) {
            return None;
        }
    }
    Some(1)
}

pub(super) fn synthesize(
    text: &str,
    saved: &str,
    language: &str,
    rate: f32,
) -> Result<Vec<u8>, String> {
    let _apartment = Apartment::enter().map_err(|e| e.to_string())?;
    let result = (|| -> WinResult<Vec<u8>> {
        let synth = SpeechSynthesizer::new()?;
        let voices = installed()?;
        let selected = voices
            .iter()
            .find(|(_, v)| {
                // Older settings used the Web Speech voice URI, which can be the display name.
                v.id.eq_ignore_ascii_case(saved) || v.label.eq_ignore_ascii_case(saved)
            })
            .or_else(|| {
                voices
                    .iter()
                    .filter_map(|entry| {
                        let rank = rank_language(language, entry.1.language.as_deref()?)?;
                        Some((rank, entry))
                    })
                    .min_by_key(|(rank, _)| *rank)
                    .map(|(_, entry)| entry)
            });
        if let Some((native, _)) = selected {
            synth.SetVoice(native)?;
        }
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

    #[test]
    fn voice_locale_matching_respects_script_and_aliases() {
        assert_eq!(rank_language("zh-Hant", "zh-TW"), Some(1));
        assert_eq!(rank_language("zh-Hant", "zh-CN"), None);
        assert_eq!(rank_language("tl", "fil-PH"), Some(1));
        assert_eq!(rank_language("en_US", "en-US"), Some(0));
        assert_eq!(rank_language("ja", "en-US"), None);
    }

    #[test]
    #[ignore = "requires an installed Windows speech voice"]
    fn installed_windows_voice_returns_wav_audio() {
        let voices = voices().unwrap();
        let voice = voices.first().expect("installed voice");
        let audio = synthesize(
            "Mumo",
            &voice.id,
            voice.language.as_deref().unwrap_or(""),
            1.0,
        )
        .unwrap();
        assert!(audio.len() > 44);
        assert_eq!(&audio[..4], b"RIFF");
        assert_eq!(&audio[8..12], b"WAVE");
    }
}
