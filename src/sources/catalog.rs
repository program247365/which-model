//! Model catalogs: models.dev, OpenRouter, and Hugging Face's trending list.

use super::*;
use anyhow::{bail, Context, Result};
use serde_json::value::RawValue;
use std::collections::BTreeMap;

/// models.dev lists every reseller. These are the makers' own entries, and
/// the id prefixes that are theirs: some makers also resell others' models.
const MAKERS: [(&str, &str, &[&str]); 12] = [
    ("anthropic", "Anthropic", &["claude"]),
    (
        "openai",
        "OpenAI",
        &["gpt", "o1", "o3", "o4", "codex", "text-"],
    ),
    ("google", "Google", &["gemini", "gemma"]),
    ("xai", "xAI", &["grok"]),
    (
        "mistral",
        "Mistral",
        &["mistral", "ministral", "magistral", "codestral", "devstral"],
    ),
    ("deepseek", "DeepSeek", &["deepseek"]),
    ("alibaba", "Alibaba", &["qwen", "qwq"]),
    ("moonshotai", "Moonshot", &["kimi"]),
    ("zai", "Z.ai", &["glm"]),
    ("minimax", "MiniMax", &["minimax"]),
    ("meta", "Meta", &["muse", "llama"]),
    ("xiaomi", "Xiaomi", &["mimo"]),
];

/// Words in an id that mark a variant built for one job, or a moving alias.
const SPECIAL: [&str; 21] = [
    "audio",
    "banana",
    "customtools",
    "cyber",
    "daybreak",
    "embedding",
    "guard",
    "healthcare",
    "image",
    "imagine",
    "latest",
    "legal",
    "live",
    "ocr",
    "realtime",
    "safeguard",
    "search",
    "transcribe",
    "translate",
    "tts",
    "voice",
];

fn is_general(id: &str, output: &[String], tools: bool) -> bool {
    let id = id.to_lowercase();
    let special = id
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|word| SPECIAL.contains(&word));
    tools && output == ["text"] && !special
}

#[derive(Deserialize)]
struct Provider {
    models: BTreeMap<String, DevModel>,
}

#[derive(Deserialize)]
struct DevModel {
    id: String,
    name: String,
    release_date: Option<String>,
    #[serde(default)]
    tool_call: bool,
    open_weights: Option<bool>,
    modalities: Option<Modalities>,
    limit: Option<Limit>,
    cost: Option<Cost>,
}

#[derive(Deserialize)]
struct Modalities {
    #[serde(default, alias = "output_modalities")]
    output: Vec<String>,
}

#[derive(Deserialize)]
struct Limit {
    context: Option<u64>,
}

#[derive(Deserialize)]
struct Cost {
    input: Option<f64>,
    output: Option<f64>,
}

pub fn parse_models_dev(bodies: &[Vec<u8>]) -> Result<Payload> {
    let body = bodies.first().context("no response")?;
    let mut all: BTreeMap<String, Box<RawValue>> = serde_json::from_slice(body)?;
    let mut models = Vec::new();
    for (id, vendor, prefixes) in MAKERS {
        let Some(raw) = all.remove(id) else { continue };
        let provider: Provider = serde_json::from_str(raw.get())?;
        for m in provider.models.into_values() {
            let lower = m.id.to_lowercase();
            if !prefixes.iter().any(|p| lower.starts_with(p)) {
                continue;
            }
            let output = m.modalities.map(|m| m.output).unwrap_or_default();
            models.push(Model {
                general: is_general(&m.id, &output, m.tool_call),
                id: m.id,
                name: m.name,
                vendor: vendor.to_string(),
                released: m.release_date.and_then(|d| d.parse().ok()),
                listed_at: None,
                input_price: m.cost.as_ref().and_then(|c| c.input),
                output_price: m.cost.as_ref().and_then(|c| c.output),
                context: m.limit.and_then(|l| l.context),
                open_weights: m.open_weights,
            });
        }
    }
    if models.is_empty() {
        bail!("no models from known makers");
    }
    Ok(Payload::Models(models))
}

#[derive(Deserialize)]
struct Listing {
    data: Vec<Listed>,
}

#[derive(Deserialize)]
struct Listed {
    id: String,
    name: String,
    created: i64,
    context_length: Option<u64>,
    architecture: Option<Modalities>,
    pricing: Option<Pricing>,
    #[serde(default)]
    supported_parameters: Vec<String>,
    is_open_weight: Option<bool>,
}

#[derive(Deserialize)]
struct Pricing {
    prompt: Option<String>,
    completion: Option<String>,
}

