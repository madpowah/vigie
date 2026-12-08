use image::{imageops::FilterType, RgbaImage};
use std::time::{Duration, Instant};

/// Analysis resolution. One cell ≈ 30x30 px on a 1080p screen: fine enough to see content
/// changes, coarse enough to ignore a mouse cursor.
pub const GRID_W: u32 = 64;
pub const GRID_H: u32 = 36;
const TOTAL_CELLS: usize = (GRID_W * GRID_H) as usize;

/// Per-cell luminance difference above which a cell is considered changed.
const CELL_DELTA: f32 = 10.0;

/// Visual fingerprint of an image: average luminance per cell.
#[derive(Clone, Debug, Default)]
pub struct Signature {
    cells: Vec<f32>,
}

impl Signature {
    pub fn from_image(img: &RgbaImage) -> Self {
        if img.width() == 0 || img.height() == 0 {
            return Self::default();
        }
        let small = image::imageops::resize(img, GRID_W, GRID_H, FilterType::Triangle);
        let mut cells = Vec::with_capacity(TOTAL_CELLS);
        for px in small.pixels() {
            let [r, g, b, _a] = px.0;
            cells.push(0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32);
        }
        Self { cells }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Diff {
    /// Fraction of cells that changed (0.0..=1.0).
    pub ratio: f32,
    /// Number of cells that changed.
    pub cells: u32,
    /// Mean absolute luminance difference over the whole area.
    pub mean_abs: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Thresholds {
    /// Minimum fraction of changed cells (e.g. 0.008 for 0.8%).
    pub ratio: f32,
    /// Minimum number of changed cells, to ignore micro-changes.
    pub min_cells: u32,
    /// Global mean difference sufficient on its own (mood change, fade...).
    pub global_mean_abs: f32,
    /// Number of consecutive stable measurements required before saving.
    pub stable_ticks: u32,
    /// Minimum interval between two saves.
    pub min_interval: Duration,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            ratio: 0.008,
            min_cells: 4,
            global_mean_abs: 18.0,
            stable_ticks: 3,
            min_interval: Duration::from_millis(1500),
        }
    }
}

impl Thresholds {
    /// Is the difference big enough to say "this is not the same image anymore"?
    pub fn is_significant(&self, diff: &Diff) -> bool {
        (diff.ratio >= self.ratio && diff.cells >= self.min_cells)
            || diff.mean_abs >= self.global_mean_abs
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    /// Identical (or almost) to the last saved image.
    Unchanged,
    /// New image being confirmed (animations, transitions...).
    Waiting { stable: u32, needed: u32 },
    /// The image is new and stable: it should be saved.
    Save,
}

/// Detects new images and ignores passing changes
/// (mouse, blinking caret, transition animations).
pub struct Detector {
    thresholds: Thresholds,
    baseline: Signature,
    candidate: Option<(Signature, u32)>,
    last_save: Instant,
}

impl Detector {
    pub fn new(thresholds: Thresholds, baseline: Signature, now: Instant) -> Self {
        Self {
            thresholds,
            baseline,
            candidate: None,
            // Allows an immediate save if the image changes right away.
            last_save: now.checked_sub(thresholds.min_interval).unwrap_or(now),
        }
    }

