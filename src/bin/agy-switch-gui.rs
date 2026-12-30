#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{self, Align, Color32, CornerRadius, Layout, Margin, RichText, Stroke, Vec2};
use image::imageops::FilterType;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIconBuilder};

const APP_ICON_PNG: &[u8] = include_bytes!("../../assets/users.png");
const APP_VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));
const TRAY_TOOLTIP: &str = concat!("Antigravity Switcher v", env!("CARGO_PKG_VERSION"));

use antigravity_switcher::{AppSettings, ProfileMeta, StatusInfo, SystemAccountManager};

const TRAY_ID_SHOW: &str = "tray_show_window";
const TRAY_ID_NEW_LOGIN: &str = "tray_new_login";
const TRAY_ID_QUIT: &str = "tray_quit";
const TRAY_PROFILE_PREFIX: &str = "tray_profile:";

const SINGLE_INSTANCE_MUTEX: &str = "Local\\AntigravityAccountSwitcherMutex";
const WAKE_EVENT_NAME: &str = "Local\\AntigravityAccountSwitcherWakeEvent";

// Refined neutral dark palette (Linear / Vercel / Raycast inspired)
const BG_CANVAS: Color32 = Color32::from_rgb(14, 15, 18);
const BG_SURFACE: Color32 = Color32::from_rgb(22, 23, 27);
const BG_SURFACE_HOVER: Color32 = Color32::from_rgb(29, 31, 37);
const BG_ELEVATED: Color32 = Color32::from_rgb(28, 30, 36);
const BORDER_SUBTLE: Color32 = Color32::from_rgb(39, 41, 49);
const BORDER_ACTIVE: Color32 = Color32::from_rgb(34, 197, 94);
const TEXT_PRIMARY: Color32 = Color32::from_rgb(244, 244, 246);
const TEXT_SECONDARY: Color32 = Color32::from_rgb(156, 163, 175);
const TEXT_MUTED: Color32 = Color32::from_rgb(107, 114, 128);
const ACCENT_EMERALD: Color32 = Color32::from_rgb(52, 211, 153);
const ACCENT_EMERALD_BG: Color32 = Color32::from_rgb(16, 42, 33);
const ACCENT_AMBER: Color32 = Color32::from_rgb(251, 191, 36);
const ACCENT_AMBER_BG: Color32 = Color32::from_rgb(44, 34, 16);
const ACCENT_RED: Color32 = Color32::from_rgb(248, 113, 113);

enum TrayAction {
    ShowWindow,
    ExternalNotice { text: String, is_error: bool },
    Quit,
}

enum TrayControl {
    RebuildMenu,
    Shutdown,
}

enum ModalState {
    None,
    SaveCurrent {
        name: String,
        email: String,
        notes: String,
        overwrite: bool,
    },
    EditProfile {
        original_id: String,
        name: String,
        email: String,
        notes: String,
    },
    ConfirmDelete {
        id: String,
        name: String,
    },
}

struct Toast {
    text: String,
    is_error: bool,
    created_at: Instant,
}

#[cfg(windows)]
struct SingleInstanceGuard {
    _mutex: windows_sys::Win32::Foundation::HANDLE,
    wake_event: windows_sys::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
unsafe impl Send for SingleInstanceGuard {}

#[cfg(windows)]
fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Ensures only one instance of `agy-switch-gui.exe` runs at a time.
/// If another instance is already running, signals it to show its window and returns `None`.
#[cfg(windows)]
fn acquire_single_instance() -> Option<SingleInstanceGuard> {
    use std::ptr::null;
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::{
        CreateEventW, CreateMutexW, OpenEventW, SetEvent, EVENT_MODIFY_STATE,
    };

    let mutex_name = to_wide_null(SINGLE_INSTANCE_MUTEX);
    let event_name = to_wide_null(WAKE_EVENT_NAME);

    unsafe {
        let mutex = CreateMutexW(null(), 1, mutex_name.as_ptr());
        if mutex.is_null() {
            return None;
        }

        if GetLastError() == ERROR_ALREADY_EXISTS {
            // Grant foreground activation rights to the already-running instance cleanly
            // via the official Win32 API (no synthetic keyboard input hacks).
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                AllowSetForegroundWindow, ASFW_ANY,
            };
            AllowSetForegroundWindow(ASFW_ANY);

            // Wake up the already-running instance and exit cleanly
            let ev = OpenEventW(EVENT_MODIFY_STATE, 0, event_name.as_ptr());
            if !ev.is_null() {
                SetEvent(ev);
                CloseHandle(ev);
            }
            CloseHandle(mutex);
            return None;
        }

        // Auto-reset event (bManualReset = 0, bInitialState = 0)
        let wake_event = CreateEventW(null(), 0, 0, event_name.as_ptr());
        Some(SingleInstanceGuard {
            _mutex: mutex,
            wake_event,
        })
    }
}

