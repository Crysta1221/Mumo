use std::sync::LazyLock;

use regex::Regex;

use crate::document::DocumentTypography;

static MATH_FONT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)(?:^|[+_-])(?:",
        r"(?:cmmi|cmmib|cmsy|cmbsy|cmex|msam|msbm|eufm|eusm|rsfs|wasy|lmmi|lmsy|lmex)\d*",
        r"|(?:stix(?:two)?math|stixsize|xits ?math|latin ?modern ?math|cambria ?math|",
        r"asana ?math|tex ?gyre ?math|dejavu ?math|noto ?sans ?math|libertinus ?math|",
        r"mjxtex|mathjax|ntxmi|ntxsy|ntxex)[\w-]*|symbol(?:mt)?|mt ?extra)(?:$|[+_-])"
    ))
    .unwrap()
});

static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)^[\s(]*[+−-]?(?:\d+(?:[.,]\d+)*|[.,]\d+)(?:e[+−-]?\d+)?",
        r"(?:\s*[±×/–:−-]\s*[+−-]?\d+(?:[.,]\d+)*)*",
        r"\s*(?:%|‰|°[cf]?|[μµ]?[sm]²?|[kcmn]m[²³]?|[kmg]?hz|",
        r"ms|ns|kg|g|kb|mb|gb|tb|s|pt|px|fps|tok/s|[×x])?[\s)]*$"
    ))
    .unwrap()
});

static CAPTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r#"^(?:(?i:fig(?:ure)?|tab(?:le)?|alg(?:orithm)?)\.?\s*\d+[a-zA-Z]?"#,
        r#"(?:$|[:.\-–—]|\s+[\p{Lu}(\["'“‘])|[図表]\s*\d)"#
    ))
    .unwrap()
});

static HEADING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)^(?:\d+(?:\.\d+)*[.)]?\s+)?(?:abstract|introduction|related work|",
        r"background|methods?|materials and methods|results|discussion|conclusions?|",
        r"references|acknowledg(?:e)?ments?|appendix|summary|contents|limitations|",
        r"概要|要旨|はじめに|結論|参考文献)\s*[:：.]?$"
    ))
    .unwrap()
});

static LIST_START: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:[•‣◦▪●○·⁃*–—-]|\(?\d+[.)]|\(?[a-z][.)])\s+").unwrap());

static CODE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^(?:[A-Za-z_][\w.]*\s*=[^=].*[;{}]|",
        r"(?:if|while|for|switch|catch)\s*\(.+\)\s*\{?|",
        r"for\s+[A-Za-z_]\w*\s+in\s+.+:|if\s+[A-Za-z_][\w.]*\(.+\):\s*(?:break|continue|return\b.*)?|",
        r"[A-Za-z_][\w.]*\([^\n]*\)\s*;?|",
        r"(?:let|const|var)\s+[A-Za-z_$][\w$]*\s*=.+;|",
        r"(?:def|function|class)\s+[A-Za-z_$][\w$]*\s*[(:{].*|",
        r"[A-Za-z][\da-z]*(?:[A-Z][\da-z]+)+)$"
    ))
    .unwrap()
});

static CONTACT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:(?:https?://|www\.)\S+|[\w.+-]+@[\w.-]+\.[A-Za-z]{2,})$").unwrap()
});

pub(in crate::document) fn math_font(name: &str) -> bool {
    MATH_FONT.is_match(name)
}

fn cjk(c: char) -> bool {
    matches!(
        c as u32,
        0x3000..=0x30ff | 0x3400..=0x9fff | 0xac00..=0xd7af | 0xf900..=0xfaff | 0x20000..=0x3134f
    )
}

pub(super) fn join(before: &mut String, after: &str, space: bool) {
    if space
        && !before.ends_with(char::is_whitespace)
        && !after.starts_with(char::is_whitespace)
        && !before
            .chars()
            .next_back()
            .zip(after.chars().next())
            .is_some_and(|(a, b)| cjk(a) && cjk(b))
    {
        before.push(' ');
    }
    before.push_str(after);
}

pub(super) fn join_wrapped(before: &mut String, after: &str) {
    let hyphen = before.chars().next_back();
    if matches!(hyphen, Some('-' | '‐' | '\u{00ad}' | '‑'))
        && before.chars().rev().nth(1).is_some_and(char::is_alphabetic)
        && after.starts_with(char::is_lowercase)
    {
        // A non-breaking hyphen is part of the word itself.
        if hyphen != Some('‑') {
            before.pop();
        }
        before.push_str(after);
    } else {
        join(before, after, true);
    }
}

pub(super) fn caption(text: &str) -> bool {
    CAPTION.is_match(text)
}

pub(super) fn heading(text: &str) -> bool {
    HEADING.is_match(text)
        || (text.split_whitespace().take(7).count() <= 6
            && text.chars().filter(|c| c.is_uppercase()).take(2).count() == 2
            && !text.chars().any(char::is_lowercase))
}

pub(super) fn table_header(text: &str) -> bool {
    text.chars().take(33).count() <= 32
        && !ends_sentence(text)
        && !text.chars().any(cjk)
        && text.split_whitespace().take(5).count() <= 4
        && text.split_whitespace().all(|word| {
            word.starts_with(char::is_uppercase) || matches!(word, "and" | "of" | "the" | "vs")
        })
}

pub(super) fn list_start(text: &str) -> bool {
    LIST_START.is_match(text)
}

pub(super) fn ends_sentence(text: &str) -> bool {
    text.trim_end_matches(['"', '\'', '’', '”', ')', '）', '」', '』'])
        .ends_with(['.', '!', '?', '。', '！', '？'])
}

pub(super) fn numeric(text: &str) -> bool {
    NUMBER.is_match(text)
}

pub(super) fn prose(text: &str) -> bool {
    text.split(|c: char| !c.is_alphabetic())
        .filter(|token| token.chars().count() >= 3)
        .take(3)
        .count()
        == 3
        || text
            .chars()
            .filter(|&c| cjk(c) && c.is_alphabetic())
            .take(6)
            .count()
            == 6
}

pub(super) fn fixed(text: &str, style: &DocumentTypography) -> bool {
    !text.chars().any(char::is_alphabetic)
        || numeric(text)
        || CONTACT.is_match(text)
        || (text.contains('_')
            && text
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_'))
        || CODE.is_match(text)
        || (style.family == "monospace" && text.contains(['=', '{', '[', ';', '_']) && !prose(text))
}

pub(super) fn equation(text: &str, math_chars: usize) -> bool {
    let formula = (math_chars >= 2
        && math_chars * 5 >= text.chars().filter(|c| !c.is_whitespace()).count() * 3)
        || (text.contains([
            '=', '∈', '≈', '≤', '≥', '≠', '×', '÷', '∑', '∏', '∫', '√', '±', '∇',
        ]) && text
            .split(|c: char| !c.is_alphabetic())
            .filter(|word| word.chars().count() >= 3)
            .take(2)
            .count()
            < 2
            && !text.chars().any(cjk));
    formula && !prose(text)
}
