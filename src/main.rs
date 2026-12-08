#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod capture;
mod config;
mod detect;
mod i18n;
mod worker;

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Rect, Stroke, StrokeKind, TextureHandle,
    TextureOptions,
};

use capture::{MonitorInfo, PreviewImage};
use config::{Config, NormRect};
use detect::Thresholds;
use i18n::{tr, Lang, K};
use worker::{Cmd, Phase, ProblemKind, Shared};

/// Why a plan (watching configuration) could not be built.
#[derive(Clone, Copy, Debug)]
enum PlanIssue {
    NoMonitor,
    NoRegion,
    ZoneTooSmall,
    NoOutputDir,
}

impl PlanIssue {
    fn key(self) -> K {
        match self {
            PlanIssue::NoMonitor => K::IssueNoMonitor,
            PlanIssue::NoRegion => K::IssueNoRegion,
            PlanIssue::ZoneTooSmall => K::IssueZoneSmall,
            PlanIssue::NoOutputDir => K::IssueNoOutputDir,
        }
    }
}

fn problem_key(kind: ProblemKind) -> K {
    match kind {
        ProblemKind::NoScreen => K::ProblemNoScreen,
        ProblemKind::Screen => K::ProblemScreen,
        ProblemKind::Capture => K::ProblemCapture,
        ProblemKind::Preview => K::ProblemPreview,
        ProblemKind::Save => K::ProblemSave,
    }
}

fn main() -> eframe::Result {
    let cfg = Config::load();
    let (tx, shared) = worker::spawn();
    // `--start`: start watching directly with the last saved configuration.
    let autostart = std::env::args().skip(1).any(|arg| arg == "--start");

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 840.0])
            .with_min_inner_size([940.0, 660.0])
            .with_title(cfg.language.title()),
        ..Default::default()
    };

    eframe::run_native(
        "Vigie",
        options,
        Box::new(move |cc| {
            setup_style(&cc.egui_ctx);
            Ok(Box::new(App::new(
                cfg,
                tx,
                shared,
                autostart,
                cc.egui_ctx.clone(),
            )))
        }),
    )
}

fn setup_style(ctx: &egui::Context) {
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        style.visuals = egui::Visuals::dark();
        style.visuals.panel_fill = Color32::from_rgb(24, 26, 31);
        style.visuals.window_fill = Color32::from_rgb(28, 31, 37);
        style.visuals.selection.bg_fill = Color32::from_rgb(47, 129, 247);
    });
}

#[derive(Default)]
struct Tex {
    handle: Option<TextureHandle>,
    seq: u64,
    dims: (u32, u32),
}

impl Tex {
    fn push(&mut self, ctx: &egui::Context, name: &str, preview: Option<PreviewImage>) {
        let Some(p) = preview else { return };
        if p.seq == self.seq || p.w == 0 || p.h == 0 {
            return;
        }
        let image = egui::ColorImage::from_rgba_unmultiplied([p.w as usize, p.h as usize], &p.rgba);
        match &mut self.handle {
            Some(handle) => handle.set(image, TextureOptions::LINEAR),
            None => {
                self.handle = Some(ctx.load_texture(name.to_owned(), image, TextureOptions::LINEAR))
            }
        }
        self.seq = p.seq;
        self.dims = (p.w, p.h);
    }

    fn clear(&mut self) {
        self.handle = None;
        self.seq = 0;
        self.dims = (0, 0);
    }

    fn is_ready(&self) -> bool {
        self.handle.is_some() && self.dims.0 > 0 && self.dims.1 > 0
    }
}

struct App {
    cfg: Config,
    saved_cfg: Config,
    applied_lang: Lang,
    tx: Sender<Cmd>,
    shared: Arc<Shared>,
    monitors: Vec<MonitorInfo>,
    monitor_error: Option<String>,
    snapshot: Tex,
    live: Tex,
    drag_origin: Option<egui::Pos2>,
    draft: Option<NormRect>,
    stats: worker::Stats,
    saved: Vec<worker::SavedItem>,
    last_seen_saved: Option<String>,
    flash_until: Option<Instant>,
    notice: Option<(String, Instant)>,
    minimize_until: Option<Instant>,
}

