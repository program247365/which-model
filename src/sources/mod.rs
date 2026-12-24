//! Every place the app reads from. A source is a list of URLs and a pure
//! `parse` function over their bodies, so tests never touch the network.

pub mod arena;
pub mod catalog;
pub mod duel;
pub mod epoch;
pub mod hn;
pub mod labs;
pub mod posts;
pub mod tools;

use crate::catalog::Lab;
use crate::rank::Score;
use crate::signals::Outlet;
use jiff::{civil::Date, Timestamp};
use serde::{Deserialize, Serialize};

/// What one source's bodies parse to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Payload {
    Scores(ScoreSet),
    Models(Vec<Model>),
    Trending(Vec<Trend>),
    Posts(Vec<Post>),
    Latest(String),
    CodexModels(Vec<CodexModel>),
}

impl Payload {
    pub fn count(&self) -> usize {
        match self {
            Payload::Scores(s) => s.rows.len(),
            Payload::Models(m) => m.len(),
            Payload::Trending(t) => t.len(),
            Payload::Posts(p) => p.len(),
            Payload::Latest(_) => 1,
            Payload::CodexModels(m) => m.len(),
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
    pub open_weights: Option<bool>,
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodexModel {
    pub slug: String,
    pub min_version: String,
}

/// What a source is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Votes on the best coding agent.
    Coding,
    /// The overall index, which votes only when coding sources are short.
    Overall,
    Makers,
    Marketplace,
    Trending,
    Posts(Outlet),
    ClaudeCodeVersion,
    CodexVersion,
    CodexModels,
}

pub enum Request {
    One(&'static str),
    /// Rows by the hundred; the first page says how many there are.
    Paged(&'static str),
    /// Searches over a moving window of dates.
    HackerNews,
}

type Parse = fn(&[Vec<u8>]) -> anyhow::Result<Payload>;

pub struct Source {
    pub id: &'static str,
    pub title: &'static str,
    pub role: Role,
    pub request: Request,
    pub parse: Parse,
    /// Where a person can see the same data.
    pub page: &'static str,
}

const fn source(
    id: &'static str,
    title: &'static str,
    role: Role,
    request: Request,
    parse: Parse,
    page: &'static str,
) -> Source {
    Source {
        id,
        title,
        role,
        request,
        parse,
        page,
    }
}

const fn feed(id: &'static str, title: &'static str, outlet: Outlet, url: &'static str) -> Source {
    let request = Request::One(url);
    source(
        id,
        title,
        Role::Posts(outlet),
        request,
        posts::parse_feed,
        url,
    )
}

const fn notes(
    id: &'static str,
    title: &'static str,
    outlet: Outlet,
    url: &'static str,
    parse: Parse,
) -> Source {
    source(
        id,
        title,
        Role::Posts(outlet),
        Request::One(url),
        parse,
        url,
    )
}

pub static ALL: [Source; 29] = [
    source(
        "cursorbench",
        "CursorBench",
        Role::Coding,
        Request::One("https://epoch.ai/data/benchmark_data.zip"),
        epoch::parse_cursorbench,
        "https://cursor.com/cursorbench",
    ),
    source(
        "arena-webdev",
        "Arena WebDev",
        Role::Coding,
        Request::Paged("https://datasets-server.huggingface.co/rows?dataset=lmarena-ai%2Fleaderboard-dataset&config=webdev&split=latest&length=100&offset=0"),
        arena::parse_webdev,
        "https://lmarena.ai/leaderboard/webdev",
    ),
    source(
        "arena-agent",
        "Arena Agent (code)",
        Role::Coding,
        Request::Paged("https://datasets-server.huggingface.co/rows?dataset=lmarena-ai%2Fleaderboard-dataset&config=agent_capability&split=latest&length=100&offset=0"),
        arena::parse_agent,
        "https://lmarena.ai/leaderboard",
    ),
    source(
        "agent-duel",
        "Agent Duel",
        Role::Coding,
        Request::One("https://agentduel.com/leaderboard"),
        duel::parse,
        "https://agentduel.com/leaderboard",
    ),
    source(
        "eci",
        "Epoch Capabilities Index",
        Role::Overall,
        Request::One("https://epoch.ai/data/eci_scores.csv"),
        epoch::parse_eci,
        "https://epoch.ai/eci",
    ),
    source(
        "models-dev",
        "models.dev",
        Role::Makers,
        Request::One("https://models.dev/api.json"),
        catalog::parse_models_dev,
        "https://models.dev",
    ),
    source(
        "openrouter",
        "OpenRouter",
        Role::Marketplace,
        Request::One("https://openrouter.ai/api/v1/models"),
        catalog::parse_openrouter,
        "https://openrouter.ai/models",
    ),
    source(
        "hf-trending",
        "Hugging Face trending",
        Role::Trending,
        Request::One("https://huggingface.co/api/models?sort=trendingScore&limit=20"),
        catalog::parse_trending,
        "https://huggingface.co/models",
    ),
    source(
        "claude-code-npm",
        "Claude Code releases",
        Role::ClaudeCodeVersion,
        Request::One("https://registry.npmjs.org/@anthropic-ai/claude-code/latest"),
        tools::parse_npm,
        "https://www.npmjs.com/package/@anthropic-ai/claude-code",
    ),
    source(
        "codex-npm",
        "Codex releases",
        Role::CodexVersion,
        Request::One("https://registry.npmjs.org/@openai/codex/latest"),
        tools::parse_npm,
        "https://www.npmjs.com/package/@openai/codex",
    ),
    source(
        "codex-models",
        "Codex model list",
        Role::CodexModels,
        Request::One("https://raw.githubusercontent.com/openai/codex/main/codex-rs/models-manager/models.json"),
        tools::parse_codex_models,
        "https://github.com/openai/codex",
    ),
    feed("openai-news", "OpenAI news", Outlet::LabNews(Lab::OpenAI), "https://openai.com/news/rss.xml"),
    notes(
        "anthropic-news",
        "Anthropic news",
        Outlet::LabNews(Lab::Anthropic),
        "https://www.anthropic.com/news",
        labs::parse_anthropic_news,
    ),
    notes(
        "anthropic-notes",
        "Claude Platform release notes",
        Outlet::LabNotes(Lab::Anthropic),
        "https://platform.claude.com/docs/en/release-notes/overview.md",
        labs::parse_anthropic_notes,
    ),
    notes(
        "gemini-notes",
        "Gemini API changelog",
        Outlet::LabNotes(Lab::Google),
        "https://ai.google.dev/gemini-api/docs/changelog.md.txt",
        labs::parse_gemini_notes,
    ),
    feed("gemini-blog", "Gemini blog", Outlet::LabNews(Lab::Google), "https://blog.google/products/gemini/rss/"),
    feed("deepmind", "Google DeepMind blog", Outlet::LabNews(Lab::Google), "https://deepmind.google/blog/rss.xml"),
    feed("mistral-news", "Mistral news", Outlet::LabNews(Lab::Mistral), "https://mistral.ai/rss.xml"),
    notes(
        "xai-news",
        "xAI news",
        Outlet::LabNews(Lab::Xai),
        "https://spacexsi.com/news",
        labs::parse_xai_news,
    ),
    notes(
        "xai-notes",
        "xAI release notes",
        Outlet::LabNotes(Lab::Xai),
        "https://docs.x.ai/developers/release-notes.md",
        labs::parse_xai_notes,
    ),
    feed("testingcatalog", "TestingCatalog", Outlet::TestingCatalog, "https://www.testingcatalog.com/rss/"),
    source(
        "hacker-news",
        "Hacker News",
        Role::Posts(Outlet::HackerNews),
        Request::HackerNews,
        hn::parse,
        "https://news.ycombinator.com",
    ),
    feed("simonwillison", "Simon Willison", Outlet::Writer("Simon Willison"), "https://simonwillison.net/atom/everything/"),
    feed("micjm", "micjm", Outlet::Writer("micjm"), "https://micjm.com/index.xml"),
    feed("latent-space", "Latent Space", Outlet::Writer("Latent Space"), "https://www.latent.space/feed"),
    feed("zvi", "Zvi", Outlet::Writer("Zvi"), "https://thezvi.substack.com/feed"),
    feed("one-useful-thing", "One Useful Thing", Outlet::Writer("One Useful Thing"), "https://www.oneusefulthing.org/feed"),
    feed("interconnects", "Interconnects", Outlet::Writer("Interconnects"), "https://www.interconnects.ai/feed"),
    feed("metr", "METR", Outlet::Writer("METR"), "https://metr.org/feed.xml"),
];
