use super::*;

#[test]
fn token_limits_reject_partial_answers_in_both_modes() {
    use serde_json::json;
    for (format, value) in [
        (
            Protocol::OpenAi,
            json!({"choices":[{"finish_reason":"length","message":{"content":"x"}}]}),
        ),
        (
            Protocol::Gemini,
            json!({"candidates":[{"finishReason":"MAX_TOKENS","content":{"parts":[{"text":"x"}]}}]}),
        ),
        (
            Protocol::Anthropic,
            json!({"stop_reason":"max_tokens","content":[{"type":"text","text":"x"}]}),
        ),
        (
            Protocol::Ollama,
            json!({"done":true,"done_reason":"length","message":{"content":"x"}}),
        ),
    ] {
        assert!(
            matches!(format.completion(&value,"m"),Err(e) if e.starts_with(ERROR_PREFIX_STREAM_INTERRUPTED))
        );
        let event = if format == Protocol::Anthropic {
            json!({"type":"message_delta","delta":value})
        } else {
            value
        };
        assert!(
            matches!(format.stream_item(&event),StreamItem::Error(e) if e.starts_with(ERROR_PREFIX_STREAM_INTERRUPTED))
        );
    }
}
