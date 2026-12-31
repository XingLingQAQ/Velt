//! Neutral application frame (prototype `src/neutral/Frame.tsx`):
//! sky background + left sidebar (232 / 52 / overlay 256) + bordered sheet
//! (`my-2 mr-2 rounded-xl border-line bg-sheet`) with 48px header.

use crate::painter::{Rect, SidebarIcon, TextAlign};
use crate::themes::neutral::state::ease;
use crate::themes::neutral::tokens::*;
use crate::themes::shared::kit::{self, Icon, NSM, NSM_MED, NSM_SEMI, SMALL, alpha};
use crate::{ActiveTab, UiAction, VeltUi};
use velt_core::i18n;
use velt_state::AppState;

fn page_label(tab: ActiveTab) -> &'static str {
    let en = i18n::is_en();
    match tab {
        ActiveTab::Processes => {
            if en {
                "Processes"
            } else {
                "进程"
            }
        }
        ActiveTab::Performance => {
            if en {
                "Performance"
            } else {
                "性能"
            }
        }
        ActiveTab::Startup => {
            if en {
                "Startup apps"
            } else {
                "启动应用"
            }
        }
        ActiveTab::Users => {
            if en {
                "Users"
            } else {
                "用户"
            }
        }
        ActiveTab::Services => {
            if en {
                "Services"
            } else {
                "服务"
            }
        }
        ActiveTab::Hunter => {
            if en {
                "Ports & usage"
            } else {
                "占用与端口"
            }
        }
        ActiveTab::MemoryCleaner => {
            if en {
                "Memory cleaner"
            } else {
                "内存清理"
            }
        }
        ActiveTab::Settings => {
            if en {
                "Settings"
            } else {
                "设置"
            }
        }
        #[cfg(feature = "plus")]
        ActiveTab::Kernel => {
            if en {
                "Kernel"
            } else {
                "内核"
            }
        }
    }
}

fn page_group(tab: ActiveTab) -> &'static str {
    let en = i18n::is_en();
    match tab {
        ActiveTab::Processes | ActiveTab::Performance => {
            if en {
                "Monitor"
            } else {
                "监控"
            }
        }
        ActiveTab::Startup
        | ActiveTab::Users
        | ActiveTab::Services
        | ActiveTab::Hunter
        | ActiveTab::MemoryCleaner => {
            if en {
                "Manage"
            } else {
                "管理"
            }
        }
        ActiveTab::Settings => {
            if en {
                "App"
            } else {
                "应用"
            }
        }
        #[cfg(feature = "plus")]
        ActiveTab::Kernel => "Velt+",
    }
}

fn nav_icon(tab: ActiveTab) -> SidebarIcon {
    match tab {
        ActiveTab::Processes => SidebarIcon::Processes,
        ActiveTab::Performance => SidebarIcon::Performance,
        ActiveTab::Startup => SidebarIcon::Startup,
        ActiveTab::Users => SidebarIcon::Users,
        ActiveTab::Services => SidebarIcon::Services,
        ActiveTab::Hunter => SidebarIcon::Hunter,
        ActiveTab::MemoryCleaner => SidebarIcon::MemoryCleaner,
        ActiveTab::Settings => SidebarIcon::Settings,
        #[cfg(feature = "plus")]
        ActiveTab::Kernel => SidebarIcon::Kernel,
    }
}

/// Lucide `PanelLeft`: 18×18 rounded rect with a vertical rail at x=7.
fn draw_panel_left(
    p: &crate::painter::Painter,
    r: Rect,
    color: &windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
) {
    p.stroke_rounded_rect(r, 2.0, 1.5, color);
    let x = (r.x + r.w * 7.0 / 18.0).round() + 0.5;
    p.draw_line(x, r.y + 1.0, x, r.y + r.h - 1.0, 1.5, color);
}

