//! Small configuration file reader/writer.
//!
//! The config format is intentionally a tiny TOML subset (`key = value`) so the
//! toy does not need a serialization framework. Unknown keys and comments are
//! preserved when the app updates a single setting.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::physics::{Mode, Skin};

pub const CONFIG_ENV: &str = "BUTTER_TOY_CONFIG";
pub const SOCKET_ENV: &str = "BUTTER_TOY_SOCKET";

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub mode: Mode,
    pub skin: Skin,
    /// `false` means muted. The mute choice is remembered in the config file.
    pub sound: bool,
    /// Master gain for synthesized effects (0.0 - 1.0). Defaults to a gentle 0.55.
    pub volume: f32,
    /// Persistent mode: seconds of inactivity before tucking back to the dock.
    /// Zero disables automatic tucking.
    pub idle_tuck_secs: f64,
    /// Optional wl_output name (for example "HDMI-A-1"). Empty = let the
    /// compositor pick the currently active monitor.
    pub output: Option<String>,
    /// Forgiving grab/poke halo around the butter in logical pixels (0-96).
    pub hit_margin: f64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            mode: Mode::OnDemand,
            skin: Skin::Classic,
            sound: true,
            volume: 0.55,
            idle_tuck_secs: 12.0,
            output: None,
            hit_margin: crate::physics::HIT_MARGIN_DEFAULT,
        }
    }
}

impl Config {
    pub fn path() -> PathBuf {
        if let Some(p) = std::env::var_os(CONFIG_ENV) {
            return PathBuf::from(p);
        }
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| {
                let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
                home.join(".config")
            });
        base.join("butter-toy").join("config.toml")
    }

    pub fn socket_path() -> PathBuf {
        if let Some(p) = std::env::var_os(SOCKET_ENV) {
            return PathBuf::from(p);
        }
        if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") {
            let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "wayland".into());
            let clean: String = display
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
                .collect();
            return PathBuf::from(dir).join(format!("butter-toy-{clean}.sock"));
        }
        PathBuf::from(format!("/tmp/butter-toy-{}.sock", unsafe { libc::getuid() }))
    }

    /// Load a config file, returning defaults plus warnings for bad values.
    pub fn load(path: &Path) -> (Self, Vec<String>) {
        let mut cfg = Self::default();
        let mut warnings = Vec::new();
        let text = match fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return (cfg, warnings),
            Err(e) => {
                warnings.push(format!("could not read {}: {e}", path.display()));
                return (cfg, warnings);
            }
        };
        cfg.apply_str(&text, &mut warnings);
        (cfg, warnings)
    }

    fn apply_str(&mut self, text: &str, warnings: &mut Vec<String>) {
        for (idx, raw) in text.lines().enumerate() {
            let line = strip_comment(raw).trim();
            if line.is_empty() || line.starts_with('[') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                warnings.push(format!("config line {}: expected key = value", idx + 1));
                continue;
            };
            let key = key.trim();
            let value = unquote(value.trim());
            match key {
                "mode" => match Mode::parse(value) {
                    Some(m) => self.mode = m,
                    None => warnings.push(format!(
                        "config line {}: invalid mode {value:?} (use on-demand or persistent)",
                        idx + 1
                    )),
                },
                "skin" => match Skin::parse(value) {
                    Some(s) => self.skin = s,
                    None => warnings.push(format!(
                        "config line {}: invalid skin {value:?} (use classic, minimal or melty)",
                        idx + 1
                    )),
                },
                "sound" => match parse_bool(value) {
                    Some(b) => self.sound = b,
                    None => warnings.push(format!("config line {}: invalid sound value {value:?}", idx + 1)),
                },
                "volume" => match value.parse::<f32>() {
                    Ok(v) if v.is_finite() => self.volume = v.clamp(0.0, 1.0),
                    _ => warnings.push(format!("config line {}: invalid volume {value:?}", idx + 1)),
                },
                "idle_tuck_secs" => match value.parse::<f64>() {
                    Ok(v) if v.is_finite() && v >= 0.0 => self.idle_tuck_secs = v.min(86_400.0),
                    _ => warnings.push(format!(
                        "config line {}: invalid idle_tuck_secs {value:?}",
                        idx + 1
                    )),
                },
                "output" => {
                    self.output = if value.is_empty() || value.eq_ignore_ascii_case("auto") {
                        None
                    } else {
                        Some(value.to_string())
                    }
                }
                "hit_margin" => match value.parse::<f64>() {
                    Ok(v) if v.is_finite() && v >= 0.0 => self.hit_margin = v.min(96.0),
                    _ => warnings.push(format!(
                        "config line {}: invalid hit_margin {value:?}",
                        idx + 1
                    )),
                },
                _ => {} // ignore unknown keys for forwards compatibility
            }
        }
    }

    /// Format a value for writing into the config file.
    pub fn format_value(key: &str, value: &str) -> String {
        match key {
            "mode" | "skin" | "output" => format!("\"{value}\""),
            _ => value.to_string(),
        }
    }
}

