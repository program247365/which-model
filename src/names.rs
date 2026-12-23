//! Turning the many spellings of a model's name into one key.

use regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

static ALIASES: LazyLock<HashMap<String, String>> =
    LazyLock::new(|| toml::from_str(include_str!("../aliases.toml")).expect("aliases.toml parses"));

static PARENS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\(([^)]*)\)").unwrap());

static EFFORT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\s*\((minimal|low|medium|high|x-?high|extra high|max|none|thinking)\)\s*$")
        .unwrap()
});

/// "anthropic/claude-opus-5.6", "Claude Opus 5.6" and "Opus 5.6" all become
/// "opus-5-6".
pub fn key(name: &str) -> String {
    let name = name.to_lowercase();
    let name = name.rsplit('/').next().unwrap_or(&name);
    let name = name.rsplit(": ").next().unwrap_or(name);
    let name = PARENS.replace_all(name, |c: &regex::Captures| {
        let is_date = !c[1].is_empty() && c[1].bytes().all(|b| b.is_ascii_digit());
        if is_date {
            format!(" {} ", &c[1])
        } else {
            " ".to_string()
        }
    });
    let mut words: Vec<String> = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(short_date)
        .collect();
    if words.len() > 1 && words[0] == "claude" {
        words.remove(0);
    }
    if let Some((family, version)) = words.first().and_then(|w| split_family(w)) {
        words.splice(0..1, [family, version]);
    }
    let key = words.join("-");
    ALIASES.get(&key).cloned().unwrap_or(key)
}

/// Sources write the same dated release as 20261017 or 1017.
fn short_date(word: &str) -> String {
    let is_date =
        word.len() == 8 && word.starts_with("20") && word.bytes().all(|b| b.is_ascii_digit());
    if is_date { &word[4..] } else { word }.to_string()
}

/// "qwen4" is the same family and version as "qwen 4".
fn split_family(word: &str) -> Option<(String, String)> {
    let at = word.find(|c: char| c.is_ascii_digit())?;
    let (family, version) = word.split_at(at);
    (!family.is_empty() && version.bytes().all(|b| b.is_ascii_digit()))
        .then(|| (family.to_string(), version.to_string()))
}

/// Leaderboards put the reasoning effort in trailing parentheses.
pub fn split_effort(name: &str) -> (String, Option<String>) {
    match EFFORT.captures(name) {
        Some(c) => (
            name[..c.get(0).unwrap().start()].to_string(),
            Some(c[1].to_string()),
        ),
        None => (name.to_string(), None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vendor_prefixes_and_punctuation_do_not_matter() {
        assert_eq!(key("Claude Opus 5.6"), "opus-5-6");
        assert_eq!(key("anthropic/claude-opus-5.6"), "opus-5-6");
        assert_eq!(key("OpenAI: GPT-6.3 Astra"), "gpt-6-3-astra");
        assert_eq!(key("GPT 6.3 Astra"), "gpt-6-3-astra");
        assert_eq!(key("Qwen 4 Max"), key("Qwen4-Max"));
    }

    #[test]
    fn dated_versions_stay_separate_and_agree_on_the_date() {
        assert_eq!(key("Qwen3.8-Max (0902)"), "qwen-3-8-max-0902");
        assert_eq!(
            key("DeepSeek-V4.1-Flash-20261017"),
            key("DeepSeek V4.1 Flash 1017")
        );
        assert_ne!(
            key("DeepSeek-V4.1-Flash-20261017"),
            key("DeepSeek-V4.1-Flash-20261214")
        );
    }

    #[test]
    fn aliases_apply() {
        assert_eq!(key("Gemini Carbon"), "gemini-4-carbon");
        assert_eq!(key("Gemini 4 Helium"), "gemini-helium");
    }

    #[test]
    fn effort_is_split_from_the_name() {
        assert_eq!(
            split_effort("GPT-6.3 Astra (Max)"),
            ("GPT-6.3 Astra".to_string(), Some("Max".to_string()))
        );
        assert_eq!(split_effort("Qwen3.8-Max (0902)").1, None);
        assert_eq!(split_effort("Nemotron (NVFP4)").1, None);
        assert_eq!(split_effort("Hy4").0, "Hy4");
    }
}