#[cfg(windows)]
fn show_main_window_win32() {
    use std::ptr::null;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SetForegroundWindow, ShowWindowAsync, SW_RESTORE, SW_SHOW,
    };

    let title = to_wide_null("Antigravity Switcher");
    unsafe {
        let hwnd = FindWindowW(null(), title.as_ptr());
        if !hwnd.is_null() {
            ShowWindowAsync(hwnd, SW_SHOW);
            ShowWindowAsync(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
    }
}

fn wake_main_window(evt_tx: &Sender<TrayAction>, ctx: &egui::Context) {
    let _ = evt_tx.send(TrayAction::ShowWindow);
    #[cfg(windows)]
    show_main_window_win32();
    // IMPORTANT: Never call `egui::ViewportCommand::Focus` on Windows!
    // `winit 0.30`'s `focus_window()` calls `force_window_active()` which injects
    // `SendInput(VK_LMENU | KEYEVENTF_EXTENDEDKEY)`, corrupting Windows' Alt key state
    // and causing Explorer double-clicks to open File Properties instead of opening files.
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
    ctx.request_repaint();
}

#[cfg(windows)]
fn start_wake_listener(
    wake_event: windows_sys::Win32::Foundation::HANDLE,
    tx: Sender<TrayAction>,
    ctx: egui::Context,
) {
    use windows_sys::Win32::System::Threading::{WaitForSingleObject, INFINITE};

    if wake_event.is_null() {
        return;
    }
    let raw = wake_event as usize;
    thread::spawn(move || {
        let handle = raw as windows_sys::Win32::Foundation::HANDLE;
        loop {
            let wait_res = unsafe { WaitForSingleObject(handle, INFINITE) };
            if wait_res != 0 {
                break;
            }
            wake_main_window(&tx, &ctx);
        }
    });
}

struct SwitcherApp {
    manager: SystemAccountManager,
    profiles: Vec<ProfileMeta>,
    active_profile_id: Option<String>,
    status: Option<StatusInfo>,
    settings: AppSettings,
    modal: ModalState,
    toast: Option<Toast>,
    tray_ctrl_tx: Sender<TrayControl>,
    tray_evt_tx: Sender<TrayAction>,
    tray_rx: Receiver<TrayAction>,
    should_quit: Arc<AtomicBool>,
    is_busy: Arc<AtomicBool>,
    last_auto_refresh: Instant,
    #[cfg(windows)]
    _single_instance: SingleInstanceGuard,
}

impl SwitcherApp {
    fn new(
        cc: &eframe::CreationContext<'_>,
        #[cfg(windows)] single_instance: SingleInstanceGuard,
    ) -> Self {
        configure_theme(&cc.egui_ctx);

        let manager = SystemAccountManager::from_system_env()
            .expect("Gagal menginisialisasi Antigravity Account Switcher");
        let settings = manager.load_settings().unwrap_or_default();
        let should_quit = Arc::new(AtomicBool::new(false));
        let is_busy = Arc::new(AtomicBool::new(false));

        let (tray_evt_tx, tray_evt_rx) = mpsc::channel::<TrayAction>();
        let (tray_ctrl_tx, tray_ctrl_rx) = mpsc::channel::<TrayControl>();

        start_tray_thread(
            tray_evt_tx.clone(),
            tray_ctrl_rx,
            cc.egui_ctx.clone(),
            Arc::clone(&should_quit),
            Arc::clone(&is_busy),
        );
        #[cfg(windows)]
        start_wake_listener(single_instance.wake_event, tray_evt_tx.clone(), cc.egui_ctx.clone());

        let mut app = Self {
            manager,
            profiles: Vec::new(),
            active_profile_id: None,
            status: None,
            settings,
            modal: ModalState::None,
            toast: None,
            tray_ctrl_tx,
            tray_evt_tx,
            tray_rx: tray_evt_rx,
            should_quit,
            is_busy,
            last_auto_refresh: Instant::now(),
            #[cfg(windows)]
            _single_instance: single_instance,
        };

        app.refresh_state();
        app
    }

    fn rebuild_tray_menu(&self) {
        let _ = self.tray_ctrl_tx.send(TrayControl::RebuildMenu);
    }

    fn poll_live_status(&mut self) {
        let prev_active = self.active_profile_id.clone();
        let prev_count = self.profiles.len();
        if let Ok((profiles, active_id)) = self.manager.list_profiles() {
            self.profiles = profiles;
            self.active_profile_id = active_id;
        }
        if let Ok(st) = self.manager.status() {
            self.status = Some(st);
        }
        if self.active_profile_id != prev_active || self.profiles.len() != prev_count {
            self.rebuild_tray_menu();
        }
        self.last_auto_refresh = Instant::now();
    }

    fn refresh_state(&mut self) {
        match self.manager.list_profiles() {
            Ok((profiles, active_id)) => {
                self.profiles = profiles;
                self.active_profile_id = active_id;
            }
            Err(e) => self.set_error(format!("Gagal memuat profil: {e}")),
        }
        match self.manager.status() {
            Ok(st) => self.status = Some(st),
            Err(e) => self.set_error(format!("Gagal membaca status: {e}")),
        }
        if let Ok(settings) = self.manager.load_settings() {
            self.settings = settings;
        }
        self.rebuild_tray_menu();
    }

    fn set_info(&mut self, msg: impl Into<String>) {
        self.toast = Some(Toast {
            text: msg.into(),
            is_error: false,
            created_at: Instant::now(),
        });
    }

    fn set_error(&mut self, msg: impl Into<String>) {
        self.toast = Some(Toast {
            text: msg.into(),
            is_error: true,
            created_at: Instant::now(),
        });
    }

    fn perform_switch(&mut self, profile_id_or_name: &str, ctx: &egui::Context) {
        if self
            .is_busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            self.set_info("Sedang memproses perpindahan akun...");
            return;
        }

        self.set_info("Berpindah akun...");
        let target = profile_id_or_name.to_string();
        let evt_tx = self.tray_evt_tx.clone();
        let ctrl_tx = self.tray_ctrl_tx.clone();
        let busy = Arc::clone(&self.is_busy);
        let ctx = ctx.clone();

        thread::spawn(move || {
            let notice = match SystemAccountManager::from_system_env()
                .and_then(|m| m.switch_to(&target, None))
            {
                Ok(outcome) => {
                    let note = if outcome.relaunched_desktop {
                        " · Desktop dibuka ulang"
                    } else {
                        ""
                    };
                    TrayAction::ExternalNotice {
                        text: format!("Aktif: {}{}", outcome.switched_to.name, note),
                        is_error: false,
                    }
                }
                Err(e) => TrayAction::ExternalNotice {
                    text: e.to_string(),
                    is_error: true,
                },
            };
            busy.store(false, Ordering::SeqCst);
            let _ = ctrl_tx.send(TrayControl::RebuildMenu);
            let _ = evt_tx.send(notice);
            ctx.request_repaint();
        });
    }

    fn perform_new_login(&mut self, ctx: &egui::Context) {
        if self
            .is_busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            self.set_info("Sedang memproses perpindahan akun...");
            return;
        }

        self.set_info("Menyiapkan login akun baru...");
        let evt_tx = self.tray_evt_tx.clone();
        let ctrl_tx = self.tray_ctrl_tx.clone();
        let busy = Arc::clone(&self.is_busy);
        let ctx = ctx.clone();

        thread::spawn(move || {
            let notice = match SystemAccountManager::from_system_env()
                .and_then(|m| m.new_login(None))
            {
                Ok(_) => TrayAction::ExternalNotice {
                    text: "Sesi dibersihkan. Login di Antigravity lalu klik 'Simpan Akun'."
                        .to_string(),
                    is_error: false,
                },
                Err(e) => TrayAction::ExternalNotice {
                    text: e.to_string(),
                    is_error: true,
                },
            };
            busy.store(false, Ordering::SeqCst);
            let _ = ctrl_tx.send(TrayControl::RebuildMenu);
            let _ = evt_tx.send(notice);
            ctx.request_repaint();
        });
    }

    fn request_exit(&mut self, ctx: &egui::Context) {
        self.should_quit.store(true, Ordering::SeqCst);
        let _ = self.tray_ctrl_tx.send(TrayControl::Shutdown);
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn handle_tray_actions(&mut self, ctx: &egui::Context) {
        while let Ok(action) = self.tray_rx.try_recv() {
            match action {
                TrayAction::ShowWindow => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    let level = if self.settings.always_on_top {
                        egui::WindowLevel::AlwaysOnTop
                    } else {
                        egui::WindowLevel::Normal
                    };
                    ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(level));
                    self.refresh_state();
                }
                TrayAction::ExternalNotice { text, is_error } => {
                    if is_error {
                        self.set_error(text);
                    } else {
                        self.set_info(text);
                    }
                    self.refresh_state();
                }
                TrayAction::Quit => {
                    self.request_exit(ctx);
                }
            }
        }
    }
}