/// Update (or append) several keys in `path` while preserving comments and
/// unrelated lines. Only called when the user actually changes a setting.
pub fn update_file(path: &Path, updates: &[(&str, String)]) -> io::Result<()> {
    let existing = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let mut lines: Vec<String> = existing.lines().map(|l| l.to_string()).collect();

    for (key, value) in updates {
        let replacement = format!("{key} = {}", Config::format_value(key, value));
        let mut found = false;
        for line in &mut lines {
            let trimmed = line.trim_start();
            if trimmed.starts_with('#') {
                continue;
            }
            if let Some((k, _)) = trimmed.split_once('=') {
                if k.trim() == *key {
                    *line = replacement.clone();
                    found = true;
                    break;
                }
            }
        }
        if !found {
            lines.push(replacement);
        }
    }

    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    // Write beside the target and rename so a crash can never leave a partial file.
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".tmp.{}", std::process::id()));
    let tmp_path = PathBuf::from(tmp);
    fs::write(&tmp_path, out)?;
    if let Err(e) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }
    Ok(())
}

/// Persist the values the user can change from the toy's menu or IPC.
pub fn persist_settings(
    path: &Path,
    mode: Mode,
    skin: Skin,
    sound_on: bool,
) -> io::Result<()> {
    update_file(
        path,
        &[
            ("mode", mode.name().to_string()),
            ("skin", skin.name().to_string()),
            ("sound", sound_on.to_string()),
        ],
    )
}

fn strip_comment(line: &str) -> &str {
    let mut in_quote = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => in_quote = !in_quote,
            '#' if !in_quote => return &line[..i],
            _ => {}
        }
    }
    line
}

fn unquote(v: &str) -> &str {
    let v = v.trim();
    if v.len() >= 2 && ((v.starts_with('"') && v.ends_with('"')) || (v.starts_with('\'') && v.ends_with('\''))) {
        &v[1..v.len() - 1]
    } else {
        v
    }
}

fn parse_bool(v: &str) -> Option<bool> {
    match v.to_ascii_lowercase().as_str() {
        "true" | "on" | "yes" | "1" => Some(true),
        "false" | "off" | "no" | "0" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "butter-toy-test-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_full_config() {
        let mut cfg = Config::default();
        let mut warnings = Vec::new();
        cfg.apply_str(
            r#"
            # comment
            mode = "persistent"
            skin = 'melty' # trailing comment
            sound = false
            volume = 0.25
            idle_tuck_secs = 7.5
            output = "DP-1"
            hit_margin = 28
            future_key = "ignored"
            "#,
            &mut warnings,
        );
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(cfg.mode, Mode::Persistent);
        assert_eq!(cfg.skin, Skin::Melty);
        assert!(!cfg.sound);
        assert!((cfg.volume - 0.25).abs() < 1e-6);
        assert!((cfg.idle_tuck_secs - 7.5).abs() < 1e-6);
        assert_eq!(cfg.output.as_deref(), Some("DP-1"));
        assert!((cfg.hit_margin - 28.0).abs() < 1e-6);
    }

    #[test]
    fn invalid_values_warn_and_keep_defaults() {
        let mut cfg = Config::default();
        let mut warnings = Vec::new();
        cfg.apply_str(
            "mode = turbo\nskin = extra\nsound = maybe\nvolume = 12\nidle_tuck_secs = -4\nbroken",
            &mut warnings,
        );
        assert_eq!(cfg.mode, Mode::OnDemand);
        assert_eq!(cfg.skin, Skin::Classic);
        assert!(cfg.sound);
        // Out-of-range volumes are safely clamped rather than rejected.
        assert!((cfg.volume - 1.0).abs() < 1e-6);
        assert_eq!(cfg.idle_tuck_secs, 12.0);
        assert_eq!(warnings.len(), 5);
        let mut cfg2 = Config::default();
        let mut w2 = Vec::new();
        cfg2.apply_str("volume = 3.5\nidle_tuck_secs = 1e30", &mut w2);
        assert!((cfg2.volume - 1.0).abs() < 1e-6);
        assert!(w2.is_empty());
    }

    #[test]
    fn update_preserves_comments_and_unrelated_lines() {
        let dir = temp_dir("update");
        let path = dir.join("config.toml");
        fs::write(&path, "# my settings\nvolume = 0.4\nskin = \"classic\" # old\n").unwrap();
        update_file(&path, &[("skin", "melty".into()), ("sound", "false".into())]).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("# my settings"));
        assert!(text.contains("volume = 0.4"));
        assert!(text.contains("skin = \"melty\"\n"));
        assert!(text.contains("sound = false"));
        let (cfg, warnings) = Config::load(&path);
        assert!(warnings.is_empty());
        assert_eq!(cfg.skin, Skin::Melty);
        assert!(!cfg.sound);
        assert!((cfg.volume - 0.4).abs() < 1e-6);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_file_returns_defaults_without_warning() {
        let dir = temp_dir("missing");
        let (cfg, warnings) = Config::load(&dir.join("nope.toml"));
        assert!(warnings.is_empty());
        assert_eq!(cfg, Config::default());
        fs::remove_dir_all(dir).unwrap();
    }
}
