//! Native installer window state, message routing, and page flow.
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP, WM_CLOSE};

use crate::config::{
    APP_VERSION, DEFAULT_INSTALL_DIR, normalize_install_dir, validate_install_dir,
};
use crate::ops::{
    InstallOptions, UninstallOptions, detect_installed_dir, is_installed_at, launch_velt,
    run_install, run_uninstall,
};
use crate::painter::{DrawCtx, PALETTE, Rect, TextStyle, rgba};

pub const WORK_TIMER: usize = 0x401;
pub const WIN_W: f32 = 560.0;
pub const WIN_H: f32 = 420.0;
pub const TITLEBAR_H: f32 = 36.0;

pub const WM_APP_PROGRESS: u32 = WM_APP + 10;
pub const WM_APP_WORK_DONE: u32 = WM_APP + 11;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    InstallConfig,
    InstallProgress,
    InstallDone,
    UninstallConfirm,
    UninstallProgress,
    UninstallDone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitId {
    Minimize,
    Close,
    PathBox,
    BrowseBtn,
    CheckDesktop,
    CheckStartMenu,
    CheckAutostart,
    CheckTaskmgr,
    PrimaryBtn,
    SecondaryBtn,
    CheckLaunch,
    CheckDeleteData,
}

#[derive(Default)]
pub struct SharedProgress {
    pub fraction: f32,
    pub status: String,
    pub error: Option<String>,
    finished: bool,
}

pub struct SetupUi {
    pub screen: Screen,
    pub install_dir: String,
    pub path_focused: bool,
    pub desktop_shortcut: bool,
    pub start_menu_shortcut: bool,
    pub autostart: bool,
    pub replace_taskmgr: bool,
    pub launch_after: bool,
    pub delete_user_data: bool,
    pub progress: f32,
    pub status_text: String,
    pub error_text: Option<String>,
    pub hovered: Option<HitId>,
    pub pressed: Option<HitId>,
    pub installed_detected: bool,
    pub shared_progress: Arc<Mutex<SharedProgress>>,
    account: String,
}

impl SetupUi {
    pub fn new(uninstall_mode: bool, cli_dir: Option<String>) -> Self {
        let detected = if cli_dir.is_none() {
            detect_installed_dir()
        } else {
            None
        };
        let install_dir = cli_dir
            .or_else(|| detected.clone())
            .unwrap_or_else(|| DEFAULT_INSTALL_DIR.to_string());
        let installed_detected = is_installed_at(&install_dir);
        Self {
            screen: if uninstall_mode {
                Screen::UninstallConfirm
            } else {
                Screen::InstallConfig
            },
            install_dir,
            path_focused: false,
            desktop_shortcut: true,
            start_menu_shortcut: true,
            autostart: false,
            replace_taskmgr: false,
            launch_after: false,
            delete_user_data: false,
            progress: 0.0,
            status_text: String::new(),
            error_text: None,
            hovered: None,
            pressed: None,
            installed_detected,
            shared_progress: Arc::new(Mutex::new(SharedProgress::default())),
            account: format!(
                "{}\\{}",
                std::env::var("USERDOMAIN").unwrap_or_default(),
                std::env::var("USERNAME")
                    .unwrap_or_else(|_| crate::i18n::strings().ui_current_user_fallback.into())
            ),
        }
    }

    pub fn can_close(&self) -> bool {
        !matches!(
            self.screen,
            Screen::InstallProgress | Screen::UninstallProgress
        )
    }

    pub fn is_uninstall_title(&self) -> bool {
        matches!(
            self.screen,
            Screen::UninstallConfirm | Screen::UninstallProgress | Screen::UninstallDone
        )
    }

    pub fn refresh_installed_flag(&mut self) {
        self.installed_detected = is_installed_at(&self.install_dir);
    }