impl eframe::App for SwitcherApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_tray_actions(ctx);

        if self.should_quit.load(Ordering::SeqCst) {
            let _ = self.tray_ctrl_tx.send(TrayControl::Shutdown);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        // Auto-hide non-error toast after 4.5s
        if let Some(t) = &self.toast {
            if !t.is_error && t.created_at.elapsed() > Duration::from_millis(4500) {
                self.toast = None;
            }
        }

        // Periodically refresh Desktop running & live session state while visible
        if self.last_auto_refresh.elapsed() >= Duration::from_secs(2) {
            self.poll_live_status();
        }

        // Minimize to tray on X button
        if ctx.input(|i| i.viewport().close_requested())
            && !self.should_quit.load(Ordering::SeqCst)
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }

        ctx.request_repaint_after(Duration::from_millis(500));

        // ── Top Bar ──────────────────────────────────────────────────────────
        egui::TopBottomPanel::top("top_bar")
            .frame(
                egui::Frame::new()
                    .fill(BG_CANVAS)
                    .inner_margin(Margin {
                        left: 20,
                        right: 20,
                        top: 18,
                        bottom: 12,
                    }),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Antigravity")
                                    .size(17.5)
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            egui::Frame::new()
                                .fill(BG_SURFACE)
                                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .corner_radius(CornerRadius::same(4))
                                .inner_margin(Margin::symmetric(5, 1))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(APP_VERSION)
                                            .size(10.0)
                                            .color(TEXT_MUTED),
                                    );
                                });
                        });
                        ui.label(
                            RichText::new("Account Switcher · Desktop & CLI")
                                .size(11.5)
                                .color(TEXT_MUTED),
                        );
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let desktop_running =
                            self.status.as_ref().is_some_and(|s| s.desktop_running);
                        let (dot_col, label_txt) = if desktop_running {
                            (ACCENT_EMERALD, "Desktop aktif")
                        } else {
                            (TEXT_MUTED, "Desktop mati")
                        };

                        egui::Frame::new()
                            .fill(BG_SURFACE)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::symmetric(9, 4))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let (rect, _) = ui.allocate_exact_size(
                                        Vec2::splat(7.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().circle_filled(rect.center(), 3.2, dot_col);
                                    ui.label(
                                        RichText::new(label_txt)
                                            .size(11.0)
                                            .color(TEXT_SECONDARY),
                                    );
                                });
                            });
                    });
                });
            });

        // ── Bottom Action Bar ────────────────────────────────────────────────
        egui::TopBottomPanel::bottom("bottom_bar")
            .frame(
                egui::Frame::new()
                    .fill(BG_CANVAS)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(Margin::symmetric(20, 13)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let busy_now = self.is_busy.load(Ordering::SeqCst);

                    let save_btn = egui::Button::new(
                        RichText::new("+ Simpan Akun")
                            .size(12.5)
                            .strong()
                            .color(BG_CANVAS),
                    )
                    .fill(TEXT_PRIMARY)
                    .corner_radius(CornerRadius::same(7))
                    .min_size(Vec2::new(0.0, 32.0));

                    if ui.add_enabled(!busy_now, save_btn).clicked() {
                        self.modal = ModalState::SaveCurrent {
                            name: String::new(),
                            email: String::new(),
                            notes: String::new(),
                            overwrite: false,
                        };
                    }

                    ui.add_space(6.0);

                    let new_login_btn = egui::Button::new(
                        RichText::new("Login Baru")
                            .size(12.5)
                            .color(TEXT_PRIMARY),
                    )
                    .fill(BG_SURFACE)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(7))
                    .min_size(Vec2::new(0.0, 32.0));

                    if ui
                        .add_enabled(!busy_now, new_login_btn)
                        .on_hover_text("Logout sesi aktif & buka Antigravity untuk login akun baru")
                        .clicked()
                    {
                        self.perform_new_login(ctx);
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.menu_button(
                            RichText::new("⚙").size(15.0).color(TEXT_SECONDARY),
                            |ui| {
                                ui.set_min_width(220.0);
                                let mut always_on_top = self.settings.always_on_top;
                                if ui
                                    .checkbox(&mut always_on_top, "Selalu di depan (Always on Top)")
                                    .changed()
                                {
                                    self.settings.always_on_top = always_on_top;
                                    let level = if always_on_top {
                                        egui::WindowLevel::AlwaysOnTop
                                    } else {
                                        egui::WindowLevel::Normal
                                    };
                                    ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                                        level,
                                    ));
                                    if let Err(e) =
                                        self.manager.update_settings(self.settings.clone())
                                    {
                                        self.set_error(format!("Gagal simpan pengaturan: {e}"));
                                    }
                                }
                                let mut auto_relaunch = self.settings.auto_relaunch_desktop;
                                if ui
                                    .checkbox(&mut auto_relaunch, "Buka ulang Desktop otomatis")
                                    .changed()
                                {
                                    self.settings.auto_relaunch_desktop = auto_relaunch;
                                    if let Err(e) =
                                        self.manager.update_settings(self.settings.clone())
                                    {
                                        self.set_error(format!("Gagal simpan pengaturan: {e}"));
                                    }
                                }
                                ui.separator();
                                if ui.button("Buka Antigravity Desktop").clicked() {
                                    ui.close_menu();
                                    match self.manager.launch_desktop() {
                                        Ok(()) => self.set_info("Membuka Antigravity Desktop..."),
                                        Err(e) => self.set_error(e.to_string()),
                                    }
                                }
                                if ui.button("Keluar Aplikasi").clicked() {
                                    ui.close_menu();
                                    self.request_exit(ctx);
                                }
                                ui.separator();
                                ui.label(
                                    RichText::new(format!("Antigravity Switcher {APP_VERSION}"))
                                        .size(10.5)
                                        .color(TEXT_MUTED),
                                );
                            },
                        );
                    });
                });
            });

        // ── Main Content ─────────────────────────────────────────────────────
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BG_CANVAS)
                    .inner_margin(Margin {
                        left: 20,
                        right: 20,
                        top: 4,
                        bottom: 12,
                    }),
            )
            .show(ctx, |ui| {
                if self.status.as_ref().is_some_and(|s| s.live_session_unsaved) {
                    let mut open_save = false;
                    egui::Frame::new()
                        .fill(ACCENT_AMBER_BG)
                        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(92, 68, 22)))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(12, 9))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new("Sesi aktif belum tersimpan")
                                            .size(12.5)
                                            .strong()
                                            .color(ACCENT_AMBER),
                                    );
                                    ui.label(
                                        RichText::new("Simpan dulu agar bisa berpindah kapan saja.")
                                            .size(11.0)
                                            .color(TEXT_SECONDARY),
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let btn = egui::Button::new(
                                        RichText::new("Simpan")
                                            .size(11.5)
                                            .strong()
                                            .color(BG_CANVAS),
                                    )
                                    .fill(ACCENT_AMBER)
                                    .corner_radius(CornerRadius::same(5));
                                    if ui.add(btn).clicked() {
                                        open_save = true;
                                    }
                                });
                            });
                        });
                    if open_save {
                        self.modal = ModalState::SaveCurrent {
                            name: String::new(),
                            email: String::new(),
                            notes: String::new(),
                            overwrite: false,
                        };
                    }
                    ui.add_space(12.0);
                }

                ui.horizontal(|ui| {
                    ui.label(RichText::new("AKUN").size(10.5).strong().color(TEXT_MUTED));
                    ui.label(
                        RichText::new(format!("· {}", self.profiles.len()))
                            .size(10.5)
                            .color(TEXT_MUTED),
                    );
                });
                ui.add_space(8.0);

                if self.profiles.is_empty() {
                    self.render_empty_state(ui);
                } else {
                    self.render_profile_list(ui, ctx);
                }
            });

        self.render_toast(ctx);
        self.render_modals(ctx);
    }
}

