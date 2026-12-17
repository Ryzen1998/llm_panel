//! First-run GUI Setup Wizard for NVIDIA RTX 50-series (Blackwell):
//! Self-installs LLM Panel + desktop entry, installs uv, Basalt (latest Linux x64),
//! CUDA 13 cuBLAS (no sudo needed), Qwen4-35B-A3B-Unbound-NVFP4.basalt (~34.4 GB),
//! and OpenCode wired directly to Basalt.
use crate::server;
use crate::store::{self, ModelProfile, root};
use crate::theme::{self, icon};
use egui::{Align, CornerRadius, Frame, Label, Layout, Margin, RichText, Stroke, Ui, vec2};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

const MODEL_NAME: &str = "Qwen4-35B-A3B-Unbound-NVFP4.basalt";
const MODEL_URL: &str = "https://huggingface.co/nokeepai/Qwen4-35B-A3B-Unbound-Basalt/resolve/main/Qwen4-35B-A3B-Unbound-NVFP4.basalt";
const MODEL_BYTES: u64 = 34_384_265_959;

pub fn needs_setup() -> bool {
    !(server::has_basalt() && has_basalt_model() && root().join("start-server.sh").is_file())
}

pub fn has_basalt_model() -> bool {
    let p = root().join("models").join(MODEL_NAME);
    p.metadata().is_ok_and(|m| m.len() >= MODEL_BYTES)
        || !server::discover_basalts().is_empty()
}

pub fn has_opencode() -> bool {
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
    home.join(".local/bin/opencode").is_file()
        || home.join(".opencode/bin/opencode").is_file()
        || Command::new("which")
            .arg("opencode")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
}

pub fn has_dsh() -> bool {
    root().join("dsh/node_modules/.bin/dsh").is_file()
}

fn find_uv() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
    for cand in [home.join(".local/bin/uv"), home.join(".cargo/bin/uv"), PathBuf::from("/usr/bin/uv")] {
        if cand.is_file() {
            return Some(cand);
        }
    }
    let out = Command::new("which").arg("uv").output().ok()?;
    if out.status.success() {
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !s.is_empty() {
            return Some(PathBuf::from(s));
        }
    }
    None
}

fn has_cublas13() -> bool {
    let lib = root().join("basalt/lib");
    if lib.join("libcublas.so.13").is_file() && lib.join("libcublasLt.so.13").is_file() {
        return true;
    }
    Command::new("ldconfig")
        .arg("-p")
        .output()
        .ok()
        .is_some_and(|o| String::from_utf8_lossy(&o.stdout).contains("libcublasLt.so.13"))
}

fn is_blackwell(cap: &str, name: &str) -> bool {
    if let Ok(v) = cap.parse::<f32>() {
        if v >= 12.0 {
            return true;
        }
    }
    let low = name.to_lowercase();
    low.contains("rtx 50") || low.contains("blackwell") || low.contains("gb10") || low.contains("b200")
}

fn total_ram_gb() -> u64 {
    std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("MemTotal:"))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|n| n.parse::<u64>().ok())
        })
        .map(|kb| kb / (1024 * 1024))
        .unwrap_or(16)
}

pub enum SetupEvent {
    Step(String),
    Progress(f32, String),
    Log(String),
    Done(Result<(ModelProfile, u64), String>),
}

pub struct SetupWizard {
    pub gpu: Option<(String, u64, String)>,
    pub blackwell_ok: bool,
    pub ram_gb: u64,
    pub has_basalt: bool,
    pub has_cublas: bool,
    pub has_model: bool,
    pub has_opencode: bool,
    pub install_opencode: bool,
    pub ctx_size: u64,
    pub running: bool,
    pub step: String,
    pub progress: f32,
    pub detail: String,
    pub logs: Vec<String>,
    pub error: Option<String>,
    rx: Option<Receiver<SetupEvent>>,
    cancel: Arc<AtomicBool>,
}

