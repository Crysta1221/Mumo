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