impl VeltUi {
    pub(crate) fn paint_neutral_body(&mut self, state: &AppState) {
        self.permission_status_rect = None;
        self.hit_regions.clear();
        self.dbl_regions.clear();
        self.rclick_regions.clear();
        self.context_titles.clear();
        self.col_dividers.clear();
        self.mem_comp_rect = Rect::default();
        self.perf_chart_rect = Rect::default();
        self.cpu_grid = Default::default();
        self.heatmap_cells.clear();
        self.col_menu_anchor = Rect::default();
        self.drawer_edge_x = None;
        self.drawer_panel_rect = Rect::default();
        self.active_ime_pos.set(None);
        self.history_hover_idx = None;
        self.text_input_rects.clear();
        self.clear_text_input_layouts();
        self.pending_icons.clear();
        self.list_scroll.thumb = Rect::default();
        self.list_scroll.content_h = 0.0;
        self.drawer_scroll.viewport = Rect::default();
        self.drawer_scroll.content_h = 0.0;
        self.switch_anim_gen = self.switch_anim_gen.wrapping_add(1);
        self.search_rect = Rect::default();
        self.search_text_rect = Rect::default();
        self.anomaly_hover_text.clear();
        self.metric_stage_rect = Rect::default();

        if self.process_index_rev != state.view_rev {
            self.process_indices.clear();
            if let Some(snap) = &state.latest {
                self.process_indices
                    .extend(snap.processes.iter().enumerate().map(|(i, p)| (p.pid, i)));
            }
            self.process_index_rev = state.view_rev;
        }
        self.prepare_process_items(state);
        let proc_items = std::mem::take(&mut self.cached_proc_items);

        let t = self.theme;
        kit::paint_mica(self);

        let w = self.width;
        let h = self.height;
        let minimal = crate::themes::neutral::state::NeutralState::is_minimal(w);
        if !self.neutral.nav_init {
            self.neutral.nav_w = self.neutral.nav_target_w(w);
            self.neutral.nav_init = true;
        }
        let nav_w = if minimal {
            0.0
        } else {
            self.neutral.nav_w.round()
        };
        let wide = self.neutral.nav_is_wide(w);

        if !minimal && nav_w > 0.5 {
            self.draw_neutral_side(state, Rect::new(0.0, 0.0, nav_w, h), wide);
        }

        let sheet = if minimal {
            Rect::new(0.0, 0.0, w, h)
        } else {
            Rect::new(nav_w, 8.0, (w - nav_w - 8.0).max(1.0), (h - 16.0).max(1.0))
        };
        if minimal {
            self.painter.fill_rect(sheet, &t.surface);
        } else {
            self.painter
                .fill_rounded_rect(sheet, RADIUS_CARD, &t.surface);
            self.painter
                .stroke_rounded_rect(sheet, RADIUS_CARD, 1.0, &t.border);
        }

        let content_r = self.draw_neutral_header(sheet, minimal);

        {
            let clip_r = if minimal {
                content_r
            } else {
                Rect::new(
                    sheet.x + 1.0,
                    content_r.y,
                    (sheet.w - 2.0).max(1.0),
                    (content_r.h - 1.0).max(1.0),
                )
            };
            let _clip = self.painter.push_clip(clip_r);
            let p = self.page_entrance();
            let dy = ((1.0 - p) * 8.0).round();
            let page_r = Rect::new(content_r.x, content_r.y + dy, content_r.w, content_r.h);
            super::pages::draw(self, state, page_r, &proc_items);
            if p < 1.0 {
                self.painter
                    .fill_rect(clip_r, &kit::alpha_mul(t.surface, 1.0 - p));
            }
        }
        let list_sb_covered = self.drawer_panel_rect.w > 0.0
            && self.list_scroll.viewport.w > 0.0
            && self.drawer_panel_rect.x
                <= self.list_scroll.viewport.x + self.list_scroll.viewport.w
            && self.drawer_panel_rect.x + self.drawer_panel_rect.w
                >= self.list_scroll.viewport.x + self.list_scroll.viewport.w - 14.0;
        if !list_sb_covered {
            self.draw_scrollbar();
        }

        // Narrow-window overlay navigation (scrim black/30, 256px sky drawer).
        if minimal && self.neutral.overlay_nav {
            let ov = self.neutral.overlay_anim.clamp(0.0, 1.0);
            let scrim_t = (ov * 1.875).min(1.0);
            self.painter.fill_rect(
                Rect::new(0.0, 0.0, w, h),
                &windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.30 * scrim_t,
                },
            );
            self.push_hit(Rect::new(0.0, 0.0, w, h), UiAction::FluentCloseOverlayNav);
            let dx = -((1.0 - ease(ov)) * 32.0);
            let drawer = Rect::new(dx, 0.0, NAV_OVERLAY_W.min(w), h);
            self.painter.fill_rect(drawer, &t.sky);
            self.painter.draw_line(
                drawer.x + drawer.w - 0.5,
                0.0,
                drawer.x + drawer.w - 0.5,
                h,
                1.0,
                &t.border,
            );
            self.draw_neutral_side(state, drawer, true);
        }