pub fn parse_openrouter(bodies: &[Vec<u8>]) -> Result<Payload> {
    let listing: Listing = serde_json::from_slice(bodies.first().context("no response")?)?;
    let per_million = |price: Option<String>| {
        let price: f64 = price?.parse().ok()?;
        (price >= 0.0).then(|| (price * 1e12).round() / 1e6)
    };
    let models: Vec<Model> = listing
        .data
        .into_iter()
        // ":batch" and "~vendor" entries are other ways to buy the same model.
        .filter(|m| !m.id.contains(':') && !m.id.starts_with('~'))
        .map(|m| {
            let (vendor, name) = m.name.split_once(": ").unwrap_or(("", &m.name));
            let output = m.architecture.map(|a| a.output).unwrap_or_default();
            let tools = m.supported_parameters.iter().any(|p| p == "tools");
            let (input, output_price) =
                m.pricing.map_or((None, None), |p| (p.prompt, p.completion));
            Model {
                general: is_general(&m.id, &output, tools),
                name: name.to_string(),
                vendor: vendor.to_string(),
                id: m.id,
                released: None,
                listed_at: Timestamp::from_second(m.created).ok(),
                input_price: per_million(input),
                output_price: per_million(output_price),
                context: m.context_length,
                open_weights: m.is_open_weight,
            }
        })
        .collect();
    if models.is_empty() {
        bail!("no models listed");
    }
    Ok(Payload::Models(models))
}

pub fn parse_trending(bodies: &[Vec<u8>]) -> Result<Payload> {
    #[derive(Deserialize)]
    struct Raw {
        id: String,
        #[serde(default)]
        likes: u64,
        #[serde(default)]
        downloads: u64,
        #[serde(rename = "createdAt")]
        created: Option<Timestamp>,
    }
    let raw: Vec<Raw> = serde_json::from_slice(bodies.first().context("no response")?)?;
    if raw.is_empty() {
        bail!("no trending models");
    }
    Ok(Payload::Trending(
        raw.into_iter()
            .map(|r| Trend {
                id: r.id,
                likes: r.likes,
                downloads: r.downloads,
                created: r.created,
            })
            .collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn models(p: Payload) -> Vec<Model> {
        match p {
            Payload::Models(m) => m,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn models_dev_keeps_each_makers_own_models() {
        let m = models(
            parse_models_dev(&[include_bytes!("../../tests/fixtures/models_dev.json").to_vec()])
                .unwrap(),
        );
        let opus = m.iter().find(|m| m.id == "claude-opus-5-6").unwrap();
        assert_eq!(
            (opus.name.as_str(), opus.vendor.as_str()),
            ("Claude Opus 5.6", "Anthropic")
        );
        assert_eq!(opus.released, Some(jiff::civil::date(2026, 12, 21)));
        assert_eq!(
            (opus.input_price, opus.output_price),
            (Some(4.0), Some(20.0))
        );
        assert!(opus.general);
        // Resold models belong to their maker, not the reseller.
        for resold in ["zai-glm-5-4", "DeepSeek-Flash", "kimi-k3"] {
            assert!(!m.iter().any(|m| m.id == resold), "{resold}");
        }
        let general = |id: &str| m.iter().find(|m| m.id == id).unwrap().general;
        assert!(general("gpt-6.3-astra") && general("gemini-helium"));
        for special in [
            "gpt-6.3-astra-healthcare",
            "gpt-image-2",
            "text-embedding-3-small",
            "gemini-3.1-flash-tts-preview",
        ] {
            assert!(!general(special), "{special}");
        }
    }

    #[test]
    fn openrouter_drops_variants_and_keeps_the_listing_time() {
        let m = models(
            parse_openrouter(&[include_bytes!("../../tests/fixtures/openrouter.json").to_vec()])
                .unwrap(),
        );
        assert!(m.iter().all(|m| !m.id.contains(':')));
        let hy4 = m.iter().find(|m| m.id == "tencent/hy4").unwrap();
        assert_eq!((hy4.name.as_str(), hy4.vendor.as_str()), ("Hy4", "Tencent"));
        let cyber = m.iter().find(|m| m.id == "openai/gpt-6.2-cyber").unwrap();
        assert_eq!(cyber.name, "GPT-6.2 Cyber");
        assert_eq!(cyber.listed_at.unwrap().as_second(), 1797888342);
        assert_eq!(cyber.input_price, Some(40.0));
        assert!(!cyber.general);
        assert_eq!(cyber.released, None);
    }

    #[test]
    fn trending_reads_likes() {
        let body = include_bytes!("../../tests/fixtures/hf_trending.json").to_vec();
        let Payload::Trending(t) = parse_trending(&[body]).unwrap() else {
            panic!()
        };
        assert_eq!(t.len(), 3);
        assert_eq!(t[0].id, "mistralai/NemoChonk-Nano-95B-A7B-Preview");
        assert_eq!(t[0].likes, 2532);
    }

    #[test]
    fn empty_catalogs_are_errors() {
        assert!(parse_models_dev(&[b"{}".to_vec()]).is_err());
        assert!(parse_openrouter(&[br#"{"data":[]}"#.to_vec()]).is_err());
        assert!(parse_trending(&[b"[]".to_vec()]).is_err());
    }
}
