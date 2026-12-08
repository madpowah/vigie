use anyhow::{anyhow, Context, Result};
use image::{imageops::FilterType, RgbaImage};
use std::path::{Path, PathBuf};
use xcap::Monitor;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PxRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl PxRect {
    pub fn is_usable(&self) -> bool {
        self.w >= 8 && self.h >= 8
    }
}

/// Image ready to be sent to the UI (RGBA8, known width/height).
#[derive(Clone, Debug)]
pub struct PreviewImage {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
    pub seq: u64,
}

impl PreviewImage {
    pub fn from_rgba_image(img: &RgbaImage, seq: u64) -> Self {
        Self {
            w: img.width(),
            h: img.height(),
            rgba: img.as_raw().clone(),
            seq,
        }
    }
}

#[derive(Clone, Debug)]
pub struct MonitorInfo {
    pub id: u32,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub primary: bool,
}

impl MonitorInfo {
    pub fn label(&self) -> String {
        format!(
            "{} — {}x{} @{:.0}%",
            self.name,
            self.width,
            self.height,
            self.scale * 100.0
        )
    }
}

pub fn list_monitors() -> Result<Vec<MonitorInfo>> {
    let monitors = Monitor::all().context("failed to list screens")?;
    let mut out = Vec::with_capacity(monitors.len());
    for m in monitors {
        let name = m
            .friendly_name()
            .or_else(|_| m.name())
            .unwrap_or_else(|_| "Screen".to_string());
        out.push(MonitorInfo {
            id: m.id()?,
            name,
            x: m.x().unwrap_or(0),
            y: m.y().unwrap_or(0),
            width: m.width()?,
            height: m.height()?,
            scale: m.scale_factor().unwrap_or(1.0),
            primary: m.is_primary().unwrap_or(false),
        });
    }
    out.sort_by_key(|m| (!m.primary, m.id));
    Ok(out)
}

pub fn find_monitor(id: u32) -> Result<Monitor> {
    let monitors = Monitor::all().context("failed to list screens")?;
    let fallback = monitors
        .iter()
        .position(|m| m.is_primary().unwrap_or(false));
    let chosen = monitors
        .iter()
        .position(|m| m.id().map(|mid| mid == id).unwrap_or(false))
        .or(fallback)
        .unwrap_or(0);
    monitors
        .into_iter()
        .nth(chosen)
        .ok_or_else(|| anyhow!("no screen available"))
}

pub fn capture_region(monitor: &Monitor, rect: PxRect) -> Result<RgbaImage> {
    let mw = monitor.width()?;
    let mh = monitor.height()?;
    let x = rect.x.min(mw.saturating_sub(1));
    let y = rect.y.min(mh.saturating_sub(1));
    let w = rect.w.clamp(1, mw.saturating_sub(x).max(1));
    let h = rect.h.clamp(1, mh.saturating_sub(y).max(1));
    monitor
        .capture_region(x, y, w, h)
        .with_context(|| format!("failed to capture area {w}x{h} at ({x},{y})"))
}

/// Downscales an image for display, keeping the aspect ratio.
pub fn thumbnail(img: &RgbaImage, max_w: u32) -> RgbaImage {
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return img.clone();
    }
    if w <= max_w {
        return img.clone();
    }
    let nh = ((h as f32 * max_w as f32 / w as f32).round() as u32).max(1);
    image::imageops::resize(img, max_w, nh, FilterType::Triangle)
}

/// Removes a margin (as a percentage of the dimension) around the area before analysis.
/// Useful to ignore an animated border (title bar, blinking caret...).
pub fn crop_margin(img: &RgbaImage, margin_pct: f32) -> RgbaImage {
    let (w, h) = (img.width(), img.height());
    let pct = margin_pct.clamp(0.0, 20.0) / 100.0;
    if pct <= 0.0 || w < 16 || h < 16 {
        return img.clone();
    }
    let mx = (w as f32 * pct).round() as u32;
    let my = (h as f32 * pct).round() as u32;
    if mx == 0 && my == 0 {
        return img.clone();
    }
    let nw = w.saturating_sub(mx * 2).max(8);
    let nh = h.saturating_sub(my * 2).max(8);
    let nx = ((w - nw) / 2).min(w - 1);
    let ny = ((h - nh) / 2).min(h - 1);
    image::imageops::crop_imm(img, nx, ny, nw.min(w - nx), nh.min(h - ny)).to_image()
}

pub fn save_png(img: &RgbaImage, dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)
        .with_context(|| format!("failed to create folder {}", dir.display()))?;
    let stamp = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S").to_string();
    let mut path = dir.join(format!("capture_{stamp}.png"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("capture_{stamp}_{n}.png"));
        n += 1;
    }
    img.save(&path)
        .with_context(|| format!("failed to write {}", path.display()))?;
    Ok(path)
}

pub fn open_folder(dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("explorer").arg(dir).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(dir).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
    }
}

/// Opens the file manager on the file (Windows) or its folder.
pub fn reveal(path: &Path) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let mut cmd = std::process::Command::new("explorer");
        cmd.raw_arg(format!("/select,\"{}\"", path.display()));
        let _ = cmd.spawn();
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Some(parent) = path.parent() {
            open_folder(parent);
        }
    }
}
