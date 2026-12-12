use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::storage::SettingsFile;

pub const AUTO_STYLE: &str = "文体お任せ";
pub const DEFAULT_MARK: &str = "📝";
pub const ICON_PREFIX: &str = "icon:";
pub const JAPANESE_FORMS: [(&str, &str); 2] = [("常体", "📝"), ("丁寧体", "🤝")];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleMark<'a> {
    Emoji(&'a str),
    Icon(&'a str),
}

impl<'a> StyleMark<'a> {
    pub fn parse(text: &'a str) -> Self {
        let text = text.trim();
        if let Some(name) = text.strip_prefix(ICON_PREFIX).filter(|name| {
            !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphanumeric())
        }) {
            Self::Icon(name)
        } else {
            Self::Emoji(single_emoji(text).unwrap_or(DEFAULT_MARK))
        }
    }
}

pub fn single_emoji(text: &str) -> Option<&str> {
    static EXTENDED_PICTOGRAPHIC: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\p{Extended_Pictographic}").expect("supported Unicode property")
    });
    let text = text.trim();
    let mut clusters = text.graphemes(true);
    let cluster = clusters.next()?;
    (clusters.next().is_none() && EXTENDED_PICTOGRAPHIC.is_match(cluster)).then_some(cluster)
}

pub fn clean_mark(text: &str) -> &str {
    let text = text.trim();
    if text.starts_with(ICON_PREFIX) {
        return text;
    }
    text.graphemes(true).next().unwrap_or(DEFAULT_MARK)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StylePreset {
    pub name: &'static str,
    pub mark: &'static str,
    pub instruction: &'static str,
}

pub const PRESET_STYLES: &[StylePreset] = &[
    StylePreset {
        mark: "✨",
        name: AUTO_STYLE,
        instruction: "原文の内容・文脈・相手との距離感に合わせて最も自然な文体を選んでください。",
    },
    StylePreset {
        mark: "👔",
        name: "フォーマル",
        instruction: "礼儀正しく格式のある丁寧な表現を使ってください。敬語や書き言葉として自然な語彙を選びます。",
    },
    StylePreset {
        mark: "💼",
        name: "ビジネス",
        instruction: "ビジネスメールや社内文書に適した、簡潔で礼儀正しく明確な表現にしてください。",
    },
    StylePreset {
        mark: "🛎️",
        name: "お客様向け",
        instruction: "顧客対応・サポート向けに、配慮が行き届いた柔らかく丁寧な敬語表現にしてください。",
    },
    StylePreset {
        mark: "😎",
        name: "カジュアル",
        instruction: "親しみやすく肩の力の抜けた自然な会話表現にしてください。硬すぎる言い回しは避けます。",
    },
    StylePreset {
        mark: "💬",
        name: "SNS・チャット",
        instruction: "チャットやSNSに投稿しやすい、短くテンポの良い口語的な表現にしてください。",
    },
    StylePreset {
        mark: "🎓",
        name: "学術・論文",
        instruction: "論文・レポートに適した客観的で論理的な文体と専門的な語彙を使ってください。",
    },
    StylePreset {
        mark: "🛠️",
        name: "技術文書",
        instruction: "技術ドキュメント・仕様書・Issue向けに、曖昧さを排した正確で簡潔な表現にしてください。",
    },
    StylePreset {
        mark: "🌱",
        name: "やさしい言葉",
        instruction: "専門用語や難しい漢字・表現を避け、誰にでもすぐ理解できる平易でやさしい表現にしてください。",
    },
];

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct WritingStyle {
    #[serde(rename = "emoji")]
    pub mark: String,
    pub name: String,
    #[serde(default)]
    pub instruction: String,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

pub fn custom_styles(settings: &SettingsFile) -> Vec<WritingStyle> {
    let Some(styles) = settings
        .extra
        .get("customStyles")
        .or_else(|| settings.extra.get("styles"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut seen: BTreeSet<_> = PRESET_STYLES
        .iter()
        .map(|style| style.name.to_owned())
        .collect();
    styles
        .iter()
        .filter_map(|value| serde_json::from_value::<WritingStyle>(value.clone()).ok())
        .filter_map(|mut style| {
            let name = style.name.trim();
            if name.is_empty() || !seen.insert(name.to_owned()) {
                return None;
            }
            style.name = name.to_owned();
            style.mark = style.mark.trim().to_owned();
            style.instruction = style.instruction.trim().to_owned();
            Some(style)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_phosphor_names_and_emoji_graphemes() {
        assert_eq!(
            StyleMark::parse("icon:BookOpen"),
            StyleMark::Icon("BookOpen")
        );
        assert_eq!(clean_mark(" 👩🏽‍💻 hi"), "👩🏽‍💻");
        assert_eq!(single_emoji(" 👩🏽‍💻 "), Some("👩🏽‍💻"));
        assert_eq!(single_emoji("🇯🇵"), None);
    }
}