impl SwitcherApp {
    fn render_toast(&mut self, ctx: &egui::Context) {
        let Some(toast) = &self.toast else {
            return;
        };

        let (bg, border, dot_col, text_col) = if toast.is_error {
            (
                Color32::from_rgb(36, 18, 21),
                Color32::from_rgb(127, 29, 29),
                ACCENT_RED,
                Color32::from_rgb(254, 202, 202),
            )
        } else {
            (
                Color32::from_rgb(24, 26, 32),
                Color32::from_rgb(52, 56, 68),
                ACCENT_EMERALD,
                TEXT_PRIMARY,
            )
        };

        let mut dismiss = false;
        egui::Area::new(egui::Id::new("toast_overlay"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_BOTTOM, Vec2::new(0.0, -68.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(bg)
                    .stroke(Stroke::new(1.0_f32, border))
                    .corner_radius(CornerRadius::same(20))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 6],
                        blur: 18,
                        spread: 0,
                        color: Color32::from_black_alpha(140),
                    })
                    .inner_margin(Margin::symmetric(14, 7))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (r, _) =
                                ui.allocate_exact_size(Vec2::splat(7.0), egui::Sense::hover());
                            ui.painter().circle_filled(r.center(), 3.2, dot_col);
                            ui.add_space(2.0);
                            ui.label(RichText::new(&toast.text).size(12.0).color(text_col));
                            ui.add_space(4.0);
                            let close_btn = egui::Button::new(
                                RichText::new("×").size(13.0).color(TEXT_MUTED),
                            )
                            .fill(Color32::TRANSPARENT)
                            .stroke(Stroke::NONE)
                            .min_size(Vec2::splat(18.0));
                            if ui.add(close_btn).clicked() {
                                dismiss = true;
                            }
                        });
                    });
            });

        if dismiss {
            self.toast = None;
        }
    }
    fn render_empty_state(&self, ui: &mut egui::Ui) {
        egui::Frame::new()
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(20, 28))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new("Belum ada akun tersimpan")
                            .size(14.0)
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(
                            "Klik '+ Simpan Akun' di bawah untuk menyimpan sesi Antigravity yang sedang login.",
                        )
                        .size(12.0)
                        .color(TEXT_SECONDARY),
                    );
                });
            });
    }

    fn render_profile_list(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut action_switch: Option<String> = None;
        let mut action_edit: Option<ProfileMeta> = None;
        let mut action_delete: Option<(String, String)> = None;
        let busy_now = self.is_busy.load(Ordering::SeqCst);

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for profile in &self.profiles {
                    let is_active =
                        self.active_profile_id.as_deref() == Some(profile.id.as_str());

                    let card_border = if is_active {
                        Stroke::new(1.0_f32, BORDER_ACTIVE.gamma_multiply(0.55))
                    } else {
                        Stroke::new(1.0_f32, BORDER_SUBTLE)
                    };

                    egui::Frame::new()
                        .fill(BG_SURFACE)
                        .stroke(card_border)
                        .corner_radius(CornerRadius::same(9))
                        .inner_margin(Margin::symmetric(14, 11))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let (avatar_rect, _) = ui.allocate_exact_size(
                                    Vec2::splat(32.0),
                                    egui::Sense::hover(),
                                );
                                let avatar_bg = avatar_color(&profile.name);
                                ui.painter().rect_filled(
                                    avatar_rect,
                                    CornerRadius::same(8),
                                    avatar_bg,
                                );
                                let initial = profile
                                    .name
                                    .chars()
                                    .next()
                                    .map(|c| c.to_uppercase().to_string())
                                    .unwrap_or_else(|| "?".to_string());
                                ui.painter().text(
                                    avatar_rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    initial,
                                    egui::FontId::proportional(13.5),
                                    TEXT_PRIMARY,
                                );

                                ui.add_space(10.0);

                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(&profile.name)
                                                .size(13.5)
                                                .strong()
                                                .color(TEXT_PRIMARY),
                                        );
                                        if let Some(notes) = &profile.notes {
                                            egui::Frame::new()
                                                .fill(BG_ELEVATED)
                                                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                                .corner_radius(CornerRadius::same(4))
                                                .inner_margin(Margin::symmetric(6, 1))
                                                .show(ui, |ui| {
                                                    ui.label(
                                                        RichText::new(notes)
                                                            .size(10.0)
                                                            .color(TEXT_SECONDARY),
                                                    );
                                                });
                                        }
                                    });

                                    let sub = profile
                                        .email
                                        .as_deref()
                                        .unwrap_or("Antigravity Account");
                                    ui.label(RichText::new(sub).size(11.5).color(TEXT_MUTED));
                                });

                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.menu_button(
                                        RichText::new("···")
                                            .size(14.0)
                                            .strong()
                                            .color(TEXT_MUTED),
                                        |ui| {
                                            ui.set_min_width(130.0);
                                            if is_active && ui.button("Buka Ulang").clicked() {
                                                ui.close_menu();
                                                action_switch = Some(profile.id.clone());
                                            }
                                            if ui.button("Edit Profil").clicked() {
                                                ui.close_menu();
                                                action_edit = Some(profile.clone());
                                            }
                                            ui.separator();
                                            if ui
                                                .button(
                                                    RichText::new("Hapus Profil")
                                                        .color(ACCENT_RED),
                                                )
                                                .clicked()
                                            {
                                                ui.close_menu();
                                                action_delete = Some((
                                                    profile.id.clone(),
                                                    profile.name.clone(),
                                                ));
                                            }
                                        },
                                    );

                                    ui.add_space(4.0);

                                    if is_active {
                                        egui::Frame::new()
                                            .fill(ACCENT_EMERALD_BG)
                                            .corner_radius(CornerRadius::same(12))
                                            .inner_margin(Margin::symmetric(9, 4))
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    let (r, _) = ui.allocate_exact_size(
                                                        Vec2::splat(6.0),
                                                        egui::Sense::hover(),
                                                    );
                                                    ui.painter().circle_filled(
                                                        r.center(),
                                                        2.8,
                                                        ACCENT_EMERALD,
                                                    );
                                                    ui.label(
                                                        RichText::new("Aktif")
                                                            .size(11.0)
                                                            .strong()
                                                            .color(ACCENT_EMERALD),
                                                    );
                                                });
                                            });
                                    } else {
                                        let switch_btn = egui::Button::new(
                                            RichText::new(if busy_now { "..." } else { "Switch" })
                                                .size(12.0)
                                                .strong()
                                                .color(TEXT_PRIMARY),
                                        )
                                        .fill(BG_SURFACE_HOVER)
                                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                        .corner_radius(CornerRadius::same(6))
                                        .min_size(Vec2::new(64.0, 28.0));

                                        if ui.add_enabled(!busy_now, switch_btn).clicked() {
                                            action_switch = Some(profile.id.clone());
                                        }
                                    }
                                });
                            });
                        });

                    ui.add_space(7.0);
                }
            });

        if let Some(id) = action_switch {
            self.perform_switch(&id, ctx);
        } else if let Some(p) = action_edit {
            self.modal = ModalState::EditProfile {
                original_id: p.id,
                name: p.name,
                email: p.email.unwrap_or_default(),
                notes: p.notes.unwrap_or_default(),
            };
        } else if let Some((id, name)) = action_delete {
            self.modal = ModalState::ConfirmDelete { id, name };
        }
    }

    fn render_modals(&mut self, ctx: &egui::Context) {
        if matches!(self.modal, ModalState::None) {
            return;
        }

        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("modal_backdrop"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
                ui.painter()
                    .rect_filled(rect, 0.0, Color32::from_black_alpha(150));
            });

        let mut close_modal = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let enter_pressed = ctx.input(|i| i.key_pressed(egui::Key::Enter));
        let mut do_save: Option<(String, String, String, bool)> = None;
        let mut do_edit: Option<(String, String, String, String)> = None;
        let mut do_delete: Option<String> = None;

        let modal_frame = egui::Frame::new()
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::same(20));

        match &mut self.modal {
            ModalState::None => {}
            ModalState::SaveCurrent {
                name,
                email,
                notes,
                overwrite,
            } => {
                egui::Window::new("save_modal")
                    .title_bar(false)
                    .collapsible(false)
                    .resizable(false)
                    .frame(modal_frame)
                    .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                    .show(ctx, |ui| {
                        ui.set_width(310.0);
                        ui.label(
                            RichText::new("Simpan Akun Aktif")
                                .size(15.0)
                                .strong()
                                .color(TEXT_PRIMARY),
                        );
                        ui.label(
                            RichText::new("Menyimpan sesi Antigravity yang sedang login saat ini.")
                                .size(11.5)
                                .color(TEXT_MUTED),
                        );
                        ui.add_space(14.0);

                        labeled_input(ui, "Nama Profil", name, "mis. Personal, Kerja");
                        ui.add_space(10.0);
                        labeled_input(ui, "Email (opsional)", email, "nama@gmail.com");
                        ui.add_space(10.0);
                        labeled_input(ui, "Tag / Paket (opsional)", notes, "Pro, Workspace, Free");
                        ui.add_space(10.0);
                        ui.checkbox(overwrite, "Timpa jika nama profil sudah ada");
                        ui.add_space(16.0);

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let primary = egui::Button::new(
                                RichText::new("Simpan").size(12.5).strong().color(BG_CANVAS),
                            )
                            .fill(TEXT_PRIMARY)
                            .corner_radius(CornerRadius::same(6))
                            .min_size(Vec2::new(76.0, 30.0));
                            if ui.add(primary).clicked() || enter_pressed {
                                do_save =
                                    Some((name.clone(), email.clone(), notes.clone(), *overwrite));
                            }
                            ui.add_space(6.0);
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("Batal").color(TEXT_SECONDARY))
                                        .fill(Color32::TRANSPARENT)
                                        .corner_radius(CornerRadius::same(6))
                                        .min_size(Vec2::new(64.0, 30.0)),
                                )
                                .clicked()
                            {
                                close_modal = true;
                            }
                        });
                    });
            }
            ModalState::EditProfile {
                original_id,
                name,
                email,
                notes,
            } => {
                egui::Window::new("edit_modal")
                    .title_bar(false)
                    .collapsible(false)
                    .resizable(false)
                    .frame(modal_frame)
                    .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                    .show(ctx, |ui| {
                        ui.set_width(310.0);
                        ui.label(
                            RichText::new("Edit Profil")
                                .size(15.0)
                                .strong()
                                .color(TEXT_PRIMARY),
                        );
                        ui.add_space(14.0);

                        labeled_input(ui, "Nama Profil", name, "Nama profil");
                        ui.add_space(10.0);
                        labeled_input(ui, "Email (opsional)", email, "nama@gmail.com");
                        ui.add_space(10.0);
                        labeled_input(ui, "Tag / Paket (opsional)", notes, "Pro, Workspace");
                        ui.add_space(16.0);

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let primary = egui::Button::new(
                                RichText::new("Simpan").size(12.5).strong().color(BG_CANVAS),
                            )
                            .fill(TEXT_PRIMARY)
                            .corner_radius(CornerRadius::same(6))
                            .min_size(Vec2::new(76.0, 30.0));
                            if ui.add(primary).clicked() || enter_pressed {
                                do_edit = Some((
                                    original_id.clone(),
                                    name.clone(),
                                    email.clone(),
                                    notes.clone(),
                                ));
                            }
                            ui.add_space(6.0);
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("Batal").color(TEXT_SECONDARY))
                                        .fill(Color32::TRANSPARENT)
                                        .corner_radius(CornerRadius::same(6))
                                        .min_size(Vec2::new(64.0, 30.0)),
                                )
                                .clicked()
                            {
                                close_modal = true;
                            }
                        });
                    });
            }
            ModalState::ConfirmDelete { id, name } => {
                let id_clone = id.clone();
                let name_clone = name.clone();
                egui::Window::new("delete_modal")
                    .title_bar(false)
                    .collapsible(false)
                    .resizable(false)
                    .frame(modal_frame)
                    .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                    .show(ctx, |ui| {
                        ui.set_width(300.0);
                        ui.label(
                            RichText::new("Hapus Profil?")
                                .size(15.0)
                                .strong()
                                .color(TEXT_PRIMARY),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!(
                                "Profil '{name_clone}' akan dihapus dari vault. Riwayat chat & workspace lokal tetap aman."
                            ))
                            .size(12.0)
                            .color(TEXT_SECONDARY),
                        );
                        ui.add_space(16.0);

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let del_btn = egui::Button::new(
                                RichText::new("Hapus")
                                    .size(12.5)
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .fill(Color32::from_rgb(200, 40, 48))
                            .corner_radius(CornerRadius::same(6))
                            .min_size(Vec2::new(72.0, 30.0));
                            if ui.add(del_btn).clicked() {
                                do_delete = Some(id_clone);
                            }
                            ui.add_space(6.0);
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("Batal").color(TEXT_SECONDARY))
                                        .fill(Color32::TRANSPARENT)
                                        .corner_radius(CornerRadius::same(6))
                                        .min_size(Vec2::new(64.0, 30.0)),
                                )
                                .clicked()
                            {
                                close_modal = true;
                            }
                        });
                    });
            }
        }

        if let Some((name, email, notes, overwrite)) = do_save {
            match self
                .manager
                .save_current(&name, Some(email), Some(notes), overwrite)
            {
                Ok(saved) => {
                    self.set_info(format!("Profil '{}' tersimpan.", saved.name));
                    self.modal = ModalState::None;
                    self.refresh_state();
                }
                Err(e) => self.set_error(e.to_string()),
            }
        } else if let Some((id, name, email, notes)) = do_edit {
            match self
                .manager
                .update_profile_meta(&id, &name, Some(email), Some(notes))
            {
                Ok(updated) => {
                    self.set_info(format!("Profil '{}' diperbarui.", updated.name));
                    self.modal = ModalState::None;
                    self.refresh_state();
                }
                Err(e) => self.set_error(e.to_string()),
            }
        } else if let Some(id) = do_delete {
            match self.manager.remove_profile(&id) {
                Ok(removed) => {
                    self.set_info(format!("Profil '{}' dihapus.", removed.name));
                    self.modal = ModalState::None;
                    self.refresh_state();
                }
                Err(e) => self.set_error(e.to_string()),
            }
        } else if close_modal {
            self.modal = ModalState::None;
        }
    }
}

