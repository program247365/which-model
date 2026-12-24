//! A LaunchAgent that refreshes the cache and sends notifications.

use anyhow::{bail, Context, Result};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

const LABEL: &str = "com.program247365.which-model";
const SHORTEST: u64 = 15 * 60;

/// "30m", "6h" or "1d", in seconds.
pub fn parse_every(text: &str) -> Result<u64> {
    let unit = match text.chars().last() {
        Some('m') => 60,
        Some('h') => 3600,
        Some('d') => 86_400,
        _ => bail!("\"{text}\" isn't an interval. Use something like 30m, 6h or 1d."),
    };
    let number: Option<u64> = text[..text.len() - 1].parse().ok();
    match number.and_then(|n| n.checked_mul(unit)) {
        Some(seconds) if seconds >= SHORTEST => Ok(seconds),
        Some(_) => bail!("\"{text}\" is too often. The shortest interval is 15m."),
        None => bail!("\"{text}\" isn't an interval. Use something like 30m, 6h or 1d."),
    }
}

fn every(seconds: u64) -> String {
    match seconds {
        s if s % 86_400 == 0 => format!("{}d", s / 86_400),
        s if s % 3600 == 0 => format!("{}h", s / 3600),
        s => format!("{}m", s / 60),
    }
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub fn plist(program: &Path, seconds: u64, log: &Path, vars: &[(String, String)]) -> String {
    let program = xml_escape(&program.to_string_lossy());
    let log = xml_escape(&log.to_string_lossy());
    let vars: String = vars
        .iter()
        .map(|(name, value)| {
            let (name, value) = (xml_escape(name), xml_escape(value));
            format!("    <key>{name}</key>\n    <string>{value}</string>\n")
        })
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{LABEL}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{program}</string>
    <string>refresh</string>
    <string>--notify</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>StartInterval</key>
  <integer>{seconds}</integer>
  <key>ProcessType</key>
  <string>Background</string>
  <key>EnvironmentVariables</key>
  <dict>
{vars}  </dict>
  <key>StandardOutPath</key>
  <string>{log}</string>
  <key>StandardErrorPath</key>
  <string>{log}</string>
</dict>
</plist>
"#
    )
}

/// The path to launch. Homebrew's Cellar path changes with every version, so
/// the stable link is used when it leads to this binary.
fn program() -> Result<PathBuf> {
    let current = std::env::current_exe()?.canonicalize()?;
    let links = ["/opt/homebrew/bin", "/usr/local/bin"].map(|d| Path::new(d).join("which-model"));
    let stable = links
        .into_iter()
        .find(|link| link.canonicalize().is_ok_and(|real| real == current));
    Ok(stable.unwrap_or(current))
}

fn launchctl(args: &[&str]) -> Result<Output> {
    let program: OsString =
        std::env::var_os("WHICH_MODEL_LAUNCHCTL").unwrap_or_else(|| "/bin/launchctl".into());
    Command::new(program)
        .args(args)
        .output()
        .context("couldn't run launchctl")
}

fn domain() -> Result<String> {
    let id = Command::new("/usr/bin/id").arg("-u").output()?;
    Ok(format!(
        "gui/{}",
        String::from_utf8_lossy(&id.stdout).trim()
    ))
}

fn agent(home: &Path) -> PathBuf {
    home.join("Library/LaunchAgents")
        .join(format!("{LABEL}.plist"))
}

fn needs_macos() -> Result<()> {
    if cfg!(target_os = "macos") {
        return Ok(());
    }
    bail!("`schedule` uses launchd, which only macOS has. With cron, run `which-model refresh`.")
}

pub fn install(home: &Path, seconds: u64) -> Result<String> {
    needs_macos()?;
    let (path, logs) = (agent(home), home.join("Library/Logs"));
    std::fs::create_dir_all(path.parent().context("no parent folder")?)?;
    std::fs::create_dir_all(&logs)?;
    // launchd starts jobs with a bare PATH, and `check` has to find the same
    // tools you do.
    let vars: Vec<(String, String)> = ["PATH", "CLAUDE_CONFIG_DIR", "CODEX_HOME"]
        .into_iter()
        .filter_map(|name| Some((name.to_string(), std::env::var(name).ok()?)))
        .collect();
    let log = logs.join("which-model.log");
    std::fs::write(&path, plist(&program()?, seconds, &log, &vars))?;

    let domain = domain()?;
    let _ = launchctl(&["bootout", &format!("{domain}/{LABEL}")]);
    let file = path.to_string_lossy();
    // An old job takes a moment to leave, and until then this is refused.
    let mut result = launchctl(&["bootstrap", &domain, &file])?;
    for _ in 0..10 {
        if result.status.success() {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
        result = launchctl(&["bootstrap", &domain, &file])?;
    }
    if !result.status.success() {
        let why = String::from_utf8_lossy(&result.stderr);
        bail!("launchctl couldn't start the schedule: {}", why.trim());
    }
    Ok(format!(
        "Scheduled every {}, starting now.\n  {}\n  Log: {}\n",
        every(seconds),
        path.display(),
        log.display()
    ))
}

pub fn status(home: &Path) -> Result<String> {
    needs_macos()?;
    let Ok(text) = std::fs::read_to_string(agent(home)) else {
        return Ok("Not scheduled.\n".to_string());
    };
    let seconds = text
        .split_once("<integer>")
        .and_then(|(_, rest)| rest.split_once("</integer>")?.0.parse().ok())
        .context("its plist has no interval. Run `which-model schedule install` again.")?;
    let job = launchctl(&["print", &format!("{}/{LABEL}", domain()?)])?;
    if !job.status.success() {
        return Ok(format!(
            "Set to run every {}, but launchd hasn't loaded it. Run `which-model schedule install`.\n",
            every(seconds)
        ));
    }
    let job = String::from_utf8_lossy(&job.stdout);
    let last = job
        .lines()
        .find_map(|l| l.trim().strip_prefix("last exit code = "))
        .map_or(String::new(), |code| format!(" Last exit code: {code}."));
    Ok(format!("Runs every {}.{last}\n", every(seconds)))
}

pub fn uninstall(home: &Path) -> Result<String> {
    needs_macos()?;
    let path = agent(home);
    if !path.exists() {
        return Ok("Not scheduled.\n".to_string());
    }
    let _ = launchctl(&["bootout", &format!("{}/{LABEL}", domain()?)]);
    std::fs::remove_file(&path)?;
    Ok("Schedule removed.\n".to_string())
}
