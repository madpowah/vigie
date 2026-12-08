use crate::capture::{self, PreviewImage, PxRect};
use crate::detect::{Detector, Signature, Thresholds, Verdict};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Sampling period for the watched area.
pub const TICK_MS: u64 = 250;

#[derive(Clone, Debug)]
pub struct Plan {
    pub monitor_id: u32,
    pub monitor_label: String,
    pub region: PxRect,
    pub out_dir: PathBuf,
    pub thresholds: Thresholds,
    pub save_on_start: bool,
    pub ignore_margin_pct: f32,
    /// Delay before the first capture (gives the window time to minimize).
    pub start_delay_ms: u64,
}

pub enum Cmd {
    Start(Plan),
    Stop,
    OneShot(Plan),
    Snapshot { monitor_id: Option<u32>, max_w: u32 },
    Shutdown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Phase {
    #[default]
    Idle,
    Watching,
    Confirming,
    Saved,
    Error,
}

/// Category of a user-facing problem; the UI turns it into a localized message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProblemKind {
    NoScreen,
    Screen,
    Capture,
    Preview,
    Save,
}

#[derive(Clone, Debug)]
pub struct Problem {
    pub kind: ProblemKind,
    pub detail: String,
}

impl Problem {
    fn new(kind: ProblemKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Stats {
    pub phase: Phase,
    pub ratio: f32,
    pub mean_abs: f32,
    pub stable: u32,
    pub needed: u32,
    pub saved_count: u32,
    pub last_saved: Option<String>,
    pub error: Option<Problem>,
    pub region_px: (u32, u32),
    pub threshold_pct: f32,
}

impl Default for Stats {
    fn default() -> Self {
        Self {
            phase: Phase::Idle,
            ratio: 0.0,
            mean_abs: 0.0,
            stable: 0,
            needed: 0,
            saved_count: 0,
            last_saved: None,
            error: None,
            region_px: (0, 0),
            threshold_pct: 0.0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SavedItem {
    pub name: String,
    pub path: PathBuf,
    pub at: String,
    pub w: u32,
    pub h: u32,
}

#[derive(Default)]
pub struct Shared {
    pub live: Mutex<Option<PreviewImage>>,
    pub snapshot: Mutex<Option<PreviewImage>>,
    pub stats: Mutex<Stats>,
    pub saved: Mutex<Vec<SavedItem>>,
    pub running: AtomicBool,
    seq: AtomicU64,
}

impl Shared {
    fn next_seq(&self) -> u64 {
        self.seq.fetch_add(1, Ordering::Relaxed) + 1
    }
}

pub fn spawn() -> (Sender<Cmd>, Arc<Shared>) {
    let (tx, rx) = channel();
    let shared = Arc::new(Shared::default());
    let worker_shared = Arc::clone(&shared);
    std::thread::Builder::new()
        .name("vigie-worker".to_string())
        .spawn(move || run(rx, worker_shared))
        .expect("failed to start the capture thread");
    (tx, shared)
}

struct WorkerState {
    plan: Option<Plan>,
    detector: Option<Detector>,
    last_tick: Instant,
    start_at: Instant,
    error_streak: u32,
}

fn run(rx: Receiver<Cmd>, shared: Arc<Shared>) {
    let mut state = WorkerState {
        plan: None,
        detector: None,
        last_tick: Instant::now(),
        start_at: Instant::now(),
        error_streak: 0,
    };

    loop {
        match rx.recv_timeout(Duration::from_millis(30)) {
            Ok(Cmd::Shutdown) => break,
            Ok(cmd) => handle(cmd, &mut state, &shared),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }

        if state.plan.is_some()
            && Instant::now() >= state.start_at
            && state.last_tick.elapsed() >= Duration::from_millis(TICK_MS)
        {
            state.last_tick = Instant::now();
            tick(&mut state, &shared);
        }
    }
}

fn handle(cmd: Cmd, state: &mut WorkerState, shared: &Shared) {
    match cmd {
        Cmd::Shutdown => {}
        Cmd::Start(plan) => {
            {
                let mut stats = shared.stats.lock().unwrap();
                *stats = Stats {
                    phase: Phase::Watching,
                    needed: plan.thresholds.stable_ticks.max(1),
                    threshold_pct: plan.thresholds.ratio * 100.0,
                    region_px: (plan.region.w, plan.region.h),
                    ..Stats::default()
                };
            }
            state.detector = None;
            state.error_streak = 0;
            state.start_at = Instant::now() + Duration::from_millis(plan.start_delay_ms);
            state.last_tick = Instant::now() - Duration::from_millis(TICK_MS);
            state.plan = Some(plan);
            shared.running.store(true, Ordering::Relaxed);
        }
        Cmd::Stop => {
            state.plan = None;
            state.detector = None;
            state.start_at = Instant::now();
            shared.running.store(false, Ordering::Relaxed);
            shared.stats.lock().unwrap().phase = Phase::Idle;
            *shared.live.lock().unwrap() = None;
        }
        Cmd::OneShot(plan) => {
            let Some(monitor) = get_monitor_or_report(&plan, shared) else {
                return;
            };
            match capture::capture_region(&monitor, plan.region) {
                Ok(img) => {
                    save_image(&img, &plan, shared);
                }
                Err(err) => report_error(
                    shared,
                    &mut state.error_streak,
                    Problem::new(ProblemKind::Capture, format!("{err}")),
                ),
            }
        }
        Cmd::Snapshot { monitor_id, max_w } => {
            let Some(id) = monitor_id else {
                report_error(
                    shared,
                    &mut state.error_streak,
                    Problem::new(ProblemKind::NoScreen, ""),
                );
                return;
            };
            let monitor = match capture::find_monitor(id) {
                Ok(m) => m,
                Err(err) => {
                    report_error(
                        shared,
                        &mut state.error_streak,
                        Problem::new(ProblemKind::Screen, format!("{err}")),
                    );
                    return;
                }
            };
            match monitor.capture_image() {
                Ok(img) => {
                    let small = capture::thumbnail(&img, max_w);
                    let seq = shared.next_seq();
                    *shared.snapshot.lock().unwrap() =
                        Some(PreviewImage::from_rgba_image(&small, seq));
                    shared.stats.lock().unwrap().error = None;
                    state.error_streak = 0;
                }
                Err(err) => report_error(
                    shared,
                    &mut state.error_streak,
                    Problem::new(ProblemKind::Preview, format!("{err}")),
                ),
            }
        }
    }
}

fn tick(state: &mut WorkerState, shared: &Shared) {
    let Some(plan) = state.plan.as_ref() else {
        return;
    };
    let Some(monitor) = get_monitor_or_report(plan, shared) else {
        return;
    };
    let full = match capture::capture_region(&monitor, plan.region) {
        Ok(img) => img,
        Err(err) => {
            report_error(
                shared,
                &mut state.error_streak,
                Problem::new(ProblemKind::Capture, format!("{err}")),
            );
            return;
        }
    };
    state.error_streak = 0;
    shared.stats.lock().unwrap().error = None;

    let sig = if plan.ignore_margin_pct > 0.0 {
        Signature::from_image(&capture::crop_margin(&full, plan.ignore_margin_pct))
    } else {
        Signature::from_image(&full)
    };

    if state.detector.is_none() {
        if plan.save_on_start {
            save_image(&full, plan, shared);
        }
        state.detector = Some(Detector::new(plan.thresholds, sig, Instant::now()));
        let mut stats = shared.stats.lock().unwrap();
        stats.phase = Phase::Watching;
        stats.ratio = 0.0;
        stats.mean_abs = 0.0;
        stats.stable = 0;
        stats.error = None;
    } else {
        let detector = state.detector.as_mut().unwrap();
        let (verdict, diff) = detector.update(&sig, Instant::now());
        let mut saved_now = false;
        match verdict {
            Verdict::Unchanged => {
                let mut stats = shared.stats.lock().unwrap();
                stats.phase = Phase::Watching;
                stats.ratio = diff.ratio;
                stats.mean_abs = diff.mean_abs;
                stats.stable = 0;
            }
            Verdict::Waiting { stable, needed } => {
                let mut stats = shared.stats.lock().unwrap();
                stats.phase = Phase::Confirming;
                stats.ratio = diff.ratio;
                stats.mean_abs = diff.mean_abs;
                stats.stable = stable;
                stats.needed = needed;
            }
            Verdict::Save => {
                saved_now = save_image(&full, plan, shared);
            }
        }
        if saved_now {
            let mut stats = shared.stats.lock().unwrap();
            stats.phase = Phase::Saved;
            stats.ratio = 0.0;
            stats.mean_abs = 0.0;
            stats.stable = 0;
        }
    }

    let preview = capture::thumbnail(&full, 720);
    let seq = shared.next_seq();
    *shared.live.lock().unwrap() = Some(PreviewImage::from_rgba_image(&preview, seq));
}

fn get_monitor_or_report(plan: &Plan, shared: &Shared) -> Option<xcap::Monitor> {
    match capture::find_monitor(plan.monitor_id) {
        Ok(m) => Some(m),
        Err(err) => {
            let mut stats = shared.stats.lock().unwrap();
            stats.error = Some(Problem::new(
                ProblemKind::Screen,
                format!("{} ({})", err, plan.monitor_label),
            ));
            None
        }
    }
}

fn save_image(img: &image::RgbaImage, plan: &Plan, shared: &Shared) -> bool {
    match capture::save_png(img, &plan.out_dir) {
        Ok(path) => {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            let mut saved = shared.saved.lock().unwrap();
            saved.push(SavedItem {
                name: name.clone(),
                path,
                at: chrono::Local::now().format("%H:%M:%S").to_string(),
                w: img.width(),
                h: img.height(),
            });
            if saved.len() > 60 {
                let excess = saved.len() - 60;
                saved.drain(0..excess);
            }
            drop(saved);

            let mut stats = shared.stats.lock().unwrap();
            stats.saved_count += 1;
            stats.last_saved = Some(name);
            stats.error = None;
            true
        }
        Err(err) => {
            let mut stats = shared.stats.lock().unwrap();
            stats.error = Some(Problem::new(ProblemKind::Save, format!("{err}")));
            stats.phase = Phase::Error;
            false
        }
    }
}

fn report_error(shared: &Shared, streak: &mut u32, problem: Problem) {
    *streak += 1;
    // Avoid spamming the UI when the error repeats on every tick.
    if *streak <= 2 || *streak % 20 == 0 {
        let mut stats = shared.stats.lock().unwrap();
        stats.error = Some(problem);
    }
}