fn labeled_input(ui: &mut egui::Ui, label: &str, value: &mut String, placeholder: &str) {
    ui.label(RichText::new(label).size(11.5).color(TEXT_SECONDARY));
    ui.add_space(4.0);
    ui.add(
        egui::TextEdit::singleline(value)
            .hint_text(placeholder)
            .desired_width(f32::INFINITY)
            .margin(Margin::symmetric(10, 7)),
    );
}

fn avatar_color(name: &str) -> Color32 {
    const PALETTE: [Color32; 6] = [
        Color32::from_rgb(45, 58, 92),
        Color32::from_rgb(38, 68, 64),
        Color32::from_rgb(68, 48, 86),
        Color32::from_rgb(82, 54, 42),
        Color32::from_rgb(44, 66, 84),
        Color32::from_rgb(62, 62, 74),
    ];
    let hash = name
        .bytes()
        .fold(0usize, |acc, b| acc.wrapping_add(b as usize));
    PALETTE[hash % PALETTE.len()]
}

fn build_tray_menu_from_disk() -> Menu {
    let menu = Menu::new();
    let (profiles, active_id) = SystemAccountManager::from_system_env()
        .and_then(|m| m.list_profiles())
        .unwrap_or_else(|_| (Vec::new(), None));

    if profiles.is_empty() {
        let empty = MenuItem::with_id(
            MenuId::new("tray_empty"),
            "(Belum ada profil tersimpan)",
            false,
            None,
        );
        let _ = menu.append(&empty);
    } else {
        for p in &profiles {
            let checked = active_id.as_deref() == Some(p.id.as_str());
            let label = match &p.email {
                Some(email) => format!("{}  —  {}", p.name, email),
                None => p.name.clone(),
            };
            let item = CheckMenuItem::with_id(
                MenuId::new(format!("{TRAY_PROFILE_PREFIX}{}", p.id)),
                label,
                true,
                checked,
                None,
            );
            let _ = menu.append(&item);
        }
    }

    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&MenuItem::with_id(
        MenuId::new(TRAY_ID_NEW_LOGIN),
        "Login Akun Baru...",
        true,
        None,
    ));
    let _ = menu.append(&MenuItem::with_id(
        MenuId::new(TRAY_ID_SHOW),
        "Buka Jendela",
        true,
        None,
    ));
    let _ = menu.append(&MenuItem::with_id(
        MenuId::new(TRAY_ID_QUIT),
        "Keluar",
        true,
        None,
    ));

    menu
}