        // Shared overlays (modals, palette, context menu, onboarding).
        if self.modal_progress > 0.01 {
            self.draw_run_modal();
        }
        if self.restart_explorer_modal_open {
            self.draw_restart_explorer_modal();
        }
        if self.col_picker_open {
            self.draw_col_picker_modal();
        }
        if self.delete_confirm.is_some() {
            self.draw_delete_confirm_modal();
        }
        if self.wait_chain_modal.is_some() {
            self.draw_wait_chain_modal();
        }
        if self.palette_open || self.palette_progress > 0.01 {
            self.draw_command_palette(state);
        }
        if self.menu_progress > 0.01 && self.context_menu.open {
            self.draw_context_menu();
        }
        if self.update_popup_visible && !self.onboarding_open {
            self.draw_update_popup();
        }
        if self.onboarding_open {
            self.draw_onboarding_modal();
        }
        crate::toast::draw(self);
        if self.overlay.details.is_some() {
            self.draw_message_details();
        }
        if self.close_modal_open {
            self.draw_close_modal();
        }
        self.draw_extra_focus();

        self.cached_proc_items = proc_items;

        #[cfg(feature = "theme-switcher")]
        self.paint_theme_switch();
    }

    fn draw_neutral_header(&mut self, sheet: Rect, minimal: bool) -> Rect {
        let t = self.theme;
        let w = self.width;
        let bar = Rect::new(sheet.x, sheet.y, sheet.w, TITLEBAR_H);

        // PanelLeft toggle button (32×32, rounded-lg, hover fill-2).
        let btn = Rect::new(bar.x + 10.0, bar.y + 8.0, 32.0, 32.0);
        let btn_hov = kit::hovered(self, btn);
        if btn_hov {
            self.painter
                .fill_rounded_rect(btn, RADIUS_CONTROL, &t.track);
        }
        let btn_col = if btn_hov { t.text_1 } else { t.text_2 };
        draw_panel_left(
            &self.painter,
            Rect::new(btn.x + 8.0, btn.y + 8.0, 16.0, 16.0),
            &btn_col,
        );
        self.push_hit(btn, UiAction::FluentToggleNav);

        // 1×16 divider.
        let div_x = (btn.x + btn.w + 8.0).round() + 0.5;
        self.painter.draw_line(
            div_x,
            bar.y + (bar.h - 16.0) * 0.5,
            div_x,
            bar.y + (bar.h + 16.0) * 0.5,
            1.0,
            &t.border,
        );

        // Right cluster: quick tools, divider, window controls.
        let controls_x = bar.x + bar.w - 132.0;
        let sep_x = (controls_x - 8.0).round() + 0.5;
        self.painter.draw_line(
            sep_x,
            bar.y + (bar.h - 16.0) * 0.5,
            sep_x,
            bar.y + (bar.h + 16.0) * 0.5,
            1.0,
            &t.border,
        );
        let btn = 32.0_f32;
        let gap = 4.0_f32;
        let by = bar.y + 8.0;
        let show_theme = w >= 900.0;
        let show_pin = w >= 860.0;
        let show_spy = w >= 800.0;
        let show_run = w >= 750.0;
        let mut tools_left = controls_x - 16.0;
        if show_theme {
            let r = Rect::new(tools_left - btn, by, btn, btn);
            self.draw_neutral_title_tool(
                r,
                3,
                false,
                UiAction::SetThemeDark(t.mode == crate::themes::ThemeMode::Light),
            );
            tools_left = r.x - gap;
        }
        if show_pin {
            let r = Rect::new(tools_left - btn, by, btn, btn);
            self.draw_neutral_title_tool(r, 2, self.always_on_top, UiAction::ToggleAlwaysOnTop);
            tools_left = r.x - gap;
        }
        if show_spy {
            let r = Rect::new(tools_left - btn, by, btn, btn);
            self.draw_neutral_title_tool(r, 1, self.window_spy_active, UiAction::StartWindowSpy);
            tools_left = r.x - gap;
        }
        if show_run {
            let r = Rect::new(tools_left - btn, by, btn, btn);
            self.draw_neutral_title_tool(r, 0, false, UiAction::OpenRunModal);
            tools_left = r.x - gap;
        }
        let crumb_x = div_x + 1.0 + 8.0 + 4.0;
        let group = page_group(self.active_tab);
        let label = page_label(self.active_tab);
        let gw = self.painter.measure_text_width(group, NSM);
        let slash = "/";
        let sw = self.painter.measure_text_width(slash, NSM);
        let lw = self.painter.measure_text_width(label, NSM);
        let crumb_end = crumb_x + gw + 8.0 + sw + 8.0 + lw + 12.0;
        let palette_label = i18n::strings().ui_accessibility.palette_name;
        let expanded_search = w >= 960.0;
        let shortcut_w = self.painter.measure_text_width("Ctrl+K", SMALL).ceil() + 12.0;
        let search_w = if expanded_search {
            self.painter.measure_text_width(palette_label, NSM).ceil() + shortcut_w + 50.0
        } else {
            34.0
        };
        let centered_sx = (bar.x + (bar.w - search_w) * 0.5).round();
        let max_sx = (tools_left - 12.0 - search_w).max(crumb_x);
        let search_x = if expanded_search && centered_sx >= crumb_end && centered_sx <= max_sx {
            centered_sx
        } else {
            max_sx
        };
        let search_r = Rect::new(search_x, by, search_w, 32.0);

        // Breadcrumb: group / page.
        let crumb_w = (search_r.x - 12.0 - crumb_x).max(0.0);
        let group_w = gw.ceil() + 8.0 + sw.ceil() + 8.0;
        let px = if crumb_w >= group_w + lw.ceil() + 2.0 {
            self.painter.draw_text(
                group,
                Rect::new(crumb_x, bar.y, gw.ceil() + 2.0, bar.h),
                NSM,
                TextAlign::Left,
                &t.text_3,
            );
            self.painter.draw_text(
                slash,
                Rect::new(crumb_x + gw.ceil() + 8.0, bar.y, sw.ceil() + 2.0, bar.h),
                NSM,
                TextAlign::Left,
                &alpha(t.text_3, 0.5),
            );
            crumb_x + group_w
        } else {
            crumb_x
        };
        let pw = (crumb_x + crumb_w - px).max(0.0);
        if pw > 1.0 {
            self.painter.draw_text(
                label,
                Rect::new(px, bar.y, pw, bar.h),
                NSM,
                TextAlign::Left,
                &t.text_1,
            );
        }

        // The command palette is global; editable filters live on their pages.
        let hover = kit::hovered(self, search_r);
        self.painter.fill_rounded_rect(
            search_r,
            RADIUS_CONTROL,
            &if hover { t.control_hover } else { t.subtle },
        );
        self.painter
            .stroke_rounded_rect(search_r, RADIUS_CONTROL, 1.0, &t.border);
        let fg = if hover { t.text_1 } else { t.text_2 };
        kit::draw_icon(
            self,
            Icon::Search,
            Rect::new(search_r.x + 10.0, search_r.y + 9.0, 14.0, 14.0),
            fg,
        );
        if expanded_search {
            let shortcut = Rect::new(
                search_r.x + search_r.w - shortcut_w - 7.0,
                by + 6.0,
                shortcut_w,
                20.0,
            );
            self.painter.fill_rounded_rect(shortcut, 4.0, &t.track);
            self.painter
                .draw_text("Ctrl+K", shortcut, SMALL, TextAlign::Center, &t.text_2);
            self.painter.draw_text(
                palette_label,
                Rect::new(search_r.x + 32.0, by, shortcut.x - search_r.x - 40.0, 32.0),
                NSM,
                TextAlign::Left,
                &fg,
            );
        }
        self.push_hit(search_r, UiAction::OpenPalette);

        // WindowControls: 44px wide each, full header height.
        let actions = [
            UiAction::WinMinimize,
            UiAction::WinMaximize,
            UiAction::WinClose,
        ];
        let icons = [
            Icon::Minus,
            if self.is_maximized {
                Icon::Restore
            } else {
                Icon::Maximize
            },
            Icon::Close,
        ];
        for i in 0..3 {
            let cr = Rect::new(controls_x + i as f32 * 44.0, bar.y, 44.0, bar.h);
            let hov = kit::hovered(self, cr) && !self.any_overlay_open();
            let close = i == 2;
            if hov {
                if close {
                    self.painter.fill_rect(cr, &t.danger);
                } else {
                    self.painter.fill_rect(cr, &t.track);
                }
            }
            let col = if hov && close {
                crate::themes::rgb(0xffffff)
            } else if hov {
                t.text_1
            } else {
                t.text_2
            };
            let isz = if close {
                24.0
            } else if i == 1 {
                22.0
            } else {
                21.0
            };
            kit::draw_icon(
                self,
                icons[i],
                Rect::new(
                    (cr.x + (cr.w - isz) * 0.5).round(),
                    (cr.y + (cr.h - isz) * 0.5).round(),
                    isz,
                    isz,
                ),
                col,
            );
            self.push_hit(cr, actions[i].clone());
        }

        // Bottom border of the header.
        self.painter.draw_line(
            sheet.x + 1.0,
            bar.y + bar.h - 0.5,
            sheet.x + sheet.w - 1.0,
            bar.y + bar.h - 0.5,
            1.0,
            &t.border,
        );

        self.header_rect = if minimal {
            Rect::new(0.0, 0.0, w, TITLEBAR_H)
        } else {
            bar
        };
        let _ = minimal;
        Rect::new(
            sheet.x,
            sheet.y + TITLEBAR_H,
            sheet.w,
            (sheet.h - TITLEBAR_H).max(1.0),
        )
    }

    fn draw_neutral_title_tool(&mut self, r: Rect, kind: u8, active: bool, action: UiAction) {
        let t = self.theme;
        let hov = kit::hovered(self, r);
        if hov || active {
            self.painter.fill_rounded_rect(r, RADIUS_CONTROL, &t.track);
        }
        let col = if active || hov { t.text_1 } else { t.text_2 };
        let ir = Rect::new(r.x + 8.0, r.y + 8.0, 16.0, 16.0);
        match kind {
            0 => kit::draw_icon(self, Icon::Plus, ir, col),
            1 => kit::draw_crosshair_icon(&self.painter, ir, col),
            2 => kit::draw_pin_icon(&self.painter, ir, col, active),
            3 => kit::draw_icon(
                self,
                if t.mode == crate::themes::ThemeMode::Dark {
                    Icon::Sun
                } else {
                    Icon::Moon
                },
                ir,
                col,
            ),
            4 => {
                self.painter
                    .draw_text("Ctrl K", r, SMALL, TextAlign::Center, &col);
            }
            _ => kit::draw_icon(self, Icon::Plus, ir, col),
        }
        self.push_hit(r, action);
    }

    fn draw_neutral_side(&mut self, _state: &AppState, pane: Rect, wide: bool) {
        let t = self.theme;
        let en = i18n::is_en();
        let content = Rect::new(
            pane.x + 8.0,
            pane.y + 8.0,
            (pane.w - 16.0).max(1.0),
            (pane.h - 16.0).max(1.0),
        );

        // Header: original Velt application icon 32×32 + wordmark.
        let tile = Rect::new(content.x + 2.0, content.y + 6.0, 32.0, 32.0);
        self.painter.draw_velt_logo(tile);
        if wide {
            let tx = tile.x + tile.w + 10.0;
            let word = if crate::edition_is_plus() {
                "Velt+"
            } else {
                "Velt"
            };
            self.painter.draw_text(
                word,
                Rect::new(
                    tx,
                    tile.y - 3.0,
                    (content.x + content.w - tx).max(10.0),
                    20.0,
                ),
                NSM_SEMI,
                TextAlign::Left,
                &t.text_1,
            );
            self.painter.draw_text(
                if en {
                    "Task manager"
                } else {
                    "任务管理器"
                },
                Rect::new(
                    tx,
                    tile.y + 15.0,
                    (content.x + content.w - tx).max(10.0),
                    18.0,
                ),
                SMALL,
                TextAlign::Left,
                &t.text_3,
            );
        }

        let mut y = content.y + 44.0 + 8.0;
        let gap = 2.0;
        let group_monitor = [ActiveTab::Processes, ActiveTab::Performance];
        let group_manage = [
            ActiveTab::Startup,
            ActiveTab::Users,
            ActiveTab::Services,
            ActiveTab::Hunter,
            ActiveTab::MemoryCleaner,
        ];
        #[cfg(feature = "plus")]
        let group_plus = [ActiveTab::Kernel];
        #[cfg(not(feature = "plus"))]
        let groups: [(&[ActiveTab], &str, &str); 2] = [
            (&group_monitor, "监控", "Monitor"),
            (&group_manage, "管理", "Manage"),
        ];
        #[cfg(feature = "plus")]
        let groups: [(&[ActiveTab], &str, &str); 3] = [
            (&group_monitor, "监控", "Monitor"),
            (&group_manage, "管理", "Manage"),
            (&group_plus, "Velt+", "Velt+"),
        ];
        let separators = (groups.len() - 1) as f32;
        let (grouped, item_h) = kit::nav_metrics(
            content.y + content.h - y,
            groups.iter().map(|g| g.0.len()).sum(),
            if wide {
                24.0 + separators * 40.0
            } else {
                separators * 25.0
            },
            34.0,
            gap,
        );
        for (gi, (tabs, zh, eng)) in groups.iter().enumerate() {
            if grouped && wide {
                if gi > 0 {
                    y += 16.0;
                }
                self.painter.draw_text(
                    if en { eng } else { zh },
                    Rect::new(content.x + 10.0, y, content.w - 20.0, 20.0),
                    SMALL,
                    TextAlign::Left,
                    &t.text_3,
                );
                y += 24.0;
            } else if grouped && gi > 0 {
                y += 8.0;
                self.painter.draw_line(
                    content.x + 8.0,
                    y + 0.5,
                    content.x + content.w - 8.0,
                    y + 0.5,
                    1.0,
                    &t.border,
                );
                y += 17.0;
            }
            for &tab in tabs.iter() {
                self.draw_neutral_nav_item(tab, Rect::new(content.x, y, content.w, item_h), wide);
                y += item_h + gap;
            }
        }

        // Settings fixed at the bottom.
        let settings_r = Rect::new(content.x, content.y + content.h - item_h, content.w, item_h);
        self.draw_neutral_nav_item(ActiveTab::Settings, settings_r, wide);
    }

    fn draw_neutral_nav_item(&mut self, tab: ActiveTab, r: Rect, wide: bool) {
        let t = self.theme;
        let on = self.active_tab == tab;
        let hov = kit::hovered(self, r);
        let active = on || hov;
        if active {
            self.painter.fill_rounded_rect(r, RADIUS_NAV, &t.track);
        }
        let col = if active { t.text_1 } else { t.text_2 };
        let icon_r = Rect::new(r.x + 10.0, r.y + (r.h - 16.0) * 0.5, 16.0, 16.0);
        kit::draw_icon(self, Icon::Sidebar(nav_icon(tab)), icon_r, col);
        if wide {
            self.painter.draw_text(
                page_label(tab),
                Rect::new(r.x + 36.0, r.y, (r.w - 44.0).max(10.0), r.h),
                if on { NSM_MED } else { NSM },
                TextAlign::Left,
                &col,
            );
        }
        self.push_hit(r, UiAction::SelectTab(tab));
    }
}
