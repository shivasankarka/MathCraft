//! Settings that outlive a session: Vim keys, appearance and the accent colour, in `settings.json` in the config
//! folder, plus an optional `theme.json` of colour overrides. Both are plain JSON a person can edit; unknown or
//! malformed entries are ignored so a typo never stops the app from starting.

use crate::theme::Theme;
use egui::{Color32, ThemePreference};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub vim: bool,
    /// Draw powers as superscripts in notebook cells.
    pub pretty_powers: bool,
    pub appearance: ThemePreference,
    /// A preset name (`purple`) or a `#rrggbb` colour; `None` keeps the theme's own accent.
    pub accent: Option<String>,
    /// Interface scale (Cmd/Ctrl + and - change it); 1.0 is the default size.
    pub zoom: f32,
    /// No sliding or fading: panels and hover changes switch at once.
    pub reduce_motion: bool,
    /// The tip of the day on the start page is switched off.
    pub hide_tips: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { vim: false, pretty_powers: true, appearance: ThemePreference::System, accent: None, zoom: 1.0, reduce_motion: false, hide_tips: false }
    }
}

/// Built-in accent colours: name, dark theme, light theme.
pub const ACCENTS: [(&str, [u8; 3], [u8; 3]); 6] = [
    ("blue", [84, 150, 255], [20, 104, 225]),
    ("purple", [168, 128, 255], [112, 64, 220]),
    ("pink", [255, 120, 170], [206, 40, 110]),
    ("orange", [255, 150, 70], [200, 92, 0]),
    ("green", [80, 200, 130], [20, 130, 72]),
    ("graphite", [170, 176, 190], [84, 90, 104]),
];

/// The smallest and largest interface scale that is kept.
pub const ZOOM_RANGE: (f32, f32) = (0.5, 3.0);

impl Settings {
    /// Read settings from JSON text; anything missing or invalid keeps its default.
    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        let Ok(Value::Object(m)) = serde_json::from_str::<Value>(text) else { return s };
        if let Some(Value::Bool(v)) = m.get("vim") {
            s.vim = *v;
        }
        if let Some(Value::Bool(v)) = m.get("pretty_powers") {
            s.pretty_powers = *v;
        }
        s.appearance = match m.get("appearance").and_then(Value::as_str) {
            Some("light") => ThemePreference::Light,
            Some("dark") => ThemePreference::Dark,
            _ => ThemePreference::System,
        };
        if let Some(Value::Bool(v)) = m.get("reduce_motion") {
            s.reduce_motion = *v;
        }
        if let Some(Value::Bool(v)) = m.get("hide_tips") {
            s.hide_tips = *v;
        }
        s.accent = m.get("accent").and_then(Value::as_str).filter(|a| accent_colors(a).is_some()).map(str::to_owned);
        if let Some(z) = m.get("zoom").and_then(Value::as_f64).filter(|z| z.is_finite()) {
            s.zoom = (z as f32).clamp(ZOOM_RANGE.0, ZOOM_RANGE.1);
        }
        s
    }

    pub fn to_json(&self) -> String {
        let appearance = match self.appearance {
            ThemePreference::Light => "light",
            ThemePreference::Dark => "dark",
            ThemePreference::System => "system",
        };
        let mut m = Map::new();
        m.insert("vim".into(), json!(self.vim));
        m.insert("pretty_powers".into(), json!(self.pretty_powers));
        m.insert("appearance".into(), json!(appearance));
        if self.hide_tips {
            m.insert("hide_tips".into(), json!(true));
        }
        if self.reduce_motion {
            m.insert("reduce_motion".into(), json!(true));
        }
        if let Some(a) = &self.accent {
            m.insert("accent".into(), json!(a));
        }
        if (self.zoom - 1.0).abs() > 0.005 {
            m.insert("zoom".into(), json!((self.zoom * 100.0).round() / 100.0));
        }
        serde_json::to_string_pretty(&Value::Object(m)).unwrap_or_default() + "\n"
    }

    pub fn load(dir: &Path) -> Settings {
        std::fs::read_to_string(dir.join("settings.json")).map(|t| Settings::parse(&t)).unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join("settings.json"), self.to_json())
    }
}

/// The accent for the dark and light themes: a preset name or `#rrggbb` (the same colour in both).
pub fn accent_colors(spec: &str) -> Option<(Color32, Color32)> {
    if let Some(c) = parse_hex(spec) {
        return Some((c, c));
    }
    let spec = if spec == SYSTEM_ACCENT && cfg!(target_os = "macos") { system_accent() } else { spec };
    let (_, d, l) = ACCENTS.iter().find(|(n, ..)| *n == spec)?;
    Some((Color32::from_rgb(d[0], d[1], d[2]), Color32::from_rgb(l[0], l[1], l[2])))
}

/// The accent that follows the system's own choice (macOS only).
pub const SYSTEM_ACCENT: &str = "system";

/// The preset nearest to the macOS accent colour. The `AppleAccentColor` values are from memory (unverified): -1
/// graphite, 0 red, 1 orange, 2 yellow, 3 green, 4 blue, 5 purple, 6 pink, and no value at all for the default blue.
/// Red and yellow have no preset of their own and take the nearest one. Read once, when first needed.
fn system_accent() -> &'static str {
    // read once per run: the settings page asks every frame
    static READ: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    READ.get_or_init(read_system_accent)
}

