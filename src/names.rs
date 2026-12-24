//! Turning the many spellings of a model's name into one key.

use crate::catalog::{Catalog, Lab};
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
    let parens = |c: &regex::Captures| {
        let is_date = !c[1].is_empty() && c[1].bytes().all(|b| b.is_ascii_digit());
        if is_date {
            format!(" {} ", &c[1])
        } else {
            " ".to_string()
        }
    };
    // Most names have none, and this runs for every phrase in every title.
    let name = if name.contains('(') {
        PARENS.replace_all(name, parens)
    } else {
        name.into()
    };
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

/// Catalog keys named in a title, snippet or URL, in order of appearance.
pub fn find_models(text: &str, catalog: &Catalog) -> Vec<String> {
    let is_url = text.starts_with("http");
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || c == '/' || (is_url && c == '-'))
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
        .map(|w| w.trim_end_matches("'s").trim_end_matches("’s"))
        .filter(|w| !w.is_empty())
        .collect();
    let mut found: Vec<String> = Vec::new();
    let mut at = 0;
    while at < words.len() {
        if !catalog.has_family(leading_word(words[at])) {
            at += 1;
            continue;
        }
        // The longest run of words that is a name wins: "GPT-6.3 Astra", not "GPT-6.3".
        let longest = (1..=7.min(words.len() - at)).rev().find_map(|n| {
            let phrase = words[at..at + n].join(" ");
            // A one-word name such as "Ergo" is too ordinary to trust in prose.
            let ordinary = phrase.chars().all(char::is_alphabetic);
            let keys = if ordinary {
                Vec::new()
            } else {
                named(&key(&phrase), catalog)
            };
            (!keys.is_empty()).then_some((n, keys))
        });
        let Some((n, keys)) = longest else {
            at += 1;
            continue;
        };
        found.extend(keys);
        let start = at;
        at += n;
        // "GPT-6.2 Astra and Sol" names two models.
        while let [join, word, ..] = words[at..] {
            let sibling = [&words[start..start + n - 1], &[word]].concat().join(" ");
            let sibling = key(&sibling);
            if !matches!(join, "and" | "&") || n < 2 || catalog.get(&sibling).is_none() {
                break;
            }
            found.push(sibling);
            at += 2;
        }
    }
    let mut seen = std::collections::HashSet::new();
    found.retain(|k| seen.insert(k.clone()));
    found
}

/// The letters a name opens with: "GPT" in "GPT‑6.3", "Qwen" in "Qwen4".
pub fn leading_word(text: &str) -> &str {
    let end = text
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(text.len());
    &text[..end]
}

static BARE_VERSION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z]+(-\d{1,2}){1,2}$").unwrap());

/// The models a normalized phrase names. A bare version such as "gpt-6-3"
/// stands for its models when there are only one or two of them.
fn named(key: &str, catalog: &Catalog) -> Vec<String> {
    if catalog.get(key).is_some() {
        return vec![key.to_string()];
    }
    if !BARE_VERSION.is_match(key) {
        return Vec::new();
    }
    let members: Vec<String> = catalog
        .iter()
        .filter(|m| m.general)
        .filter(|m| {
            m.key
                .strip_prefix(key)
                .and_then(|rest| rest.strip_prefix('-'))
                .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_alphabetic()))
        })
        .map(|m| m.key.clone())
        .collect();
    if members.len() <= 2 {
        members
    } else {
        Vec::new()
    }
}

/// A model name that looks real and isn't in the catalog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub key: String,
    pub name: String,
    pub lab: Lab,
}

struct Family {
    lab: Lab,
    /// Captures `tier` (Opus, Large), `version` and `codename`, where it has them.
    pattern: Regex,
}

static FAMILIES: LazyLock<Vec<Family>> = LazyLock::new(|| {
    [
        (
            Lab::OpenAI,
            r"\bGPT[-‑ ]?(?<version>\d+(?:\.\d+)?)(?:[-‑ ](?<codename>[A-Z][a-z]+))?\b",
        ),
        (Lab::OpenAI, r"\bGPT[-‑](?<codename>[A-Z][a-z]{2,})\b"),
        (
            Lab::Anthropic,
            r"\b(?<tier>Opus|Sonnet|Haiku|Fable|Mythos) (?:(?<version>\d+(?:\.\d+)?)|(?<codename>Next))\b",
        ),
        (
            Lab::Google,
            r"\bGemini (?<version>\d+(?:\.\d+)?)(?: (?<codename>[A-Z][a-z]+))?\b",
        ),
        (Lab::Xai, r"\bGrok (?<version>\d+(?:\.\d+)?)\b"),
        (
            Lab::Mistral,
            r"\bMistral (?:(?<tier>Large|Medium|Small) )?(?<version>\d+(?:\.\d+)?)\b",
        ),
    ]
    .into_iter()
    .map(|(lab, pattern)| Family {
        lab,
        pattern: Regex::new(pattern).unwrap(),
    })
    .collect()
});