#[cfg(windows)]
fn pump_win32_messages() {
    use std::ptr::null_mut;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
    };

    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Runs the System Tray icon on its own dedicated Win32 message-pump thread.
/// This guarantees tray clicks, menu checkmark rebuilds, CLI-sync, and "Keluar" work instantly
/// even while the main `eframe` window is hidden (`Visible(false)`).
fn start_tray_thread(
    evt_tx: Sender<TrayAction>,
    ctrl_rx: Receiver<TrayControl>,
    ctx: egui::Context,
    should_quit: Arc<AtomicBool>,
    is_busy: Arc<AtomicBool>,
) {
    thread::spawn(move || {
        let icon = build_tray_icon();
        let initial_menu = build_tray_menu_from_disk();
        let Ok(tray) = TrayIconBuilder::new()
            .with_menu(Box::new(initial_menu))
            .with_tooltip(TRAY_TOOLTIP)
            .with_icon(icon)
            .build()
        else {
            return;
        };

        let menu_rx = MenuEvent::receiver();
        let profiles_path = antigravity_switcher::storage::resolve_data_dir()
            .ok()
            .map(|d| d.join("profiles.json"));
        let mut last_mtime = profiles_path
            .as_ref()
            .and_then(|p| std::fs::metadata(p).ok())
            .and_then(|m| m.modified().ok());
        let mut last_disk_check = Instant::now();

        loop {
            #[cfg(windows)]
            pump_win32_messages();

            // Sync tray menu automatically if CLI modified profiles.json while window is hidden
            if last_disk_check.elapsed() >= Duration::from_millis(1500) {
                last_disk_check = Instant::now();
                let current_mtime = profiles_path
                    .as_ref()
                    .and_then(|p| std::fs::metadata(p).ok())
                    .and_then(|m| m.modified().ok());
                if current_mtime != last_mtime {
                    last_mtime = current_mtime;
                    tray.set_menu(Some(Box::new(build_tray_menu_from_disk())));
                }
            }

            // Handle GUI -> Tray control signals
            while let Ok(ctrl) = ctrl_rx.try_recv() {
                match ctrl {
                    TrayControl::RebuildMenu => {
                        tray.set_menu(Some(Box::new(build_tray_menu_from_disk())));
                        last_mtime = profiles_path
                            .as_ref()
                            .and_then(|p| std::fs::metadata(p).ok())
                            .and_then(|m| m.modified().ok());
                    }
                    TrayControl::Shutdown => {
                        drop(tray);
                        return;
                    }
                }
            }

            // Handle tray menu item clicks
            while let Ok(event) = menu_rx.try_recv() {
                let id = event.id().0.as_str();
                if id == TRAY_ID_SHOW {
                    wake_main_window(&evt_tx, &ctx);
                } else if id == TRAY_ID_NEW_LOGIN {
                    if is_busy
                        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                        .is_err()
                    {
                        tray.set_menu(Some(Box::new(build_tray_menu_from_disk())));
                        continue;
                    }
                    let notice = match SystemAccountManager::from_system_env()
                        .and_then(|m| m.new_login(None))
                    {
                        Ok(_) => TrayAction::ExternalNotice {
                            text: "Sesi dibersihkan. Login di Antigravity lalu klik 'Simpan Akun'."
                                .to_string(),
                            is_error: false,
                        },
                        Err(e) => TrayAction::ExternalNotice {
                            text: e.to_string(),
                            is_error: true,
                        },
                    };
                    is_busy.store(false, Ordering::SeqCst);
                    tray.set_menu(Some(Box::new(build_tray_menu_from_disk())));
                    last_mtime = profiles_path
                        .as_ref()
                        .and_then(|p| std::fs::metadata(p).ok())
                        .and_then(|m| m.modified().ok());
                    let _ = evt_tx.send(notice);
                    ctx.request_repaint();
                } else if id == TRAY_ID_QUIT {
                    should_quit.store(true, Ordering::SeqCst);
                    drop(tray);
                    let _ = evt_tx.send(TrayAction::Quit);
                    // Exit cleanly without flashing the hidden window
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    ctx.request_repaint();
                    thread::sleep(Duration::from_millis(120));
                    std::process::exit(0);
                } else if let Some(profile_id) = id.strip_prefix(TRAY_PROFILE_PREFIX) {
                    if is_busy
                        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                        .is_err()
                    {
                        tray.set_menu(Some(Box::new(build_tray_menu_from_disk())));
                        continue;
                    }
                    let profile_id = profile_id.to_string();
                    let notice = match SystemAccountManager::from_system_env()
                        .and_then(|m| m.switch_to(&profile_id, None))
                    {
                        Ok(outcome) => {
                            let note = if outcome.relaunched_desktop {
                                " · Desktop dibuka ulang"
                            } else {
                                ""
                            };
                            TrayAction::ExternalNotice {
                                text: format!("Aktif: {}{}", outcome.switched_to.name, note),
                                is_error: false,
                            }
                        }
                        Err(e) => TrayAction::ExternalNotice {
                            text: e.to_string(),
                            is_error: true,
                        },
                    };
                    is_busy.store(false, Ordering::SeqCst);
                    tray.set_menu(Some(Box::new(build_tray_menu_from_disk())));
                    last_mtime = profiles_path
                        .as_ref()
                        .and_then(|p| std::fs::metadata(p).ok())
                        .and_then(|m| m.modified().ok());
                    let _ = evt_tx.send(notice);
                    ctx.request_repaint();
                }
            }

            thread::sleep(Duration::from_millis(25));
        }
    });
}