impl App {
    fn new(
        cfg: Config,
        tx: Sender<Cmd>,
        shared: Arc<Shared>,
        autostart: bool,
        ctx: egui::Context,
    ) -> Self {
        let applied_lang = cfg.language;
        let mut app = Self {
            saved_cfg: cfg.clone(),
            cfg,
            applied_lang,
            tx,
            shared,
            monitors: Vec::new(),
            monitor_error: None,
            snapshot: Tex::default(),
            live: Tex::default(),
            drag_origin: None,
            draft: None,
            stats: worker::Stats::default(),
            saved: Vec::new(),
            last_seen_saved: None,
            flash_until: None,
            notice: None,
            minimize_until: None,
        };
        app.reload_monitors();
        app.request_snapshot();
        if autostart {
            app.start(&ctx);
        }
        app
    }

    fn reload_monitors(&mut self) {
        match capture::list_monitors() {
            Ok(list) => {
                self.monitors = list;
                self.monitor_error = None;
                let still_there = self
                    .cfg
                    .monitor_id
                    .map(|id| self.monitors.iter().any(|m| m.id == id))
                    .unwrap_or(false);
                if !still_there {
                    self.cfg.monitor_id = self
                        .monitors
                        .iter()
                        .find(|m| m.primary)
                        .or_else(|| self.monitors.first())
                        .map(|m| m.id);
                }
            }
            Err(err) => {
                self.monitors.clear();
                self.monitor_error = Some(format!("{err}"));
            }
        }
    }

    fn current_monitor(&self) -> Option<&MonitorInfo> {
        self.cfg
            .monitor_id
            .and_then(|id| self.monitors.iter().find(|m| m.id == id))
            .or_else(|| self.monitors.iter().find(|m| m.primary))
            .or_else(|| self.monitors.first())
    }

    fn is_running(&self) -> bool {
        self.shared.running.load(Ordering::Relaxed)
    }

    fn request_snapshot(&mut self) {
        let max_w = 1700;
        let _ = self.tx.send(Cmd::Snapshot {
            monitor_id: self.cfg.monitor_id,
            max_w,
        });
    }

    fn notify(&mut self, msg: impl Into<String>) {
        self.notice = Some((msg.into(), Instant::now() + Duration::from_secs(6)));
    }

    fn build_plan(&self) -> Result<worker::Plan, PlanIssue> {
        let monitor = self
            .current_monitor()
            .cloned()
            .ok_or(PlanIssue::NoMonitor)?;
        let region = self.cfg.region.ok_or(PlanIssue::NoRegion)?;
        if !region.is_usable() {
            return Err(PlanIssue::ZoneTooSmall);
        }
        if self.cfg.output_dir.trim().is_empty() {
            return Err(PlanIssue::NoOutputDir);
        }
        let (x, y, w, h) = region.to_px(monitor.width, monitor.height);
        let region_px = capture::PxRect { x, y, w, h };
        if !region_px.is_usable() {
            return Err(PlanIssue::ZoneTooSmall);
        }
        let stable_ticks =
            ((self.cfg.stable_ms as f64 / worker::TICK_MS as f64).round() as u32).max(1);
        Ok(worker::Plan {
            monitor_id: monitor.id,
            monitor_label: monitor.label(),
            region: region_px,
            out_dir: PathBuf::from(self.cfg.output_dir.trim()),
            thresholds: Thresholds {
                ratio: (self.cfg.sensitivity_pct / 100.0).clamp(0.0005, 0.5),
                min_cells: 4,
                global_mean_abs: 18.0,
                stable_ticks,
                min_interval: Duration::from_millis(self.cfg.min_interval_ms),
            },
            save_on_start: self.cfg.save_on_start,
            ignore_margin_pct: self.cfg.ignore_margin_pct,
            start_delay_ms: 0,
        })
    }