/// Capitalized words that follow a family name without naming a new model.
const NOT_CODENAMES: &str = " agent agents and api app apps audio based class code codex cyber \
    decision deep embedding family flash for generated healthcare image in is level lite live \
    mini model models nano omni on oss powered preview pro realtime release robotics series \
    style system the thinking transcribe translate turbo ultra video voice vs with written zero ";

/// Names in a title that a later release might confirm: a version newer than
/// any known one, or a codename nobody has listed.
pub fn find_unknown(title: &str, catalog: &Catalog) -> Vec<Candidate> {
    let mut found: Vec<Candidate> = Vec::new();
    for family in FAMILIES.iter() {
        for c in family.pattern.captures_iter(title) {
            let part = |name| c.name(name).map(|m| m.as_str());
            let brand = match family.lab {
                Lab::OpenAI => "GPT",
                Lab::Anthropic => "Claude",
                Lab::Google => "Gemini",
                Lab::Xai => "Grok",
                Lab::Mistral => "Mistral",
            };
            let line = match part("tier") {
                Some(tier) => format!("{brand} {tier}"),
                None => brand.to_string(),
            };
            let newest = newest_version(&key(&line), catalog);
            let codename = part("codename");
            let known_codename =
                codename.filter(|w| has_word(catalog, family.lab, &w.to_lowercase()));
            let new_codename = codename.filter(|w| {
                *w == "Next"
                    || (known_codename.is_none()
                        && !is_pun(catalog, family.lab, &w.to_lowercase())
                        && !NOT_CODENAMES.contains(&format!(" {} ", w.to_lowercase()))
                        && !is_title_case(title, c.get(0).unwrap().range()))
            });
            let dash = if family.lab == Lab::OpenAI { "-" } else { " " };
            let name = match (part("version"), newest) {
                (Some(v), Some(newest)) => {
                    let version = parse_version(v);
                    if version > newest && version.0 <= newest.0 + 1 {
                        let codename = known_codename.map(|w| format!(" {w}"));
                        format!("{line}{dash}{v}{}", codename.unwrap_or_default())
                    } else if let Some(word) = new_codename.filter(|_| version.0 == newest.0) {
                        format!("{line}{dash}{v} {word}")
                    } else {
                        continue;
                    }
                }
                (None, _) => match new_codename {
                    Some(word) => format!("{line}{dash}{word}"),
                    None => continue,
                },
                _ => continue,
            };
            let key = key(&name);
            if catalog.get(&key).is_none() && !found.iter().any(|f| f.key == key) {
                found.push(Candidate {
                    key,
                    name,
                    lab: family.lab,
                });
            }
        }
    }
    found
}

fn parse_version(text: &str) -> (u32, u32) {
    let (major, minor) = text.split_once('.').unwrap_or((text, "0"));
    (major.parse().unwrap_or(0), parse_minor(minor).unwrap_or(0))
}

/// Grok 4.20 came before Grok 4.3: a trailing zero marks a decimal.
fn parse_minor(text: &str) -> Option<u32> {
    let digits = text.trim_end_matches('0');
    if digits.is_empty() { "0" } else { digits }.parse().ok()
}

/// The version in the rest of a key: "6-3-astra" is 6.3. Longer numbers are dates.
fn version_of(rest: &str) -> Option<(u32, u32)> {
    let mut words = rest.split('-').take_while(|w| w.len() <= 2);
    let major = words.next()?.parse().ok()?;
    Some((major, words.next().and_then(parse_minor).unwrap_or(0)))
}

fn newest_version(line: &str, catalog: &Catalog) -> Option<(u32, u32)> {
    catalog
        .iter()
        .filter_map(|m| version_of(m.key.strip_prefix(line)?.strip_prefix('-')?))
        .max()
}

