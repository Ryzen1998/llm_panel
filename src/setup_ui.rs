//! The first-run wizard's drawing (egui). Its state and the install itself are the engine's
//! (`setup::SetupWizard`, `setup::run_setup`).
use crate::setup::SetupWizard;
use crate::{platform, store};
use crate::theme::{self, icon};
use egui::{Align, CornerRadius, Frame, Label, Layout, Margin, RichText, Stroke, Ui, vec2};
use std::time::Duration;

pub trait SetupWizardUi {
    /// Render the wizard body. Returns `(skip_clicked, start_clicked)`.
    fn show(&mut self, ui: &mut Ui, sizes: (f32, f32, f32)) -> (bool, bool);
}

impl SetupWizardUi for SetupWizard {
    fn show(&mut self, ui: &mut Ui, sizes: (f32, f32, f32)) -> (bool, bool) {
        let (body, ui_sz, small) = sizes;
        let mut skip = false;
        let mut start = false;

        ui.spacing_mut().item_spacing.y = 10.0;
        ui.horizontal(|ui| {
            theme::pill(ui, "RTX 50-Series · Blackwell", theme::accent(), small - 0.5);
            if self.blackwell_ok {
                theme::pill(ui, "GPU Ready", theme::OK, small - 0.5);
            } else {
                theme::pill(ui, "Unsupported GPU", theme::ERR, small - 0.5);
            }
        });
        ui.add(Label::new(RichText::new("Set up LLM Panel").font(theme::semibold(body + 6.0)).color(theme::STRONG)).selectable(false));
        ui.add(
            Label::new(
                RichText::new("Installs Basalt, CUDA 13 cuBLAS, Qwen4 35B-A3B Unbound (NVFP4), and OpenCode automatically — no terminal needed.")
                    .size(ui_sz)
                    .color(theme::MUTED),
            )
            .wrap()
            .selectable(false),
        );
        ui.add_space(6.0);

        // Hardware + component status card
        Frame::new()
            .fill(theme::BG)
            .stroke(Stroke::new(1.0, theme::BORDER))
            .corner_radius(theme::R_BOX)
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 8.0;
                let gpu_txt = match &self.gpu {
                    Some((name, mib, cap)) => format!("{name} ({:.1} GB VRAM · sm_{})", *mib as f64 / 1024.0, cap.replace('.', "")),
                    None => "No NVIDIA Blackwell GPU detected".to_string(),
                };
                ui.horizontal(|ui| {
                    ui.add(Label::new(RichText::new("Hardware").font(theme::semibold(small)).color(theme::FAINT)).selectable(false));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add(
                            Label::new(
                                RichText::new(format!("{gpu_txt}  ·  {} GB RAM", self.ram_gb))
                                    .size(small)
                                    .color(if self.blackwell_ok { theme::TEXT } else { theme::ERR }),
                            )
                            .selectable(false),
                        );
                    });
                });
                if !self.blackwell_ok {
                    ui.add(
                        Label::new(
                            RichText::new(format!("{}  Basalt requires an NVIDIA RTX 50-series (Blackwell, sm_120+) GPU.", icon::WARNING))
                                .size(small)
                                .color(theme::ERR),
                        )
                        .wrap()
                        .selectable(false),
                    );
                }
                ui.add_space(2.0);
                theme::rule(ui);
                ui.add_space(2.0);

                let status_row = |ui: &mut Ui, ok: bool, title: &str, sub: &str| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.add(Label::new(RichText::new(title).font(theme::semibold(ui_sz)).color(theme::TEXT)).selectable(false));
                            ui.add(Label::new(RichText::new(sub).size(small).color(theme::MUTED)).selectable(false));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ok {
                                theme::pill(ui, "Installed", theme::OK, small - 0.5);
                            } else {
                                theme::pill(ui, "Will install", theme::FAINT, small - 0.5);
                            }
                        });
                    });
                };
                status_row(ui, self.has_basalt, "Basalt Inference Engine", "Latest Linux x64 release + Python environment");
                status_row(ui, self.has_cublas, "CUDA 13 cuBLAS", "Self-contained libraries (no sudo required)");
                status_row(ui, self.has_model, "Qwen4 35B-A3B Unbound (NVFP4)", "Uncensored · GPU Vision · DFlash 2 (~32.0 GiB, resumable)");
                status_row(ui, self.has_opencode, "OpenCode Coding Agent", "Wired to Basalt while keeping your other providers");
            });

        ui.add_space(6.0);
        if !self.running {
            ui.horizontal(|ui| {
                let label = if platform::WINDOWS { "Configure OpenCode coding agent" } else { "Install & configure OpenCode coding agent" };
                ui.checkbox(&mut self.install_opencode, label);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    egui::ComboBox::from_id_salt("setup-ctx")
                        .width(190.0)
                        .selected_text(format!("{} context", store::fmt_k(self.ctx_size)))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.ctx_size, 32768, "32K context (under 12 GB VRAM)");
                            ui.selectable_value(&mut self.ctx_size, 65536, "64K context (RTX 5070 / 12 GB)");
                            ui.selectable_value(&mut self.ctx_size, 131072, "128K context (RTX 5070 Ti / 16 GB+)");
                            ui.selectable_value(&mut self.ctx_size, 196608, "192K context (long sessions)");
                            ui.selectable_value(&mut self.ctx_size, 262144, "256K context (max)");
                        });
                    ui.add(Label::new(RichText::new("Context:").size(ui_sz).color(theme::MUTED)).selectable(false));
                });
            });
        } else {
            ui.ctx().request_repaint_after(Duration::from_millis(250));
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(15.0).color(theme::accent()));
                ui.add(Label::new(RichText::new(&self.step).font(theme::semibold(ui_sz)).color(theme::STRONG)).selectable(false));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add(
                        Label::new(RichText::new(format!("{:.0}%", self.progress * 100.0)).font(theme::semibold(small)).color(theme::accent()))
                            .selectable(false),
                    );
                });
            });
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 10.0), egui::Sense::hover());
            ui.painter().rect_filled(r, CornerRadius::same(5), theme::RAISED);
            let mut fr = r;
            fr.set_width((r.width() * self.progress).max(6.0));
            ui.painter().rect_filled(fr, CornerRadius::same(5), theme::accent());
            if !self.detail.is_empty() {
                ui.add(Label::new(RichText::new(&self.detail).size(small).color(theme::MUTED)).selectable(false));
            }
            if !self.logs.is_empty() {
                Frame::new()
                    .fill(theme::CODE)
                    .stroke(Stroke::new(1.0, theme::BORDER))
                    .corner_radius(theme::R)
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical().max_height(130.0).stick_to_bottom(true).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            for line in &self.logs {
                                ui.add(Label::new(RichText::new(line).monospace().size(small).color(theme::MUTED)).selectable(false));
                            }
                        });
                    });
            }
        }

        if let Some(err) = &self.error {
            Frame::new()
                .fill(theme::mix(theme::BG, theme::ERR, 0.14))
                .stroke(Stroke::new(1.0, theme::mix(theme::BG, theme::ERR, 0.45)))
                .corner_radius(theme::R)
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.add(Label::new(RichText::new(format!("{}  {err}", icon::WARNING)).size(small).color(theme::ERR)).wrap().selectable(true));
                });
        }

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if !self.running {
                if ui.add(egui::Button::new("Skip for now").min_size(vec2(110.0, 34.0))).clicked() {
                    skip = true;
                }
            } else if ui.add(egui::Button::new("Cancel").min_size(vec2(96.0, 34.0))).clicked() {
                self.cancel();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let lbl = if self.error.is_some() { "Retry setup" } else { "Install & Set Up" };
                let can_start = !self.running && self.blackwell_ok;
                if theme::tinted_btn(ui, lbl, theme::accent(), ui_sz, vec2(164.0, 36.0), can_start).clicked() {
                    start = true;
                }
            });
        });
        (skip, start)
    }
}
