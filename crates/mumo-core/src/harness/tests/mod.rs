mod attachments;
mod learning;
mod quiz;
mod routing;
mod translation;

use super::stream::TurnEvent;
use crate::paths::AppPaths;
use serde_json::{Value, json};
use tokio::sync::mpsc::unbounded_channel;

use crate::test_http::{Response, serve};

use super::guardrails;
use super::review::{byok_translation_notes, byok_verify_back};
use super::routing::{Verdict, route_by_rules};
use super::turn::byok_run_turn;
use super::types::*;

fn paths(root: &std::path::Path) -> AppPaths {
    AppPaths {
        config_dir: root.join("config"),
        local_data_dir: root.join("local"),
    }
}

fn completion(content: &str) -> Response {
    Response {
        status: "200 OK",
        content_type: "application/json",
        extra_headers: String::new(),
        body: json!({"choices": [{"message": {"role": "assistant", "content": content}}]})
            .to_string()
            .into_bytes(),
    }
}

fn stream(pieces: &[&str]) -> Response {
    let mut body = String::new();
    for piece in pieces {
        let data = json!({"choices": [{"delta": {"content": piece}}]});
        body.push_str(&format!("data: {data}\n\n"));
    }
    body.push_str("data: [DONE]\n\n");
    Response {
        status: "200 OK",
        content_type: "text/event-stream",
        extra_headers: String::new(),
        body: body.into_bytes(),
    }
}

const PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jLv8AAAAASUVORK5CYII=";

fn png_attachment() -> crate::byok::AttachmentInput {
    serde_json::from_value(json!({"name": "image.png", "mimeType": "image/png", "data": PNG}))
        .unwrap()
}

fn provider(base: &str) -> Value {
    json!({"providerId": "fixture", "kind": "openai_compat", "authMode": "none",
        "baseUrl": format!("{base}/v1"), "model": "fixture-model"})
}

fn input(base: &str, mode: &str, text: &str) -> RunTurnInput {
    let config = json!({"provider": provider(base), "sourceLang": "自動判定",
        "sourceLangEng": "Auto-detect", "targetLang": "日本語", "targetLangEng": "Japanese",
        "targetLangCode": "ja", "styleName": "お任せ", "preserveTokens": true,
        "learnKind": "添削"});
    let mut value = json!({"currentMode": mode, "autoMode": false, "approach": "自然",
        "detail": "標準", "glossaryEnabled": true,
        "glossaryEntries": [{"source": "project", "target": "プロジェクト"}],
        "text": text, "modeTargets": {"translate": config, "talk": config, "learn": config},
        "knownLanguages": [{"name": "英語", "english": "English", "code": "en"}]});
    // A quoted question stays in Talk without calling the intent classifier.
    if mode == "talk" {
        value["quote"] = json!({"intent": "ask", "text": "Can you help?"});
    }
    serde_json::from_value(value).unwrap()
}