    pub fn hit_test(&self, x: f32, y: f32) -> Option<HitId> {
        if rect_minimize().contains(x, y) {
            return Some(HitId::Minimize);
        }
        if rect_close().contains(x, y) {
            return Some(HitId::Close);
        }
        match self.screen {
            Screen::InstallConfig => {
                if rect_path_box().contains(x, y) {
                    return Some(HitId::PathBox);
                }
                if rect_browse_btn().contains(x, y) {
                    return Some(HitId::BrowseBtn);
                }
                if rect_check(0).contains(x, y) {
                    return Some(HitId::CheckDesktop);
                }
                if rect_check(1).contains(x, y) {
                    return Some(HitId::CheckStartMenu);
                }
                if rect_check(2).contains(x, y) {
                    return Some(HitId::CheckAutostart);
                }
                if rect_check(3).contains(x, y) {
                    return Some(HitId::CheckTaskmgr);
                }
                if self.installed_detected && rect_footer_left().contains(x, y) {
                    return Some(HitId::SecondaryBtn);
                }
                if validate_install_dir(&self.install_dir).is_ok()
                    && rect_footer_primary().contains(x, y)
                {
                    return Some(HitId::PrimaryBtn);
                }
                None
            }
            Screen::InstallDone => {
                if self.error_text.is_none() && rect_launch_check().contains(x, y) {
                    return Some(HitId::CheckLaunch);
                }
                if rect_footer_primary().contains(x, y) {
                    return Some(HitId::PrimaryBtn);
                }
                None
            }
            Screen::UninstallConfirm => {
                if rect_delete_data_check().contains(x, y) {
                    return Some(HitId::CheckDeleteData);
                }
                if rect_footer_cancel().contains(x, y) {
                    return Some(HitId::SecondaryBtn);
                }
                if rect_footer_primary().contains(x, y) {
                    return Some(HitId::PrimaryBtn);
                }
                None
            }
            Screen::UninstallDone => {
                if rect_footer_primary().contains(x, y) {
                    return Some(HitId::PrimaryBtn);
                }
                None
            }
            Screen::InstallProgress | Screen::UninstallProgress => None,
        }
    }

    pub fn is_interactive_hit(hit: HitId) -> bool {
        !matches!(hit, HitId::PathBox)
    }

    pub fn on_char(&mut self, ch: char) -> bool {
        if self.screen != Screen::InstallConfig || !self.path_focused {
            return false;
        }
        if ch == '\x08' {
            self.install_dir.pop();
            self.refresh_installed_flag();
            return true;
        }
        if !ch.is_control() && !matches!(ch, '<' | '>' | '"' | '|' | '?' | '*') {
            self.install_dir.push(ch);
            self.refresh_installed_flag();
            return true;
        }
        false
    }

    pub fn set_install_dir(&mut self, dir: &str) {
        self.install_dir = normalize_install_dir(dir);
        self.refresh_installed_flag();
    }