fn configure_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = BG_SURFACE;
    visuals.panel_fill = BG_CANVAS;
    visuals.extreme_bg_color = BG_CANVAS;
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.widgets.noninteractive.bg_fill = BG_SURFACE;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_SECONDARY);
    visuals.widgets.inactive.bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.hovered.bg_fill = BG_SURFACE_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(68, 72, 84));
    visuals.widgets.active.bg_fill = Color32::from_rgb(44, 47, 56);
    visuals.selection.bg_fill = Color32::from_rgb(49, 76, 134);
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 16,
        spread: 0,
        color: Color32::from_black_alpha(110),
    };
    ctx.set_visuals(visuals);

    ctx.style_mut(|style| {
        style.spacing.item_spacing = Vec2::new(8.0, 6.0);
        style.spacing.button_padding = Vec2::new(10.0, 5.0);
    });
}

fn decode_icon_rgba(size: u32) -> (Vec<u8>, u32, u32) {
    let img = image::load_from_memory(APP_ICON_PNG)
        .expect("Failed to decode embedded assets/users.png");
    let resized = img.resize_exact(size, size, FilterType::Lanczos3).to_rgba8();
    (resized.into_raw(), size, size)
}

fn build_tray_icon() -> Icon {
    let (rgba, width, height) = decode_icon_rgba(32);
    Icon::from_rgba(rgba, width, height).expect("Failed to create tray icon")
}

fn build_window_icon() -> egui::IconData {
    let (rgba, width, height) = decode_icon_rgba(64);
    egui::IconData {
        rgba,
        width,
        height,
    }
}

fn main() -> eframe::Result<()> {
    #[cfg(windows)]
    let Some(single_instance) = acquire_single_instance() else {
        // Existing instance has been woken up; exit silently
        return Ok(());
    };

    let initial_always_on_top = SystemAccountManager::from_system_env()
        .and_then(|m| m.load_settings())
        .map(|s| s.always_on_top)
        .unwrap_or(true);

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([400.0, 520.0])
        .with_min_inner_size([360.0, 420.0])
        .with_icon(build_window_icon())
        .with_title("Antigravity Switcher");
    if initial_always_on_top {
        viewport = viewport.with_always_on_top();
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "Antigravity Switcher",
        options,
        Box::new(move |cc| {
            Ok(Box::new(SwitcherApp::new(
                cc,
                #[cfg(windows)]
                single_instance,
            )))
        }),
    )
}
