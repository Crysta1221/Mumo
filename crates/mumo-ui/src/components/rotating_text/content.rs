#[derive(Clone, Copy)]
pub struct Headline {
    pub text: &'static str,
    pub flag: &'static str,
}

#[derive(Clone, Copy)]
pub(super) struct LanguageHeadlines {
    pub(super) flag: &'static str,
    pub(super) lines: &'static [&'static str],
}

pub(super) const LANGUAGE_POOLS: [LanguageHeadlines; 30] = [
    LanguageHeadlines {
        flag: "jp",
        lines: &[
            "どこから始めますか？",
            "何から始めましょう？",
            "今日は何を伝えますか？",
            "伝えたいのは何ですか？",
        ],
    },
    LanguageHeadlines {
        flag: "us",
        lines: &[
            "Where should we start?",
            "What's on your mind?",
            "Where do we begin?",
        ],
    },
    LanguageHeadlines {
        flag: "cn",
        lines: &["我们从哪里开始呢？", "今天想聊点什么？"],
    },
    LanguageHeadlines {
        flag: "tw",
        lines: &["我們從哪裡開始呢？", "今天想聊些什麼？"],
    },
    LanguageHeadlines {
        flag: "kr",
        lines: &["어디서부터 시작할까요?", "무엇을 도와드릴까요?"],
    },
    LanguageHeadlines {
        flag: "es",
        lines: &["¿Por dónde empezamos?", "¿En qué te ayudo?"],
    },
    LanguageHeadlines {
        flag: "fr",
        lines: &["On commence par quoi ?", "Par où commencer ?"],
    },
    LanguageHeadlines {
        flag: "de",
        lines: &["Womit fangen wir an?", "Wo fangen wir an?"],
    },
    LanguageHeadlines {
        flag: "it",
        lines: &["Da dove cominciamo?", "Di cosa hai bisogno?"],
    },
    LanguageHeadlines {
        flag: "pt",
        lines: &["Por onde começamos?", "Como posso ajudar?"],
    },
    LanguageHeadlines {
        flag: "ru",
        lines: &["С чего начнём?", "Чем могу помочь?"],
    },
    LanguageHeadlines {
        flag: "nl",
        lines: &["Waar beginnen we?"],
    },
    LanguageHeadlines {
        flag: "pl",
        lines: &["Od czego zaczniemy?"],
    },
    LanguageHeadlines {
        flag: "tr",
        lines: &["Nereden başlayalım?"],
    },
    LanguageHeadlines {
        flag: "sa",
        lines: &["من أين نبدأ؟"],
    },
    LanguageHeadlines {
        flag: "in",
        lines: &["हम कहाँ से शुरू करें?"],
    },
    LanguageHeadlines {
        flag: "th",
        lines: &["เริ่มจากตรงไหนดี"],
    },
    LanguageHeadlines {
        flag: "vn",
        lines: &["Bắt đầu từ đâu nhỉ?"],
    },
    LanguageHeadlines {
        flag: "id",
        lines: &["Mulai dari mana?"],
    },
    LanguageHeadlines {
        flag: "se",
        lines: &["Var ska vi börja?"],
    },
    LanguageHeadlines {
        flag: "gr",
        lines: &["Από πού να ξεκινήσουμε;"],
    },
    LanguageHeadlines {
        flag: "il",
        lines: &["מאיפה מתחילים?"],
    },
    LanguageHeadlines {
        flag: "ua",
        lines: &["З чого почнемо?"],
    },
    LanguageHeadlines {
        flag: "cz",
        lines: &["Kde začneme?"],
    },
    LanguageHeadlines {
        flag: "fi",
        lines: &["Mistä aloitetaan?"],
    },
    LanguageHeadlines {
        flag: "hu",
        lines: &["Hol kezdjük?"],
    },
    LanguageHeadlines {
        flag: "ro",
        lines: &["De unde începem?"],
    },
    LanguageHeadlines {
        flag: "dk",
        lines: &["Hvor skal vi starte?"],
    },
    LanguageHeadlines {
        flag: "no",
        lines: &["Hvor skal vi begynne?"],
    },
    LanguageHeadlines {
        flag: "ir",
        lines: &["از کجا شروع کنیم؟"],
    },
];

pub(super) fn static_headline_for_locale(locale_id: &str) -> Headline {
    let target_flag = match locale_id.trim().to_ascii_lowercase().as_str() {
        "ja" | "ja-jp" => "jp",
        "en" | "en-us" | "en-gb" => "us",
        "zh" | "zh-cn" | "zh-hans" => "cn",
        "zh-tw" | "zh-hant" => "tw",
        "ko" | "ko-kr" => "kr",
        "es" => "es",
        "fr" => "fr",
        "de" => "de",
        "it" => "it",
        "pt" | "pt-br" => "pt",
        "ru" => "ru",
        _ => "us",
    };
    let entry = LANGUAGE_POOLS
        .iter()
        .find(|pool| pool.flag == target_flag)
        .unwrap_or(&LANGUAGE_POOLS[1]);
    Headline {
        text: entry.lines[0],
        flag: entry.flag,
    }
}

#[cfg(test)]
mod tests {
    use super::static_headline_for_locale;

    #[test]
    fn picks_japanese_headline_for_ja_locale() {
        let h = static_headline_for_locale("ja");
        assert_eq!(h.flag, "jp");
        assert_eq!(h.text, "どこから始めますか？");
    }

    #[test]
    fn picks_english_headline_for_en_and_unknown_locales() {
        let en = static_headline_for_locale("en");
        assert_eq!(en.flag, "us");
        assert_eq!(en.text, "Where should we start?");

        let unknown = static_headline_for_locale("xx");
        assert_eq!(unknown.flag, "us");
    }
}