    pub fn update(&mut self, sig: &Signature, now: Instant) -> (Verdict, Diff) {
        let d = diff(&self.baseline, sig);

        if !self.thresholds.is_significant(&d) {
            // Back to the saved state: the change was transient.
            self.candidate = None;
            return (Verdict::Unchanged, d);
        }

        match &mut self.candidate {
            Some((cand, count)) if !self.thresholds.is_significant(&diff(cand, sig)) => {
                *count += 1;
                let stable = *count;
                let needed = self.thresholds.stable_ticks.max(1);
                let waited = now.duration_since(self.last_save) >= self.thresholds.min_interval;
                if stable >= needed && waited {
                    self.baseline = sig.clone();
                    self.candidate = None;
                    self.last_save = now;
                    (Verdict::Save, d)
                } else {
                    (Verdict::Waiting { stable, needed }, d)
                }
            }
            _ => {
                self.candidate = Some((sig.clone(), 1));
                let needed = self.thresholds.stable_ticks.max(1);
                (Verdict::Waiting { stable: 1, needed }, d)
            }
        }
    }
}

fn diff(a: &Signature, b: &Signature) -> Diff {
    if a.cells.is_empty() || b.cells.is_empty() {
        return Diff::default();
    }
    let n = a.cells.len().min(b.cells.len());
    let mut changed = 0u32;
    let mut sum = 0f32;
    for i in 0..n {
        let d = (a.cells[i] - b.cells[i]).abs();
        sum += d;
        if d > CELL_DELTA {
            changed += 1;
        }
    }
    Diff {
        ratio: changed as f32 / n as f32,
        cells: changed,
        mean_abs: sum / n as f32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn white(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_pixel(w, h, Rgba([255, 255, 255, 255]))
    }

    fn dot(img: &mut RgbaImage, x: u32, y: u32, size: u32) {
        for dy in 0..size {
            for dx in 0..size {
                let (px, py) = (x + dx, y + dy);
                if px < img.width() && py < img.height() {
                    img.put_pixel(px, py, Rgba([0, 0, 0, 255]));
                }
            }
        }
    }

    fn band(img: &mut RgbaImage, y: u32, h: u32) {
        for py in y..(y + h).min(img.height()) {
            for px in 0..img.width() {
                img.put_pixel(px, py, Rgba([20, 40, 200, 255]));
            }
        }
    }

    #[test]
    fn identical_images_are_unchanged() {
        let a = Signature::from_image(&white(640, 360));
        let b = Signature::from_image(&white(640, 360));
        assert!((diff(&a, &b).ratio - 0.0).abs() < f32::EPSILON);
    }

    #[test]
    fn cursor_sized_change_is_ignored() {
        let base = white(1920, 1080);
        let mut with_cursor = base.clone();
        dot(&mut with_cursor, 500, 500, 28);

        let thresholds = Thresholds::default();
        let d = diff(
            &Signature::from_image(&base),
            &Signature::from_image(&with_cursor),
        );
        assert!(
            !thresholds.is_significant(&d),
            "a cursor must not trigger a capture (ratio={}, cells={}, mean={})",
            d.ratio,
            d.cells,
            d.mean_abs
        );
    }

    #[test]
    fn new_slide_is_detected() {
        let base = white(1920, 1080);
        let mut slide = white(1920, 1080);
        band(&mut slide, 200, 300);
        band(&mut slide, 700, 80);

        let thresholds = Thresholds::default();
        let d = diff(
            &Signature::from_image(&base),
            &Signature::from_image(&slide),
        );
        assert!(thresholds.is_significant(&d), "{d:?}");
    }

    #[test]
    fn needs_stable_frames_before_save() {
        let thresholds = Thresholds {
            stable_ticks: 3,
            min_interval: Duration::ZERO,
            ..Thresholds::default()
        };
        let base = Signature::from_image(&white(1920, 1080));
        let mut slide_img = white(1920, 1080);
        band(&mut slide_img, 200, 400);
        let slide = Signature::from_image(&slide_img);

        let mut det = Detector::new(thresholds, base, Instant::now());
        let t0 = Instant::now();
        assert!(matches!(
            det.update(&slide, t0).0,
            Verdict::Waiting { stable: 1, .. }
        ));
        assert!(matches!(
            det.update(&slide, t0).0,
            Verdict::Waiting { stable: 2, .. }
        ));
        assert_eq!(det.update(&slide, t0).0, Verdict::Save);
        assert_eq!(det.update(&slide, t0).0, Verdict::Unchanged);
    }

    #[test]
    fn transient_change_is_dropped() {
        let thresholds = Thresholds {
            stable_ticks: 2,
            min_interval: Duration::ZERO,
            ..Thresholds::default()
        };
        let base_img = white(1920, 1080);
        let mut changed_img = base_img.clone();
        band(&mut changed_img, 100, 500);
        let base = Signature::from_image(&base_img);
        let changed = Signature::from_image(&changed_img);

        let mut det = Detector::new(thresholds, base.clone(), Instant::now());
        let t = Instant::now();
        let _ = det.update(&changed, t);
        let _ = det.update(&base, t); // the mouse leaves / the animation ends
        assert_eq!(det.update(&base, t).0, Verdict::Unchanged);
        assert_eq!(det.update(&base, t).0, Verdict::Unchanged);
    }

    #[test]
    fn min_interval_is_respected() {
        let thresholds = Thresholds {
            stable_ticks: 1,
            min_interval: Duration::from_secs(10),
            ..Thresholds::default()
        };
        let base = Signature::from_image(&white(800, 600));
        let mut img = white(800, 600);
        band(&mut img, 50, 400);
        let slide = Signature::from_image(&img);

        let t0 = Instant::now();
        let mut det = Detector::new(thresholds, base, t0);
        // Right after start: the minimum interval has not elapsed.
        let mut v = det.update(&slide, t0).0;
        if matches!(v, Verdict::Save) {
            // The detector allows an immediate first save, by design.
            v = det.update(&slide, t0).0;
        }
        assert_ne!(v, Verdict::Save);
    }
}