impl SetupWizard {
    pub fn new() -> Self {
        let gpu = server::detect_gpu_full();
        let blackwell_ok = gpu.as_ref().is_some_and(|(n, _, c)| is_blackwell(c, n));
        let ram_gb = total_ram_gb();
        let ctx_size = match gpu.as_ref().map(|g| g.1) {
            Some(vram) if vram >= 15_000 => 131072,
            Some(vram) if vram >= 11_000 => 65536,
            _ => 32768,
        };
        Self {
            gpu,
            blackwell_ok,
            ram_gb,
            has_basalt: server::has_basalt(),
            has_cublas: has_cublas13(),
            has_model: has_basalt_model(),
            has_opencode: has_opencode(),
            install_opencode: true,
            ctx_size,
            running: false,
            step: String::new(),
            progress: 0.0,
            detail: String::new(),
            logs: vec![],
            error: None,
            rx: None,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn start(&mut self, ctx: egui::Context) {
        if self.running {
            return;
        }
        self.running = true;
        self.error = None;
        self.logs.clear();
        self.progress = 0.0;
        self.step = "Starting setup…".into();
        self.detail.clear();
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = cancel.clone();
        let (tx, rx) = channel();
        self.rx = Some(rx);
        let install_opencode = self.install_opencode;
        let ctx_size = self.ctx_size;
        let ram_gb = self.ram_gb;
        std::thread::spawn(move || {
            let res = run_setup(&tx, &cancel, &ctx, install_opencode, ctx_size, ram_gb);
            let _ = tx.send(SetupEvent::Done(res));
            ctx.request_repaint();
        });
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Returns `Some((profile, ctx_size))` when setup completes successfully.
    pub fn pump(&mut self) -> Option<(ModelProfile, u64)> {
        let rx = self.rx.as_ref()?;
        let mut finished = None;
        while let Ok(ev) = rx.try_recv() {
            match ev {
                SetupEvent::Step(s) => self.step = s,
                SetupEvent::Progress(p, d) => {
                    self.progress = p.clamp(0.0, 1.0);
                    self.detail = d;
                }
                SetupEvent::Log(l) => {
                    self.logs.push(l);
                    if self.logs.len() > 80 {
                        self.logs.remove(0);
                    }
                }
                SetupEvent::Done(res) => {
                    self.running = false;
                    match res {
                        Ok(pair) => finished = Some(pair),
                        Err(e) => self.error = Some(e),
                    }
                }
            }
        }
        if !self.running {
            self.rx = None;
        }
        finished
    }

    /// Render the wizard body. Returns `(skip_clicked, start_clicked)`.
    pub fn show(&mut self, ui: &mut Ui, sizes: (f32, f32, f32)) -> (bool, bool) {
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
                ui.checkbox(&mut self.install_opencode, "Install & configure OpenCode coding agent");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    egui::ComboBox::from_id_salt("setup-ctx")
                        .width(190.0)
                        .selected_text(format!("{} context", store::fmt_k(self.ctx_size)))
                        .show_ui(ui, |ui| {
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

fn send_log(tx: &Sender<SetupEvent>, ctx: &egui::Context, msg: impl Into<String>) {
    let _ = tx.send(SetupEvent::Log(msg.into()));
    ctx.request_repaint();
}

fn self_install_panel(tx: &Sender<SetupEvent>, ctx: &egui::Context) {
    let dest = root();
    let bin_dir = dest.join("bin");
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
    let local_bin = home.join(".local/bin");
    let apps_dir = home.join(".local/share/applications");
    let _ = std::fs::create_dir_all(&bin_dir);
    let _ = std::fs::create_dir_all(&local_bin);
    let _ = std::fs::create_dir_all(&apps_dir);

    let target_bin = bin_dir.join("llm-panel");
    if let Ok(exe) = std::env::current_exe() {
        if exe != target_bin {
            if std::fs::copy(&exe, &target_bin).is_ok() {
                let _ = std::fs::set_permissions(&target_bin, std::fs::Permissions::from_mode(0o755));
                send_log(tx, ctx, format!("Installed binary to {}", target_bin.display()));
            }
        }
        // Copy bundled icon if sitting beside the launched binary
        if let Some(parent) = exe.parent() {
            for cand in [parent.join("llm-panel.svg"), parent.join("../llm-panel.svg")] {
                if cand.is_file() && !dest.join("llm-panel.svg").is_file() {
                    let _ = std::fs::copy(&cand, dest.join("llm-panel.svg"));
                }
            }
        }
    }
    let link = local_bin.join("llm-panel");
    let _ = std::fs::remove_file(&link);
    let _ = std::os::unix::fs::symlink(&target_bin, &link);

    let desktop = format!(
        "[Desktop Entry]\nType=Application\nName=LLM Panel\nGenericName=Local AI Chat (Basalt)\nComment=Chat with local Qwen4 on Basalt, start/stop server, open OpenCode\nExec={}\nIcon={}\nTerminal=false\nCategories=Development;\nStartupWMClass=llm-panel\n",
        target_bin.display(),
        dest.join("llm-panel.svg").display()
    );
    let _ = std::fs::write(apps_dir.join("llm-panel.desktop"), desktop);
    let _ = Command::new("update-desktop-database").arg(&apps_dir).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

fn run_setup(
    tx: &Sender<SetupEvent>,
    cancel: &Arc<AtomicBool>,
    ctx: &egui::Context,
    install_opencode: bool,
    ctx_size: u64,
    ram_gb: u64,
) -> Result<(ModelProfile, u64), String> {
    let check_cancel = || -> Result<(), String> {
        if cancel.load(Ordering::Relaxed) {
            Err("Setup cancelled (downloads are saved and can be resumed anytime).".into())
        } else {
            Ok(())
        }
    };

    // 0. Self-install binary & desktop entry
    self_install_panel(tx, ctx);

    // 1. Ensure uv is installed
    let uv_bin = if let Some(u) = find_uv() {
        send_log(tx, ctx, format!("Found uv: {}", u.display()));
        u
    } else {
        let _ = tx.send(SetupEvent::Step("1/5 · Installing uv Python manager…".into()));
        let _ = tx.send(SetupEvent::Progress(0.03, "Downloading uv installer…".into()));
        ctx.request_repaint();
        send_log(tx, ctx, "Installing uv to ~/.local/bin…");
        let st = Command::new("bash")
            .args(["-c", "curl -LsSf https://astral.sh/uv/install.sh | sh"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .status()
            .map_err(|e| format!("Failed to install uv: {e}"))?;
        if !st.success() {
            return Err("Failed to install uv (needed for Basalt server environment).".into());
        }
        find_uv().ok_or("uv installed but binary was not found in ~/.local/bin/uv")?
    };
    check_cancel()?;

    // 2. Install Basalt (latest Linux x64) + uv sync
    if !server::has_basalt() {
        let _ = tx.send(SetupEvent::Step("2/5 · Installing Basalt engine…".into()));
        let _ = tx.send(SetupEvent::Progress(0.06, "Fetching latest Basalt Linux x64 release…".into()));
        ctx.request_repaint();
        install_basalt(tx, cancel, ctx, &uv_bin)?;
    } else {
        send_log(tx, ctx, "Basalt engine already installed.");
    }
    check_cancel()?;

    // 3. Ensure CUDA 13 cuBLAS libraries exist in ~/local-llm/basalt/lib
    if !has_cublas13() {
        let _ = tx.send(SetupEvent::Step("3/5 · Fetching CUDA 13 cuBLAS libraries…".into()));
        let _ = tx.send(SetupEvent::Progress(0.11, "Downloading nvidia-cublas (CUDA 13) wheel…".into()));
        ctx.request_repaint();
        install_cublas13(tx, cancel, ctx)?;
    } else {
        send_log(tx, ctx, "CUDA 13 cuBLAS libraries ready.");
    }
    check_cancel()?;

    // 4. Download Qwen4-35B-A3B-Unbound-NVFP4.basalt
    let models_dir = root().join("models");
    std::fs::create_dir_all(&models_dir).map_err(|e| format!("Failed to create models dir: {e}"))?;
    let dest = models_dir.join(MODEL_NAME);
    if dest.metadata().is_ok_and(|m| m.len() >= MODEL_BYTES) {
        send_log(tx, ctx, format!("Model already downloaded: {MODEL_NAME}"));
    } else {
        let _ = tx.send(SetupEvent::Step("4/5 · Downloading Qwen4 35B-A3B Unbound (NVFP4)…".into()));
        ctx.request_repaint();
        send_log(tx, ctx, format!("Downloading {MODEL_NAME} (~32.0 GiB, resumable)…"));
        download_model(MODEL_URL, &dest, tx, cancel, ctx)?;
    }
    check_cancel()?;

    // 5. Write optimized start-server.sh + basalt_config.json + install OpenCode
    let _ = tx.send(SetupEvent::Step("5/5 · Configuring Basalt & OpenCode…".into()));
    let _ = tx.send(SetupEvent::Progress(0.94, "Writing Basalt launcher and config…".into()));
    ctx.request_repaint();

    let ple_io = if ram_gb >= 28 { "ram" } else { "direct" };
    write_basalt_configs(ctx_size, ple_io)?;
    send_log(tx, ctx, format!("Configured Basalt (ctx={ctx_size}, kv=int8, ple-io={ple_io}, vision=dynamic)."));

    if install_opencode {
        if !has_opencode() {
            let _ = tx.send(SetupEvent::Progress(0.96, "Installing OpenCode coding agent…".into()));
            ctx.request_repaint();
            send_log(tx, ctx, "Installing OpenCode…");
            let st = Command::new("bash")
                .args(["-c", "curl -fsSL https://opencode.ai/v2/install | bash"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .status();
            match st {
                Ok(s) if s.success() => {
                    let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
                    let oc = home.join(".opencode/bin/opencode");
                    if oc.is_file() {
                        let link = home.join(".local/bin/opencode");
                        let _ = std::fs::remove_file(&link);
                        let _ = std::os::unix::fs::symlink(&oc, &link);
                    }
                    send_log(tx, ctx, "OpenCode installed.");
                }
                _ => send_log(tx, ctx, "Warning: OpenCode install failed — you can run `curl -fsSL https://opencode.ai/v2/install | bash` later."),
            }
        } else {
            send_log(tx, ctx, "OpenCode already installed.");
        }
        merge_opencode_config(
            &format!("http://127.0.0.1:{}/v1", server::PORT),
            "local",
            "qwen4-unbound",
            "Qwen4 35B-A3B Unbound (NVFP4)",
            ctx_size,
        );
        send_log(tx, ctx, "Added Basalt provider to ~/.config/opencode/opencode.json (existing settings preserved).");
    }

    let _ = tx.send(SetupEvent::Progress(1.0, "Setup complete! Ready to chat.".into()));
    ctx.request_repaint();

    let profile = ModelProfile {
        name: "Qwen4 35B Unbound".into(),
        is_remote: false,
        model: MODEL_NAME.into(),
        mmproj: String::new(),
        use_script: true,
        port: server::PORT,
        base_url: String::new(),
        api_key: String::new(),
        default_ctx: ctx_size,
        extra_args: String::new(),
    };
    Ok((profile, ctx_size))
}

fn write_basalt_configs(ctx_size: u64, ple_io: &str) -> Result<(), String> {
    let dest = root();
    let basalt_dir = dest.join("basalt");
    let model_path = dest.join("models").join(MODEL_NAME);

    let cfg = serde_json::json!({
        "version": 2,
        "models": [{
            "model": model_path.to_string_lossy(),
            "alias": "qwen4-unbound",
            "gpu": 0,
            "kv": "int8",
            "max-context": ctx_size,
            "ple-io": ple_io,
            "vision": "dynamic"
        }],
        "server": { "port": server::PORT }
    });
    std::fs::write(
        basalt_dir.join("basalt_config.json"),
        serde_json::to_string_pretty(&cfg).unwrap_or_default(),
    )
    .map_err(|e| format!("Failed to write basalt_config.json: {e}"))?;

    let script = format!(
        "#!/usr/bin/env bash\nset -euo pipefail\nDIR=\"$(cd \"$(dirname \"$0\")\" && pwd)\"\nBASALT_DIR=\"$DIR/basalt\"\nexport LD_LIBRARY_PATH=\"$BASALT_DIR/lib${{LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}}\"\nCTX=\"${{CTX:-{ctx_size}}}\"\nPORT=\"${{PORT:-8080}}\"\ncd \"$BASALT_DIR\"\nexec ./bin/basalt serve \"$DIR/models/{MODEL_NAME}\" --alias qwen4-unbound --gpu 0 --kv int8 --max-context \"$CTX\" --ple-io {ple_io} --vision dynamic --port \"$PORT\" \"$@\"\n"
    );
    let script_path = dest.join("start-server.sh");
    std::fs::write(&script_path, script).map_err(|e| format!("Failed to write start-server.sh: {e}"))?;
    let _ = std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755));
    Ok(())
}

pub fn merge_opencode_config(base_url: &str, api_key: &str, model_id: &str, model_name: &str, ctx_size: u64) {
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
    let cfg_dir = home.join(".config/opencode");
    let _ = std::fs::create_dir_all(&cfg_dir);
    let cfg_path = cfg_dir.join("opencode.json");

    let mut root = std::fs::read_to_string(&cfg_path)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .filter(|v| v.is_object())
        .unwrap_or_else(|| serde_json::json!({}));

    let obj = root.as_object_mut().unwrap();
    obj.entry("$schema")
        .or_insert_with(|| serde_json::json!("https://opencode.ai/config.json"));
    obj.entry("model")
        .or_insert_with(|| serde_json::json!(format!("basalt/{model_id}")));

    let providers = obj
        .entry("provider")
        .or_insert_with(|| serde_json::json!({}));
    if !providers.is_object() {
        *providers = serde_json::json!({});
    }
    providers.as_object_mut().unwrap().insert(
        "basalt".into(),
        serde_json::json!({
            "npm": "@ai-sdk/openai-compatible",
            "name": "Basalt (Local)",
            "options": {
                "baseURL": base_url,
                "apiKey": api_key
            },
            "models": {
                model_id: {
                    "name": model_name,
                    "limit": { "context": ctx_size, "output": 32768 },
                    "modalities": { "input": ["text", "image"], "output": ["text"] }
                }
            }
        }),
    );

    if let Ok(pretty) = serde_json::to_string_pretty(&root) {
        let _ = std::fs::write(&cfg_path, pretty);
    }
}

fn install_basalt(tx: &Sender<SetupEvent>, cancel: &Arc<AtomicBool>, ctx: &egui::Context, uv_bin: &PathBuf) -> Result<(), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build().into();
    let mut resp = agent
        .get("https://api.github.com/repos/jesdga95/basalt/releases/latest")
        .header("User-Agent", "llm-panel")
        .call()
        .map_err(|e| format!("Couldn't query Basalt releases: {e}"))?;
    let body = resp.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let v: serde_json::Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let assets = v["assets"].as_array().ok_or("No Basalt release assets found")?;
    let pick = assets
        .iter()
        .find(|a| {
            let n = a["name"].as_str().unwrap_or("");
            n.contains("linux-x64") && n.ends_with(".tar.gz")
        })
        .ok_or("No Linux x64 Basalt release tarball found")?;
    let url = pick["browser_download_url"].as_str().ok_or("Missing Basalt download URL")?;
    let name = pick["name"].as_str().unwrap_or("basalt-linux-x64.tar.gz");
    send_log(tx, ctx, format!("Downloading {name}…"));

    let basalt_dir = root().join("basalt");
    let _ = std::fs::create_dir_all(&basalt_dir);
    let archive = root().join(name);
    let st = Command::new("curl")
        .args(["-fL", "-sS", "-o"])
        .arg(&archive)
        .arg(url)
        .status()
        .map_err(|e| format!("Failed to download Basalt: {e}"))?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    if !st.success() {
        return Err("Failed to download Basalt release archive".into());
    }

    send_log(tx, ctx, "Extracting Basalt…");
    let st = Command::new("tar")
        .args(["-xzf"])
        .arg(&archive)
        .arg("-C")
        .arg(&basalt_dir)
        .args(["--strip-components=1"])
        .status()
        .map_err(|e| format!("tar failed: {e}"))?;
    let _ = std::fs::remove_file(&archive);
    if !st.success() {
        return Err("Failed to extract Basalt archive".into());
    }

    let _ = tx.send(SetupEvent::Progress(0.09, "Syncing Basalt Python environment (uv sync)…".into()));
    ctx.request_repaint();
    send_log(tx, ctx, "Running uv sync --locked…");
    let st = Command::new(uv_bin)
        .args(["sync", "--locked", "--directory"])
        .arg(&basalt_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .status()
        .map_err(|e| format!("Failed to run uv sync: {e}"))?;
    if !st.success() {
        return Err("uv sync failed inside Basalt directory".into());
    }
    send_log(tx, ctx, "Basalt engine installed.");
    Ok(())
}

fn install_cublas13(tx: &Sender<SetupEvent>, cancel: &Arc<AtomicBool>, ctx: &egui::Context) -> Result<(), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build().into();
    let mut resp = agent
        .get("https://pypi.org/pypi/nvidia-cublas/json")
        .header("User-Agent", "llm-panel")
        .call()
        .map_err(|e| format!("Couldn't query PyPI nvidia-cublas: {e}"))?;
    let body = resp.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let v: serde_json::Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let urls = v["urls"].as_array().ok_or("No nvidia-cublas wheels found")?;
    let pick = urls
        .iter()
        .find(|u| {
            let f = u["filename"].as_str().unwrap_or("");
            f.contains("manylinux") && f.contains("x86_64") && f.ends_with(".whl")
        })
        .ok_or("No Linux x86_64 nvidia-cublas wheel found")?;
    let whl_url = pick["url"].as_str().ok_or("Missing wheel URL")?;
    let whl_name = pick["filename"].as_str().unwrap_or("nvidia_cublas.whl");
    send_log(tx, ctx, format!("Downloading {whl_name}…"));

    let lib_dir = root().join("basalt/lib");
    let _ = std::fs::create_dir_all(&lib_dir);
    let tmp_whl = root().join("basalt").join(whl_name);
    let st = Command::new("curl")
        .args(["-fL", "-sS", "-o"])
        .arg(&tmp_whl)
        .arg(whl_url)
        .status()
        .map_err(|e| format!("Failed to download nvidia-cublas wheel: {e}"))?;
    if cancel.load(Ordering::Relaxed) {
        let _ = std::fs::remove_file(&tmp_whl);
        return Err("Cancelled".into());
    }
    if !st.success() {
        let _ = std::fs::remove_file(&tmp_whl);
        return Err("Failed to download CUDA 13 cuBLAS wheel".into());
    }

    send_log(tx, ctx, "Extracting libcublas.so.13 & libcublasLt.so.13…");
    let py = root().join("basalt/.venv/bin/python");
    let python_bin = if py.is_file() { py } else { PathBuf::from("python3") };
    let extract_code = "import sys, zipfile, os, shutil\nwhl, out = sys.argv[1], sys.argv[2]\nwith zipfile.ZipFile(whl) as z:\n    for n in z.namelist():\n        b = os.path.basename(n)\n        if b in ('libcublas.so.13', 'libcublasLt.so.13', 'libnvblas.so.13'):\n            with z.open(n) as src, open(os.path.join(out, b), 'wb') as dst:\n                shutil.copyfileobj(src, dst)\n";
    let st = Command::new(python_bin)
        .args(["-c", extract_code])
        .arg(&tmp_whl)
        .arg(&lib_dir)
        .status()
        .map_err(|e| format!("Failed to extract cuBLAS wheel: {e}"))?;
    let _ = std::fs::remove_file(&tmp_whl);
    if !st.success() || !lib_dir.join("libcublasLt.so.13").is_file() {
        return Err("Failed to extract libcublasLt.so.13 from nvidia-cublas wheel".into());
    }
    send_log(tx, ctx, "CUDA 13 cuBLAS libraries installed into ~/local-llm/basalt/lib.");
    Ok(())
}

fn download_model(
    url: &str,
    dest: &PathBuf,
    tx: &Sender<SetupEvent>,
    cancel: &Arc<AtomicBool>,
    ctx: &egui::Context,
) -> Result<(), String> {
    let mut child = Command::new("curl")
        .args(["-fL", "-C", "-", "-sS", "-o"])
        .arg(dest)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to start curl: {e}"))?;

    let t0 = Instant::now();
    let start_bytes = dest.metadata().map(|m| m.len()).unwrap_or(0);
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Download cancelled (progress is saved and resumable).".into());
        }
        match child.try_wait() {
            Ok(Some(st)) => {
                if st.success() {
                    return Ok(());
                }
                return Err(format!("Model download failed (curl exited with {st})"));
            }
            Ok(None) => {
                let cur = dest.metadata().map(|m| m.len()).unwrap_or(0);
                let frac = (cur as f64 / MODEL_BYTES as f64).clamp(0.0, 0.99) as f32;
                let elapsed = t0.elapsed().as_secs_f64().max(0.5);
                let mbps = (cur.saturating_sub(start_bytes) as f64 / (1024.0 * 1024.0)) / elapsed;
                let detail = format!(
                    "{:.2} / {:.2} GiB  ({:.1} MB/s)",
                    cur as f64 / (1024.0 * 1024.0 * 1024.0),
                    MODEL_BYTES as f64 / (1024.0 * 1024.0 * 1024.0),
                    mbps
                );
                let _ = tx.send(SetupEvent::Progress(0.14 + frac * 0.78, detail));
                ctx.request_repaint();
                std::thread::sleep(Duration::from_millis(400));
            }
            Err(e) => return Err(format!("curl error: {e}")),
        }
    }
}
