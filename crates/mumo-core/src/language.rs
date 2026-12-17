#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Language {
    pub name: &'static str,
    pub english: &'static str,
    pub code: &'static str,
    pub flag: Option<&'static str>,
}

impl Language {
    pub const fn is_rtl(self) -> bool {
        matches!(self.code.as_bytes(), b"ar" | b"he" | b"fa" | b"ur")
    }
}

pub const AUTO_SOURCE: &str = "自動判定";
pub const AUTOMATIC: Language = Language {
    name: AUTO_SOURCE,
    english: "Automatic",
    code: "auto",
    flag: None,
};

const fn language(
    name: &'static str,
    english: &'static str,
    code: &'static str,
    flag: &'static str,
) -> Language {
    Language {
        name,
        english,
        code,
        flag: Some(flag),
    }
}

pub const LANGUAGES: &[Language] = &[
    language("日本語", "Japanese", "ja", "jp"),
    language("英語", "English", "en", "us"),
    language("中国語（簡体字）", "Chinese Simplified", "zh-Hans", "cn"),
    language("中国語（繁体字）", "Chinese Traditional", "zh-Hant", "tw"),
    language("韓国語", "Korean", "ko", "kr"),
    language("スペイン語", "Spanish", "es", "es"),
    language("フランス語", "French", "fr", "fr"),
    language("ドイツ語", "German", "de", "de"),
    language("ポルトガル語", "Portuguese", "pt", "pt"),
    language("イタリア語", "Italian", "it", "it"),
    language("ロシア語", "Russian", "ru", "ru"),
    language("オランダ語", "Dutch", "nl", "nl"),
    language("インドネシア語", "Indonesian", "id", "id"),
    language("タイ語", "Thai", "th", "th"),
    language("ベトナム語", "Vietnamese", "vi", "vn"),
    language("アラビア語", "Arabic", "ar", "sa"),
    language("ヒンディー語", "Hindi", "hi", "in"),
    language("ベンガル語", "Bengali", "bn", "bd"),
    language("マレー語", "Malay", "ms", "my"),
    language("トルコ語", "Turkish", "tr", "tr"),
    language("ポーランド語", "Polish", "pl", "pl"),
    language("ウクライナ語", "Ukrainian", "uk", "ua"),
    language("スウェーデン語", "Swedish", "sv", "se"),
    language("チェコ語", "Czech", "cs", "cz"),
    language("ルーマニア語", "Romanian", "ro", "ro"),
    language("ギリシャ語", "Greek", "el", "gr"),
    language("ハンガリー語", "Hungarian", "hu", "hu"),
    language("ヘブライ語", "Hebrew", "he", "il"),
    language("フィンランド語", "Finnish", "fi", "fi"),
    language("デンマーク語", "Danish", "da", "dk"),
    language("スワヒリ語", "Swahili", "sw", "ke"),
    language("ペルシア語", "Persian", "fa", "ir"),
    language("ウルドゥー語", "Urdu", "ur", "pk"),
    language("タガログ語", "Tagalog Filipino", "tl", "ph"),
    language("ネパール語", "Nepali", "ne", "np"),
    language("ミャンマー語", "Burmese Myanmar", "my", "mm"),
    language("クメール語", "Khmer", "km", "kh"),
    language("モンゴル語", "Mongolian", "mn", "mn"),
    language("ノルウェー語", "Norwegian", "no", "no"),
    language("ブルガリア語", "Bulgarian", "bg", "bg"),
    language("クロアチア語", "Croatian", "hr", "hr"),
    language("セルビア語", "Serbian", "sr", "rs"),
    language("スロバキア語", "Slovak", "sk", "sk"),
    language("スロベニア語", "Slovenian", "sl", "si"),
    language("リトアニア語", "Lithuanian", "lt", "lt"),
    language("ラトビア語", "Latvian", "lv", "lv"),
    language("エストニア語", "Estonian", "et", "ee"),
    language("カタルーニャ語", "Catalan", "ca", "es-ct"),
    language("アイスランド語", "Icelandic", "is", "is"),
    language("カザフ語", "Kazakh", "kk", "kz"),
    language("ウズベク語", "Uzbek", "uz", "uz"),
    language("アゼルバイジャン語", "Azerbaijani", "az", "az"),
    language("ジョージア語", "Georgian", "ka", "ge"),
    language("アルメニア語", "Armenian", "hy", "am"),
    language("シンハラ語", "Sinhala", "si", "lk"),
    language("アムハラ語", "Amharic", "am", "et"),
    language("アフリカーンス語", "Afrikaans", "af", "za"),
    language("ラオ語", "Lao", "lo", "la"),
];

pub fn find_language(name: &str) -> Option<&'static Language> {
    if name == AUTO_SOURCE {
        return Some(&AUTOMATIC);
    }
    LANGUAGES.iter().find(|language| language.name == name)
}

pub fn language_of_tag(tag: &str) -> Option<&'static Language> {
    let tag = tag.to_ascii_lowercase();
    let mut parts = tag.split('-');
    let code = match parts.next()? {
        "zh" => {
            if matches!(parts.next(), Some("hant" | "tw" | "hk" | "mo")) {
                "zh-Hant"
            } else {
                "zh-Hans"
            }
        }
        "nb" | "nn" => "no",
        "fil" => "tl",
        "iw" => "he",
        code => code,
    };
    LANGUAGES.iter().find(|language| language.code == code)
}

pub fn is_rtl(value: &str) -> bool {
    find_language(value)
        .or_else(|| language_of_tag(value))
        .is_some_and(|language| language.is_rtl())
}

#[test]
fn chinese_script_precedes_region() {
    for (tag, expected) in [
        ("zh-Hans-HK", "zh-Hans"),
        ("zh-Hant-CN", "zh-Hant"),
        ("zh-HK", "zh-Hant"),
    ] {
        assert_eq!(language_of_tag(tag).unwrap().code, expected);
    }
}