    /// Returns whether the caller should open the folder picker after releasing UI borrows.
    pub fn on_click(&mut self, hwnd: HWND, hit: HitId) -> bool {
        self.path_focused = hit == HitId::PathBox;
        match hit {
            HitId::Minimize => {
                // SAFETY: Minimizes the installer window.
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
                        hwnd,
                        windows::Win32::UI::WindowsAndMessaging::SW_MINIMIZE,
                    );
                }
            }
            HitId::Close => {
                // SAFETY: Closes the installer window.
                unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            HitId::PathBox => {}
            HitId::BrowseBtn => return true,
            HitId::CheckDesktop => self.desktop_shortcut = !self.desktop_shortcut,
            HitId::CheckStartMenu => self.start_menu_shortcut = !self.start_menu_shortcut,
            HitId::CheckAutostart => self.autostart = !self.autostart,
            HitId::CheckTaskmgr => self.replace_taskmgr = !self.replace_taskmgr,
            HitId::CheckLaunch => self.launch_after = !self.launch_after,
            HitId::CheckDeleteData => self.delete_user_data = !self.delete_user_data,
            HitId::SecondaryBtn => match self.screen {
                Screen::InstallConfig => {
                    self.screen = Screen::UninstallConfirm;
                }
                Screen::UninstallConfirm => {
                    // SAFETY: Closes the uninstaller window on cancel.
                    unsafe {
                        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
                _ => {}
            },
            HitId::PrimaryBtn => match self.screen {
                Screen::InstallConfig => self.start_install(hwnd),
                Screen::InstallDone => {
                    if self.error_text.is_none()
                        && self.launch_after
                        && let Err(e) = launch_velt(&self.install_dir)
                    {
                        self.error_text = Some(e);
                        return false;
                    }
                    // SAFETY: Closes window upon completion.
                    unsafe {
                        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
                Screen::UninstallConfirm => self.start_uninstall(hwnd),
                Screen::UninstallDone => {
                    // SAFETY: Closes window upon completion.
                    unsafe {
                        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
                _ => {}
            },
        }
        false
    }

    fn start_install(&mut self, hwnd: HWND) {
        if validate_install_dir(&self.install_dir).is_err() {
            return;
        }
        self.install_dir = normalize_install_dir(&self.install_dir);
        let opts = InstallOptions {
            install_dir: self.install_dir.clone(),
            desktop_shortcut: self.desktop_shortcut,
            start_menu_shortcut: self.start_menu_shortcut,
            autostart: self.autostart,
            replace_taskmgr: self.replace_taskmgr,
        };
        self.screen = Screen::InstallProgress;
        self.begin_worker(hwnd, move |progress| run_install(&opts, progress));
    }

    fn start_uninstall(&mut self, hwnd: HWND) {
        let opts = UninstallOptions {
            install_dir: self.install_dir.clone(),
            delete_user_data: self.delete_user_data,
        };
        self.screen = Screen::UninstallProgress;
        self.begin_worker(hwnd, move |progress| run_uninstall(&opts, progress));
    }

    fn begin_worker(
        &mut self,
        hwnd: HWND,
        work: impl FnOnce(&mut dyn FnMut(f32, &str)) -> Result<(), String> + Send + 'static,
    ) {
        use windows::Win32::UI::WindowsAndMessaging::SetTimer;
        let s = crate::i18n::strings();
        self.progress = 0.05;
        self.status_text = s.ui_checking_location_account.into();
        self.error_text = None;
        self.shared_progress = Arc::new(Mutex::new(SharedProgress::default()));
        // SAFETY: the timer belongs to this live UI window and is cancelled
        // by the UI on completion; a lost final PostMessage is not fatal.
        if unsafe { SetTimer(Some(hwnd), WORK_TIMER, 250, None) } == 0 {
            self.worker_failed(s.ui_progress_monitor_failed.into());
            return;
        }
        let shared = Arc::clone(&self.shared_progress);
        let hwnd_raw = hwnd.0 as usize;
        let spawned = std::thread::Builder::new()
            .name("velt-maintenance".into())
            .spawn(move || {
                let post = |msg| {
                    // SAFETY: asynchronous notification only; no pointer is sent.
                    unsafe {
                        let _ =
                            PostMessageW(Some(HWND(hwnd_raw as *mut _)), msg, WPARAM(0), LPARAM(0));
                    }
                };
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    work(&mut |frac, text| {
                        let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
                        guard.fraction = frac;
                        guard.status = text.into();
                        drop(guard);
                        post(WM_APP_PROGRESS);
                    })
                }))
                .unwrap_or_else(|_| Err(crate::i18n::strings().ui_worker_aborted.into()));
                let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
                guard.error = result.err();
                guard.finished = true;
                drop(guard);
                post(WM_APP_WORK_DONE);
            });
        if let Err(e) = spawned {
            self.worker_failed(format!(
                "{}{e}",
                crate::i18n::strings().ui_worker_spawn_failed_prefix
            ));
        }
    }

    fn worker_failed(&mut self, message: String) {
        let mut guard = self
            .shared_progress
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard.finished = true;
        guard.error = Some(message);
        drop(guard);
        self.finish_work();
    }

    pub fn sync_progress(&mut self) {
        if self.can_close() {
            return;
        }
        {
            let guard = self
                .shared_progress
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            self.progress = guard.fraction;
            if !guard.status.is_empty() {
                self.status_text = guard.status.clone();
            }
        }
        self.finish_work();
    }

    pub fn finish_work(&mut self) {
        if self.can_close() {
            return;
        }
        let mut guard = self
            .shared_progress
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if !guard.finished && guard.error.is_none() {
            return;
        }
        self.error_text = guard.error.take();
        if self.error_text.is_none() {
            self.progress = 1.0;
        }
        self.screen = if self.screen == Screen::InstallProgress {
            Screen::InstallDone
        } else {
            Screen::UninstallDone
        };
    }

    pub fn render(&self, ctx: &DrawCtx<'_>) {
        ctx.clear(PALETTE.bg);
        self.draw_titlebar(ctx);

        let s = crate::i18n::strings();
        match self.screen {
            Screen::InstallConfig => self.draw_install_config(ctx),
            Screen::InstallProgress => self.draw_progress(ctx, s.ui_installing_heading),
            Screen::InstallDone => self.draw_install_done(ctx),
            Screen::UninstallConfirm => self.draw_uninstall_confirm(ctx),
            Screen::UninstallProgress => self.draw_progress(ctx, s.ui_uninstalling_heading),
            Screen::UninstallDone => self.draw_uninstall_done(ctx),
        }

        // Subtle outer frame border for crisp edges on light wallpapers.
        ctx.stroke_round_rect(
            Rect::new(0.5, 0.5, WIN_W - 1.0, WIN_H - 1.0),
            8.0,
            1.0,
            PALETTE.border,
        );
    }

    fn draw_titlebar(&self, ctx: &DrawCtx<'_>) {
        let s = crate::i18n::strings();
        ctx.draw_velt_logo(Rect::new(16.0, 10.0, 16.0, 16.0));
        let title = if self.is_uninstall_title() {
            format!("{}{APP_VERSION}", s.ui_titlebar_uninstall_prefix)
        } else {
            format!("{}{APP_VERSION}", s.ui_titlebar_install_prefix)
        };
        ctx.draw_text(
            &title,
            Rect::new(40.0, 0.0, 320.0, TITLEBAR_H),
            TextStyle::TitleBar,
            PALETTE.text_2,
        );

        let min_r = rect_minimize();
        if self.pressed == Some(HitId::Minimize) {
            ctx.fill_rect(min_r, PALETTE.secondary_pressed);
        } else if self.hovered == Some(HitId::Minimize) {
            ctx.fill_rect(min_r, PALETTE.secondary_bg);
        }
        ctx.draw_line(
            min_r.x + 15.0,
            min_r.y + 18.0,
            min_r.x + 25.0,
            min_r.y + 18.0,
            1.2,
            PALETTE.text_2,
        );

        let close_r = rect_close();
        let close_hot = self.hovered == Some(HitId::Close) || self.pressed == Some(HitId::Close);
        if self.pressed == Some(HitId::Close) {
            ctx.fill_rect(close_r, PALETTE.danger_hover);
        } else if self.hovered == Some(HitId::Close) {
            ctx.fill_rect(close_r, PALETTE.danger);
        }
        let x_color = if close_hot {
            PALETTE.white
        } else {
            PALETTE.text_2
        };
        ctx.draw_line(
            close_r.x + 15.5,
            close_r.y + 13.5,
            close_r.x + 24.5,
            close_r.y + 22.5,
            1.25,
            x_color,
        );
        ctx.draw_line(
            close_r.x + 24.5,
            close_r.y + 13.5,
            close_r.x + 15.5,
            close_r.y + 22.5,
            1.25,
            x_color,
        );

        ctx.draw_line(0.0, TITLEBAR_H, WIN_W, TITLEBAR_H, 1.0, PALETTE.border);
    }

    fn draw_brand_header(&self, ctx: &DrawCtx<'_>, title: &str, subtitle: &str) {
        ctx.draw_velt_logo(Rect::new(28.0, 56.0, 42.0, 42.0));
        ctx.draw_text(
            title,
            Rect::new(84.0, 54.0, 448.0, 26.0),
            TextStyle::Heading,
            PALETTE.text_1,
        );
        ctx.draw_text(
            subtitle,
            Rect::new(84.0, 81.0, 448.0, 18.0),
            TextStyle::Small,
            PALETTE.text_2,
        );
    }

    fn draw_install_config(&self, ctx: &DrawCtx<'_>) {
        let s = crate::i18n::strings();
        self.draw_brand_header(
            ctx,
            &format!("Velt v{APP_VERSION}"),
            &format!(
                "{}{}{}",
                s.ui_machine_install_prefix, self.account, s.ui_machine_install_suffix
            ),
        );

        ctx.draw_text(
            s.ui_install_location,
            Rect::new(28.0, 118.0, 160.0, 18.0),
            TextStyle::BodyMedium,
            PALETTE.text_1,
        );

        let path_r = rect_path_box();
        ctx.fill_round_rect(path_r, 6.0, PALETTE.input_bg);
        let path_border = if self.path_focused {
            PALETTE.accent
        } else if self.hovered == Some(HitId::PathBox) {
            PALETTE.border_strong
        } else {
            PALETTE.border
        };
        ctx.stroke_round_rect(
            path_r,
            6.0,
            if self.path_focused { 1.5 } else { 1.0 },
            path_border,
        );
        ctx.draw_text(
            &self.install_dir,
            Rect::new(path_r.x + 12.0, path_r.y, path_r.w - 24.0, path_r.h),
            TextStyle::Body,
            PALETTE.text_1,
        );

        self.draw_secondary_button(ctx, rect_browse_btn(), HitId::BrowseBtn, s.ui_browse);

        let card_r = Rect::new(28.0, 192.0, 504.0, 134.0);
        ctx.fill_round_rect(card_r, 10.0, PALETTE.card);
        ctx.stroke_round_rect(card_r, 10.0, 1.0, PALETTE.border);
        ctx.draw_text(
            s.ui_install_options,
            Rect::new(44.0, 204.0, 160.0, 18.0),
            TextStyle::Small,
            PALETTE.text_3,
        );

        self.draw_checkbox(
            ctx,
            rect_check(0),
            HitId::CheckDesktop,
            self.desktop_shortcut,
            s.ui_opt_desktop,
        );
        self.draw_checkbox(
            ctx,
            rect_check(1),
            HitId::CheckStartMenu,
            self.start_menu_shortcut,
            s.ui_opt_start_menu_full,
        );
        self.draw_checkbox(
            ctx,
            rect_check(2),
            HitId::CheckAutostart,
            self.autostart,
            if self.installed_detected {
                s.ui_opt_autostart_existing
            } else {
                s.ui_opt_autostart_fresh
            },
        );
        self.draw_checkbox(
            ctx,
            rect_check(3),
            HitId::CheckTaskmgr,
            self.replace_taskmgr,
            s.ui_opt_replace_taskmgr,
        );

        if validate_install_dir(&self.install_dir).is_err() {
            ctx.draw_text(
                s.ui_invalid_dir_hint,
                Rect::new(28.0, 354.0, 504.0, 38.0),
                TextStyle::Small,
                PALETTE.danger,
            );
            return;
        }
        if self.installed_detected {
            self.draw_secondary_button(
                ctx,
                rect_footer_left(),
                HitId::SecondaryBtn,
                s.ui_btn_uninstall,
            );
            self.draw_primary_button(
                ctx,
                rect_footer_primary(),
                HitId::PrimaryBtn,
                s.ui_btn_overwrite_update,
                false,
            );
        } else {
            self.draw_primary_button(
                ctx,
                rect_footer_primary(),
                HitId::PrimaryBtn,
                s.ui_btn_install_now,
                false,
            );
        }
    }

    fn draw_progress(&self, ctx: &DrawCtx<'_>, title: &str) {
        self.draw_brand_header(
            ctx,
            &format!("Velt v{APP_VERSION}"),
            crate::i18n::strings().ui_tagline,
        );

        let card_r = Rect::new(28.0, 134.0, 504.0, 152.0);
        ctx.fill_round_rect(card_r, 10.0, PALETTE.card);
        ctx.stroke_round_rect(card_r, 10.0, 1.0, PALETTE.border);

        ctx.draw_text(
            title,
            Rect::new(52.0, 156.0, 456.0, 24.0),
            TextStyle::BodyMedium,
            PALETTE.text_1,
        );
        ctx.draw_text(
            &self.status_text,
            Rect::new(52.0, 186.0, 456.0, 20.0),
            TextStyle::Small,
            PALETTE.text_2,
        );

        let track = Rect::new(52.0, 224.0, 456.0, 8.0);
        ctx.fill_round_rect(track, 4.0, PALETTE.secondary_bg);
        let fill_w = (track.w * self.progress.clamp(0.0, 1.0)).max(8.0);
        ctx.fill_round_rect(
            Rect::new(track.x, track.y, fill_w, track.h),
            4.0,
            PALETTE.accent,
        );

        let pct = format!(
            "{}%",
            (self.progress.clamp(0.0, 1.0) * 100.0).round() as u32
        );
        ctx.draw_text(
            &pct,
            Rect::new(52.0, 242.0, 120.0, 18.0),
            TextStyle::Small,
            PALETTE.text_3,
        );
    }

    fn draw_install_done(&self, ctx: &DrawCtx<'_>) {
        let card_r = Rect::new(28.0, 76.0, 504.0, 210.0);
        ctx.fill_round_rect(card_r, 10.0, PALETTE.card);
        ctx.stroke_round_rect(card_r, 10.0, 1.0, PALETTE.border);

        if let Some(err) = &self.error_text {
            let badge = Rect::new(52.0, 106.0, 36.0, 36.0);
            ctx.fill_round_rect(badge, 18.0, rgba(0xDC2626, 0.12));
            ctx.draw_line(
                badge.x + 12.0,
                badge.y + 12.0,
                badge.x + 24.0,
                badge.y + 24.0,
                2.0,
                PALETTE.danger,
            );
            ctx.draw_line(
                badge.x + 24.0,
                badge.y + 12.0,
                badge.x + 12.0,
                badge.y + 24.0,
                2.0,
                PALETTE.danger,
            );
            ctx.draw_text(
                crate::i18n::strings().ui_install_needs_confirm,
                Rect::new(102.0, 104.0, 404.0, 26.0),
                TextStyle::Heading,
                PALETTE.text_1,
            );
            ctx.draw_text(
                err,
                Rect::new(102.0, 136.0, 404.0, 72.0),
                TextStyle::Small,
                PALETTE.danger,
            );
        } else {
            let s = crate::i18n::strings();
            let badge = Rect::new(52.0, 106.0, 36.0, 36.0);
            ctx.fill_round_rect(badge, 18.0, rgba(0x16A34A, 0.12));
            ctx.draw_checkmark(badge, 2.2, PALETTE.success);
            ctx.draw_text(
                s.ui_install_complete,
                Rect::new(102.0, 104.0, 404.0, 26.0),
                TextStyle::Heading,
                PALETTE.text_1,
            );
            let sub = format!(
                "Velt v{APP_VERSION}{}{}",
                s.ui_installed_to_mid, self.install_dir
            );
            ctx.draw_text(
                &sub,
                Rect::new(102.0, 136.0, 404.0, 44.0),
                TextStyle::Small,
                PALETTE.text_2,
            );
            self.draw_checkbox(
                ctx,
                rect_launch_check(),
                HitId::CheckLaunch,
                self.launch_after,
                s.ui_launch_now,
            );
        }

        self.draw_primary_button(
            ctx,
            rect_footer_primary(),
            HitId::PrimaryBtn,
            crate::i18n::strings().ui_btn_done,
            false,
        );
    }

    fn draw_uninstall_confirm(&self, ctx: &DrawCtx<'_>) {
        let s = crate::i18n::strings();
        self.draw_brand_header(
            ctx,
            &format!("{}{APP_VERSION}", s.ui_uninstall_heading_prefix),
            &format!("{}{}", s.ui_install_dir_prefix, self.install_dir),
        );

        let card_r = Rect::new(28.0, 132.0, 504.0, 136.0);
        ctx.fill_round_rect(card_r, 10.0, PALETTE.card);
        ctx.stroke_round_rect(card_r, 10.0, 1.0, PALETTE.border);
        ctx.draw_text(
            &format!(
                "{}{}{}",
                s.ui_uninstall_scope_prefix, self.account, s.ui_uninstall_scope_suffix
            ),
            Rect::new(48.0, 150.0, 464.0, 42.0),
            TextStyle::Small,
            PALETTE.text_2,
        );
        self.draw_checkbox(
            ctx,
            rect_delete_data_check(),
            HitId::CheckDeleteData,
            self.delete_user_data,
            s.ui_clean_user_data,
        );

        self.draw_secondary_button(
            ctx,
            rect_footer_cancel(),
            HitId::SecondaryBtn,
            s.ui_btn_cancel,
        );
        self.draw_primary_button(
            ctx,
            rect_footer_primary(),
            HitId::PrimaryBtn,
            s.ui_btn_start_uninstall,
            true,
        );
    }

    fn draw_uninstall_done(&self, ctx: &DrawCtx<'_>) {
        let s = crate::i18n::strings();
        let card_r = Rect::new(28.0, 76.0, 504.0, 180.0);
        ctx.fill_round_rect(card_r, 10.0, PALETTE.card);
        ctx.stroke_round_rect(card_r, 10.0, 1.0, PALETTE.border);

        if let Some(err) = &self.error_text {
            ctx.draw_text(
                s.ui_uninstall_needs_confirm,
                Rect::new(52.0, 104.0, 456.0, 26.0),
                TextStyle::Heading,
                PALETTE.text_1,
            );
            ctx.draw_text(
                err,
                Rect::new(52.0, 140.0, 456.0, 72.0),
                TextStyle::Small,
                PALETTE.danger,
            );
        } else {
            let badge = Rect::new(52.0, 106.0, 36.0, 36.0);
            ctx.fill_round_rect(badge, 18.0, rgba(0x16A34A, 0.12));
            ctx.draw_checkmark(badge, 2.2, PALETTE.success);
            ctx.draw_text(
                s.ui_uninstall_complete,
                Rect::new(102.0, 104.0, 404.0, 26.0),
                TextStyle::Heading,
                PALETTE.text_1,
            );
            ctx.draw_text(
                s.ui_uninstall_done_desc,
                Rect::new(102.0, 138.0, 404.0, 42.0),
                TextStyle::Small,
                PALETTE.text_2,
            );
        }

        self.draw_primary_button(
            ctx,
            rect_footer_primary(),
            HitId::PrimaryBtn,
            s.ui_btn_done,
            false,
        );
    }

    fn draw_checkbox(&self, ctx: &DrawCtx<'_>, rect: Rect, id: HitId, checked: bool, label: &str) {
        let box_r = Rect::new(rect.x, rect.y + (rect.h - 16.0) * 0.5, 16.0, 16.0);
        let hovered = self.hovered == Some(id);
        if checked {
            ctx.fill_round_rect(box_r, 4.0, PALETTE.accent);
            ctx.draw_checkmark(box_r, 1.8, PALETTE.white);
        } else {
            ctx.fill_round_rect(box_r, 4.0, PALETTE.input_bg);
            ctx.stroke_round_rect(
                box_r,
                4.0,
                1.2,
                if hovered {
                    PALETTE.accent
                } else {
                    PALETTE.border_strong
                },
            );
        }
        ctx.draw_text(
            label,
            Rect::new(rect.x + 24.0, rect.y, rect.w - 24.0, rect.h),
            TextStyle::Body,
            PALETTE.text_1,
        );
    }

    fn draw_primary_button(
        &self,
        ctx: &DrawCtx<'_>,
        rect: Rect,
        id: HitId,
        label: &str,
        danger: bool,
    ) {
        let bg = if danger {
            if self.pressed == Some(id) || self.hovered == Some(id) {
                PALETTE.danger_hover
            } else {
                PALETTE.danger
            }
        } else if self.pressed == Some(id) {
            PALETTE.accent_pressed
        } else if self.hovered == Some(id) {
            PALETTE.accent_hover
        } else {
            PALETTE.accent
        };
        ctx.fill_round_rect(rect, 7.0, bg);
        ctx.draw_text(label, rect, TextStyle::Button, PALETTE.white);
    }

    fn draw_secondary_button(&self, ctx: &DrawCtx<'_>, rect: Rect, id: HitId, label: &str) {
        let bg = if self.pressed == Some(id) {
            PALETTE.secondary_pressed
        } else if self.hovered == Some(id) {
            PALETTE.secondary_hover
        } else {
            PALETTE.secondary_bg
        };
        ctx.fill_round_rect(rect, 7.0, bg);
        ctx.stroke_round_rect(rect, 7.0, 1.0, PALETTE.border);
        ctx.draw_text(label, rect, TextStyle::Button, PALETTE.text_1);
    }
}

fn rect_minimize() -> Rect {
    Rect::new(WIN_W - 80.0, 0.0, 40.0, TITLEBAR_H)
}

fn rect_close() -> Rect {
    Rect::new(WIN_W - 40.0, 0.0, 40.0, TITLEBAR_H)
}

fn rect_path_box() -> Rect {
    Rect::new(28.0, 142.0, 412.0, 34.0)
}

fn rect_browse_btn() -> Rect {
    Rect::new(448.0, 142.0, 84.0, 34.0)
}

fn rect_check(idx: usize) -> Rect {
    let col = (idx % 2) as f32;
    let row = (idx / 2) as f32;
    Rect::new(44.0 + col * 240.0, 232.0 + row * 40.0, 220.0, 30.0)
}

fn rect_launch_check() -> Rect {
    Rect::new(102.0, 204.0, 200.0, 32.0)
}

fn rect_delete_data_check() -> Rect {
    Rect::new(48.0, 208.0, 440.0, 32.0)
}

fn rect_footer_left() -> Rect {
    Rect::new(28.0, 354.0, 92.0, 38.0)
}

fn rect_footer_cancel() -> Rect {
    Rect::new(298.0, 354.0, 100.0, 38.0)
}

fn rect_footer_primary() -> Rect {
    Rect::new(412.0, 354.0, 120.0, 38.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_is_blocked_until_install_or_uninstall_completes() {
        let mut ui = SetupUi::new(false, Some(r"C:\Velt".into()));
        for screen in [
            Screen::InstallConfig,
            Screen::UninstallConfirm,
            Screen::InstallDone,
            Screen::UninstallDone,
        ] {
            ui.screen = screen;
            assert!(ui.can_close());
        }
        for screen in [Screen::InstallProgress, Screen::UninstallProgress] {
            ui.screen = screen;
            assert!(!ui.can_close());
            ui.shared_progress.lock().unwrap().error = Some("test failure".into());
            ui.finish_work();
            assert!(ui.can_close());
            assert!(ui.error_text.is_some());
        }
    }

    #[test]
    fn late_or_lost_completion_never_reopens_work_or_clears_errors() {
        let mut ui = SetupUi::new(false, Some(String::new()));
        assert!(ui.hit_test(450.0, 370.0).is_none());
        ui.screen = Screen::InstallProgress;
        ui.finish_work();
        assert!(!ui.can_close());
        {
            let mut guard = ui.shared_progress.lock().unwrap();
            guard.finished = true;
            guard.error = Some("injected".into());
        }
        ui.sync_progress();
        assert!(ui.can_close());
        ui.finish_work();
        assert_eq!(ui.error_text.as_deref(), Some("injected"));
        ui.screen = Screen::UninstallProgress;
        ui.worker_failed("spawn".into());
        assert!(ui.can_close());
        assert_eq!(ui.error_text.as_deref(), Some("spawn"));
    }

    #[test]
    fn browse_click_requests_a_dialog_without_entering_a_modal_loop() {
        let ui = std::cell::RefCell::new(SetupUi::new(false, Some(r"C:\Velt".into())));
        let browse = ui.borrow_mut().on_click(HWND::default(), HitId::BrowseBtn);
        assert!(browse);
        let mut reentrant_paint = ui.try_borrow_mut().unwrap();
        assert_eq!(reentrant_paint.install_dir, r"C:\Velt");
        reentrant_paint.set_install_dir(r"D:\Velt");
        assert_eq!(reentrant_paint.install_dir, r"D:\Velt");
    }
}
