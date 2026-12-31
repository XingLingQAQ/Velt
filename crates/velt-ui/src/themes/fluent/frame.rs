//! Fluent / WinUI 3 application frame: Mica backdrop, 48px title bar,
//! left navigation pane (248 / 48 / 256px overlay), layered page surface,
//! and shared overlay styling.

use crate::painter::{Rect, SidebarIcon, TextAlign};
use crate::themes::ThemeMode;
use crate::themes::shared::kit::{self, BASE, Icon, SMALL};
use crate::themes::shared::pages;
use crate::themes::shared::tokens::*;
use crate::{ActiveTab, FocusedInput, UiAction, VeltUi};
use velt_core::i18n;
use velt_state::AppState;

impl VeltUi {
    pub(crate) fn paint_fluent_body(&mut self, state: &AppState) {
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

        self.header_rect = Rect::new(0.0, 0.0, self.width, TITLEBAR_H);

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

        kit::paint_mica(self);

        let w = self.width;
        let h = self.height;
        let minimal = w < NAV_MINIMAL_W;
        let nav_target = self.fluent.nav_target_w(w);
        if !self.fluent.nav_init {
            self.fluent.nav_w = nav_target;
            self.fluent.nav_init = true;
        }
        let nav_w = if minimal {
            0.0
        } else {
            self.fluent.nav_w.round()
        };
        let wide = self.fluent.nav_is_wide(w);

        // Left navigation pane (behind the layered page surface).
        if !minimal && nav_w > 0.5 {
            let pane = Rect::new(0.0, TITLEBAR_H, nav_w, (h - TITLEBAR_H).max(1.0));
            self.draw_fluent_nav(pane, wide, false);
        }

        // Main layered surface: `--layer`, 1px top/left line, 8px top-left radius.
        let t = self.theme;
        let main_r = Rect::new(
            nav_w,
            TITLEBAR_H,
            (w - nav_w).max(1.0),
            (h - TITLEBAR_H).max(1.0),
        );
        if minimal {
            self.painter.fill_rect(main_r, &t.layer);
        } else {
            let layer = Rect::new(main_r.x, main_r.y, main_r.w + 12.0, main_r.h + 12.0);
            self.painter.fill_rounded_rect(layer, 8.0, &t.layer);
            self.painter.stroke_rounded_rect(layer, 8.0, 1.0, &t.border);
        }

        self.draw_fluent_titlebar(state, nav_w, wide);

        // Fade the composed page against its own surface, without a render target per frame.
        {
            let _clip = self.painter.push_clip(main_r);
            let p = self.page_entrance();
            let dy = ((1.0 - p) * 20.0).round();
            let page_r = Rect::new(main_r.x, main_r.y + dy, main_r.w, main_r.h);
            pages::draw(self, state, page_r, &proc_items);
            if p < 1.0 {
                self.painter
                    .fill_rect(main_r, &kit::alpha_mul(t.layer, 1.0 - p));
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

        // Narrow-window overlay navigation pane.
        if minimal && self.fluent.overlay_nav {
            let scrim = Rect::new(0.0, TITLEBAR_H, w, (h - TITLEBAR_H).max(0.0));
            self.push_hit(scrim, UiAction::FluentCloseOverlayNav);
            let drawer = Rect::new(
                0.0,
                TITLEBAR_H,
                NAV_OVERLAY_W.min(w),
                (h - TITLEBAR_H).max(1.0),
            );
            self.painter.draw_shadow_rounded_rect(drawer, 8.0, 0.8);
            self.painter.fill_rounded_rect(drawer, 8.0, &t.raised);
            self.painter
                .stroke_rounded_rect(drawer, 8.0, 1.0, &t.border);
            self.painter
                .fill_rect(Rect::new(drawer.x, drawer.y, 12.0, drawer.h), &t.raised);
            self.draw_fluent_nav(drawer, true, true);
        }

        // Shared overlays (command palette, context menu, modals, onboarding).
        if self.active_tab == ActiveTab::Processes
            && self.col_menu_open
            && self.col_menu_anchor.w > 0.0
        {
            self.draw_col_menu(state);
        }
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

    pub(crate) fn draw_fluent_mark(&mut self, _state: &AppState, x: f32, cy: f32, size: f32) {
        // Original Velt application icon (assets/velt-icon.svg), shared by every theme.
        self.painter
            .draw_velt_logo(Rect::new(x, cy - size * 0.5, size, size));
    }

    fn draw_fluent_titlebar(&mut self, state: &AppState, nav_w: f32, wide: bool) {
        let t = self.theme;
        let w = self.width;
        let bar = Rect::new(0.0, 0.0, w, TITLEBAR_H);
        self.header_rect = bar;

        // 1. Sidebar top brand area (kept inside the sidebar rail so it never
        //    collides with the main header when collapsed, matching Neutral).
        let plus = crate::edition_is_plus();
        if nav_w >= 40.0 {
            let mark_size = 20.0_f32;
            let brand_x = if wide {
                16.0
            } else {
                ((nav_w - mark_size) * 0.5).round()
            };
            self.draw_fluent_mark(state, brand_x, TITLEBAR_H * 0.5, mark_size);
            if wide && nav_w >= 120.0 {
                let word = if plus { "Velt+" } else { "Velt" };
                self.painter.draw_text(
                    word,
                    Rect::new(
                        brand_x + 25.0,
                        0.0,
                        if plus { 54.0 } else { 44.0 },
                        TITLEBAR_H,
                    ),
                    SMALL,
                    TextAlign::Left,
                    &t.text_1,
                );
            }
            let brand_r = Rect::new(4.0, 6.0, (nav_w - 8.0).max(36.0), 36.0);
            self.push_hit(brand_r, UiAction::SelectTab(ActiveTab::Processes));
        }

        // 2. Navigation toggle button anchored at the left edge of the main
        //    content area (`nav_w`), matching Neutral's sidebar toggle placement.
        let nav_btn = Rect::new(nav_w + 10.0, 8.0, 32.0, 32.0);
        let nav_hov = kit::hovered(self, nav_btn);
        if nav_hov {
            self.painter
                .fill_rounded_rect(nav_btn, RADIUS_MD, &t.subtle);
        }
        kit::draw_icon(
            self,
            Icon::Nav,
            Rect::new(nav_btn.x + 8.0, nav_btn.y + 8.0, 16.0, 16.0),
            if nav_hov { t.text_1 } else { t.text_2 },
        );
        self.push_hit(nav_btn, UiAction::FluentToggleNav);
        let div_x = (nav_btn.x + nav_btn.w + 8.0).round() + 0.5;
        self.painter
            .draw_line(div_x, 16.0, div_x, TITLEBAR_H - 16.0, 1.0, &t.border);

        // 3. Window controls on the right (44px wide each, full titlebar height).
        let caps_x = w - 132.0;
        let cap_actions = [
            UiAction::WinMinimize,
            UiAction::WinMaximize,
            UiAction::WinClose,
        ];
        let cap_icons = [
            Icon::Minus,
            if self.is_maximized {
                Icon::Restore
            } else {
                Icon::Maximize
            },
            Icon::Close,
        ];
        for i in 0..3 {
            let cr = Rect::new(caps_x + i as f32 * 44.0, 0.0, 44.0, TITLEBAR_H);
            let hov = kit::hovered(self, cr);
            let close = i == 2;
            if hov {
                let bg = if close { t.danger } else { t.subtle };
                self.painter.fill_rect(cr, &bg);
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
                cap_icons[i],
                Rect::new(
                    (cr.x + (cr.w - isz) * 0.5).round(),
                    (cr.y + (cr.h - isz) * 0.5).round(),
                    isz,
                    isz,
                ),
                col,
            );
            self.push_hit(cr, cap_actions[i].clone());
        }

        // Subtle divider separating app quick tools from OS window controls.
        let sep_x = (caps_x - 8.0).round() + 0.5;
        self.painter
            .draw_line(sep_x, 16.0, sep_x, TITLEBAR_H - 16.0, 1.0, &t.border);

        // 3.5 Title-bar quick tools styled as WinUI subtle icon buttons:
        // Run new task / Pick window / Keep on top / Theme.
        // (Settings is already pinned at the bottom of the left navigation pane.)
        let btn = 32.0_f32;
        let gap = 4.0_f32;
        let by = 8.0_f32;
        let show_theme = w >= 720.0;
        let show_pin = w >= 680.0;
        let show_spy = w >= 640.0;
        let show_run = w >= 600.0;
        let mut tools_left = caps_x - 16.0;
        if show_theme {
            let r = Rect::new(tools_left - btn, by, btn, btn);
            self.draw_fluent_title_tool(
                r,
                3,
                false,
                UiAction::SetThemeDark(t.mode == ThemeMode::Light),
            );
            tools_left = r.x - gap;
        }
        if show_pin {
            let r = Rect::new(tools_left - btn, by, btn, btn);
            self.draw_fluent_title_tool(r, 2, self.always_on_top, UiAction::ToggleAlwaysOnTop);
            tools_left = r.x - gap;
        }
        if show_spy {
            let r = Rect::new(tools_left - btn, by, btn, btn);
            self.draw_fluent_title_tool(r, 1, self.window_spy_active, UiAction::StartWindowSpy);
            tools_left = r.x - gap;
        }
        if show_run {
            let r = Rect::new(tools_left - btn, by, btn, btn);
            self.draw_fluent_title_tool(r, 0, false, UiAction::OpenRunModal);
            tools_left = r.x - gap;
        }
        // 4. Centered direct-search field (`fx-text`, max 360px).
        let left_end = div_x + 12.0;
        let right_end = tools_left - 8.0;
        let avail = (right_end - left_end).max(0.0);
        let sw = avail.min(360.0);
        let placeholder = match self.active_tab {
            ActiveTab::Processes => Some(kit::tr("搜索名称或 PID", "Filter name or PID")),
            ActiveTab::Services => Some(kit::tr("搜索服务", "Filter services")),
            ActiveTab::Users => Some(i18n::strings().ui_nav.search_users_placeholder),
            _ => None,
        };
        if let Some(placeholder) = placeholder.filter(|_| sw >= 120.0) {
            let sx = (left_end + (avail - sw) * 0.5).round();
            let sr = Rect::new(sx, 8.0, sw, 32.0);
            self.search_rect = sr;
            kit::text_box(
                self,
                sr,
                state.search_query.as_str(),
                placeholder,
                FocusedInput::Search,
                UiAction::FocusSearch,
                Some(UiAction::ClearSearch),
            );
        } else if placeholder.is_none()
            && !matches!(self.active_tab, ActiveTab::Hunter | ActiveTab::Settings)
        {
            let label = kit::tr("命令 · Ctrl+K", "Commands · Ctrl+K");
            let bw = kit::button_width(self, label, Some(Icon::Search), false);
            if bw <= avail {
                let x = (left_end + (avail - bw) * 0.5).round();
                kit::button(
                    self,
                    Rect::new(x, 8.0, bw, 32.0),
                    label,
                    Some(Icon::Search),
                    kit::ButtonTone::Subtle,
                    false,
                    true,
                    UiAction::OpenPalette,
                );
            }
        }
    }

    fn draw_fluent_title_tool(&mut self, r: Rect, kind: u8, active: bool, action: UiAction) {
        let t = self.theme;
        let hov = kit::hovered(self, r);
        if hov || active {
            let bg = if active { t.track } else { t.subtle };
            self.painter.fill_rounded_rect(r, RADIUS_MD, &bg);
        }
        let col = if active {
            t.accent
        } else if hov {
            t.text_1
        } else {
            t.text_2
        };
        let ir = Rect::new(r.x + 8.0, r.y + 8.0, 16.0, 16.0);
        match kind {
            0 => kit::draw_icon(self, Icon::Plus, ir, col),
            1 => kit::draw_crosshair_icon(&self.painter, ir, col),
            2 => kit::draw_pin_icon(&self.painter, ir, col, active),
            3 => kit::draw_icon(
                self,
                if t.mode == ThemeMode::Dark {
                    Icon::Sun
                } else {
                    Icon::Moon
                },
                ir,
                col,
            ),
            4 => {
                self.painter
                    .draw_text("Ctrl K", r, BASE, TextAlign::Center, &col);
            }
            _ => kit::draw_icon(self, Icon::Sidebar(SidebarIcon::Settings), ir, col),
        }
        self.push_hit(r, action);
    }

    fn draw_fluent_nav(&mut self, pane: Rect, wide: bool, overlay: bool) {
        let t = self.theme;
        let snav = &i18n::strings().ui_nav;
        let en = i18n::is_en();
        let _clip = self.painter.push_clip(pane);
        let item_x = pane.x + 4.0;
        let item_w = (pane.w - 8.0).max(4.0);
        let gap = 4.0;
        let mut y = pane.y + 4.0;

        let monitor = [
            (
                ActiveTab::Processes,
                SidebarIcon::Processes,
                snav.tab_processes,
            ),
            (
                ActiveTab::Performance,
                SidebarIcon::Performance,
                snav.tab_performance,
            ),
        ];
        let manage = [
            (ActiveTab::Startup, SidebarIcon::Startup, snav.tab_startup),
            (ActiveTab::Users, SidebarIcon::Users, snav.tab_users),
            (
                ActiveTab::Services,
                SidebarIcon::Services,
                snav.tab_services,
            ),
            (ActiveTab::Hunter, SidebarIcon::Hunter, snav.tab_hunter),
            (
                ActiveTab::MemoryCleaner,
                SidebarIcon::MemoryCleaner,
                snav.tab_memory,
            ),
        ];
        #[cfg(feature = "plus")]
        let plus = [(
            ActiveTab::Kernel,
            SidebarIcon::Kernel,
            if en { "Kernel" } else { "内核" },
        )];
        type NavGroup<'a> = (&'a [(ActiveTab, SidebarIcon, &'a str)], &'a str, &'a str);
        #[cfg(not(feature = "plus"))]
        let groups: [NavGroup<'_>; 2] =
            [(&monitor, "监控", "Monitor"), (&manage, "管理", "Manage")];
        #[cfg(feature = "plus")]
        let groups: [NavGroup<'_>; 3] = [
            (&monitor, "监控", "Monitor"),
            (&manage, "管理", "Manage"),
            (&plus, "Velt+", "Velt+"),
        ];

        let separators = (groups.len() - 1) as f32;
        let (grouped, item_h) = kit::nav_metrics(
            pane.h - 8.0,
            groups.iter().map(|g| g.0.len()).sum(),
            if wide {
                24.0 + separators * 32.0
            } else {
                separators * 25.0
            },
            36.0,
            gap,
        );
        let indicator_offset = (item_h - 16.0) * 0.5;
        let mut active_y: Option<f32> = None;
        for (gi, (items, zh, eng)) in groups.iter().enumerate() {
            if grouped && gi > 0 {
                if wide {
                    y += 8.0;
                } else {
                    y += 8.0;
                    self.painter.draw_line(
                        item_x + 8.0,
                        y.round() + 0.5,
                        item_x + item_w - 8.0,
                        y.round() + 0.5,
                        1.0,
                        &t.border,
                    );
                    y += 17.0;
                }
            }
            if grouped && wide {
                self.painter.draw_text(
                    if en { eng } else { zh },
                    Rect::new(item_x + 12.0, y, (item_w - 24.0).max(10.0), 20.0),
                    SMALL,
                    TextAlign::Left,
                    &t.text_3,
                );
                y += 24.0;
            }
            for &(tab, icon, label) in items.iter() {
                let r = Rect::new(item_x, y, item_w, item_h);
                self.draw_fluent_nav_item(r, tab, icon, label, wide, overlay);
                if self.active_tab == tab {
                    active_y = Some(y + indicator_offset);
                }
                y += item_h + gap;
            }
        }
        // Settings pinned to the bottom of the pane.
        let settings_r = Rect::new(item_x, pane.y + pane.h - 4.0 - item_h, item_w, item_h);
        self.draw_fluent_nav_item(
            settings_r,
            ActiveTab::Settings,
            SidebarIcon::Settings,
            snav.tab_settings,
            wide,
            overlay,
        );
        if self.active_tab == ActiveTab::Settings {
            active_y = Some(settings_r.y + indicator_offset);
        }
        if let Some(ty) = active_y {
            self.fluent.nav_ind_target = ty;
            if !self.motion_enabled {
                self.fluent.nav_ind_y = Some(ty);
            }
            let ay = *self.fluent.nav_ind_y.get_or_insert(ty);
            kit::nav_indicator(self, item_x, ay.round());
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_fluent_nav_item(
        &mut self,
        r: Rect,
        tab: ActiveTab,
        icon: SidebarIcon,
        label: &str,
        wide: bool,
        overlay: bool,
    ) {
        let t = self.theme;
        let active = self.active_tab == tab;
        let hov = kit::hovered(self, r);
        if active {
            self.painter.fill_rounded_rect(r, RADIUS_MD, &t.nav_active);
        } else if hov {
            self.painter.fill_rounded_rect(r, RADIUS_MD, &t.hover);
        }
        let icon_r = if wide {
            Rect::new(r.x + 12.0, r.y + (r.h - 20.0) * 0.5, 20.0, 20.0)
        } else {
            Rect::new(
                r.x + (r.w - 20.0) * 0.5,
                r.y + (r.h - 20.0) * 0.5,
                20.0,
                20.0,
            )
        };
        kit::draw_icon(
            self,
            Icon::Sidebar(icon),
            icon_r,
            if active { t.accent } else { t.text_1 },
        );
        if wide && r.w >= 120.0 {
            let lr = Rect::new(r.x + 46.0, r.y, (r.w - 54.0).max(0.0), r.h);
            kit::draw_ellipsis(self, label, lr, BASE, TextAlign::Left, &t.text_1);
        }
        if overlay && tab == ActiveTab::Settings {
            self.push_hit(r, UiAction::FluentSettingsHome);
            self.push_hit(r, UiAction::SelectTab(tab));
        } else {
            self.push_hit(r, UiAction::SelectTab(tab));
        }
    }
}