    fn start(&mut self, ctx: &egui::Context) {
        match self.build_plan() {
            Ok(mut plan) => {
                self.live.clear();
                self.last_seen_saved = None;
                if self.cfg.minimize_on_start {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    // Re-sent for a while: at startup (--start) the native window does not exist
                    // yet when this command is first issued.
                    self.minimize_until = Some(Instant::now() + Duration::from_millis(2200));
                    // Give the window time to minimize (and the screen time to repaint) before
                    // the reference capture.
                    plan.start_delay_ms = 2600;
                }
                let _ = self.tx.send(Cmd::Start(plan));
                self.notice = None;
            }
            Err(issue) => {
                let msg = tr(self.cfg.language, issue.key());
                self.notify(msg);
            }
        }
    }

    fn stop(&mut self) {
        self.minimize_until = None;
        let _ = self.tx.send(Cmd::Stop);
    }

    fn capture_now(&mut self) {
        match self.build_plan() {
            Ok(plan) => {
                let _ = self.tx.send(Cmd::OneShot(plan));
            }
            Err(issue) => {
                let msg = tr(self.cfg.language, issue.key());
                self.notify(msg);
            }
        }
    }

    fn pull_worker(&mut self, ctx: &egui::Context) {
        let live = self.shared.live.lock().unwrap().take();
        self.live.push(ctx, "live-preview", live);
        let snapshot = self.shared.snapshot.lock().unwrap().take();
        self.snapshot.push(ctx, "monitor-snapshot", snapshot);
        self.stats = self.shared.stats.lock().unwrap().clone();
        self.saved = self.shared.saved.lock().unwrap().clone();

        if self.stats.last_saved.is_some() && self.stats.last_saved != self.last_seen_saved {
            self.last_seen_saved = self.stats.last_saved.clone();
            self.flash_until = Some(Instant::now() + Duration::from_millis(1400));
        }
        if self
            .flash_until
            .map(|until| Instant::now() >= until)
            .unwrap_or(false)
        {
            self.flash_until = None;
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let lang = self.cfg.language;
        egui::Panel::top("top")
            .frame(
                egui::Frame::NONE
                    .fill(Color32::from_rgb(18, 20, 24))
                    .inner_margin(egui::Margin::symmetric(14, 10)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Vigie")
                            .size(20.0)
                            .strong()
                            .color(Color32::from_rgb(230, 237, 243)),
                    );
                    ui.add_space(10.0);
                    self.status_badge(ui);
                    ui.add_space(6.0);
                    let lang_resp = egui::ComboBox::from_id_salt("language")
                        .selected_text(lang.label())
                        .width(96.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.cfg.language, Lang::En, "English");
                            ui.selectable_value(&mut self.cfg.language, Lang::Fr, "Français");
                        });
                    let _ = lang_resp.response.on_hover_text(tr(lang, K::LanguageLabel));

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let running = self.is_running();
                        if running {
                            let btn = egui::Button::new(
                                egui::RichText::new(tr(lang, K::BtnStop)).strong(),
                            )
                            .fill(Color32::from_rgb(120, 40, 44));
                            if ui.add(btn).clicked() {
                                self.stop();
                            }
                        } else {
                            let btn = egui::Button::new(
                                egui::RichText::new(tr(lang, K::BtnStart)).strong(),
                            )
                            .fill(Color32::from_rgb(38, 110, 66));
                            if ui.add(btn).clicked() {
                                self.start(ui.ctx());
                            }
                        }
                        if ui
                            .button(tr(lang, K::BtnCaptureNow))
                            .on_hover_text(tr(lang, K::HoverCaptureNow))
                            .clicked()
                        {
                            self.capture_now();
                        }
                        if ui.button(tr(lang, K::BtnRefreshPreview)).clicked() {
                            self.request_snapshot();
                        }
                    });
                });

                if let Some((msg, until)) = &self.notice {
                    if Instant::now() < *until {
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(msg)
                                .color(Color32::from_rgb(240, 180, 80))
                                .small(),
                        );
                    } else {
                        self.notice = None;
                    }
                }
            });
    }

    fn status_badge(&self, ui: &mut egui::Ui) {
        let lang = self.cfg.language;
        let (color, text) = if self.is_running() {
            match self.stats.phase {
                Phase::Confirming => (
                    Color32::from_rgb(240, 180, 60),
                    tr(lang, K::StatusConfirming),
                ),
                Phase::Error => (Color32::from_rgb(230, 90, 90), tr(lang, K::StatusError)),
                _ => (Color32::from_rgb(80, 200, 120), tr(lang, K::StatusWatching)),
            }
        } else {
            (Color32::from_rgb(130, 140, 155), tr(lang, K::StatusStopped))
        };

        let (rect, _) = ui.allocate_exact_size(egui::vec2(9.0, 9.0), egui::Sense::hover());
        ui.painter().circle_filled(rect.center(), 4.5, color);
        ui.label(egui::RichText::new(text).color(color).small());
    }

    fn settings(&mut self, ui: &mut egui::Ui) {
        let lang = self.cfg.language;
        egui::Panel::left("settings")
            .resizable(false)
            .exact_size(330.0)
            .frame(
                egui::Frame::NONE
                    .fill(Color32::from_rgb(21, 23, 28))
                    .inner_margin(egui::Margin::symmetric(14, 12)),
            )
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(tr(lang, K::SettingsTitle))
                            .size(16.0)
                            .strong(),
                    );
                    ui.add_space(2.0);

                    ui.label(tr(lang, K::MonitorLabel));
                    let before = self.cfg.monitor_id;
                    let selected_label = self
                        .current_monitor()
                        .map(|m| m.label())
                        .unwrap_or_else(|| tr(lang, K::NoScreen).to_string());
                    egui::ComboBox::from_id_salt("monitor")
                        .selected_text(selected_label)
                        .width(280.0)
                        .show_ui(ui, |ui| {
                            for m in &self.monitors {
                                let label = m.label();
                                ui.selectable_value(&mut self.cfg.monitor_id, Some(m.id), label);
                            }
                        });
                    if before != self.cfg.monitor_id {
                        self.snapshot.clear();
                        self.request_snapshot();
                    }
                    if let Some(err) = &self.monitor_error {
                        ui.label(
                            egui::RichText::new(err)
                                .color(Color32::from_rgb(230, 90, 90))
                                .small(),
                        );
                    }
                    if ui.button(tr(lang, K::BtnRefreshMonitors)).clicked() {
                        self.reload_monitors();
                        self.request_snapshot();
                    }

                    ui.add_space(6.0);
                    ui.label(tr(lang, K::OutputLabel));
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.cfg.output_dir)
                                .desired_width(232.0),
                        );
                        if ui
                            .button("…")
                            .on_hover_text(tr(lang, K::PickFolder))
                            .clicked()
                        {
                            let mut dialog = rfd::FileDialog::new();
                            if !self.cfg.output_dir.trim().is_empty() {
                                dialog = dialog.set_directory(self.cfg.output_dir.trim());
                            }
                            if let Some(dir) = dialog.pick_folder() {
                                self.cfg.output_dir = dir.to_string_lossy().into_owned();
                            }
                        }
                    });
                    if ui.small_button(tr(lang, K::BtnOpenFolder)).clicked() {
                        capture::open_folder(std::path::Path::new(self.cfg.output_dir.trim()));
                    }

                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(tr(lang, K::DetectionTitle))
                            .size(15.0)
                            .strong(),
                    );

                    ui.add(
                        egui::Slider::new(&mut self.cfg.sensitivity_pct, 0.1..=10.0)
                            .suffix(" %")
                            .fixed_decimals(2)
                            .text(tr(lang, K::SliderSensitivity)),
                    )
                    .on_hover_text(tr(lang, K::HoverSensitivity));

                    ui.add(
                        egui::Slider::new(&mut self.cfg.stable_ms, 250..=4000)
                            .suffix(" ms")
                            .step_by(50.0)
                            .text(tr(lang, K::SliderConfirm)),
                    )
                    .on_hover_text(tr(lang, K::HoverConfirm));

                    ui.add(
                        egui::Slider::new(&mut self.cfg.min_interval_ms, 300..=20000)
                            .suffix(" ms")
                            .step_by(100.0)
                            .text(tr(lang, K::SliderInterval)),
                    )
                    .on_hover_text(tr(lang, K::HoverInterval));

                    ui.add(
                        egui::Slider::new(&mut self.cfg.ignore_margin_pct, 0.0..=10.0)
                            .suffix(" %")
                            .fixed_decimals(1)
                            .text(tr(lang, K::SliderMargin)),
                    )
                    .on_hover_text(tr(lang, K::HoverMargin));

                    ui.add_space(4.0);
                    ui.checkbox(&mut self.cfg.save_on_start, tr(lang, K::ChkSaveOnStart));
                    ui.checkbox(
                        &mut self.cfg.minimize_on_start,
                        tr(lang, K::ChkMinimizeOnStart),
                    )
                    .on_hover_text(tr(lang, K::HoverMinimize));

                    ui.add_space(10.0);
                    ui.separator();
                    egui::CollapsingHeader::new(tr(lang, K::HelpHeader))
                        .default_open(false)
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(tr(lang, K::HelpBody))
                                    .small()
                                    .color(Color32::from_gray(160)),
                            );
                        });
                });
            });
    }

    fn main_area(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(Color32::from_rgb(24, 26, 31))
                    .inner_margin(egui::Margin::symmetric(18, 14)),
            )
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    self.zone_section(ui);
                    ui.add_space(12.0);
                    self.live_section(ui);
                });
            });
    }

    fn zone_section(&mut self, ui: &mut egui::Ui) {
        let lang = self.cfg.language;
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(tr(lang, K::ZoneTitle))
                    .size(17.0)
                    .strong(),
            );
            if ui.button(tr(lang, K::BtnClearZone)).clicked() {
                self.cfg.region = None;
                self.draft = None;
            }
        });
        ui.label(
            egui::RichText::new(tr(lang, K::ZoneHint))
                .small()
                .color(Color32::from_gray(150)),
        );
        ui.add_space(4.0);

        if self.snapshot.is_ready() {
            let max_w = ui.available_width().min(1000.0);
            if let Some((rect, resp)) = image_widget(
                ui,
                &self.snapshot,
                max_w,
                440.0,
                egui::Sense::click_and_drag(),
            ) {
                if resp.drag_started() {
                    self.drag_origin = resp.interact_pointer_pos();
                }
                if resp.dragged() {
                    if let (Some(origin), Some(pos)) =
                        (self.drag_origin, resp.interact_pointer_pos())
                    {
                        let (ax, ay) = norm_from_pos(rect, origin);
                        let (bx, by) = norm_from_pos(rect, pos);
                        self.draft = Some(NormRect::new(
                            ax.min(bx),
                            ay.min(by),
                            (ax - bx).abs(),
                            (ay - by).abs(),
                        ));
                    }
                }
                if resp.drag_stopped() {
                    if let Some(draft) = self.draft.take() {
                        if draft.is_usable() {
                            self.cfg.region = Some(draft.clamped());
                        }
                    }
                    self.drag_origin = None;
                }
                if resp.secondary_clicked() {
                    self.cfg.region = None;
                    self.draft = None;
                }
                if let Some(sel) = self.draft.or(self.cfg.region) {
                    self.draw_selection(ui, rect, sel);
                }
            }
        } else {
            let (rect, _) = ui.allocate_exact_size(
                egui::vec2(ui.available_width().min(1000.0), 90.0),
                egui::Sense::hover(),
            );
            ui.painter()
                .rect_filled(rect, CornerRadius::same(6), Color32::from_rgb(32, 35, 42));
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                tr(lang, K::PreviewUnavailable),
                FontId::proportional(14.0),
                Color32::from_gray(150),
            );
        }

        ui.add_space(4.0);
        match (self.cfg.region, self.current_monitor()) {
            (Some(region), Some(monitor)) => {
                let (x, y, w, h) = region.to_px(monitor.width, monitor.height);
                ui.label(
                    egui::RichText::new(fill(
                        tr(lang, K::ZoneInfo),
                        &[
                            ("w", w.to_string()),
                            ("h", h.to_string()),
                            ("x", x.to_string()),
                            ("y", y.to_string()),
                            ("monitor", monitor.name.clone()),
                        ],
                    ))
                    .small()
                    .color(Color32::from_rgb(110, 190, 255)),
                );
            }
            _ => {
                ui.label(
                    egui::RichText::new(tr(lang, K::NoZone))
                        .small()
                        .color(Color32::from_rgb(240, 180, 80)),
                );
            }
        }
    }

    fn draw_selection(&self, ui: &egui::Ui, rect: Rect, norm: NormRect) {
        let sel = Rect::from_min_max(
            rect.min + egui::vec2(norm.x * rect.width(), norm.y * rect.height()),
            rect.min
                + egui::vec2(
                    (norm.x + norm.w) * rect.width(),
                    (norm.y + norm.h) * rect.height(),
                ),
        );
        let dim = Color32::from_black_alpha(135);
        let painter = ui.painter_at(rect);
        painter.rect_filled(
            Rect::from_min_max(rect.min, egui::pos2(rect.max.x, sel.min.y)),
            CornerRadius::ZERO,
            dim,
        );
        painter.rect_filled(
            Rect::from_min_max(egui::pos2(rect.min.x, sel.max.y), rect.max),
            CornerRadius::ZERO,
            dim,
        );
        painter.rect_filled(
            Rect::from_min_max(
                egui::pos2(rect.min.x, sel.min.y),
                egui::pos2(sel.min.x, sel.max.y),
            ),
            CornerRadius::ZERO,
            dim,
        );
        painter.rect_filled(
            Rect::from_min_max(
                egui::pos2(sel.max.x, sel.min.y),
                egui::pos2(rect.max.x, sel.max.y),
            ),
            CornerRadius::ZERO,
            dim,
        );
        painter.rect_stroke(
            sel,
            CornerRadius::same(2),
            Stroke::new(2.0, Color32::from_rgb(90, 200, 255)),
            StrokeKind::Outside,
        );

        if let Some(monitor) = self.current_monitor() {
            let (_, _, w, h) = norm.to_px(monitor.width, monitor.height);
            let label = format!("{w} × {h}");
            let text_pos = egui::pos2(sel.min.x + 6.0, sel.min.y + 6.0);
            painter.text(
                text_pos,
                Align2::LEFT_TOP,
                &label,
                FontId::monospace(13.0),
                Color32::WHITE,
            );
        }
    }

    fn overlap_warning(&self, ctx: &egui::Context, lang: Lang) -> Option<String> {
        let monitor = self.current_monitor()?;
        let region = self.cfg.region?;
        let (rx, ry, rw, rh) = region.to_px(monitor.width, monitor.height);
        let rx = monitor.x + rx as i32;
        let ry = monitor.y + ry as i32;

        let vp = ctx.input(|i| i.viewport().outer_rect)?;
        let ppp = ctx
            .native_pixels_per_point()
            .unwrap_or_else(|| ctx.pixels_per_point());
        let (l, t) = ((vp.min.x * ppp) as i32, (vp.min.y * ppp) as i32);
        let (r, b) = ((vp.max.x * ppp) as i32, (vp.max.y * ppp) as i32);

        let overlaps = l < rx + rw as i32 && r > rx && t < ry + rh as i32 && b > ry;
        overlaps.then(|| tr(lang, K::OverlapWarning).to_string())
    }

    fn live_section(&mut self, ui: &mut egui::Ui) {
        let lang = self.cfg.language;
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(tr(lang, K::LiveTitle))
                    .size(17.0)
                    .strong(),
            );
            if !self.saved.is_empty() && ui.small_button(tr(lang, K::BtnOpenFolder)).clicked() {
                capture::open_folder(std::path::Path::new(self.cfg.output_dir.trim()));
            }
        });

        let running = self.is_running();
        let stats = self.stats.clone();

        ui.horizontal_wrapped(|ui| {
            let (phase_text, phase_color) =
                phase_label(&stats, running, self.flash_until.is_some(), lang);
            ui.label(egui::RichText::new(phase_text).color(phase_color).strong());
            if stats.region_px.0 > 0 {
                ui.label(
                    egui::RichText::new(fill(
                        tr(lang, K::ZonePx),
                        &[
                            ("w", stats.region_px.0.to_string()),
                            ("h", stats.region_px.1.to_string()),
                        ],
                    ))
                    .small()
                    .color(Color32::from_gray(130)),
                );
            }
            if running {
                let threshold = stats.threshold_pct.max(0.01);
                ui.add(
                    egui::ProgressBar::new((stats.ratio / (threshold / 100.0)).clamp(0.0, 1.0))
                        .desired_width(180.0)
                        .text(fill(
                            tr(lang, K::DiffText),
                            &[
                                ("ratio", format!("{:.2}", stats.ratio * 100.0)),
                                ("thr", format!("{:.2}", threshold)),
                            ],
                        )),
                );
            }
        });

        if running && stats.phase == Phase::Confirming {
            ui.add(
                egui::ProgressBar::new(
                    (stats.stable as f32 / stats.needed.max(1) as f32).clamp(0.0, 1.0),
                )
                .desired_width(260.0)
                .text(fill(
                    tr(lang, K::ConfirmText),
                    &[
                        ("stable", stats.stable.to_string()),
                        ("needed", stats.needed.to_string()),
                    ],
                )),
            );
        }

        if let Some(problem) = &stats.error {
            let label = tr(lang, problem_key(problem.kind));
            let text = if problem.detail.trim().is_empty() {
                format!("⚠ {label}")
            } else {
                format!("⚠ {label}: {}", problem.detail)
            };
            ui.label(
                egui::RichText::new(text)
                    .color(Color32::from_rgb(235, 100, 100))
                    .small(),
            );
        }

        if running {
            if let Some(warning) = self.overlap_warning(ui.ctx(), lang) {
                ui.label(
                    egui::RichText::new(warning)
                        .color(Color32::from_rgb(240, 180, 80))
                        .small(),
                );
            }
        }

        if let Some(last) = &stats.last_saved {
            let color = if self.flash_until.is_some() {
                Color32::from_rgb(120, 220, 140)
            } else {
                Color32::from_gray(165)
            };
            ui.label(
                egui::RichText::new(fill(
                    tr(lang, K::LastCapture),
                    &[
                        ("name", last.clone()),
                        ("count", stats.saved_count.to_string()),
                    ],
                ))
                .color(color)
                .small(),
            );
        }

        ui.add_space(4.0);
        if self.live.is_ready() {
            let max_w = ui.available_width().min(1000.0);
            let _ = image_widget(ui, &self.live, max_w, 360.0, egui::Sense::hover());
        } else {
            ui.label(
                egui::RichText::new(tr(lang, K::EmptyLive))
                    .small()
                    .color(Color32::from_gray(140)),
            );
        }

        if !self.saved.is_empty() {
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(tr(lang, K::RecentCaptures))
                    .small()
                    .strong(),
            );
            for item in self.saved.iter().rev().take(8) {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "{}  ·  {}  ·  {}×{}",
                            item.at, item.name, item.w, item.h
                        ))
                        .monospace()
                        .size(12.0)
                        .color(Color32::from_gray(150)),
                    );
                    if ui.small_button(tr(lang, K::BtnShow)).clicked() {
                        capture::reveal(&item.path);
                    }
                });
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        if self.cfg.language != self.applied_lang {
            self.applied_lang = self.cfg.language;
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(
                self.cfg.language.title().to_string(),
            ));
        }

        if let Some(until) = self.minimize_until {
            let already_minimized = ctx.input(|i| i.viewport().minimized).unwrap_or(false);
            if already_minimized || Instant::now() >= until {
                self.minimize_until = None;
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
        }

        self.pull_worker(&ctx);
        self.top_bar(ui);
        self.settings(ui);
        self.main_area(ui);

        if self.cfg != self.saved_cfg {
            self.cfg.save();
            self.saved_cfg = self.cfg.clone();
        }

        let delay = if self.is_running() { 90 } else { 300 };
        ctx.request_repaint_after(Duration::from_millis(delay));
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Shutdown);
    }
}

