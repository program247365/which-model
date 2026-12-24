//! The bundled agent skill.

use anyhow::{bail, Context, Result};
use std::path::PathBuf;

const SKILL: &str = include_str!("../skill/SKILL.md");
const MARK: &str = "Installed by `which-model skill install`";

/// Copies the skill into each tool's settings folder that exists. A file with
/// the same name that this app didn't write is left alone.
pub fn install(tool_dirs: &[PathBuf]) -> Result<String> {
    let mut report = String::new();
    let mut refused = Vec::new();
    for dir in tool_dirs {
        if !dir.is_dir() {
            report += &format!("Skipped {}: no such folder\n", dir.display());
            continue;
        }
        let path = dir.join("skills/which-model/SKILL.md");
        let ours = std::fs::read_to_string(&path).map_or(!path.exists(), |t| t.contains(MARK));
        if !ours {
            refused.push(path.display().to_string());
            continue;
        }
        let write = || {
            std::fs::create_dir_all(path.parent().expect("has a parent"))?;
            std::fs::write(&path, SKILL)
        };
        write().with_context(|| format!("couldn't write {}", path.display()))?;
        report += &format!("Installed {}\n", path.display());
    }
    if !refused.is_empty() {
        bail!(
            "{report}{} wasn't written by which-model, so it was left alone. Move it, then try again.",
            refused.join(" and ")
        );
    }
    Ok(report)
}