fn has_word(catalog: &Catalog, lab: Lab, word: &str) -> bool {
    catalog
        .iter()
        .any(|m| m.lab == Some(lab) && m.key.split('-').any(|w| w == word))
}

/// "Astraturfing" plays on Astra. It isn't the next codename.
fn is_pun(catalog: &Catalog, lab: Lab, word: &str) -> bool {
    catalog
        .iter()
        .filter(|m| m.lab == Some(lab))
        .flat_map(|m| m.key.split('-'))
        .any(|w| w.len() >= 4 && word.len() > w.len() && word.starts_with(w))
}

/// In "A Headline Written Like This" a capital letter doesn't mark a name.
fn is_title_case(title: &str, name: std::ops::Range<usize>) -> bool {
    let rest = format!("{} {}", &title[..name.start], &title[name.end..]);
    let words: Vec<&str> = rest
        .split_whitespace()
        .skip(usize::from(name.start > 0))
        .filter(|w| w.chars().count() >= 4)
        .collect();
    let capitals = words
        .iter()
        .filter(|w| w.starts_with(|c: char| c.is_uppercase()))
        .count();
    capitals * 2 > words.len()
}

/// Whether an id found in the wild is a newer version of a family we know.
pub fn is_newer_than_known(id: &str, catalog: &Catalog) -> bool {
    let key = key(id);
    if catalog.get(&key).is_some() {
        return false;
    }
    let Some((line, rest)) = key.split_once('-') else {
        return false;
    };
    match (version_of(rest), newest_version(line, catalog)) {
        (Some(version), Some(newest)) => version > newest,
        _ => false,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::sources::Model;

    /// The current models, as of 2026-12-23.
    pub(crate) fn catalog() -> Catalog {
        let day = |d: &str| Some(d.parse().unwrap());
        let model = |id: &str, name: &str, vendor: &str, released: &str| Model {
            id: id.into(),
            name: name.into(),
            vendor: vendor.into(),
            released: day(released),
            listed_at: None,
            input_price: None,
            output_price: None,
            context: None,
            general: !id.contains("healthcare"),
            open_weights: None,
        };
        Catalog::build(
            &[
                model("gpt-6-astra", "GPT-6 Astra", "OpenAI", "2026-09-03"),
                model("gpt-6-sol", "GPT-6 Sol", "OpenAI", "2026-09-22"),
                model("gpt-6-luna", "GPT-6 Luna", "OpenAI", "2026-09-22"),
                model("gpt-6.2-astra", "GPT-6.2 Astra", "OpenAI", "2026-11-17"),
                model("gpt-6.2-sol", "GPT-6.2 Sol", "OpenAI", "2026-11-17"),
                model("gpt-6.3-astra", "GPT-6.3 Astra", "OpenAI", "2026-12-11"),
                model(
                    "gpt-6.3-astra-healthcare",
                    "GPT-6.3 Astra Healthcare",
                    "OpenAI",
                    "2026-12-11",
                ),
                model(
                    "claude-opus-5-5",
                    "Claude Opus 5.5",
                    "Anthropic",
                    "2026-09-22",
                ),
                model(
                    "claude-opus-5-6",
                    "Claude Opus 5.6",
                    "Anthropic",
                    "2026-12-21",
                ),
                model(
                    "claude-sonnet-5-6",
                    "Claude Sonnet 5.6",
                    "Anthropic",
                    "2026-12-21",
                ),
                model(
                    "claude-fable-5-2",
                    "Claude Fable 5.2",
                    "Anthropic",
                    "2026-11-09",
                ),
                model("gemini-4-carbon", "Gemini 4 Carbon", "Google", "2026-11-10"),
                model("gemini-4-neon", "Gemini 4 Neon", "Google", "2026-11-18"),
                model("gemini-helium", "Gemini Helium", "Google", "2026-12-18"),
                model("grok-4.7", "Grok 4.7", "xAI", "2026-09-21"),
                model("grok-4.20", "Grok 4.20", "xAI", "2026-02-17"),
                model(
                    "mistral-5-flash",
                    "Mistral 5 Flash",
                    "Mistral",
                    "2026-12-17",
                ),
                model("mistral-5-nano", "Mistral 5 Nano", "Mistral", "2026-12-17"),
                model(
                    "mistral-large-4",
                    "Mistral Large 4",
                    "Mistral",
                    "2026-10-14",
                ),
                model("ergo", "Ergo", "Amazon", "2026-12-01"),
            ],
            &[],
            &[],
        )
    }

    #[test]
    fn finds_catalog_models_in_titles() {
        let c = catalog();
        let find = |t: &str| find_models(t, &c);
        assert_eq!(
            find("Introducing Claude Opus 5.6 and Claude Sonnet 5.6"),
            ["opus-5-6", "sonnet-5-6"]
        );
        assert_eq!(
            find("Introducing GPT-6.2 Astra and Sol"),
            ["gpt-6-2-astra", "gpt-6-2-sol"]
        );
        assert_eq!(find("Opus 5.6's odd habit: a story"), ["opus-5-6"]);
        assert_eq!(find("GPT‑6.3-Astra, tested"), ["gpt-6-3-astra"]);
        assert_eq!(
            find("Google launches Gemini 4 Helium on Gemini apps"),
            ["gemini-helium"]
        );
        assert_eq!(find("We tried GPT-6.3"), ["gpt-6-3-astra"]);
        assert_eq!(
            find("Mistral 5 is here"),
            ["mistral-5-flash", "mistral-5-nano"]
        );
        assert_eq!(
            find("https://openai.com/index/introducing-gpt-6-3-astra/"),
            ["gpt-6-3-astra"]
        );
    }

    #[test]
    fn vague_or_ordinary_words_name_no_model() {
        let c = catalog();
        for title in [
            "Ergo, we ship",
            "GPT-6 and Intelligent UI for everyone",
            "Gemini in Chrome",
            "Neon lights",
            "",
        ] {
            assert_eq!(find_models(title, &c), Vec::<String>::new(), "{title}");
        }
    }

    #[test]
    fn finds_unreleased_names() {
        let c = catalog();
        let find = |t: &str| {
            find_unknown(t, &c)
                .into_iter()
                .map(|c| c.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            find("OpenAI is testing GPT-6.4 with a few users"),
            ["GPT-6.4"]
        );
        assert_eq!(find("GPT-6.4 Astra spotted in the wild"), ["GPT-6.4 Astra"]);
        assert_eq!(
            find("Google prepares Gemini 4 Krypton for launch"),
            ["Gemini 4 Krypton"]
        );
        assert_eq!(find("Grok 4.8 will be released next week"), ["Grok 4.8"]);
        assert_eq!(
            find("Anthropic tests new Opus Next and Sonnet Next checkpoints"),
            ["Claude Opus Next", "Claude Sonnet Next"]
        );
        assert_eq!(
            find("Early outputs: Claude Opus 5.7 is on Arena"),
            ["Claude Opus 5.7"]
        );
        assert_eq!(
            find("OpenAI launches a program with new GPT-Ada model"),
            ["GPT-Ada"]
        );
        assert_eq!(find_unknown("Is Grok 4.8 out?", &c)[0].lab, Lab::Xai);
    }

    #[test]
    fn a_pun_on_a_codename_is_not_a_model() {
        let c = catalog();
        assert!(find_unknown("GPT-6.3 Astraturfing", &c).is_empty());
        assert!(find_unknown("Grok 4.6 was better", &c).is_empty());
    }

    #[test]
    fn only_newer_ids_in_a_known_family_are_news() {
        let c = catalog();
        assert!(is_newer_than_known("claude-opus-5-7", &c));
        assert!(is_newer_than_known("claude-opus-6", &c));
        for old in [
            "claude-opus-4",
            "claude-opus-5-6",
            "claude-opus-4-1-20250805",
            "claude-code-9",
        ] {
            assert!(!is_newer_than_known(old, &c), "{old}");
        }
    }

    #[test]
    fn old_known_and_product_names_are_not_rumors() {
        let c = catalog();
        for title in [
            "OpenAI retires GPT-4.5",
            "Google launches Gemini 4 Live and Gemini 4 Live Translate",
            "Gemini 4 Helium is coming",
            "Claude Opus 5.6 is out",
            "Gemini 4 Beats Every Other Model On Long Documents",
            "What to expect from GPT-60",
            "Mistral 5 is fast",
            "GPT-Live gets full-duplex video",
        ] {
            assert_eq!(find_unknown(title, &c), Vec::new(), "{title}");
        }
    }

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
