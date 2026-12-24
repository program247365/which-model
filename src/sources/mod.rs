//! Every place the app reads from. A source is a list of URLs and a pure
//! `parse` function over their bodies, so tests never touch the network.

pub mod arena;
pub mod catalog;
pub mod duel;
pub mod epoch;
pub mod hn;
pub mod labs;
pub mod posts;

use crate::rank::Score;
use jiff::{civil::Date, Timestamp};
use serde::{Deserialize, Serialize};

/// What one source's bodies parse to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Payload {
    Scores(ScoreSet),
    Models(Vec<Model>),
    Trending(Vec<Trend>),
    Posts(Vec<Post>),
}

impl Payload {
    pub fn count(&self) -> usize {
        match self {
            Payload::Scores(s) => s.rows.len(),
            Payload::Models(m) => m.len(),
            Payload::Trending(t) => t.len(),
            Payload::Posts(p) => p.len(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScoreSet {
    pub rows: Vec<ScoreRow>,
    /// When the data itself is from. Never the time it was fetched.
    pub data_date: Option<Date>,
}

/// One model at one effort level.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScoreRow {
    pub name: String,
    /// The source's own id for the model, a better key than its display name.
    pub slug: Option<String>,
    pub effort: Option<String>,
    pub score: Score,
    pub cost: Option<String>,
    pub time: Option<String>,
    pub released: Option<Date>,
    pub org: Option<String>,
    pub access: Option<String>,
}

impl ScoreRow {
    pub fn key(&self) -> String {
        crate::names::key(self.slug.as_deref().unwrap_or(&self.name))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub released: Option<Date>,
    /// When a marketplace first listed it.
    pub listed_at: Option<Timestamp>,
    /// Dollars per million tokens.
    pub input_price: Option<f64>,
    pub output_price: Option<f64>,
    pub context: Option<u64>,
    /// A text model that can use tools, and not a specialised variant.
    pub general: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Trend {
    pub id: String,
    pub likes: u64,
    pub downloads: u64,
    pub created: Option<Timestamp>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Post {
    pub title: String,
    pub url: String,
    pub at: Timestamp,
    pub summary: Option<String>,
    /// Short snippets of the body around model names. Bodies are too big to keep.
    pub mentions: Vec<String>,
    pub points: Option<u32>,
    pub comments: Option<u32>,
    /// The Hacker News thread, when `url` is what it links to.
    pub discussion: Option<String>,
}
