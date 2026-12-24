//! What the makers of Claude Code and Codex currently ship.

use super::*;
use anyhow::{bail, Context, Result};

pub fn parse_npm(bodies: &[Vec<u8>]) -> Result<Payload> {
    #[derive(Deserialize)]
    struct Package {
        version: String,
    }
    let package: Package = serde_json::from_slice(bodies.first().context("no response")?)?;
    // It ends up in a command we suggest running.
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+');
    if !package.version.chars().all(plain) {
        bail!("odd version number");
    }
    Ok(Payload::Latest(package.version))
}

pub fn parse_codex_models(bodies: &[Vec<u8>]) -> Result<Payload> {
    #[derive(Deserialize)]
    struct Listing {
        models: Vec<Raw>,
    }
    #[derive(Deserialize)]
    struct Raw {
        slug: String,
        minimal_client_version: Option<String>,
        visibility: Option<String>,
    }
    let listing: Listing = serde_json::from_slice(bodies.first().context("no response")?)?;
    let models: Vec<CodexModel> = listing
        .models
        .into_iter()
        .filter(|m| m.visibility.as_deref() != Some("hide"))
        .filter_map(|m| {
            Some(CodexModel {
                slug: m.slug,
                min_version: m.minimal_client_version?,
            })
        })
        .collect();
    if models.is_empty() {
        bail!("no models listed");
    }
    Ok(Payload::CodexModels(models))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn npm_gives_the_latest_version() {
        let p = parse_npm(&[br#"{"name":"x","version":"0.180.0"}"#.to_vec()]).unwrap();
        assert_eq!(p, Payload::Latest("0.180.0".into()));
        assert!(parse_npm(&[b"{}".to_vec()]).is_err());
        assert!(parse_npm(&[br#"{"version":"soon; rm -rf"}"#.to_vec()]).is_err());
    }

    #[test]
    fn codex_models_have_a_minimum_version() {
        let body = br#"{"models":[{"slug":"gpt-6.3-astra","minimal_client_version":"0.177.0","visibility":"list"},
            {"slug":"codex-auto-review","minimal_client_version":"0.98.0","visibility":"hide"},{"slug":"gpt-x"}]}"#;
        let p = parse_codex_models(&[body.to_vec()]).unwrap();
        assert_eq!(
            p,
            Payload::CodexModels(vec![CodexModel {
                slug: "gpt-6.3-astra".into(),
                min_version: "0.177.0".into()
            }])
        );
        assert!(parse_codex_models(&[br#"{"models":[]}"#.to_vec()]).is_err());
    }
}