fn read_system_accent() -> &'static str {
    let out = std::process::Command::new("defaults").args(["read", "-g", "AppleAccentColor"]).output().ok();
    let value = out.as_ref().and_then(|o| std::str::from_utf8(&o.stdout).ok()).map(str::trim).and_then(|t| t.parse::<i32>().ok());
    match value {
        Some(-1) => "graphite",
        Some(0 | 6) => "pink",
        Some(1 | 2) => "orange",
        Some(3) => "green",
        Some(5) => "purple",
        _ => "blue",
    }
}

pub fn parse_hex(s: &str) -> Option<Color32> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 || !h.is_ascii() {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
    Some(Color32::from_rgb(byte(0)?, byte(2)?, byte(4)?))
}

/// Where settings live: the platform's config folder, or `MATHCRAFT_CONFIG_DIR` when set.
pub fn config_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("MATHCRAFT_CONFIG_DIR") {
        return Some(PathBuf::from(d));
    }
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos") {
        home().map(|h| h.join("Library/Application Support/MathCraft"))
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("MathCraft"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| home().map(|h| h.join(".config"))).map(|c| c.join("mathcraft"))
    }
}

/// The two themes with the user's `theme.json` (`{"dark": {"bg": "#101014"}, "light": {...}}`) and accent applied.
pub fn themes(dir: Option<&Path>, accent: Option<&str>) -> (Theme, Theme) {
    let file: Value = dir.and_then(|d| std::fs::read_to_string(d.join("theme.json")).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    let (mut dark, mut light) = (Theme::dark(), Theme::light());
    if let Some(Value::Object(o)) = file.get("dark") {
        dark.override_colors(o);
    }
    if let Some(Value::Object(o)) = file.get("light") {
        light.override_colors(o);
    }
    if let Some((d, l)) = accent.and_then(accent_colors) {
        // a colour typed in as hex is nudged along lightness until it reads on each theme's page (4.5:1, hue kept);
        // the presets were chosen by hand and stay as they are
        let custom = accent.is_some_and(|a| parse_hex(a).is_some());
        dark.accent = if custom { crate::colour::legible_on(d, dark.bg, 4.5) } else { d };
        light.accent = if custom { crate::colour::legible_on(l, light.bg, 4.5) } else { l };
    }
    (dark, light)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_ignores_junk() {
        let s = Settings {
            vim: true,
            pretty_powers: false,
            appearance: ThemePreference::Dark,
            accent: Some("purple".into()),
            zoom: 1.25,
            reduce_motion: true,
            hide_tips: true,
        };
        assert_eq!(Settings::parse(&s.to_json()), s);
        assert_eq!(Settings::parse(r#"{"zoom": 9}"#).zoom, ZOOM_RANGE.1);
        assert_eq!(Settings::parse(r#"{"zoom": "big"}"#).zoom, 1.0);
        assert_eq!(Settings::parse("not json"), Settings::default());
        assert_eq!(Settings::parse(r##"{"vim": 3, "appearance": "sepia", "accent": "#12"}"##), Settings::default());
        assert_eq!(Settings::parse(r##"{"accent": "#ff8800"}"##).accent.as_deref(), Some("#ff8800"));
    }

    #[test]
    fn hex_colours() {
        assert_eq!(parse_hex("#ff8000"), Some(Color32::from_rgb(255, 128, 0)));
        assert_eq!(parse_hex("ff8000"), None);
        assert_eq!(parse_hex("#ff80"), None);
        assert_eq!(parse_hex("#gg0000"), None);
        assert!(accent_colors("green").is_some() && accent_colors("teal").is_none());
    }

    #[test]
    fn theme_file_overrides_colours() {
        let dir = std::env::temp_dir().join(format!("mathcraft-theme-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join("theme.json"), r##"{"dark": {"bg": "#101014", "nonsense": "#fff", "text": "oops"}}"##);
        let (dark, light) = themes(Some(&dir), Some("orange"));
        assert_eq!(dark.bg, Color32::from_rgb(16, 16, 20));
        assert_eq!(dark.text, Theme::dark().text, "an invalid colour is ignored");
        assert_eq!(light.bg, Theme::light().bg);
        assert_eq!(dark.accent, Color32::from_rgb(255, 150, 70));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_typed_accent_is_made_legible_but_a_preset_is_not() {
        let (dark, light) = themes(None, Some("#141e78"));
        assert!(crate::colour::contrast(dark.accent, dark.bg) >= 4.5, "navy on the dark page");
        assert!(crate::colour::contrast(light.accent, light.bg) >= 4.5);
        let (dark, _) = themes(None, Some("purple"));
        assert_eq!(dark.accent, Color32::from_rgb(168, 128, 255));
    }

    #[test]
    fn saves_to_a_folder() {
        let dir = std::env::temp_dir().join(format!("mathcraft-settings-{}", std::process::id()));
        let s = Settings { vim: true, ..Settings::default() };
        assert!(s.save(&dir).is_ok());
        assert_eq!(Settings::load(&dir), s);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
