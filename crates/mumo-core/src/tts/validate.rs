use super::types::Request;

pub(super) fn validate_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err("tts.id".into());
    }
    Ok(())
}

pub(super) fn validate_request(request: &Request) -> Result<(), String> {
    validate_id(&request.id)?;
    validate_id(&request.connection.id)?;
    if request.text.trim().is_empty() {
        return Err("tts.empty_text".into());
    }
    if request.text.len() > 96 * 1024 || request.text.contains('\0') {
        return Err("tts.invalid_text".into());
    }
    let rates = if request.connection.kind == super::Engine::System {
        0.25..=4.0
    } else {
        0.5..=2.0
    };
    if !rates.contains(&request.rate) {
        return Err("tts.rate".into());
    }
    if request.language.len() > 64
        || request.voice_id.len() > 512
        || request.voice_id.chars().any(char::is_control)
    {
        return Err("tts.voice".into());
    }
    if request.voice_id.trim().is_empty() && request.connection.kind.needs_voice() {
        return Err("tts.missing_voice".into());
    }
    Ok(())
}
