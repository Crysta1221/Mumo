#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LanguageTier {
    Automatic,
    Core,
    Standard,
    Extended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Language {
    pub name: &'static str,
    pub english: &'static str,
    pub code: &'static str,
    pub flag: Option<&'static str>,
    pub tier: LanguageTier,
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
    tier: LanguageTier::Automatic,
};

macro_rules! languages_in_tier {
    ($name:ident, $tier:ident) => {
        const fn $name(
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
                tier: LanguageTier::$tier,
            }
        }
    };
}

languages_in_tier!(core, Core);
languages_in_tier!(standard, Standard);
languages_in_tier!(extended, Extended);

pub const LANGUAGES: &[Language] = &[
    core("日本語", "Japanese", "ja", "jp"),
    core("英語", "English", "en", "us"),
    core("中国語（簡体字）", "Chinese Simplified", "zh-Hans", "cn"),
    core("中国語（繁体字）", "Chinese Traditional", "zh-Hant", "tw"),
    core("韓国語", "Korean", "ko", "kr"),
    core("スペイン語", "Spanish", "es", "es"),
    core("フランス語", "French", "fr", "fr"),
    core("ドイツ語", "German", "de", "de"),
    core("ポルトガル語", "Portuguese", "pt", "pt"),
    core("イタリア語", "Italian", "it", "it"),
    core("ロシア語", "Russian", "ru", "ru"),
    core("オランダ語", "Dutch", "nl", "nl"),
    core("インドネシア語", "Indonesian", "id", "id"),
    core("タイ語", "Thai", "th", "th"),
    core("ベトナム語", "Vietnamese", "vi", "vn"),
    core("アラビア語", "Arabic", "ar", "sa"),
    standard("ヒンディー語", "Hindi", "hi", "in"),
    standard("ベンガル語", "Bengali", "bn", "bd"),
    standard("マレー語", "Malay", "ms", "my"),
    standard("トルコ語", "Turkish", "tr", "tr"),
    standard("ポーランド語", "Polish", "pl", "pl"),
    standard("ウクライナ語", "Ukrainian", "uk", "ua"),
    standard("スウェーデン語", "Swedish", "sv", "se"),
    standard("チェコ語", "Czech", "cs", "cz"),
    standard("ルーマニア語", "Romanian", "ro", "ro"),
    standard("ギリシャ語", "Greek", "el", "gr"),
    standard("ハンガリー語", "Hungarian", "hu", "hu"),
    standard("ヘブライ語", "Hebrew", "he", "il"),
    standard("フィンランド語", "Finnish", "fi", "fi"),
    standard("デンマーク語", "Danish", "da", "dk"),
    standard("スワヒリ語", "Swahili", "sw", "ke"),
    standard("ペルシア語", "Persian", "fa", "ir"),
    standard("ウルドゥー語", "Urdu", "ur", "pk"),
    extended("タガログ語", "Tagalog Filipino", "tl", "ph"),
    extended("ネパール語", "Nepali", "ne", "np"),
    extended("ミャンマー語", "Burmese Myanmar", "my", "mm"),
    extended("クメール語", "Khmer", "km", "kh"),
    extended("モンゴル語", "Mongolian", "mn", "mn"),
    extended("ノルウェー語", "Norwegian", "no", "no"),
    extended("ブルガリア語", "Bulgarian", "bg", "bg"),
    extended("クロアチア語", "Croatian", "hr", "hr"),
    extended("セルビア語", "Serbian", "sr", "rs"),
    extended("スロバキア語", "Slovak", "sk", "sk"),
    extended("スロベニア語", "Slovenian", "sl", "si"),
    extended("リトアニア語", "Lithuanian", "lt", "lt"),
    extended("ラトビア語", "Latvian", "lv", "lv"),
    extended("エストニア語", "Estonian", "et", "ee"),
    extended("カタルーニャ語", "Catalan", "ca", "es-ct"),
    extended("アイスランド語", "Icelandic", "is", "is"),
    extended("カザフ語", "Kazakh", "kk", "kz"),
    extended("ウズベク語", "Uzbek", "uz", "uz"),
    extended("アゼルバイジャン語", "Azerbaijani", "az", "az"),
    extended("ジョージア語", "Georgian", "ka", "ge"),
    extended("アルメニア語", "Armenian", "hy", "am"),
    extended("シンハラ語", "Sinhala", "si", "lk"),
    extended("アムハラ語", "Amharic", "am", "et"),
    extended("アフリカーンス語", "Afrikaans", "af", "za"),
    extended("ラオ語", "Lao", "lo", "la"),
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
            if parts.any(|part| matches!(part, "hant" | "tw" | "hk" | "mo")) {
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
