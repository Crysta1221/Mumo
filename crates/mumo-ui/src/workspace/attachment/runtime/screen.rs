use regex::RegexSet;
use std::{path::Path, sync::LazyLock};

pub(super) fn sensitive_name(path: &Path) -> bool {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    name == ".env"
        || name.starts_with(".env.")
        || name.ends_with(".env")
        || matches!(
            name.as_str(),
            "id_rsa"
                | "id_dsa"
                | "id_ecdsa"
                | "id_ed25519"
                | ".netrc"
                | "_netrc"
                | ".npmrc"
                | ".pypirc"
                | "credentials"
                | "credentials.json"
                | "secrets.json"
                | "secrets.yml"
                | "secrets.yaml"
                | "kubeconfig"
                | "passwords.csv"
                | "passwords.txt"
                | "auth.json"
        )
        || matches!(
            name.rsplit_once('.').map(|(_, ext)| ext),
            Some("pem" | "key" | "p12" | "pfx" | "ppk" | "kdbx" | "keystore" | "jks")
        )
}

// Local heuristics only. Never include the match in diagnostics.
pub(super) fn sensitive_text(text: &str) -> bool {
    static PATTERNS: LazyLock<RegexSet> = LazyLock::new(|| {
        RegexSet::new([
        r"(?i)-----BEGIN (?:[A-Z0-9 ]+ )?PRIVATE KEY-----",
        r"(?i)\b(?:bearer|basic)\s+[A-Za-z0-9_+./=-]{16,}",
        r"\b(?:sk-[A-Za-z0-9_-]{20,}|gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{30,}|AIza[\w-]{35}|(?:AKIA|ASIA)[A-Z0-9]{16}|xox[baprs]-[\w-]{16,})",
        r#"(?i)(?:^|[^a-z0-9])(?:api[_-]?key|access[_-]?key(?:[_-]?id)?|(?:access|refresh|auth|session)[_-]?token|token|password|passwd|secret|client[_-]?secret|private[_-]?key|パスワード|秘密鍵)["']?\s*[:=：]\s*["']?[^\s"'{}<>,;$]{4,}"#,
        r"(?i)\b(?:postgres(?:ql)?|mysql|mongodb(?:\+srv)?|redis|https?)://[^/\s:@]+:[^/\s@]+@",
        r"(?i)\b(?:strictly confidential|top secret)\b|社外秘|極秘|機密扱い",
    ]).expect("valid attachment patterns")
    });
    PATTERNS.is_match(text)
}
