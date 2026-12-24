//! One catalog of known models, merged from every source that lists them.

use crate::names::{key, leading_word};
use crate::sources::{Model, ScoreRow};
use jiff::civil::Date;
use jiff::Timestamp;
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};

/// The labs whose own announcements the app follows.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, serde::Deserialize,
)]
pub enum Lab {
    OpenAI,
    Anthropic,
    Google,
    #[serde(rename = "xAI")]
    Xai,
    Mistral,
}

impl Lab {
    pub const ALL: [Lab; 5] = [
        Lab::OpenAI,
        Lab::Anthropic,
        Lab::Google,
        Lab::Xai,
        Lab::Mistral,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Lab::OpenAI => "OpenAI",
            Lab::Anthropic => "Anthropic",
            Lab::Google => "Google",
            Lab::Xai => "xAI",
            Lab::Mistral => "Mistral",
        }
    }

    /// "Google DeepMind", "Mistral AI,Nvidia" and "xAI" all find their lab.
    pub fn from_org(org: &str) -> Option<Lab> {
        let org = org.to_lowercase();
        Lab::ALL
            .into_iter()
            .find(|l| org.starts_with(&l.name().to_lowercase()))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Known {
    pub key: String,
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub lab: Option<Lab>,
    pub released: Option<Date>,
    pub listed_at: Option<Timestamp>,
    pub input_price: Option<f64>,
    pub output_price: Option<f64>,
    pub context: Option<u64>,
    pub general: bool,
    pub open_weights: Option<bool>,
    /// Epoch's note on who can use it.
    pub access: Option<String>,
    /// Listed only by a marketplace: no maker catalog or tester has it yet.
    pub only_listed: bool,
}

fn known(m: &Model, only_listed: bool) -> Known {
    Known {
        key: key(&m.id),
        id: m.id.clone(),
        name: m.name.trim_end_matches(" (latest)").to_string(),
        lab: Lab::from_org(&m.vendor),
        vendor: m.vendor.clone(),
        released: m.released,
        listed_at: m.listed_at,
        input_price: m.input_price,
        output_price: m.output_price,
        context: m.context,
        general: m.general,
        open_weights: m.open_weights,
        access: None,
        only_listed,
    }
}

#[derive(Clone, Debug, Default)]
pub struct Catalog {
    models: BTreeMap<String, Known>,
    families: HashSet<String>,
}

impl Catalog {
    pub fn build(makers: &[Model], marketplace: &[Model], eci: &[ScoreRow]) -> Catalog {
        let mut models: BTreeMap<String, Known> = BTreeMap::new();
        for m in makers {
            models.entry(key(&m.id)).or_insert_with(|| known(m, false));
        }
        for m in marketplace {
            let entry = models.entry(key(&m.id)).or_insert_with(|| known(m, true));
            entry.listed_at = m.listed_at;
        }
        for row in eci {
            let entry = models.entry(row.key()).or_insert_with(|| {
                let vendor = row.org.clone().unwrap_or_default();
                Known {
                    key: row.key(),
                    id: row.name.clone(),
                    name: row.name.clone(),
                    lab: Lab::from_org(&vendor),
                    vendor,
                    released: None,
                    listed_at: None,
                    input_price: None,
                    output_price: None,
                    context: None,
                    general: true,
                    open_weights: None,
                    access: None,
                    only_listed: false,
                }
            });
            entry.released = entry.released.or(row.released);
            entry.open_weights = entry.open_weights.or_else(|| {
                let access = row.access.as_deref()?;
                Some(access.starts_with("Open weights"))
            });
            entry.access = row.access.clone();
            entry.only_listed = false;
        }
        let families = models
            .values()
            .flat_map(|m| [leading_word(&m.key), leading_word(&m.name)])
            .map(str::to_lowercase)
            .chain(["claude".to_string()])
            .collect();
        Catalog { models, families }
    }

    /// Whether any model's name opens with this word. A quick way to rule out
    /// most of a text before looking for names in it.
    pub fn has_family(&self, word: &str) -> bool {
        self.families.contains(&word.to_ascii_lowercase())
    }

    pub fn get(&self, key: &str) -> Option<&Known> {
        self.models.get(key)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Known> {
        self.models.values()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rank::Score;
    use jiff::civil::date;

    pub(crate) fn model(id: &str, name: &str, vendor: &str, released: Option<Date>) -> Model {
        Model {
            id: id.into(),
            name: name.into(),
            vendor: vendor.into(),
            released,
            listed_at: None,
            input_price: None,
            output_price: None,
            context: None,
            general: true,
            open_weights: None,
        }
    }

    fn eci(name: &str, org: &str, access: &str) -> ScoreRow {
        ScoreRow {
            name: name.into(),
            slug: None,
            effort: None,
            score: Score {
                value: 1.0,
                low: 0.0,
                high: 2.0,
            },
            cost: None,
            time: None,
            released: Some(date(2026, 12, 1)),
            org: Some(org.into()),
            access: Some(access.into()),
        }
    }

    #[test]
    fn makers_win_and_others_fill_gaps() {
        let day = date(2026, 12, 21);
        let mut listed = model(
            "anthropic/claude-opus-5.6",
            "Claude Opus 5.6",
            "Anthropic",
            None,
        );
        listed.listed_at = Some("2026-12-21T17:00:00Z".parse().unwrap());
        let c = Catalog::build(
            &[model(
                "claude-opus-5-6",
                "Claude Opus 5.6",
                "Anthropic",
                Some(day),
            )],
            &[listed, model("tencent/hy4", "Hy4", "Tencent", None)],
            &[
                eci("Claude Opus 5.6", "Anthropic", "API access"),
                eci("GPT-Ada", "OpenAI", "Limited access"),
            ],
        );
        let opus = c.get("opus-5-6").unwrap();
        assert_eq!(
            (opus.id.as_str(), opus.released),
            ("claude-opus-5-6", Some(day))
        );
        assert_eq!(opus.access.as_deref(), Some("API access"));
        assert!(opus.listed_at.is_some() && !opus.only_listed);
        assert_eq!(opus.lab, Some(Lab::Anthropic));
        assert!(c.get("hy-4").unwrap().only_listed);
        let ada = c.get("gpt-ada").unwrap();
        assert_eq!(ada.access.as_deref(), Some("Limited access"));
        assert!(!ada.only_listed);
        assert_eq!(ada.released, Some(date(2026, 12, 1)));
    }

    #[test]
    fn labs_are_found_from_org_names() {
        assert_eq!(Lab::from_org("Google DeepMind"), Some(Lab::Google));
        assert_eq!(Lab::from_org("Mistral AI,Nvidia"), Some(Lab::Mistral));
        assert_eq!(Lab::from_org("xAI"), Some(Lab::Xai));
        assert_eq!(Lab::from_org("Moonshot"), None);
    }
}