fn phase_label(stats: &worker::Stats, running: bool, flash: bool, lang: Lang) -> (String, Color32) {
    if !running {
        return (
            tr(lang, K::PhaseStopped).to_string(),
            Color32::from_gray(150),
        );
    }
    if flash {
        return (
            tr(lang, K::PhaseSaved).to_string(),
            Color32::from_rgb(120, 220, 140),
        );
    }
    let (key, color) = match stats.phase {
        Phase::Idle => (K::PhaseIdle, Color32::from_gray(150)),
        Phase::Watching => (K::PhaseWaiting, Color32::from_rgb(120, 200, 255)),
        Phase::Confirming => (K::PhaseConfirming, Color32::from_rgb(240, 190, 90)),
        Phase::Saved => (K::PhaseSaved, Color32::from_rgb(120, 220, 140)),
        Phase::Error => (K::PhaseError, Color32::from_rgb(235, 100, 100)),
    };
    (tr(lang, key).to_string(), color)
}

/// Replaces `{name}` placeholders in a localized template (format strings must be literals in
/// Rust, so localized templates need a tiny interpolation helper).
fn fill(tpl: &str, args: &[(&str, String)]) -> String {
    let mut out = String::with_capacity(tpl.len() + 32);
    let mut rest = tpl;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(end) = after.find('}') {
            let key = &after[..end];
            if let Some((_, value)) = args.iter().find(|(k, _)| *k == key) {
                out.push_str(value);
                rest = &after[end + 1..];
                continue;
            }
        }
        out.push('{');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn norm_from_pos(rect: Rect, pos: egui::Pos2) -> (f32, f32) {
    let x = ((pos.x - rect.min.x) / rect.width().max(1.0)).clamp(0.0, 1.0);
    let y = ((pos.y - rect.min.y) / rect.height().max(1.0)).clamp(0.0, 1.0);
    (x, y)
}

fn image_widget(
    ui: &mut egui::Ui,
    tex: &Tex,
    max_w: f32,
    max_h: f32,
    sense: egui::Sense,
) -> Option<(Rect, egui::Response)> {
    let handle = tex.handle.as_ref()?;
    let (w, h) = tex.dims;
    if w == 0 || h == 0 {
        return None;
    }
    let aspect = h as f32 / w as f32;
    let mut size = egui::vec2(max_w.max(80.0), 0.0);
    size.y = size.x * aspect;
    if size.y > max_h {
        size.y = max_h;
        size.x = max_h / aspect;
    }
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    ui.painter().image(
        handle.id(),
        rect,
        Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    Some((rect, resp))
}
