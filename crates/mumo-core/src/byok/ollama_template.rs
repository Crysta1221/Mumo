const PLAMO_REPOSITORY: &str = "mitmul/plamo-2-translate";

pub fn is_plamo_ollama_model(model: &str) -> bool {
    model.split(':').next() == Some(PLAMO_REPOSITORY)
}

pub(crate) fn plamo_target_language(
    source: Option<&str>,
    target: &str,
) -> Result<&'static str, String> {
    match (source, target) {
        (None | Some("English"), "Japanese") => Ok("Japanese"),
        (None | Some("Japanese"), "English") => Ok("English"),
        _ => {
            Err("PLaMoは日本語と英語の間で翻訳できます。翻訳元と翻訳先を確認してください。".into())
        }
    }
}
