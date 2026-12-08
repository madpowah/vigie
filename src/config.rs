use crate::i18n::Lang;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Selection rectangle, expressed as fractions (0.0..=1.0) of the chosen screen.
/// Fractions are stored so the area stays valid if the resolution changes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct NormRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl NormRect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }.clamped()
    }

    pub fn clamped(self) -> Self {
        let x = self.x.clamp(0.0, 1.0);
        let y = self.y.clamp(0.0, 1.0);
        let w = self.w.clamp(0.0, 1.0 - x);
        let h = self.h.clamp(0.0, 1.0 - y);
        Self { x, y, w, h }
    }

    /// Big enough to be worth watching.
    pub fn is_usable(&self) -> bool {
        self.w > 0.003 && self.h > 0.003
    }

    /// Converts to physical pixels for a given screen, clamped to its bounds.
    pub fn to_px(self, monitor_w: u32, monitor_h: u32) -> (u32, u32, u32, u32) {
        let r = self.clamped();
        let mw = monitor_w.max(1);
        let mh = monitor_h.max(1);
        let x = ((r.x * mw as f32).round() as u32).min(mw.saturating_sub(1));
        let y = ((r.y * mh as f32).round() as u32).min(mh.saturating_sub(1));
        let w = ((r.w * mw as f32).round() as u32).clamp(1, mw - x);
        let h = ((r.h * mh as f32).round() as u32).clamp(1, mh - y);
        (x, y, w, h)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Interface language.
    pub language: Lang,
    /// xcap id of the watched screen.
    pub monitor_id: Option<u32>,
    pub output_dir: String,
    pub region: Option<NormRect>,
    /// Percentage of the area that must change to consider the image new.
    pub sensitivity_pct: f32,
    /// How long the new image must stay identical before being saved.
    pub stable_ms: u64,
    /// Minimum interval between two saved captures.
    pub min_interval_ms: u64,
    /// Save the current view as soon as watching starts.
    pub save_on_start: bool,
    /// Minimize the app window on start (keeps it out of the captured area).
    pub minimize_on_start: bool,
    /// Width of the ignored margin around the area, as a percentage of the area. Used to ignore
    /// moving borders (title bar, caret, etc.).
    pub ignore_margin_pct: f32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            language: Lang::En,
            monitor_id: None,
            output_dir: default_output_dir(),
            region: None,
            sensitivity_pct: 0.8,
            stable_ms: 900,
            min_interval_ms: 1500,
            save_on_start: true,
            minimize_on_start: true,
            ignore_margin_pct: 0.0,
        }
    }
}

impl Config {
    pub fn load() -> Self {
        let path = config_path();
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|txt| serde_json::from_str::<Config>(&txt).ok())
            .map(|mut cfg| {
                cfg.sensitivity_pct = cfg.sensitivity_pct.clamp(0.05, 50.0);
                cfg.stable_ms = cfg.stable_ms.clamp(250, 10_000);
                cfg.min_interval_ms = cfg.min_interval_ms.clamp(300, 120_000);
                cfg.ignore_margin_pct = cfg.ignore_margin_pct.clamp(0.0, 20.0);
                if cfg.output_dir.trim().is_empty() {
                    cfg.output_dir = default_output_dir();
                }
                cfg
            })
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let path = config_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(txt) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, txt);
        }
    }
}

pub fn default_output_dir() -> String {
    if let Ok(profile) = std::env::var("USERPROFILE") {
        return Path::new(&profile)
            .join("Pictures")
            .join("Vigie")
            .to_string_lossy()
            .into_owned();
    }
    if let Ok(home) = std::env::var("HOME") {
        return Path::new(&home)
            .join("Pictures")
            .join("Vigie")
            .to_string_lossy()
            .into_owned();
    }
    "captures".to_string()
}

fn config_path() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        return Path::new(&appdata).join("Vigie").join("config.json");
    }
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        return Path::new(&xdg).join("vigie").join("config.json");
    }
    if let Ok(home) = std::env::var("HOME") {
        return Path::new(&home)
            .join(".config")
            .join("vigie")
            .join("config.json");
    }
    PathBuf::from("vigie-config.json")
}
