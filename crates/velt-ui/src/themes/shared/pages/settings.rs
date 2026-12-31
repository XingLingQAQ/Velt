//! Fluent "Settings" page (prototype `fluent/Settings.tsx` + `Widgets.tsx` +
//! `components/StylePicker.tsx`).

use std::fmt::Write as _;

use crate::painter::{FontStyle, Rect, SidebarIcon, TextAlign, UiGlyph};
use crate::themes::shared::kit::{self, BASE, BASE_MED, BASE_SEMI, Icon, SECTION, SMALL, tr};
use crate::themes::shared::tokens::RADIUS_XL;
use crate::themes::{Theme as TkTheme, ThemeMode};
use crate::{
    AutostartState, CloseBehavior, FocusedInput, InputSlot, RenderPreference, UiAction,
    UpdateStatus, VeltUi,
};
use velt_core::RuleAction;
use velt_core::i18n::Language;
use velt_core::{
    ByteUnit, FLOATING_SUPPORTED_METRICS, NetSpeedOrder, PillDoubleClickAction, PillSurface,
    TASKBAR_SUPPORTED_METRICS, TaskbarLayoutMode, TrayIconStyle, WIDGET_METRIC_COUNT,
    WidgetDensity, WidgetMetric, WidgetMetricOrder,
};
use velt_state::AppState;

const ROW_H: f32 = 64.0;
const GROUP_TITLE_H: f32 = 40.0;
const METRIC_ROW_H: f32 = 48.0;
const TRAY_CARD_H: f32 = 92.0;
const TRAY_GAP: f32 = 10.0;

pub(crate) const CAT_COUNT: usize = 6;

fn cat_name(i: usize) -> &'static str {
    match i {
        0 => tr("外观", "Appearance"),
        1 => tr("桌面浮窗", "Floating widget"),
        2 => tr("任务栏", "Taskbar"),
        3 => tr("监控与规则", "Monitoring & rules"),
        4 => tr("快捷键与窗口", "Hotkeys & window"),
        _ => tr("系统", "System"),
    }
}

fn cat_desc(i: usize) -> &'static str {
    match i {
        0 => tr(
            "界面风格、主题与浅深色、语言、文字大小、行距、容量单位",
            "Style, theme & mode, language, text size, row density, byte unit",
        ),
        1 => tr(
            "浮窗形态、材质、尺寸、不透明度、显示指标与贴边行为",
            "Widget form, material, size, opacity, metrics & edge behavior",
        ),
        2 => tr(
            "任务栏读数排布、位置、字号与托盘预览",
            "Taskbar readout layout, side, font scale & tray preview",
        ),
        3 => tr(
            "刷新节拍、CPU / 内存告警阈值、全屏时行为与进程规则",
            "Sample interval, CPU / memory alert thresholds, fullscreen behavior & process rules",
        ),
        4 => tr(
            "全局快捷键、关闭窗口行为、置顶与 Esc 关闭",
            "Global hotkeys, close behavior, always on top & Esc to close",
        ),
        _ => tr(
            "开机启动、管理员权限、配置导入导出、更新方式与硬件加速",
            "Startup, administrator rights, settings import/export, updates & hardware acceleration",
        ),
    }
}

fn cat_icon(i: usize) -> Icon {
    match i {
        0 => Icon::Glyph(UiGlyph::Eye),
        1 => Icon::Glyph(UiGlyph::Activity),
        2 => Icon::Glyph(UiGlyph::Taskbar),
        3 => Icon::Glyph(UiGlyph::ShieldCheck),
        4 => Icon::Glyph(UiGlyph::Keyboard),
        _ => Icon::Sidebar(SidebarIcon::Settings),
    }
}

fn contains_ci(hay: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let hb = hay.as_bytes();
    let nb = needle.as_bytes();
    if nb.len() > hb.len() {
        return false;
    }
    for start in 0..=hb.len() - nb.len() {
        let mut ok = true;
        for k in 0..nb.len() {
            if !hb[start + k].eq_ignore_ascii_case(&nb[k]) {
                ok = false;
                break;
            }
        }
        if ok {
            return true;
        }
    }
    false
}

fn matches(q: &str, title: &str, desc: &str) -> bool {
    q.is_empty() || contains_ci(title, q) || contains_ci(desc, q)
}

fn row_text(ui: &mut VeltUi, r: Rect, title: &str, desc: &str) {
    let t = ui.theme;
    kit::draw_ellipsis(
        ui,
        title,
        Rect::new(r.x, r.y + 11.0, r.w, 20.0),
        BASE,
        TextAlign::Left,
        &t.text_1,
    );
    if !desc.is_empty() {
        kit::draw_ellipsis(
            ui,
            desc,
            Rect::new(r.x, r.y + 32.0, r.w, 16.0),
            SMALL,
            TextAlign::Left,
            &t.text_2,
        );
    }
}

/// Control rectangle right-aligned inside a row.
fn ctrl_r(row: Rect, w: f32) -> Rect {
    Rect::new(row.x + row.w - w, row.y + (row.h - 32.0) * 0.5, w, 32.0)
}

fn switch_at(ui: &mut VeltUi, row: Rect, on: bool, action: UiAction) {
    kit::switch(
        ui,
        Rect::new(
            row.x + row.w - 40.0,
            row.y + (row.h - 20.0) * 0.5,
            40.0,
            20.0,
        ),
        on,
        action,
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// Entry
// ─────────────────────────────────────────────────────────────────────────────

pub(crate) fn draw(ui: &mut VeltUi, state: &AppState, area: Rect) {
    let hit_start = ui.hit_regions.len();
    let dbl_start = ui.dbl_regions.len();
    let rclick_start = ui.rclick_regions.len();
    ui.metric_order_card = None;
    #[cfg(test)]
    ui.settings_row_bounds.borrow_mut().clear();
    let full_area = area;
    let top = kit::settings_warning(ui, area.x + 24.0, area.y, area.w - 48.0);
    let area = Rect::new(area.x, top, area.w, (area.y + area.h - top).max(1.0));
    let searching = !ui.settings_search.trim().is_empty();
    match ui.fluent.settings_cat {
        _ if searching => draw_search(ui, state, area),
        None => draw_home(ui, state, area),
        Some(cat) => draw_detail(ui, state, area, cat.min(CAT_COUNT - 1)),
    }
    ui.clip_regions_since(hit_start, dbl_start, rclick_start, full_area);
}

fn search_box(ui: &mut VeltUi, area: Rect, content_y: f32) {
    let search_w = 240.0_f32.min((area.w * 0.36).max(140.0));
    let search_r = Rect::new(
        area.x + area.w - 24.0 - search_w,
        content_y - 40.0,
        search_w,
        32.0,
    );
    let search = std::mem::take(&mut ui.settings_search);
    kit::text_box(
        ui,
        search_r,
        search.as_str(),
        tr("搜索设置", "Search settings"),
        FocusedInput::SettingsSearch,
        UiAction::FocusSettingsSearch,
        Some(UiAction::ClearSettingsSearch),
    );
    ui.settings_search = search;
}

fn draw_search(ui: &mut VeltUi, state: &AppState, area: Rect) {
    let back_l = tr("‹ 设置", "‹ Settings");
    let back_w = kit::button_width(ui, back_l, None, true);
    let hdr_y = area.y + 16.0;
    let back_r = Rect::new(area.x + 24.0, hdr_y, back_w, 32.0);
    kit::button(
        ui,
        back_r,
        back_l,
        None,
        kit::ButtonTone::Subtle,
        true,
        true,
        UiAction::ClearSettingsSearch,
    );
    let title_x = back_r.x + back_r.w + 14.0;
    ui.painter.draw_text(
        tr("搜索结果", "Results"),
        Rect::new(title_x, hdr_y - 2.0, (area.w * 0.4).max(120.0), 36.0),
        crate::themes::shared::kit::TITLE,
        TextAlign::Left,
        &ui.theme.text_1,
    );
    let content_y = area.y + 64.0;
    search_box(ui, area, content_y - 8.0);
    ui.painter.draw_line(
        area.x,
        content_y - 0.5,
        area.x + area.w,
        content_y - 0.5,
        1.0,
        &ui.theme.border,
    );

    let inner_w = (area.w - 48.0).clamp(120.0, 1000.0);
    let inner_x = area.x + ((area.w - inner_w) * 0.5).floor();
    let viewport = Rect::new(
        area.x,
        content_y + 4.0,
        area.w,
        (area.y + area.h - 10.0 - content_y).max(60.0),
    );
    let search = std::mem::take(&mut ui.settings_search);
    let q = search.trim();
    let hit_start = ui.hit_regions.len();
    let dbl_start = ui.dbl_regions.len();
    let rclick_start = ui.rclick_regions.len();
    let input_start = ui.text_input_rects.len();
    let mut total_h = 8.0;
    for cat in 0..CAT_COUNT {
        total_h += (estimate_detail_h(ui, cat, q, inner_w) - 32.0).max(0.0);
    }
    let scroll = kit::begin_scroll(ui, viewport, total_h + 24.0);
    let clip = ui.painter.push_clip(viewport);
    let ctx = DetailCtx {
        x: inner_x,
        w: inner_w,
        q,
        viewport,
    };
    let start_y = viewport.y - scroll;
    let mut y = start_y;
    for cat in 0..CAT_COUNT {
        match cat {
            0 => draw_cat_appearance(ui, state, &ctx, &mut y),
            1 => draw_cat_widget(ui, state, &ctx, &mut y),
            2 => draw_cat_taskbar(ui, state, &ctx, &mut y),
            3 => draw_cat_monitor(ui, state, &ctx, &mut y),
            4 => draw_cat_hotkeys(ui, state, &ctx, &mut y),
            _ => draw_cat_system(ui, state, &ctx, &mut y),
        }
    }
    if (y - start_y).abs() < 1.0 {
        let mut msg = kit::StackFmt::<96>::new();
        let _ = if kit::is_en() {
            write!(msg, "Nothing found for “{q}”")
        } else {
            write!(msg, "没有找到“{q}”")
        };
        ui.painter.draw_text(
            msg.as_str(),
            Rect::new(inner_x, viewport.y + 48.0, inner_w, 28.0),
            BASE,
            TextAlign::Center,
            &ui.theme.text_2,
        );
    }
    drop(clip);
    ui.clip_regions_since(hit_start, dbl_start, rclick_start, viewport);
    ui.sync_settings_focus(input_start, viewport);
    if let Some(action) = &ui.permission_focus
        && let Some(hit) = ui.hit_regions[hit_start..]
            .iter()
            .find(|h| &h.action == action)
    {
        ui.painter
            .stroke_rounded_rect(hit.rect, 4.0, 2.0, &ui.theme.focus);
    }
    ui.settings_search = search;
}

// ─────────────────────────────────────────────────────────────────────────────
// Home
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(feature = "theme-switcher")]
fn style_picker_h(_ui: &VeltUi, inner_w: f32, q: &str) -> f32 {
    use crate::themes::style_picker as sp;
    if !matches(q, sp::group_title(), sp::group_hint()) {
        return 0.0;
    }
    let inner_avail = (inner_w - 40.0).max(80.0);
    20.0 + 20.0 + 4.0 + 16.0 + 16.0 + sp::picker_height(inner_avail) + 20.0
}

fn hovered_rect(ui: &VeltUi, r: Rect) -> bool {
    !ui.any_overlay_open() && r.contains(ui.hover_pos.0, ui.hover_pos.1)
}

#[cfg(feature = "theme-switcher")]
fn draw_style_picker(ui: &mut VeltUi, x: f32, y: f32, inner_w: f32) -> f32 {
    use crate::themes::style_picker as sp;
    let t = ui.theme;
    let card_h = style_picker_h(ui, inner_w, "");
    let card_r = Rect::new(x, y, inner_w, card_h);
    kit::card(ui, card_r);
    let px = card_r.x + 20.0;
    let inner_avail = (inner_w - 40.0).max(80.0);
    let pw = sp::picker_width(inner_avail);
    ui.painter.draw_text(
        sp::group_title(),
        Rect::new(px, card_r.y + 20.0, pw, 20.0),
        BASE_SEMI,
        TextAlign::Left,
        &t.text_1,
    );
    ui.painter.draw_text(
        sp::group_hint(),
        Rect::new(px, card_r.y + 44.0, pw, 18.0),
        SMALL,
        TextAlign::Left,
        &t.text_2,
    );
    sp::draw(ui, px, card_r.y + 76.0, inner_avail);
    card_h
}

fn mode_tiles_h() -> f32 {
    20.0 + 20.0 + 12.0 + 96.0 + 26.0 + 20.0
}

fn draw_mode_card(ui: &mut VeltUi, x: f32, y: f32, inner_w: f32) -> f32 {
    let t = ui.theme;
    let h = mode_tiles_h();
    let r = Rect::new(x, y, inner_w, h);
    kit::card(ui, r);
    ui.painter.draw_text(
        tr("颜色模式", "Color mode"),
        Rect::new(r.x + 20.0, r.y + 18.0, r.w - 40.0, 20.0),
        BASE_SEMI,
        TextAlign::Left,
        &t.text_1,
    );
    let avail = r.w - 40.0;
    let tile_w = ((avail - 24.0) / 3.0).floor().min(220.0);
    let tx = r.x + 20.0;
    let ty = r.y + 48.0;
    let preview_h = 96.0;
    let modes = [
        (ThemeMode::Light, tr("浅色", "Light")),
        (ThemeMode::Dark, tr("深色", "Dark")),
    ];
    let follow = ui.theme_follow_system;
    for (i, (mode, label)) in modes.iter().enumerate() {
        let on = if follow {
            false
        } else {
            ui.theme.mode == *mode
        };
        let tile = Rect::new(tx + i as f32 * (tile_w + 12.0), ty, tile_w, preview_h);
        draw_mode_preview(ui, tile, Some(*mode));
        let ring = if on { t.accent } else { t.border };
        ui.painter
            .stroke_rounded_rect(tile, 8.0, if on { 2.0 } else { 1.0 }, &ring);
        ui.painter.draw_text(
            label,
            Rect::new(tile.x, tile.y + preview_h + 6.0, tile.w, 18.0),
            if on { BASE_SEMI } else { BASE },
            TextAlign::Center,
            &if on { t.text_1 } else { t.text_2 },
        );
        ui.push_hit(
            Rect::new(tile.x, tile.y, tile.w, preview_h + 24.0),
            UiAction::SetThemeDark(*mode == ThemeMode::Dark),
        );
    }
    // Follow system tile: split preview.
    let tile = Rect::new(tx + 2.0 * (tile_w + 12.0), ty, tile_w, preview_h);
    draw_mode_preview(ui, tile, None);
    let ring = if follow { t.accent } else { t.border };
    ui.painter
        .stroke_rounded_rect(tile, 8.0, if follow { 2.0 } else { 1.0 }, &ring);
    ui.painter.draw_text(
        tr("跟随系统", "System"),
        Rect::new(tile.x, tile.y + preview_h + 6.0, tile.w, 18.0),
        if follow { BASE_SEMI } else { BASE },
        TextAlign::Center,
        &if follow { t.text_1 } else { t.text_2 },
    );
    ui.push_hit(
        Rect::new(tile.x, tile.y, tile.w, preview_h + 24.0),
        UiAction::SetThemeFollowSystem,
    );
    h
}

fn draw_mode_preview(ui: &mut VeltUi, r: Rect, mode: Option<ThemeMode>) {
    let clip = ui.painter.push_clip(r);
    let paint_one = |ui: &mut VeltUi, rr: Rect, m: ThemeMode| {
        let tk = TkTheme::for_theme(ui.theme.id, m, ui.accent_color, ui.custom_accent_hex);
        let fluent = tk.style() == crate::themes::ThemeStyle::Fluent;
        if fluent {
            ui.painter.fill_rect(rr, &tk.sky);
            ui.painter.fill_radial_glow(
                rr.x + rr.w * 0.25,
                rr.y + rr.h * 0.15,
                rr.w * 0.5,
                rr.h * 0.7,
                &tk.mica_a,
                0.6,
            );
            ui.painter.fill_radial_glow(
                rr.x + rr.w * 0.85,
                rr.y + rr.h * 0.9,
                rr.w * 0.45,
                rr.h * 0.6,
                &tk.mica_b,
                0.6,
            );
            // Mock window card.
            let cr = Rect::new(
                rr.x + rr.w * 0.16,
                rr.y + rr.h * 0.26,
                rr.w * 0.68,
                rr.h * 0.56,
            );
            ui.painter.fill_rounded_rect(cr, 8.0, &tk.card);
            ui.painter.stroke_rounded_rect(cr, 8.0, 1.0, &tk.card_line);
            ui.painter.fill_rounded_rect(
                Rect::new(cr.x + 10.0, cr.y + 10.0, 24.0, 4.0),
                2.0,
                &tk.accent,
            );
            ui.painter.fill_rounded_rect(
                Rect::new(cr.x + 10.0, cr.y + 20.0, cr.w * 0.5, 3.0),
                1.5,
                &kit::alpha(tk.text_1, 0.25),
            );
        } else if tk.style() == crate::themes::ThemeStyle::Neutral {
            ui.painter.fill_rect(rr, &tk.panel);
            let win = Rect::new(
                rr.x + rr.w * 0.08,
                rr.y + rr.h * 0.13,
                rr.w * 0.84,
                rr.h * 0.74,
            );
            ui.painter.fill_rounded_rect(win, 6.0, &tk.surface);
            ui.painter.stroke_rounded_rect(win, 6.0, 1.0, &tk.border);
            let sidebar = win.w * 0.26;
            let title_h = win.h * 0.19;
            let text_line = kit::alpha(tk.text_1, 0.35);
            ui.painter.draw_line(
                win.x + sidebar,
                win.y + 2.0,
                win.x + sidebar,
                win.y + win.h - 2.0,
                1.0,
                &tk.border,
            );
            ui.painter.draw_line(
                win.x + sidebar,
                win.y + title_h,
                win.x + win.w - 2.0,
                win.y + title_h,
                1.0,
                &tk.border,
            );
            let sbx = win.x + sidebar * 0.16;
            for i in 0..4 {
                let sy = win.y + win.h * (0.25 + 0.14 * i as f32);
                if i == 0 {
                    ui.painter.fill_rounded_rect(
                        Rect::new(sbx - 2.0, sy - 2.0, sidebar * 0.82, 7.0),
                        2.0,
                        &tk.track,
                    );
                }
                ui.painter.fill_rounded_rect(
                    Rect::new(sbx, sy, sidebar * 0.52, 2.5),
                    1.25,
                    &text_line,
                );
            }
            let gx = win.x + sidebar + win.w * 0.06;
            let gw = win.x + win.w - gx - win.w * 0.06;
            let gy = win.y + win.h * 0.29;
            for i in 0..3 {
                let cw = (gw - 6.0) / 3.0;
                let x = gx + i as f32 * (cw + 3.0);
                ui.painter
                    .fill_rounded_rect(Rect::new(x, gy, cw, win.h * 0.21), 3.0, &tk.track);
                ui.painter.fill_rounded_rect(
                    Rect::new(x + cw * 0.17, gy + win.h * 0.07, cw * 0.48, 3.0),
                    1.5,
                    &text_line,
                );
            }
            let table = Rect::new(gx, win.y + win.h * 0.58, gw, win.h * 0.31);
            ui.painter.fill_rounded_rect(table, 3.0, &tk.card);
            ui.painter.stroke_rounded_rect(table, 3.0, 1.0, &tk.border);
            for i in 0..3 {
                let y = table.y + table.h * (0.17 + i as f32 * 0.29);
                ui.painter.fill_rounded_rect(
                    Rect::new(table.x + gw * 0.08, y, gw * 0.28, 2.0),
                    1.0,
                    &text_line,
                );
                ui.painter.fill_rounded_rect(
                    Rect::new(table.x + gw * 0.74, y, gw * 0.16, 2.0),
                    1.0,
                    &text_line,
                );
            }
        } else {
            ui.painter.fill_rect(rr, &tk.sky_top);
            ui.painter.fill_rect(
                Rect::new(rr.x, rr.y + rr.h * 0.3, rr.w, rr.h * 0.7),
                &tk.sky,
            );
            ui.painter.fill_ellipse_rect(
                Rect::new(
                    rr.x - rr.w * 0.3,
                    rr.y + rr.h * 0.46,
                    rr.w * 1.6,
                    rr.h * 1.3,
                ),
                &tk.surface,
            );
            ui.painter.fill_ellipse_rect(
                Rect::new(
                    rr.x + rr.w * 0.66,
                    rr.y + rr.h * 0.2,
                    rr.w * 0.2,
                    rr.w * 0.2,
                ),
                &tk.accent,
            );
        }
    };
    match mode {
        Some(m) => paint_one(ui, r, m),
        None => {
            paint_one(ui, r, ThemeMode::Light);
            let c2 = ui
                .painter
                .push_clip(Rect::new(r.x + r.w * 0.5, r.y, r.w * 0.5, r.h));
            paint_one(ui, r, ThemeMode::Dark);
            drop(c2);
        }
    }
    drop(clip);
    ui.painter
        .stroke_rounded_rect(r, 8.0, 1.0, &ui.theme.border);
}

fn draw_home(ui: &mut VeltUi, state: &AppState, area: Rect) {
    let _ = state;
    let content_y = kit::page_header(ui, area, tr("设置", "Settings"), None, 32.0);
    search_box(ui, area, content_y);
    let inner_w = (area.w - 48.0).clamp(120.0, 1000.0);
    let inner_x = area.x + ((area.w - inner_w) * 0.5).floor();
    let viewport = Rect::new(
        area.x,
        content_y,
        area.w,
        (area.y + area.h - 12.0 - content_y).max(60.0),
    );
    let search = std::mem::take(&mut ui.settings_search);
    let q = search.trim();
    let mut total = 0.0;
    let cat_h = 76.0;
    let mut cat_vis = [false; CAT_COUNT];
    for (i, slot) in cat_vis.iter_mut().enumerate() {
        *slot = matches(q, cat_name(i), cat_desc(i));
        if *slot {
            total += cat_h + 6.0;
        }
    }
    let scroll = kit::begin_scroll(ui, viewport, total + 8.0);
    let clip = ui.painter.push_clip(viewport);
    let mut y = viewport.y - scroll;

    for (i, visible) in cat_vis.iter().enumerate() {
        if !*visible {
            continue;
        }
        if y + cat_h > viewport.y - 2.0 && y < viewport.y + viewport.h + 2.0 {
            let r = Rect::new(inner_x, y.round(), inner_w, cat_h);
            let t = ui.theme;
            kit::card(ui, r);
            let visible = r.intersect(viewport);
            if visible.is_some_and(|v| hovered_rect(ui, v)) {
                ui.painter.fill_rounded_rect(r, RADIUS_XL, &t.hover);
            }
            kit::draw_icon(
                ui,
                cat_icon(i),
                Rect::new(r.x + 20.0, r.y + (r.h - 20.0) * 0.5, 20.0, 20.0),
                t.text_2,
            );
            ui.painter.draw_text(
                cat_name(i),
                Rect::new(r.x + 56.0, r.y + 16.0, (r.w - 100.0).max(60.0), 22.0),
                BASE_SEMI,
                TextAlign::Left,
                &t.text_1,
            );
            kit::draw_ellipsis(
                ui,
                cat_desc(i),
                Rect::new(r.x + 56.0, r.y + 40.0, (r.w - 100.0).max(60.0), 18.0),
                SMALL,
                TextAlign::Left,
                &t.text_2,
            );
            kit::draw_icon(
                ui,
                Icon::ChevronRight,
                Rect::new(r.x + r.w - 36.0, r.y + (r.h - 16.0) * 0.5, 16.0, 16.0),
                t.text_3,
            );
            if let Some(hit) = visible {
                ui.push_hit(hit, UiAction::FluentSettingsCat(i));
            }
        }
        y += cat_h + 6.0;
    }
    drop(clip);
    ui.settings_search = search;
}

// ─────────────────────────────────────────────────────────────────────────────
// Detail pages
// ─────────────────────────────────────────────────────────────────────────────

fn draw_detail(ui: &mut VeltUi, state: &AppState, area: Rect, cat: usize) {
    // Breadcrumb back button + title aligned on a single 32px baseline.
    let back_l = tr("‹ 设置", "‹ Settings");
    let back_w = kit::button_width(ui, back_l, None, true);
    let hdr_y = area.y + 16.0;
    let back_r = Rect::new(area.x + 24.0, hdr_y, back_w, 32.0);
    let title_x = back_r.x + back_r.w + 14.0;
    kit::button(
        ui,
        back_r,
        back_l,
        None,
        kit::ButtonTone::Subtle,
        true,
        true,
        UiAction::FluentSettingsHome,
    );
    ui.painter.draw_text(
        cat_name(cat),
        Rect::new(title_x, hdr_y - 2.0, (area.w * 0.4).max(120.0), 36.0),
        crate::themes::shared::kit::TITLE,
        TextAlign::Left,
        &ui.theme.text_1,
    );
    let content_y = area.y + 64.0;
    search_box(ui, area, content_y - 8.0);
    ui.painter.draw_line(
        area.x,
        content_y - 0.5,
        area.x + area.w,
        content_y - 0.5,
        1.0,
        &ui.theme.border,
    );

    let inner_w = (area.w - 48.0).clamp(120.0, 1000.0);
    let inner_x = area.x + ((area.w - inner_w) * 0.5).floor();
    let viewport = Rect::new(
        area.x,
        content_y + 4.0,
        area.w,
        (area.y + area.h - 10.0 - content_y).max(60.0),
    );
    let search = std::mem::take(&mut ui.settings_search);
    let q = search.trim();
    let content_h = estimate_detail_h(ui, cat, q, inner_w);
    let _scroll = kit::begin_scroll(ui, viewport, content_h);
    let hit_start = ui.hit_regions.len();
    let dbl_start = ui.dbl_regions.len();
    let rclick_start = ui.rclick_regions.len();
    let input_start = ui.text_input_rects.len();
    let reveal_rules = cat == 3 && q.is_empty() && ui.settings_reveal_rules;
    let clip = ui.painter.push_clip(viewport);
    let ctx = DetailCtx {
        x: inner_x,
        w: inner_w,
        q,
        viewport,
    };
    for pass in 0..2 {
        let offset = ui.list_scroll.offset;
        let mut y = viewport.y - offset;
        match cat {
            0 => draw_cat_appearance(ui, state, &ctx, &mut y),
            1 => draw_cat_widget(ui, state, &ctx, &mut y),
            2 => draw_cat_taskbar(ui, state, &ctx, &mut y),
            3 => draw_cat_monitor(ui, state, &ctx, &mut y),
            4 => draw_cat_hotkeys(ui, state, &ctx, &mut y),
            _ => draw_cat_system(ui, state, &ctx, &mut y),
        }
        #[cfg(feature = "plus")]
        if q.is_empty() {
            if cat == 3 {
                y = crate::plus::pages::draw_away_section(ui, ctx.x, y + 10.0, ctx.w);
            } else if cat == 5 {
                y = crate::plus::pages::draw_infrastructure_section(ui, ctx.x, y + 10.0, ctx.w);
            }
        }
        ui.settings_reveal_rules = false;
        if reveal_rules
            && pass == 0
            && let Some(input) = ui.hit_regions[hit_start..]
                .iter()
                .find(|hit| hit.action == UiAction::FocusRuleInput)
        {
            let target =
                (offset + input.rect.y - viewport.y - 72.0).clamp(0.0, ui.list_scroll.max_scroll());
            ui.list_scroll.offset = target;
            ui.list_scroll.target = target;
        }
        ui.list_scroll.content_h = (y + 24.0) - (viewport.y - offset);
        ui.clamp_list_scroll(viewport.h, ui.list_scroll.content_h);
        if pass == 1 || (ui.list_scroll.offset - offset).abs() < 0.5 {
            break;
        }
        ui.hit_regions.truncate(hit_start);
        ui.dbl_regions.truncate(dbl_start);
        ui.rclick_regions.truncate(rclick_start);
        ui.text_input_rects.truncate(input_start);
    }
    drop(clip);
    ui.clip_regions_since(hit_start, dbl_start, rclick_start, viewport);
    ui.sync_settings_focus(input_start, viewport);
    if let Some(action) = &ui.permission_focus
        && let Some(hit) = ui.hit_regions[hit_start..]
            .iter()
            .find(|h| &h.action == action)
    {
        ui.painter
            .stroke_rounded_rect(hit.rect, 4.0, 2.0, &ui.theme.focus);
    }
    ui.settings_search = search;
}

struct DetailCtx<'a> {
    x: f32,
    w: f32,
    q: &'a str,
    viewport: Rect,
}

impl DetailCtx<'_> {
    fn visible(&self, y: f32, h: f32) -> bool {
        y + h > self.viewport.y - 2.0 && y < self.viewport.y + self.viewport.h + 2.0
    }
}

/// One setting row inside a running card; caller draws card shell first.
fn setting_row(
    ui: &mut VeltUi,
    ctx: &DetailCtx,
    y: f32,
    title: &str,
    desc: &str,
    ctrl_w: f32,
    draw_ctrl: impl FnOnce(&mut VeltUi, Rect),
) {
    if !matches(ctx.q, title, desc) {
        return;
    }
    if !ctx.visible(y, ROW_H) {
        return;
    }
    #[cfg(test)]
    ui.settings_row_bounds
        .borrow_mut()
        .push(Rect::new(ctx.x, y, ctx.w, ROW_H));
    let row = Rect::new(ctx.x + 16.0, y, ctx.w - 32.0, ROW_H);
    let tr_w = (row.w - ctrl_w - 16.0).max(80.0);
    row_text(ui, Rect::new(row.x, row.y, tr_w, ROW_H), title, desc);
    draw_ctrl(ui, Rect::new(row.x + row.w - ctrl_w, row.y, ctrl_w, ROW_H));
}

fn row_visible(ctx: &DetailCtx, title: &str, desc: &str) -> bool {
    matches(ctx.q, title, desc)
}

// ── Category heights ────────────────────────────────────────────────────────

fn estimate_detail_h(ui: &VeltUi, cat: usize, q: &str, inner_w: f32) -> f32 {
    let _ = inner_w;
    let c = |title: &str, desc: &str| matches(q, title, desc);
    let grp = |_title: &str, n: usize| -> f32 {
        if n > 0 {
            GROUP_TITLE_H + n as f32 * ROW_H + 12.0
        } else {
            0.0
        }
    };
    let mut h = 8.0;
    match cat {
        0 => {
            #[cfg(feature = "theme-switcher")]
            {
                let sp = style_picker_h(ui, inner_w, q);
                if sp > 0.0 {
                    h += sp + 12.0;
                }
            }
            let mode_on = c(tr("颜色模式", "Color mode"), "");
            if mode_on {
                h += mode_tiles_h() + 12.0;
            }
            let rows = appearance_rows();
            let n = rows.iter().filter(|(t, d)| c(t, d)).count();
            h += grp(tr("排版与格式", "Typography & format"), n);
        }
        1 => {
            h += 280.0 + 12.0; // preview stage
            let rows = widget_rows();
            let n = rows.iter().filter(|(t, d)| c(t, d)).count();
            h += grp(tr("浮窗外观", "Widget appearance"), n);
            if metric_group_visible(q, ui.widget_metric_order, FLOATING_SUPPORTED_METRICS) {
                h += metric_group_h(FLOATING_SUPPORTED_METRICS);
            }
            let rows2 = widget_behavior_rows();
            let n2 = rows2.iter().filter(|(t, d)| c(t, d)).count();
            h += grp(tr("行为", "Behavior"), n2);
        }
        2 => {
            let rows = taskbar_rows();
            let n = rows.iter().filter(|(t, d)| c(t, d)).count();
            h += grp(tr("任务栏读数", "Taskbar readout"), n);
            if metric_group_visible(q, ui.widget_metric_order, TASKBAR_SUPPORTED_METRICS) {
                h += metric_group_h(TASKBAR_SUPPORTED_METRICS);
            }
            if tray_group_visible(q) {
                h += GROUP_TITLE_H + tray_grid_height(inner_w) + 12.0;
            }
        }
        3 => {
            let ss = &velt_core::i18n::strings().ui_settings;
            if monitor_presets_visible(q) {
                let total_h = if inner_w >= 540.0 {
                    84.0
                } else {
                    3.0 * 84.0 + 16.0
                };
                h += GROUP_TITLE_H + total_h + 12.0;
            }
            let rows = monitor_rows();
            let n = rows.iter().filter(|(t, d)| c(t, d)).count();
            h += grp(tr("监控", "Monitoring"), n);
            let rules_on = c(ss.group_watchdog, "") || c(tr("进程规则", "Process rules"), "");
            if rules_on {
                let stacked = inner_w < 540.0;
                let row_h = if stacked { 66.0 } else { 48.0 };
                let base_bar_h = if stacked { 92.0 } else { 58.0 };
                let add_bar_h = base_bar_h
                    + if ui.rule_action_idx % 3 == 2 {
                        44.0
                    } else {
                        0.0
                    };
                let rule_rows_h = (ui.rules.len() as f32 * row_h).max(row_h);
                h += GROUP_TITLE_H + add_bar_h + rule_rows_h + 12.0;
            }
            if ui.leak_detection_enabled
                && !ui.leak_ignored_processes.is_empty()
                && c(ss.group_ignored, "")
            {
                h += GROUP_TITLE_H + 46.0 + ui.leak_ignored_processes.len() as f32 * 44.0 + 12.0;
            }
        }
        4 => {
            let hk_on = c(tr("全局快捷键", "Global hotkeys"), "");
            if hk_on {
                h += GROUP_TITLE_H + 4.0 * 64.0 + 12.0;
            }
            let rows = window_rows();
            let n = rows.iter().filter(|(t, d)| c(t, d)).count();
            h += grp(tr("窗口行为", "Window behavior"), n);
        }
        _ => {
            let rows = system_perm_rows();
            let n = rows.iter().filter(|(t, d)| c(t, d)).count();
            h += grp(tr("权限与启动", "Permissions & startup"), n);
            let rows = system_update_rows();
            let n = rows.iter().filter(|(t, d)| c(t, d)).count();
            h += grp(tr("更新与性能", "Updates & performance"), n);
            let cfg_on = c(tr("配置文件", "Configuration file"), "");
            if cfg_on {
                h += GROUP_TITLE_H + 64.0 + 12.0;
            }
            let ss = &velt_core::i18n::strings().ui_settings;
            if c(ss.group_updates, "") {
                let detail_h = if matches!(ui.update_status, UpdateStatus::Available { .. }) {
                    76.0
                } else {
                    0.0
                };
                h += GROUP_TITLE_H + 74.0 + detail_h + 12.0;
            }
            let about_on = c(tr("关于", "About"), "");
            if about_on {
                h += GROUP_TITLE_H + 56.0 + 12.0;
            }
        }
    }
    #[cfg(feature = "plus")]
    if q.is_empty() {
        h += match cat {
            3 => crate::plus::pages::away_section_height(ui, inner_w) + 10.0,
            5 => 430.0,
            _ => 0.0,
        };
    }
    // Fixed sections hidden by the search query are still counted by the
    // closures above; add trailing padding.
    h + 24.0
}

// ── Category 0: Appearance ──────────────────────────────────────────────────

fn appearance_rows() -> [(&'static str, &'static str); 4] {
    [
        (
            tr("界面语言", "Language"),
            tr("切换后立即生效", "Takes effect immediately"),
        ),
        (
            tr("文字大小", "Text size"),
            tr("整体缩放窗口中的文字", "Scale text across the window"),
        ),
        (
            tr("行距", "Row density"),
            tr(
                "进程、服务与启动项的列表行高",
                "Row height for processes, services and startup",
            ),
        ),
        (
            tr("容量单位", "Byte unit"),
            tr("KB / KiB / kB 的换算口径", "KB / KiB / kB conversion"),
        ),
    ]
}

fn draw_cat_appearance(ui: &mut VeltUi, _state: &AppState, ctx: &DetailCtx, y: &mut f32) {
    let mut cy = *y;
    #[cfg(feature = "theme-switcher")]
    {
        let sp = style_picker_h(ui, ctx.w, ctx.q);
        if sp > 0.0 {
            if ctx.visible(cy, sp) {
                draw_style_picker(ui, ctx.x, cy.round(), ctx.w);
            }
            cy += sp + 12.0;
        }
    }
    if matches(ctx.q, tr("颜色模式", "Color mode"), "") {
        if ctx.visible(cy, mode_tiles_h()) {
            draw_mode_card(ui, ctx.x, cy.round(), ctx.w);
        }
        cy += mode_tiles_h() + 12.0;
    }
    let rows = appearance_rows();
    let n = rows.iter().filter(|(t, d)| row_visible(ctx, t, d)).count();
    if n == 0 {
        *y = cy;
        return;
    }
    let g = tr("排版与格式", "Typography & format");
    if !matches(ctx.q, g, "") {
        *y = cy;
        return;
    }
    if ctx.visible(cy, GROUP_TITLE_H) {
        ui.painter.draw_text(
            g,
            Rect::new(ctx.x + 2.0, cy + 12.0, ctx.w - 4.0, 22.0),
            BASE_SEMI,
            TextAlign::Left,
            &ui.theme.text_1,
        );
    }
    cy += GROUP_TITLE_H;
    // Card holds only visible rows; compute height from count.
    let card = Rect::new(ctx.x, cy, ctx.w, n as f32 * ROW_H);
    if ctx.visible(cy, card.h) {
        kit::card(ui, card);
    }
    let mut ry = cy;
    let mut first = true;
    for (i, (title, desc)) in rows.iter().enumerate() {
        if !row_visible(ctx, title, desc) {
            continue;
        }
        if !first && ctx.visible(ry, 1.0) {
            ui.painter.draw_line(
                ctx.x + 16.0,
                ry.floor() + 0.5,
                ctx.x + ctx.w - 16.0,
                ry.floor() + 0.5,
                1.0,
                &kit::alpha(ui.theme.border, 0.6),
            );
        }
        first = false;
        match i {
            0 => {
                let opts = [tr("简体中文", "简体中文"), "English"];
                let sel = if ui.language == Language::EnUs { 1 } else { 0 };
                let w = kit::segmented_width(ui, &opts);
                setting_row(ui, ctx, ry, title, desc, w, |ui, r| {
                    kit::segmented(ui, r.x, r.y + (r.h - 32.0) * 0.5, &opts, sel, |k| {
                        UiAction::SetLanguage(if k == 0 {
                            Language::ZhCn
                        } else {
                            Language::EnUs
                        })
                    });
                });
            }
            1 => {
                let opts = ["95%", "100%", "110%"];
                let sel = match ui.font_scale_pct {
                    95 => 0,
                    110 => 2,
                    _ => 1,
                };
                let w = kit::segmented_width(ui, &opts);
                setting_row(ui, ctx, ry, title, desc, w, |ui, r| {
                    kit::segmented(ui, r.x, r.y + (r.h - 32.0) * 0.5, &opts, sel, |k| {
                        UiAction::SetFontScalePct([95, 100, 110][k])
                    });
                });
            }
            2 => {
                let opts = [
                    tr("紧凑", "Compact"),
                    tr("标准", "Standard"),
                    tr("宽松", "Comfortable"),
                ];
                let sel = (ui.row_density as usize).min(2);
                let w = kit::segmented_width(ui, &opts);
                setting_row(ui, ctx, ry, title, desc, w, |ui, r| {
                    kit::segmented(ui, r.x, r.y + (r.h - 32.0) * 0.5, &opts, sel, |k| {
                        UiAction::SetRowDensity(k as u8)
                    });
                });
            }
            _ => {
                let opts = ["KB", "KiB", "kB"];
                let sel = match ui.byte_unit {
                    ByteUnit::Legacy => 0,
                    ByteUnit::BinaryIec => 1,
                    ByteUnit::DecimalSi => 2,
                };
                let w = kit::segmented_width(ui, &opts);
                setting_row(ui, ctx, ry, title, desc, w, |ui, r| {
                    kit::segmented(ui, r.x, r.y + (r.h - 32.0) * 0.5, &opts, sel, |k| {
                        UiAction::SetByteUnit(match k {
                            0 => ByteUnit::Legacy,
                            1 => ByteUnit::BinaryIec,
                            _ => ByteUnit::DecimalSi,
                        })
                    });
                });
            }
        }
        ry += ROW_H;
    }
    *y = cy + card.h + 12.0;
}

// ── Widget content controls: metric order / tray icon style ─────────────────

fn metric_title_tag(metric: WidgetMetric) -> (&'static str, &'static str) {
    let ss = &velt_core::i18n::strings().ui_settings;
    match metric {
        WidgetMetric::Cpu => (ss.metric_row_cpu, "CPU"),
        WidgetMetric::Memory => (ss.metric_row_mem, "MEM"),
        WidgetMetric::Network => (ss.metric_row_net, "NET"),
        WidgetMetric::Gpu => (ss.metric_row_gpu, "GPU"),
        WidgetMetric::Disk => (ss.metric_row_disk, "DSK"),
        WidgetMetric::Npu => (ss.metric_row_npu, "NPU"),
        WidgetMetric::Temperature => (ss.metric_row_temp, "TEMP"),
        #[cfg(feature = "plus")]
        WidgetMetric::Power => (ss.metric_row_power, "PWR"),
        #[cfg(feature = "plus")]
        WidgetMetric::Fan => (ss.metric_row_fan, "FAN"),
    }
}

fn visible_metrics_for(
    ui: &VeltUi,
    mask: velt_core::MetricMask,
) -> ([WidgetMetric; WIDGET_METRIC_COUNT], usize) {
    let mut out = [WidgetMetric::Cpu; WIDGET_METRIC_COUNT];
    let mut count = 0usize;
    for &m in ui.widget_metric_order.as_slice() {
        if (m.bit() & mask) != 0 && count < out.len() {
            out[count] = m;
            count += 1;
        }
    }
    (out, count)
}

fn metric_group_visible(q: &str, order: WidgetMetricOrder, mask: velt_core::MetricMask) -> bool {
    if q.is_empty() {
        return true;
    }
    let ss = &velt_core::i18n::strings().ui_settings;
    if matches(q, ss.group_metric_order, ss.group_metric_order_hint) {
        return true;
    }
    if contains_ci(
        "metric metrics order visibility reorder drag show hide 指标 显示 内容 排序 顺序 拖拽 隐藏 网速 内存 温度 功耗 风扇",
        q,
    ) {
        return true;
    }
    for &m in order.as_slice() {
        if (m.bit() & mask) == 0 {
            continue;
        }
        let (title, tag) = metric_title_tag(m);
        if matches(q, title, tag) {
            return true;
        }
    }
    false
}

fn metric_group_h(mask: velt_core::MetricMask) -> f32 {
    GROUP_TITLE_H + mask.count_ones() as f32 * METRIC_ROW_H + 12.0
}

fn draw_metric_order_card(
    ui: &mut VeltUi,
    state: &AppState,
    ctx: &DetailCtx,
    y: &mut f32,
    is_taskbar: bool,
) {
    if !ctx.visible(*y, GROUP_TITLE_H) {
        // The card still contributes to scroll height even when offscreen.
    }
    let mask = if is_taskbar {
        TASKBAR_SUPPORTED_METRICS
    } else {
        FLOATING_SUPPORTED_METRICS
    };
    if !metric_group_visible(ctx.q, ui.widget_metric_order, mask) {
        return;
    }
    let (metrics, row_count) = visible_metrics_for(ui, mask);
    if row_count == 0 {
        return;
    }
    let ss = &velt_core::i18n::strings().ui_settings;
    let mut cy = *y;
    if ctx.visible(cy, GROUP_TITLE_H) {
        ui.painter.draw_text(
            ss.group_metric_order,
            Rect::new(ctx.x + 2.0, cy + 4.0, ctx.w - 4.0, 20.0),
            BASE_SEMI,
            TextAlign::Left,
            &ui.theme.text_1,
        );
        kit::draw_ellipsis(
            ui,
            ss.group_metric_order_hint,
            Rect::new(ctx.x + 2.0, cy + 22.0, ctx.w - 4.0, 16.0),
            SMALL,
            TextAlign::Left,
            &ui.theme.text_2,
        );
    }
    cy += GROUP_TITLE_H;
    let card_h = row_count as f32 * METRIC_ROW_H;
    let card = Rect::new(ctx.x, cy, ctx.w, card_h);
    if ctx.visible(cy, card_h) {
        kit::card(ui, card);
    }
    let grip_cx = card.x + 20.0;
    let checkbox_x = card.x + 34.0;
    let checkbox_w = 18.0;
    let grip_end_x = checkbox_x - 6.0;
    #[cfg(test)]
    {
        let mut bounds = ui.settings_row_bounds.borrow_mut();
        // kit::card already records visible Fluent shells. Keep exactly one
        // shell before its row bounds, also when the card is outside the viewport.
        if !ui.is_fluent() || !ctx.visible(cy, card_h) {
            bounds.push(card);
        }
        for i in 0..row_count {
            bounds.push(Rect::new(
                card.x,
                card.y + i as f32 * METRIC_ROW_H,
                card.w,
                METRIC_ROW_H,
            ));
        }
    }
    ui.metric_order_card = Some(crate::MetricOrderCardLayout {
        card,
        row_h: METRIC_ROW_H,
        is_taskbar,
        row_count,
        metrics,
        checkbox_x,
        checkbox_w,
        grip_end_x,
    });

    let active_metrics = if is_taskbar {
        ui.taskbar_display_metrics
    } else {
        ui.floating_pill_metrics
    };
    let enabled_count = active_metrics.count_within(mask);
    let preview_metrics = is_taskbar.then(|| ui.live_preview_pill_metrics(state));
    let active_drag = ui
        .metric_order_drag
        .filter(|d| d.active && d.is_taskbar == is_taskbar);

    let mut ry = card.y;
    for (visible_idx, &metric) in metrics[..row_count].iter().enumerate() {
        let bit = metric.bit();
        if visible_idx > 0 && ctx.visible(ry, 1.0) {
            ui.painter.draw_line(
                card.x + 16.0,
                ry.floor() + 0.5,
                card.x + card.w - 16.0,
                ry.floor() + 0.5,
                1.0,
                &kit::alpha(ui.theme.border, 0.6),
            );
        }
        let enabled = active_metrics.has(bit);
        let locked_last = enabled && enabled_count <= 1;
        let is_drag_source = active_drag.is_some_and(|d| d.metric == metric);
        let row_rect = Rect::new(card.x + 6.0, ry + 3.0, card.w - 12.0, METRIC_ROW_H - 6.0);
        let cb = Rect::new(
            checkbox_x,
            ry + (METRIC_ROW_H - checkbox_w) * 0.5,
            checkbox_w,
            checkbox_w,
        );
        let cb_hit = Rect::new(cb.x - 6.0, ry + 6.0, cb.w + 12.0, METRIC_ROW_H - 12.0);
        let row_hovered = active_drag.is_none()
            && !ui.any_overlay_open()
            && row_rect.contains(ui.hover_pos.0, ui.hover_pos.1);
        let cb_hovered = row_hovered && cb_hit.contains(ui.hover_pos.0, ui.hover_pos.1);

        if ctx.visible(ry, METRIC_ROW_H) {
            if is_drag_source {
                let slot = Rect::new(card.x + 8.0, ry + 4.0, card.w - 16.0, METRIC_ROW_H - 8.0);
                ui.painter
                    .fill_rounded_rect(slot, 6.0, &kit::alpha(ui.theme.accent, 0.08));
                ui.painter
                    .stroke_rounded_rect(slot, 6.0, 1.0, &kit::alpha(ui.theme.accent, 0.35));
            } else if row_hovered {
                ui.painter.fill_rounded_rect(row_rect, 6.0, &ui.theme.hover);
            }
            draw_metric_order_row_content(
                ui,
                card,
                ry,
                grip_cx,
                checkbox_x,
                checkbox_w,
                metric,
                is_taskbar,
                enabled,
                locked_last,
                row_hovered,
                cb_hovered,
                is_drag_source,
                false,
                preview_metrics,
            );
        }

        if !locked_last && active_drag.is_none() {
            let action = if is_taskbar {
                UiAction::ToggleTaskbarDisplayMetric(bit)
            } else {
                UiAction::ToggleFloatingPillMetric(bit)
            };
            ui.push_hit(cb_hit, action);
        }
        ry += METRIC_ROW_H;
    }

    if let Some(drag) = active_drag {
        let ghost_y = (drag.current_y - drag.pointer_offset_y)
            .clamp(card.y - 4.0, card.y + card_h - METRIC_ROW_H + 4.0);
        let ghost_r = Rect::new(
            card.x + 4.0,
            ghost_y + 2.0,
            card.w - 8.0,
            METRIC_ROW_H - 4.0,
        );
        let shadow = windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: if ui.theme.mode == ThemeMode::Dark {
                0.36
            } else {
                0.12
            },
        };
        ui.painter.fill_rounded_rect(
            Rect::new(ghost_r.x, ghost_r.y + 4.0, ghost_r.w, ghost_r.h),
            8.0,
            &shadow,
        );
        ui.painter.fill_rounded_rect(ghost_r, 8.0, &ui.theme.card);
        ui.painter
            .stroke_rounded_rect(ghost_r, 8.0, 1.5, &ui.theme.accent);
        let enabled = active_metrics.has(drag.metric.bit());
        let locked_last = enabled && enabled_count <= 1;
        draw_metric_order_row_content(
            ui,
            card,
            ghost_y,
            grip_cx,
            checkbox_x,
            checkbox_w,
            drag.metric,
            is_taskbar,
            enabled,
            locked_last,
            false,
            false,
            false,
            true,
            preview_metrics,
        );
        let line_y = (card.y + drag.target_insert_idx as f32 * METRIC_ROW_H)
            .clamp(card.y + 1.0, card.y + card_h - 1.0);
        let bar_x = card.x + 12.0;
        let bar_w = (card.w - 24.0).max(20.0);
        ui.painter.fill_rounded_rect(
            Rect::new(bar_x, line_y - 1.0, bar_w, 2.0),
            1.0,
            &ui.theme.accent,
        );
        ui.painter.fill_circle(bar_x, line_y, 3.0, &ui.theme.accent);
        ui.painter
            .fill_circle(bar_x + bar_w, line_y, 3.0, &ui.theme.accent);
    }

    cy += card_h + 12.0;
    *y = cy;
}

#[allow(clippy::too_many_arguments)]
fn draw_metric_order_row_content(
    ui: &mut VeltUi,
    card: Rect,
    ry: f32,
    grip_cx: f32,
    checkbox_x: f32,
    checkbox_w: f32,
    metric: WidgetMetric,
    is_taskbar: bool,
    enabled: bool,
    locked_last: bool,
    row_hovered: bool,
    cb_hovered: bool,
    dimmed_source: bool,
    is_ghost: bool,
    preview_metrics: Option<crate::pill::PillMetrics>,
) {
    let t = ui.theme;
    let cy = ry + METRIC_ROW_H * 0.5;

    let grip_col = if is_ghost {
        t.accent
    } else if dimmed_source {
        t.border_strong
    } else if row_hovered {
        t.text_2
    } else {
        t.text_3
    };
    for dy in [-4.2_f32, 0.0, 4.2] {
        for dx in [-2.2_f32, 2.2] {
            ui.painter
                .fill_circle(grip_cx + dx, cy + dy, 1.25, &grip_col);
        }
    }

    let cb = Rect::new(
        checkbox_x,
        ry + (METRIC_ROW_H - checkbox_w) * 0.5,
        checkbox_w,
        checkbox_w,
    );
    if enabled {
        let fill = if dimmed_source {
            t.border_strong
        } else if locked_last {
            kit::alpha(t.text_3, 0.55)
        } else {
            t.accent
        };
        ui.painter.fill_rounded_rect(cb, 4.0, &fill);
        ui.draw_checkmark(
            cb.x + cb.w * 0.5,
            cb.y + cb.h * 0.5,
            if locked_last {
                &t.text_2
            } else {
                &t.accent_inv
            },
        );
    } else {
        ui.painter.fill_rounded_rect(cb, 4.0, &t.subtle);
        let edge = if dimmed_source {
            t.border
        } else if cb_hovered {
            t.accent
        } else {
            t.text_3
        };
        ui.painter
            .stroke_rounded_rect(cb, 4.0, if cb_hovered { 1.5 } else { 1.0 }, &edge);
    }

    let (title, tag) = metric_title_tag(metric);
    let badge_w = if is_taskbar { 72.0 } else { 54.0 };
    let badge_r = Rect::new(
        card.x + card.w - 18.0 - badge_w,
        ry + (METRIC_ROW_H - 22.0) * 0.5,
        badge_w,
        22.0,
    );
    let title_x = checkbox_x + checkbox_w + 12.0;
    let title_w = (badge_r.x - title_x - 12.0).max(80.0);
    let title_col = if dimmed_source {
        t.text_3
    } else if enabled || is_ghost {
        t.text_1
    } else {
        t.text_2
    };
    kit::draw_ellipsis(
        ui,
        title,
        Rect::new(title_x, ry, title_w, METRIC_ROW_H),
        if enabled || is_ghost { BASE_MED } else { BASE },
        TextAlign::Left,
        &title_col,
    );

    let badge_bg = if is_ghost {
        t.card
    } else if enabled && !dimmed_source {
        t.accent_soft
    } else {
        t.subtle
    };
    ui.painter.fill_rounded_rect(badge_r, 6.0, &badge_bg);
    if is_ghost {
        ui.painter.stroke_rounded_rect(badge_r, 6.0, 1.0, &t.accent);
    }
    let badge_fg = if dimmed_source {
        t.text_3
    } else if enabled {
        t.text_2
    } else {
        t.text_3
    };
    if let Some(pm) = preview_metrics {
        let mut buf = kit::StackFmt::<24>::new();
        match metric {
            WidgetMetric::Cpu => {
                if let Some(c) = pm.cpu_pct {
                    let _ = write!(buf, "{c:.0}%");
                } else {
                    let _ = write!(buf, "—");
                }
            }
            WidgetMetric::Memory => {
                let _ = write!(buf, "{:.0}%", pm.mem_pct);
            }
            WidgetMetric::Network => {
                let _ = write!(
                    buf,
                    "{}",
                    crate::tabs::settings::net_speed_order_badge(ui.widget_net_speed_order)
                );
            }
            WidgetMetric::Gpu => {
                if let Some(g) = pm.gpu_pct {
                    let _ = write!(buf, "{g:.0}%");
                } else {
                    let _ = write!(buf, "{tag}");
                }
            }
            WidgetMetric::Disk => {
                if let Some(d) = pm.disk_pct {
                    let _ = write!(buf, "{d:.0}%");
                } else {
                    let _ = write!(buf, "{tag}");
                }
            }
            WidgetMetric::Npu => {
                if let Some(n) = pm.npu_pct {
                    let _ = write!(buf, "{n:.0}%");
                } else {
                    let _ = write!(buf, "{tag}");
                }
            }
            WidgetMetric::Temperature => {
                if let Some(temp) = pm.temp_celsius {
                    let _ = write!(buf, "{temp}°C");
                } else {
                    let _ = write!(buf, "{tag}");
                }
            }
            #[cfg(feature = "plus")]
            WidgetMetric::Power => {
                if let Some(w) = pm.power_watts {
                    let _ = write!(buf, "{w:.0}W");
                } else {
                    let _ = write!(buf, "{tag}");
                }
            }
            #[cfg(feature = "plus")]
            WidgetMetric::Fan => {
                if let Some(r) = pm.fan_rpm {
                    let _ = write!(buf, "{r}");
                } else {
                    let _ = write!(buf, "{tag}");
                }
            }
        }
        ui.painter.draw_text(
            buf.as_str(),
            badge_r,
            FontStyle::SmallMono,
            TextAlign::Center,
            &badge_fg,
        );
    } else {
        let mut buf = kit::StackFmt::<24>::new();
        if metric == WidgetMetric::Network {
            let _ = write!(
                buf,
                "{}",
                crate::tabs::settings::net_speed_order_badge(ui.widget_net_speed_order)
            );
        } else {
            let _ = write!(buf, "{tag}");
        }
        ui.painter.draw_text(
            buf.as_str(),
            badge_r,
            FontStyle::SmallMono,
            TextAlign::Center,
            &badge_fg,
        );
    }
}

fn tray_icon_styles() -> [(TrayIconStyle, &'static str, &'static str); 4] {
    let ss = &velt_core::i18n::strings().ui_settings;
    [
        (TrayIconStyle::AppIcon, ss.tray_app_title, ss.tray_app_desc),
        (
            TrayIconStyle::Sparkline,
            ss.tray_spark_title,
            ss.tray_spark_desc,
        ),
        (TrayIconStyle::Bar, ss.tray_bar_title, ss.tray_bar_desc),
        (TrayIconStyle::Number, ss.tray_num_title, ss.tray_num_desc),
    ]
}

fn tray_group_visible(q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    let ss = &velt_core::i18n::strings().ui_settings;
    if matches(q, ss.group_tray_icon, ss.group_tray_icon_hint) {
        return true;
    }
    if contains_ci("tray icon 托盘 动态图标 走势 占比柱 数字", q) {
        return true;
    }
    tray_icon_styles()
        .iter()
        .any(|(_, title, desc)| matches(q, title, desc))
}

fn tray_grid_height(inner_w: f32) -> f32 {
    let cols = if inner_w >= 540.0 { 4 } else { 2 };
    let rows = 4usize.div_ceil(cols);
    rows as f32 * TRAY_CARD_H + rows.saturating_sub(1) as f32 * TRAY_GAP
}

fn draw_tray_icon_styles(ui: &mut VeltUi, ctx: &DetailCtx, y: &mut f32) {
    if !tray_group_visible(ctx.q) {
        return;
    }
    let ss = &velt_core::i18n::strings().ui_settings;
    let mut cy = *y;
    if ctx.visible(cy, GROUP_TITLE_H) {
        ui.painter.draw_text(
            ss.group_tray_icon,
            Rect::new(ctx.x + 2.0, cy + 4.0, ctx.w - 4.0, 20.0),
            BASE_SEMI,
            TextAlign::Left,
            &ui.theme.text_1,
        );
        kit::draw_ellipsis(
            ui,
            ss.group_tray_icon_hint,
            Rect::new(ctx.x + 2.0, cy + 22.0, ctx.w - 4.0, 16.0),
            SMALL,
            TextAlign::Left,
            &ui.theme.text_2,
        );
    }
    cy += GROUP_TITLE_H;
    let cols = if ctx.w >= 540.0 { 4 } else { 2 };
    let card_w = ((ctx.w - TRAY_GAP * (cols - 1) as f32) / cols as f32).floor();
    let styles = tray_icon_styles();
    for (i, (style, title, desc)) in styles.iter().enumerate() {
        let row = i / cols;
        let col = i % cols;
        let cr = Rect::new(
            ctx.x + col as f32 * (card_w + TRAY_GAP),
            cy + row as f32 * (TRAY_CARD_H + TRAY_GAP),
            card_w,
            TRAY_CARD_H,
        );
        if !ctx.visible(cr.y, cr.h) {
            continue;
        }
        let selected = ui.tray_icon_style == *style;
        let hov = !ui.any_overlay_open() && cr.contains(ui.hover_pos.0, ui.hover_pos.1);
        kit::card(ui, cr);
        if selected {
            ui.painter
                .fill_rounded_rect(cr, RADIUS_XL, &ui.theme.accent_soft);
            ui.painter
                .stroke_rounded_rect(cr, RADIUS_XL, 1.6, &ui.theme.accent);
        } else if hov {
            ui.painter
                .stroke_rounded_rect(cr, RADIUS_XL, 1.0, &ui.theme.border_strong);
        }
        let icon_box = Rect::new(cr.x + 12.0, cr.y + 12.0, 26.0, 26.0);
        ui.painter
            .fill_rounded_rect(icon_box, 6.0, &ui.theme.subtle);
        ui.painter
            .stroke_rounded_rect(icon_box, 6.0, 1.0, &kit::alpha(ui.theme.border, 0.8));
        draw_fluent_tray_mini_icon(ui, icon_box, *style);
        if selected {
            ui.draw_checkmark(cr.x + cr.w - 18.0, cr.y + 24.0, &ui.theme.accent);
        }
        kit::draw_ellipsis(
            ui,
            title,
            Rect::new(cr.x + 12.0, cr.y + 46.0, (cr.w - 24.0).max(40.0), 20.0),
            BASE_MED,
            TextAlign::Left,
            &ui.theme.text_1,
        );
        kit::draw_ellipsis(
            ui,
            desc,
            Rect::new(cr.x + 12.0, cr.y + 68.0, (cr.w - 24.0).max(40.0), 16.0),
            SMALL,
            TextAlign::Left,
            &ui.theme.text_2,
        );
        ui.push_hit(cr, UiAction::SetTrayIconStyle(*style));
    }
    cy += tray_grid_height(ctx.w) + 12.0;
    *y = cy;
}

fn draw_fluent_tray_mini_icon(ui: &VeltUi, r: Rect, style: TrayIconStyle) {
    let t = ui.theme;
    match style {
        TrayIconStyle::AppIcon => {
            let heights = [5.0_f32, 12.0, 8.0, 4.0];
            let x0 = r.x + 6.5;
            let cy = r.y + r.h * 0.5;
            for (i, h) in heights.into_iter().enumerate() {
                ui.painter.fill_rounded_rect(
                    Rect::new(x0 + i as f32 * 3.6, cy - h * 0.5, 2.2, h),
                    1.1,
                    &t.text_1,
                );
            }
        }
        TrayIconStyle::Sparkline => {
            ui.painter
                .draw_line(r.x + 4.5, r.y + 18.0, r.x + 9.5, r.y + 12.0, 1.6, &t.accent);
            ui.painter.draw_line(
                r.x + 9.5,
                r.y + 12.0,
                r.x + 14.5,
                r.y + 15.5,
                1.6,
                &t.accent,
            );
            ui.painter.draw_line(
                r.x + 14.5,
                r.y + 15.5,
                r.x + 21.0,
                r.y + 8.0,
                1.6,
                &t.accent,
            );
        }
        TrayIconStyle::Bar => {
            ui.painter.fill_rounded_rect(
                Rect::new(r.x + 6.5, r.y + 11.0, 5.0, 10.0),
                1.5,
                &t.text_1,
            );
            ui.painter.fill_rounded_rect(
                Rect::new(r.x + 14.5, r.y + 7.0, 5.0, 14.0),
                1.5,
                &t.text_2,
            );
        }
        TrayIconStyle::Number => {
            ui.painter
                .draw_text("23", r, FontStyle::SmallMono, TextAlign::Center, &t.text_1);
        }
    }
}

// ── Category 1: Floating widget ─────────────────────────────────────────────

fn widget_rows() -> [(&'static str, &'static str); 8] {
    [
        (
            tr("浮窗形态", "Widget form"),
            tr("条状 / 卡片 / 极简 / 圆环", "Bar / Card / Slim / Rings"),
        ),
        (
            tr("材质", "Material"),
            tr(
                "跟随主题、亚克力磨砂或碳黑",
                "Follow theme, frosted acrylic or carbon dark",
            ),
        ),
        (
            tr("不透明度", "Opacity"),
            tr("浮窗底板的透明度", "Backplate opacity"),
        ),
        (
            tr("尺寸", "Size"),
            tr("浮窗的密度与留白", "Density and padding"),
        ),
        (
            tr("网速上下行排布", "Network speed order"),
            tr(
                "同步应用于桌面浮窗与任务栏的双行网速",
                "Synced across floating and taskbar dual-line speeds",
            ),
        ),
        (
            tr("显示标签", "Show labels"),
            tr(
                "在数值旁显示 CPU / 内存等标签",
                "Show CPU / memory labels beside values",
            ),
        ),
        (
            tr("进度条", "Bars"),
            tr(
                "在浮窗内绘制占用进度条",
                "Draw utilization bars inside the widget",
            ),
        ),
        (
            tr("双击行为", "Double-click action"),
            tr("双击浮窗时执行的动作", "Action performed on double-click"),
        ),
    ]
}

fn widget_behavior_rows() -> [(&'static str, &'static str); 5] {
    [
        (
            tr("启用桌面浮窗", "Enable floating widget"),
            tr("在桌面上常驻显示读数", "Keep a readout on the desktop"),
        ),
        (
            tr("贴边吸附", "Snap to edges"),
            tr(
                "拖动松手后吸附到最近的屏幕边缘",
                "Snap to the nearest screen edge on release",
            ),
        ),
        (
            tr("锁定位置", "Lock position"),
            tr("禁止拖动浮窗", "Prevent dragging the widget"),
        ),
        (
            tr("点击穿透", "Click-through"),
            tr("鼠标事件穿过浮窗", "Let mouse input pass through"),
        ),
        (
            tr("全屏时自动隐藏", "Auto-hide in fullscreen"),
            tr(
                "进入全屏应用时收起浮窗",
                "Hide while a fullscreen app is active",
            ),
        ),
    ]
}

fn draw_cat_widget(ui: &mut VeltUi, state: &AppState, ctx: &DetailCtx, y: &mut f32) {
    let mut cy = *y;
    // Preview stage card.
    let stage_h = 280.0;
    let stage_title = tr("预览", "Preview");
    if ctx.visible(cy, stage_h) {
        let r = Rect::new(ctx.x, cy.round(), ctx.w, stage_h);
        let _ = stage_title;
        draw_widget_stage(ui, state, r);
    }
    cy += stage_h + 12.0;

    let rows = widget_rows();
    let n = rows.iter().filter(|(t, d)| row_visible(ctx, t, d)).count();
    if n > 0 {
        let g = tr("浮窗外观", "Widget appearance");
        if ctx.visible(cy, GROUP_TITLE_H) {
            ui.painter.draw_text(
                g,
                Rect::new(ctx.x + 2.0, cy + 12.0, ctx.w - 4.0, 22.0),
                BASE_SEMI,
                TextAlign::Left,
                &ui.theme.text_1,
            );
        }
        cy += GROUP_TITLE_H;
        let card = Rect::new(ctx.x, cy, ctx.w, n as f32 * ROW_H);
        if ctx.visible(cy, card.h) {
            kit::card(ui, card);
        }
        let mut ry = cy;
        let mut first = true;
        for (i, (title, desc)) in rows.iter().enumerate() {
            if !row_visible(ctx, title, desc) {
                continue;
            }
            if !first && ctx.visible(ry, 1.0) {
                ui.painter.draw_line(
                    ctx.x + 16.0,
                    ry.floor() + 0.5,
                    ctx.x + ctx.w - 16.0,
                    ry.floor() + 0.5,
                    1.0,
                    &kit::alpha(ui.theme.border, 0.6),
                );
            }
            first = false;
            match i {
                0 => {
                    let opts = [
                        tr("条状", "Bar"),
                        tr("卡片", "Card"),
                        tr("极简", "Slim"),
                        tr("圆环", "Rings"),
                    ];
                    let sel = (ui.floating_pill_style as usize).min(3);
                    let w = kit::segmented_width(ui, &opts);
                    setting_row(ui, ctx, ry, title, desc, w, |ui, r| {
                        kit::segmented(ui, r.x, r.y + (r.h - 32.0) * 0.5, &opts, sel, |k| {
                            UiAction::SetFloatingPillStyle(k as u8)
                        });
                    });
                }
                1 => {
                    let opts = [
                        tr("跟随主题", "Theme"),
                        tr("磨砂", "Frosted"),
                        tr("碳黑", "Carbon"),
                    ];
                    let sel = ui.floating_pill_surface.as_u8() as usize;
                    let w = kit::segmented_width(ui, &opts);
                    setting_row(ui, ctx, ry, title, desc, w, |ui, r| {
                        kit::segmented(ui, r.x, r.y + (r.h - 32.0) * 0.5, &opts, sel, |k| {
                            UiAction::SetFloatingPillSurface(PillSurface::from_u8(k as u8))
                        });
                    });
                }
                2 => {
                    let opts = ["70%", "85%", "95%", "100%"];
                    let vals = [70u8, 85, 95, 100];
                    let cur = ui.floating_pill_opacity;
                    let sel = vals.iter().position(|&v| v == cur).unwrap_or(3);
                    let w = kit::segmented_width(ui, &opts);
                    setting_row(ui, ctx, ry, title, desc, w, |ui, r| {
                        kit::segmented(ui, r.x, r.y + (r.h - 32.0) * 0.5, &opts, sel, |k| {
                            UiAction::SetFloatingPillOpacity(vals[k])
                        });
                    });
                }
                3 => {
                    let opts = [
                        tr("紧凑", "Compact"),
                        tr("标准", "Standard"),
                        tr("舒适", "Comfortable"),
                    ];
                    let sel = match ui.widget_density {
                        WidgetDensity::Compact => 0,
                        WidgetDensity::Comfortable => 2,
                        _ => 1,
                    };
                    let w = kit::segmented_width(ui, &opts);
                    setting_row(ui, ctx, ry, title, desc, w, |ui, r| {
                        kit::segmented(ui, r.x, r.y + (r.h - 32.0) * 0.5, &opts, sel, |k| {
                            UiAction::SetWidgetDensity(match k {
                                0 => WidgetDensity::Compact,
                                2 => WidgetDensity::Comfortable,
                                _ => WidgetDensity::Standard,
                            })
                        });
                    });
                }
                4 => {
                    let ss = &velt_core::i18n::strings().ui_settings;
                    let opts = [ss.net_order_upload_top, ss.net_order_download_top];
                    let sel = if ui.widget_net_speed_order == NetSpeedOrder::UploadTop {
                        0
                    } else {
                        1
                    };
                    let w = kit::segmented_width(ui, &opts);
                    setting_row(ui, ctx, ry, title, desc, w, |ui, r| {
                        kit::segmented(ui, r.x, r.y + (r.h - 32.0) * 0.5, &opts, sel, |k| {
                            UiAction::SetWidgetNetSpeedOrder(if k == 0 {
                                NetSpeedOrder::UploadTop
                            } else {
                                NetSpeedOrder::DownloadTop
                            })
                        });
                    });
                }
                5 => {
                    let on = ui.widget_show_labels;
                    setting_row(ui, ctx, ry, title, desc, 40.0, |ui, r| {
                        switch_at(ui, r, on, UiAction::ToggleWidgetShowLabels);
                    });
                }
                6 => {
                    let on = ui.floating_pill_show_bars;
                    setting_row(ui, ctx, ry, title, desc, 40.0, |ui, r| {
                        switch_at(ui, r, on, UiAction::ToggleFloatingPillShowBars);
                    });
                }
                _ => {
                    let opts = [
                        tr("打开主窗口", "Open Velt"),
                        tr("清理内存", "Clean memory"),
                        tr("切换形态", "Cycle form"),
                    ];
                    let sel = match ui.floating_pill_dblclick {
                        PillDoubleClickAction::OpenMain => 0,
                        PillDoubleClickAction::CleanMemory => 1,
                        PillDoubleClickAction::CycleStyle => 2,
                    };
                    let w = kit::segmented_width(ui, &opts);
                    setting_row(ui, ctx, ry, title, desc, w, |ui, r| {
                        kit::segmented(ui, r.x, r.y + (r.h - 32.0) * 0.5, &opts, sel, |k| {
                            UiAction::SetFloatingPillDblClick(match k {
                                0 => PillDoubleClickAction::OpenMain,
                                1 => PillDoubleClickAction::CleanMemory,
                                _ => PillDoubleClickAction::CycleStyle,
                            })
                        });
                    });
                }
            }
            ry += ROW_H;
        }
        cy += card.h + 12.0;
    }

    draw_metric_order_card(ui, state, ctx, &mut cy, false);

    let rows = widget_behavior_rows();
    let n = rows.iter().filter(|(t, d)| row_visible(ctx, t, d)).count();
    if n > 0 {
        let g = tr("行为", "Behavior");
        if ctx.visible(cy, GROUP_TITLE_H) {
            ui.painter.draw_text(
                g,
                Rect::new(ctx.x + 2.0, cy + 12.0, ctx.w - 4.0, 22.0),
                BASE_SEMI,
                TextAlign::Left,
                &ui.theme.text_1,
            );
        }
        cy += GROUP_TITLE_H;
        let card = Rect::new(ctx.x, cy, ctx.w, n as f32 * ROW_H);
        if ctx.visible(cy, card.h) {
            kit::card(ui, card);
        }
        let mut ry = cy;
        let mut first = true;
        for (i, (title, desc)) in rows.iter().enumerate() {
            if !row_visible(ctx, title, desc) {
                continue;
            }
            if !first && ctx.visible(ry, 1.0) {
                ui.painter.draw_line(
                    ctx.x + 16.0,
                    ry.floor() + 0.5,
                    ctx.x + ctx.w - 16.0,
                    ry.floor() + 0.5,
                    1.0,
                    &kit::alpha(ui.theme.border, 0.6),
                );
            }
            first = false;
            let on = match i {
                0 => ui.floating_pill_enabled,
                1 => ui.floating_pill_snap_edge,
                2 => ui.floating_pill_locked,
                3 => ui.pill_click_through,
                _ => ui.floating_pill_auto_hide_fullscreen,
            };
            let act = match i {
                0 => UiAction::ToggleFloatingPill,
                1 => UiAction::ToggleFloatingPillSnapEdge,
                2 => UiAction::ToggleFloatingPillLocked,
                3 => UiAction::TogglePillClickThrough,
                _ => UiAction::ToggleFloatingPillAutoHide,
            };
            setting_row(ui, ctx, ry, title, desc, 40.0, |ui, r| {
                switch_at(ui, r, on, act);
            });
            ry += ROW_H;
        }
        cy += card.h + 12.0;
    }
    *y = cy;
}

fn draw_widget_stage(ui: &mut VeltUi, state: &AppState, r: Rect) {
    // Wallpaper stage: layered horizon/mica reflecting the current theme.
    let t = ui.theme;
    let clip = ui.painter.push_clip(r);
    ui.painter.fill_rounded_rect(r, RADIUS_XL, &t.sky);
    if t.style() == crate::themes::ThemeStyle::Fluent {
        ui.painter.fill_radial_glow(
            r.x + r.w * 0.24,
            r.y + r.h * 0.16,
            r.w * 0.5,
            r.h * 0.7,
            &t.mica_a,
            0.6,
        );
        ui.painter.fill_radial_glow(
            r.x + r.w * 0.84,
            r.y + r.h * 0.88,
            r.w * 0.5,
            r.h * 0.65,
            &t.mica_b,
            0.6,
        );
    } else {
        ui.painter
            .fill_rounded_rect(Rect::new(r.x, r.y, r.w, r.h * 0.55), RADIUS_XL, &t.sky_top);
        ui.painter.fill_ellipse_rect(
            Rect::new(r.x - r.w * 0.2, r.y + r.h * 0.55, r.w * 1.4, r.h * 1.1),
            &t.surface,
        );
    }
    // Preview pill (uses the real widget renderer).
    let cfg = crate::pill::PillDisplayConfig {
        style: crate::pill::PillStyle::from_u8(ui.floating_pill_style),
        surface: ui.floating_pill_surface,
        byte_unit: ui.byte_unit,
        metrics: ui.floating_pill_metrics,
        show_bars: ui.floating_pill_show_bars,
        net_speed_order: ui.widget_net_speed_order,
        metric_order: ui.widget_metric_order,
        density: ui.widget_density,
        opacity_pct: ui.floating_pill_opacity,
        show_labels: ui.widget_show_labels,
    };
    let metrics = ui.live_preview_pill_metrics(state);
    let theme_for_pill = if ui.pill_preview_dark {
        TkTheme::for_theme(
            ui.theme.id,
            ThemeMode::Dark,
            ui.accent_color,
            ui.custom_accent_hex,
        )
    } else {
        TkTheme::for_theme(
            ui.theme.id,
            ThemeMode::Light,
            ui.accent_color,
            ui.custom_accent_hex,
        )
    };
    let (pw, ph) = crate::pill::pill_dimensions_for_theme(
        &theme_for_pill,
        &cfg,
        metrics.gpu_pct.is_some(),
        metrics.disk_pct.is_some(),
    );
    let stage = Rect::new(r.x + 10.0, r.y + 52.0, (r.w - 20.0).max(1.0), r.h - 64.0);
    let preview = ui.painter.fit_preview(stage, pw, ph);
    let pill_r = Rect::new(0.0, 0.0, pw, ph);
    let mut text_buf = std::mem::take(&mut ui.label_buf);
    text_buf.clear();
    let mut clean_btn: Option<Rect> = None;
    crate::pill::draw_floating_pill_widget(
        &ui.painter,
        &theme_for_pill,
        pill_r,
        &cfg,
        metrics,
        metrics.cpu_pct.unwrap_or_default(),
        metrics.mem_pct,
        &mut text_buf,
        None,
        Some(&mut clean_btn),
    );
    ui.label_buf = text_buf;
    drop(preview);
    ui.painter.stroke_rounded_rect(r, RADIUS_XL, 1.0, &t.border);
    // Light / dark stage toggle.
    let opts = [tr("浅色", "Light"), tr("深色", "Dark")];
    let mode_w = kit::segmented_width(ui, &opts);
    let lr = Rect::new(r.x + r.w - mode_w - 12.0, r.y + 12.0, mode_w, 30.0);
    let sel = if ui.pill_preview_dark { 1 } else { 0 };
    kit::segmented(ui, lr.x, lr.y, &opts, sel, |k| {
        UiAction::SetPillPreviewDark(k == 1)
    });
    // Visible show/hide control mirroring the Paper widget stage so the
    // floating desktop pill can be closed from the top of the category.
    let ss = &velt_core::i18n::strings().ui_settings;
    let pill_on = ui.floating_pill_enabled;
    let pill_lbl = if pill_on {
        ss.pill_btn_hide
    } else {
        ss.pill_btn_show
    };
    let pill_btn_w = kit::button_width(ui, pill_lbl, None, true);
    let pill_btn_r = Rect::new(lr.x - 8.0 - pill_btn_w, r.y + 12.0, pill_btn_w, 30.0);
    kit::button(
        ui,
        pill_btn_r,
        pill_lbl,
        None,
        if pill_on {
            kit::ButtonTone::Standard
        } else {
            kit::ButtonTone::Accent
        },
        true,
        true,
        UiAction::ToggleFloatingPill,
    );
    drop(clip);
    let _ = SECTION;
}

// ── Category 2: Taskbar ─────────────────────────────────────────────────────

fn taskbar_rows() -> [(&'static str, &'static str); 8] {
    [
        (
            tr("在任务栏显示读数", "Show taskbar readout"),
            tr(
                "把实时读数嵌入 Windows 任务栏",
                "Embed live readouts into the Windows taskbar",
            ),
        ),
        (
            tr("排布", "Layout"),
            tr("单行、双行或分离双行", "Single row, dual row or split dual"),
        ),
        (
            tr("位置", "Side"),
            tr("左、中、右停靠", "Dock left, center or right"),
        ),
        (
            tr("显示器", "Display"),
            tr(
                "选择状态栏停靠的显示器任务栏",
                "Choose which display's taskbar hosts the readout",
            ),
        ),
        (
            tr("字号", "Font scale"),
            tr("任务栏读数的文字缩放", "Text scale of the taskbar readout"),
        ),
        (
            tr("网速上下行排布", "Network speed order"),
            tr(
                "同步应用于桌面浮窗与任务栏的双行网速",
                "Synced across floating and taskbar dual-line speeds",
            ),
        ),
        (
            velt_core::i18n::strings()
                .ui_settings
                .row_taskbar_tray_preview_title,
            velt_core::i18n::strings()
                .ui_settings
                .row_taskbar_tray_preview_desc,
        ),
        (
            tr("全屏时自动隐藏", "Auto-hide in fullscreen"),
            tr(
                "进入全屏应用时收起任务栏读数",
                "Hide while a fullscreen app is active",
            ),
        ),
    ]
}

fn draw_cat_taskbar(ui: &mut VeltUi, state: &AppState, ctx: &DetailCtx, y: &mut f32) {
    let rows = taskbar_rows();
    let n = rows.iter().filter(|(t, d)| row_visible(ctx, t, d)).count();
    let mut cy = *y;
    if n > 0 {
        let g = tr("任务栏读数", "Taskbar readout");
        if ctx.visible(cy, GROUP_TITLE_H) {
            ui.painter.draw_text(
                g,
                Rect::new(ctx.x + 2.0, cy + 12.0, ctx.w - 4.0, 22.0),
                BASE_SEMI,
                TextAlign::Left,
                &ui.theme.text_1,
            );
        }
        cy += GROUP_TITLE_H;
        let card = Rect::new(ctx.x, cy, ctx.w, n as f32 * ROW_H);
        if ctx.visible(cy, card.h) {
            kit::card(ui, card);
        }
        let mut ry = cy;
        let mut first = true;
        for (i, (title, desc)) in rows.iter().enumerate() {
            if !row_visible(ctx, title, desc) {
                continue;
            }
            if !first && ctx.visible(ry, 1.0) {
                ui.painter.draw_line(
                    ctx.x + 16.0,
                    ry.floor() + 0.5,
                    ctx.x + ctx.w - 16.0,
                    ry.floor() + 0.5,
                    1.0,
                    &kit::alpha(ui.theme.border, 0.6),
                );
            }
            first = false;
            match i {
                0 => {
                    let on = ui.taskbar_display_enabled;
                    setting_row(ui, ctx, ry, title, desc, 40.0, |ui, r| {
                        switch_at(ui, r, on, UiAction::ToggleTaskbarDisplay);
                    });
                }
                1 => {
                    let opts = [
                        tr("单行", "Single"),
                        tr("双行", "Dual row"),
                        tr("分离双行", "Split"),
                    ];
                    let sel = ui.taskbar_layout_mode.as_u8() as usize;
                    let w = kit::segmented_width(ui, &opts);
                    setting_row(ui, ctx, ry, title, desc, w, |ui, r| {
                        kit::segmented(ui, r.x, r.y + (r.h - 32.0) * 0.5, &opts, sel, |k| {
                            UiAction::SetTaskbarLayoutMode(TaskbarLayoutMode::from_u8(k as u8))
                        });
                    });
                }
                2 => {
                    let opts = [tr("左", "Left"), tr("中", "Center"), tr("右", "Right")];
                    let sel = (ui.taskbar_display_side as usize).min(2);
                    let w = kit::segmented_width(ui, &opts);
                    setting_row(ui, ctx, ry, title, desc, w, |ui, r| {
                        kit::segmented(ui, r.x, r.y + (r.h - 32.0) * 0.5, &opts, sel, |k| {
                            UiAction::SetTaskbarDisplaySide(k as u8)
                        });
                    });
                }
                3 => {
                    let count = (ui.taskbar_monitor_count as usize).clamp(1, 4);
                    let opts = [
                        tr("显示器 1", "Display 1"),
                        tr("显示器 2", "Display 2"),
                        tr("显示器 3", "Display 3"),
                        tr("显示器 4", "Display 4"),
                    ];
                    let opts = &opts[..count];
                    let sel = (ui.taskbar_display_monitor as usize).min(count - 1);
                    let w = kit::segmented_width(ui, opts);
                    setting_row(ui, ctx, ry, title, desc, w, |ui, r| {
                        kit::segmented(ui, r.x, r.y + (r.h - 32.0) * 0.5, opts, sel, |k| {
                            UiAction::SetTaskbarDisplayMonitor(k as u8)
                        });
                    });
                }
                4 => {
                    let opts = ["100%", "115%", "130%", "150%"];
                    let vals = [100u8, 115, 130, 150];
                    let sel = vals
                        .iter()
                        .position(|&v| v == ui.taskbar_font_scale_pct)
                        .unwrap_or(0);
                    let w = kit::segmented_width(ui, &opts);
                    setting_row(ui, ctx, ry, title, desc, w, |ui, r| {
                        kit::segmented(ui, r.x, r.y + (r.h - 32.0) * 0.5, &opts, sel, |k| {
                            UiAction::SetTaskbarFontScale(vals[k])
                        });
                    });
                }
                5 => {
                    let ss = &velt_core::i18n::strings().ui_settings;
                    let opts = [ss.net_order_upload_top, ss.net_order_download_top];
                    let sel = if ui.widget_net_speed_order == NetSpeedOrder::UploadTop {
                        0
                    } else {
                        1
                    };
                    let w = kit::segmented_width(ui, &opts);
                    setting_row(ui, ctx, ry, title, desc, w, |ui, r| {
                        kit::segmented(ui, r.x, r.y + (r.h - 32.0) * 0.5, &opts, sel, |k| {
                            UiAction::SetWidgetNetSpeedOrder(if k == 0 {
                                NetSpeedOrder::UploadTop
                            } else {
                                NetSpeedOrder::DownloadTop
                            })
                        });
                    });
                }
                6 => {
                    let on = ui.taskbar_show_tray_preview;
                    setting_row(ui, ctx, ry, title, desc, 40.0, |ui, r| {
                        switch_at(ui, r, on, UiAction::ToggleTaskbarShowTrayPreview);
                    });
                }
                _ => {
                    let on = ui.taskbar_display_auto_hide_fullscreen;
                    setting_row(ui, ctx, ry, title, desc, 40.0, |ui, r| {
                        switch_at(ui, r, on, UiAction::ToggleTaskbarDisplayAutoHide);
                    });
                }
            }
            ry += ROW_H;
        }
        cy += card.h + 12.0;
    }
    draw_metric_order_card(ui, state, ctx, &mut cy, true);
    draw_tray_icon_styles(ui, ctx, &mut cy);
    *y = cy;
}

// ── Category 3: Monitoring & rules ──────────────────────────────────────────

fn monitor_rows() -> [(&'static str, &'static str); 8] {
    [
        (
            tr("刷新节拍", "Sample interval"),
            tr("后台采样的刷新频率", "Background sampling cadence"),
        ),
        (
            tr("CPU 告警阈值", "CPU alert threshold"),
            tr(
                "超过该占用率时高亮提醒",
                "Highlight when utilization exceeds this level",
            ),
        ),
        (
            tr("内存告警阈值", "Memory alert threshold"),
            tr(
                "超过该占用率时高亮提醒",
                "Highlight when utilization exceeds this level",
            ),
        ),
        (
            tr("CPU 口径", "CPU basis"),
            tr(
                "使用处理器实用程序或时间百分比",
                "Use processor utility or time percentage",
            ),
        ),
        (
            tr("悬停暂停排序", "Pause sorting on hover"),
            tr(
                "鼠标停在表头时冻结行顺序",
                "Freeze row order while hovering the list",
            ),
        ),
        (
            tr("检测异常进程", "Detect abnormal processes"),
            tr(
                "识别疑似泄漏或异常的进程",
                "Flag processes that look like leaks or anomalies",
            ),
        ),
        (
            tr("全屏时降低采样", "Throttle sampling in fullscreen"),
            tr(
                "全屏应用运行时减少采样开销",
                "Reduce sampling cost during fullscreen apps",
            ),
        ),
        (
            tr("全屏时静默告警", "Silence alerts in fullscreen"),
            tr(
                "全屏应用运行时不再弹出告警",
                "Suppress alerts during fullscreen apps",
            ),
        ),
    ]
}

fn monitor_presets_visible(q: &str) -> bool {
    let ss = &velt_core::i18n::strings().ui_settings;
    matches(q, ss.group_presets, ss.group_presets_hint)
}

fn draw_cat_monitor(ui: &mut VeltUi, _state: &AppState, ctx: &DetailCtx, y: &mut f32) {
    let ss = &velt_core::i18n::strings().ui_settings;
    let mut cy = *y;
    // Monitoring presets.
    if monitor_presets_visible(ctx.q) {
        if ctx.visible(cy, GROUP_TITLE_H) {
            ui.painter.draw_text(
                ss.group_presets,
                Rect::new(ctx.x + 2.0, cy + 12.0, ctx.w - 4.0, 22.0),
                BASE_SEMI,
                TextAlign::Left,
                &ui.theme.text_1,
            );
        }
        cy += GROUP_TITLE_H;
        let cols = if ctx.w >= 540.0 { 3 } else { 1 };
        let gap = 10.0;
        let card_w = if cols == 3 {
            ((ctx.w - gap * 2.0) / 3.0).floor()
        } else {
            ctx.w
        };
        let card_h = 84.0;
        let active_preset = if ui.sample_interval_ms == 500 && ui.cpu_alert_threshold == 70 {
            Some(1u8)
        } else if ui.sample_interval_ms == 2000 && !ui.leak_detection_enabled {
            Some(2u8)
        } else if ui.sample_interval_ms == 1000 && ui.cpu_alert_threshold == 85 {
            Some(0u8)
        } else {
            None
        };
        let presets = [
            (0u8, ss.preset_balanced_title, ss.preset_balanced_desc),
            (1u8, ss.preset_dev_title, ss.preset_dev_desc),
            (2u8, ss.preset_game_title, ss.preset_game_desc),
        ];
        let total_h = if cols == 3 {
            card_h
        } else {
            3.0 * card_h + 16.0
        };
        if ctx.visible(cy, total_h) {
            for (i, (id, title, desc)) in presets.iter().enumerate() {
                let cx = if cols == 3 {
                    ctx.x + i as f32 * (card_w + gap)
                } else {
                    ctx.x
                };
                let py = if cols == 3 {
                    cy
                } else {
                    cy + i as f32 * (card_h + 8.0)
                };
                let cr = Rect::new(cx, py.round(), card_w, card_h);
                kit::card(ui, cr);
                let selected = active_preset == Some(*id);
                if selected {
                    ui.painter
                        .stroke_rounded_rect(cr, RADIUS_XL, 1.6, &ui.theme.accent);
                } else if hovered_rect(ui, cr) {
                    ui.painter
                        .stroke_rounded_rect(cr, RADIUS_XL, 1.0, &ui.theme.card_line);
                }
                ui.painter.draw_text(
                    title,
                    Rect::new(cr.x + 14.0, cr.y + 14.0, (cr.w - 52.0).max(60.0), 20.0),
                    BASE_SEMI,
                    TextAlign::Left,
                    &ui.theme.text_1,
                );
                kit::draw_ellipsis(
                    ui,
                    desc,
                    Rect::new(cr.x + 14.0, cr.y + 38.0, (cr.w - 28.0).max(60.0), 34.0),
                    SMALL,
                    TextAlign::Left,
                    &ui.theme.text_2,
                );
                if selected {
                    kit::draw_icon(
                        ui,
                        Icon::Check,
                        Rect::new(cr.x + cr.w - 30.0, cr.y + 16.0, 16.0, 16.0),
                        ui.theme.accent,
                    );
                }
                ui.push_hit(cr, UiAction::ApplyMonitorPreset(*id));
            }
        }
        cy += total_h + 12.0;
    }

    let rows = monitor_rows();
    let n = rows.iter().filter(|(t, d)| row_visible(ctx, t, d)).count();
    if n > 0 {
        let g = tr("监控", "Monitoring");
        if ctx.visible(cy, GROUP_TITLE_H) {
            ui.painter.draw_text(
                g,
                Rect::new(ctx.x + 2.0, cy + 12.0, ctx.w - 4.0, 22.0),
                BASE_SEMI,
                TextAlign::Left,
                &ui.theme.text_1,
            );
        }
        cy += GROUP_TITLE_H;
        let card = Rect::new(ctx.x, cy, ctx.w, n as f32 * ROW_H);
        if ctx.visible(cy, card.h) {
            kit::card(ui, card);
        }
        let mut ry = cy;
        let mut first = true;
        for (i, (title, desc)) in rows.iter().enumerate() {
            if !row_visible(ctx, title, desc) {
                continue;
            }
            if !first && ctx.visible(ry, 1.0) {
                ui.painter.draw_line(
                    ctx.x + 16.0,
                    ry.floor() + 0.5,
                    ctx.x + ctx.w - 16.0,
                    ry.floor() + 0.5,
                    1.0,
                    &kit::alpha(ui.theme.border, 0.6),
                );
            }
            first = false;
            match i {
                0 => {
                    let opts = ["0.5 s", "1 s", "2 s"];
                    let vals = [500u64, 1000, 2000];
                    let sel = vals
                        .iter()
                        .position(|&v| v == ui.sample_interval_ms)
                        .unwrap_or(1);
                    let w = kit::segmented_width(ui, &opts);
                    setting_row(ui, ctx, ry, title, desc, w, |ui, r| {
                        kit::segmented(ui, r.x, r.y + (r.h - 32.0) * 0.5, &opts, sel, |k| {
                            UiAction::SetSampleInterval(vals[k])
                        });
                    });
                }
                1 => {
                    let opts = ["70%", "85%", "95%"];
                    let vals = [70u8, 85, 95];
                    let sel = vals
                        .iter()
                        .position(|&v| v == ui.cpu_alert_threshold)
                        .unwrap_or(1);
                    let w = kit::segmented_width(ui, &opts);
                    setting_row(ui, ctx, ry, title, desc, w, |ui, r| {
                        kit::segmented(ui, r.x, r.y + (r.h - 32.0) * 0.5, &opts, sel, |k| {
                            UiAction::SetCpuAlertThreshold(vals[k])
                        });
                    });
                }
                2 => {
                    let opts = ["75%", "85%", "90%"];
                    let vals = [75u8, 85, 90];
                    let sel = vals
                        .iter()
                        .position(|&v| v == ui.mem_alert_threshold)
                        .unwrap_or(1);
                    let w = kit::segmented_width(ui, &opts);
                    setting_row(ui, ctx, ry, title, desc, w, |ui, r| {
                        kit::segmented(ui, r.x, r.y + (r.h - 32.0) * 0.5, &opts, sel, |k| {
                            UiAction::SetMemAlertThreshold(vals[k])
                        });
                    });
                }
                3 => {
                    let opts = [tr("时间", "Time"), tr("实用程序", "Utility")];
                    let sel = if ui.cpu_use_utility { 1 } else { 0 };
                    let w = kit::segmented_width(ui, &opts);
                    setting_row(ui, ctx, ry, title, desc, w, |ui, r| {
                        kit::segmented(ui, r.x, r.y + (r.h - 32.0) * 0.5, &opts, sel, |k| {
                            if k != sel {
                                UiAction::ToggleCpuUseUtility
                            } else {
                                UiAction::None
                            }
                        });
                    });
                }
                4 => {
                    let on = ui.hover_pause_sort;
                    setting_row(ui, ctx, ry, title, desc, 40.0, |ui, r| {
                        switch_at(ui, r, on, UiAction::ToggleHoverPauseSort);
                    });
                }
                5 => {
                    let on = ui.leak_detection_enabled;
                    setting_row(ui, ctx, ry, title, desc, 40.0, |ui, r| {
                        switch_at(ui, r, on, UiAction::ToggleLeakDetection);
                    });
                }
                6 => {
                    let on = ui.fullscreen_throttle_sampling;
                    setting_row(ui, ctx, ry, title, desc, 40.0, |ui, r| {
                        switch_at(ui, r, on, UiAction::ToggleFullscreenThrottleSampling);
                    });
                }
                _ => {
                    let on = ui.fullscreen_silence_alerts;
                    setting_row(ui, ctx, ry, title, desc, 40.0, |ui, r| {
                        switch_at(ui, r, on, UiAction::ToggleFullscreenSilenceAlerts);
                    });
                }
            }
            ry += ROW_H;
        }
        cy += card.h + 12.0;
    }

    // Process rules editor.
    let rules_title = ss.group_watchdog;
    let rules_visible =
        matches(ctx.q, rules_title, "") || matches(ctx.q, tr("进程规则", "Process rules"), "");
    if rules_visible {
        if ctx.visible(cy, GROUP_TITLE_H) {
            ui.painter.draw_text(
                rules_title,
                Rect::new(ctx.x + 2.0, cy + 12.0, ctx.w - 4.0, 22.0),
                BASE_SEMI,
                TextAlign::Left,
                &ui.theme.text_1,
            );
        }
        cy += GROUP_TITLE_H;
        let stacked = ctx.w < 540.0;
        let row_h = if stacked { 66.0 } else { 48.0 };
        let memory_rule = ui.rule_action_idx % 3 == 2;
        let base_bar_h = if stacked { 92.0 } else { 58.0 };
        let add_bar_h = base_bar_h + if memory_rule { 44.0 } else { 0.0 };
        let rule_rows_h = (ui.rules.len() as f32 * row_h).max(row_h);
        let card_h = add_bar_h + rule_rows_h;
        let card_r = Rect::new(ctx.x, cy, ctx.w, card_h);
        // Keep the editor geometry available for the first reveal pass, even below the fold.
        if ctx.visible(cy, card_h) || ui.settings_reveal_rules {
            kit::card(ui, card_r);
            let t = ui.theme;
            let pad = 16.0;
            let act_w = 164.0_f32.min((ctx.w - pad * 2.0 - 100.0).max(96.0));
            let add_w = 96.0;
            let inp_r = if stacked {
                Rect::new(
                    card_r.x + pad,
                    card_r.y + 12.0,
                    (ctx.w - pad * 2.0).max(80.0),
                    32.0,
                )
            } else {
                Rect::new(
                    card_r.x + pad,
                    card_r.y + 13.0,
                    (ctx.w - pad * 2.0 - act_w - add_w - 16.0).max(80.0),
                    32.0,
                )
            };
            let rule_focused = ui.is_input_focused(FocusedInput::RuleInput);
            let rule_txt = std::mem::take(&mut ui.rule_input);
            ui.draw_text_input(crate::TextInputSpec {
                rect: inp_r,
                input: InputSlot::RuleInput,
                text: &rule_txt,
                placeholder: ss.rule_proc_placeholder,
                font: FontStyle::SmallMono,
                radius: 7.0,
                bg: t.subtle,
                border: if rule_focused { t.accent } else { t.border },
                pad_left: 10.0,
                pad_right: 10.0,
                focused: rule_focused,
                alpha: 1.0,
                focus_action: Some(UiAction::FocusRuleInput),
                clear_action: None,
            });
            ui.rule_input = rule_txt;

            let act_label = match ui.rule_action_idx % 3 {
                0 => ss.rule_action_eco,
                1 => ss.rule_action_below,
                _ => ss.rule_action_mem_alert,
            };
            let (act_btn, add_btn) = if stacked {
                (
                    Rect::new(card_r.x + pad, card_r.y + 50.0, act_w, 32.0),
                    Rect::new(card_r.x + ctx.w - pad - add_w, card_r.y + 50.0, add_w, 32.0),
                )
            } else {
                (
                    Rect::new(inp_r.x + inp_r.w + 8.0, card_r.y + 13.0, act_w, 32.0),
                    Rect::new(
                        inp_r.x + inp_r.w + 8.0 + act_w + 8.0,
                        card_r.y + 13.0,
                        add_w,
                        32.0,
                    ),
                )
            };
            kit::button(
                ui,
                act_btn,
                act_label,
                None,
                kit::ButtonTone::Standard,
                false,
                true,
                UiAction::CycleRuleAction,
            );
            kit::button(
                ui,
                add_btn,
                ss.btn_add_rule,
                Some(Icon::Plus),
                kit::ButtonTone::Accent,
                false,
                true,
                UiAction::AddRule,
            );

            if memory_rule {
                let input_w = (ctx.w - pad * 2.0 - 148.0).clamp(80.0, 160.0);
                let input = Rect::new(
                    card_r.x + ctx.w - pad - input_w,
                    card_r.y + base_bar_h,
                    input_w,
                    32.0,
                );
                ui.painter.draw_text(
                    ss.rule_mem_threshold_label,
                    Rect::new(card_r.x + pad, input.y, 140.0, 32.0),
                    SMALL,
                    TextAlign::Left,
                    &t.text_2,
                );
                let focused = ui.is_input_focused(FocusedInput::RuleMemory);
                let mem_txt = std::mem::take(&mut ui.rule_memory_input);
                ui.draw_text_input(crate::TextInputSpec {
                    rect: input,
                    input: InputSlot::RuleMemory,
                    text: &mem_txt,
                    placeholder: ss.rule_mem_placeholder,
                    font: FontStyle::SmallMono,
                    radius: 7.0,
                    bg: t.subtle,
                    border: if focused { t.accent } else { t.border },
                    pad_left: 10.0,
                    pad_right: 10.0,
                    focused,
                    alpha: 1.0,
                    focus_action: Some(UiAction::FocusRuleMemory),
                    clear_action: None,
                });
                ui.rule_memory_input = mem_txt;
            }
            ui.painter.draw_line(
                card_r.x + pad,
                card_r.y + add_bar_h + 0.5,
                card_r.x + card_r.w - pad,
                card_r.y + add_bar_h + 0.5,
                1.0,
                &t.border,
            );

            let rules = std::mem::take(&mut ui.rules);
            let mut fmt_buf = std::mem::take(&mut ui.fmt_buf);
            if rules.is_empty() {
                ui.painter.draw_text(
                    ss.watchdog_empty,
                    Rect::new(
                        card_r.x + pad,
                        card_r.y + add_bar_h,
                        ctx.w - pad * 2.0,
                        row_h,
                    ),
                    BASE,
                    TextAlign::Left,
                    &t.text_2,
                );
            } else {
                let pattern_w = if stacked {
                    (ctx.w - pad * 2.0 - 104.0).max(80.0)
                } else {
                    (ctx.w * 0.34).clamp(110.0, 220.0)
                };
                for (idx, rule) in rules.iter().enumerate() {
                    let ry = card_r.y + add_bar_h + idx as f32 * row_h;
                    if !ctx.visible(ry, row_h) {
                        continue;
                    }
                    if idx > 0 {
                        ui.painter.draw_line(
                            card_r.x + pad,
                            ry.floor() + 0.5,
                            card_r.x + card_r.w - pad,
                            ry.floor() + 0.5,
                            1.0,
                            &t.border,
                        );
                    }
                    kit::draw_ellipsis(
                        ui,
                        &rule.process_pattern,
                        Rect::new(
                            card_r.x + pad,
                            ry + if stacked { 6.0 } else { 0.0 },
                            pattern_w,
                            if stacked { 28.0 } else { row_h },
                        ),
                        BASE,
                        TextAlign::Left,
                        &t.text_1,
                    );
                    fmt_buf.clear();
                    match rule.action {
                        RuleAction::EcoQoS(on) => {
                            fmt_buf.push_str(if on { ss.rule_eco_on } else { ss.rule_eco_off });
                        }
                        action => action.write_label(&mut fmt_buf),
                    }
                    let act_y = if stacked { ry + 32.0 } else { ry };
                    let act_x = if stacked {
                        card_r.x + pad
                    } else {
                        card_r.x + pad + pattern_w + 10.0
                    };
                    let act_w = if stacked {
                        (ctx.w - pad * 2.0 - 104.0).max(80.0)
                    } else {
                        (card_r.w - (act_x - card_r.x) - 112.0).max(60.0)
                    };
                    kit::draw_ellipsis(
                        ui,
                        fmt_buf.as_str(),
                        Rect::new(act_x, act_y, act_w, if stacked { 28.0 } else { row_h }),
                        SMALL,
                        TextAlign::Left,
                        &t.text_2,
                    );
                    kit::switch(
                        ui,
                        Rect::new(
                            card_r.x + card_r.w - 96.0,
                            ry + (row_h - 20.0) * 0.5,
                            40.0,
                            20.0,
                        ),
                        rule.enabled,
                        UiAction::ToggleRule(idx),
                    );
                    kit::icon_button(
                        ui,
                        Rect::new(
                            card_r.x + card_r.w - 44.0,
                            ry + (row_h - 28.0) * 0.5 - 2.0,
                            28.0,
                            28.0,
                        ),
                        Icon::Delete,
                        UiAction::DeleteRule(idx),
                    );
                }
            }
            ui.fmt_buf = fmt_buf;
            ui.rules = rules;
        }
        cy += card_h + 12.0;
    }

    // Ignored leak-detection processes.
    let ignored_visible = ui.leak_detection_enabled
        && !ui.leak_ignored_processes.is_empty()
        && matches(ctx.q, ss.group_ignored, "");
    if ignored_visible {
        if ctx.visible(cy, GROUP_TITLE_H) {
            ui.painter.draw_text(
                ss.group_ignored,
                Rect::new(ctx.x + 2.0, cy + 12.0, ctx.w - 4.0, 22.0),
                BASE_SEMI,
                TextAlign::Left,
                &ui.theme.text_1,
            );
        }
        cy += GROUP_TITLE_H;
        let hdr_h = 46.0;
        let row_h = 44.0;
        let card_h = hdr_h + ui.leak_ignored_processes.len() as f32 * row_h;
        let card_r = Rect::new(ctx.x, cy, ctx.w, card_h);
        if ctx.visible(cy, card_h) {
            kit::card(ui, card_r);
            let t = ui.theme;
            kit::draw_ellipsis(
                ui,
                ss.ignored_desc,
                Rect::new(card_r.x + 16.0, card_r.y, (ctx.w - 130.0).max(80.0), hdr_h),
                SMALL,
                TextAlign::Left,
                &t.text_2,
            );
            let restore_all_w = kit::button_width(ui, ss.btn_restore_all, None, false);
            kit::button(
                ui,
                Rect::new(
                    card_r.x + card_r.w - 16.0 - restore_all_w,
                    card_r.y + 7.0,
                    restore_all_w,
                    32.0,
                ),
                ss.btn_restore_all,
                None,
                kit::ButtonTone::Standard,
                false,
                true,
                UiAction::RestoreAllLeakIgnored,
            );
            let ignored = std::mem::take(&mut ui.leak_ignored_processes);
            for (idx, name) in ignored.iter().enumerate() {
                let ry = card_r.y + hdr_h + idx as f32 * row_h;
                if !ctx.visible(ry, row_h) {
                    continue;
                }
                ui.painter.draw_line(
                    card_r.x + 16.0,
                    ry + 0.5,
                    card_r.x + card_r.w - 16.0,
                    ry + 0.5,
                    1.0,
                    &t.border,
                );
                kit::draw_ellipsis(
                    ui,
                    name,
                    Rect::new(card_r.x + 16.0, ry, (ctx.w - 110.0).max(80.0), row_h),
                    SMALL,
                    TextAlign::Left,
                    &t.text_1,
                );
                let rw = kit::button_width(ui, ss.btn_restore, None, false);
                kit::button(
                    ui,
                    Rect::new(card_r.x + card_r.w - 16.0 - rw, ry + 6.0, rw, 32.0),
                    ss.btn_restore,
                    None,
                    kit::ButtonTone::Standard,
                    false,
                    true,
                    UiAction::RestoreLeakIgnored(idx),
                );
            }
            ui.leak_ignored_processes = ignored;
        }
        cy += card_h + 12.0;
    }
    *y = cy;
}

// ── Category 4: Hotkeys & window ────────────────────────────────────────────

fn window_rows() -> [(&'static str, &'static str); 5] {
    [
        (
            tr("关闭按钮行为", "Close button"),
            tr(
                "点击窗口关闭按钮时",
                "When the window close button is clicked",
            ),
        ),
        (
            tr("Esc 关闭窗口", "Esc closes window"),
            tr("按 Esc 直接关闭主窗口", "Close the main window with Esc"),
        ),
        (
            tr("窗口置顶", "Always on top"),
            tr(
                "让主窗口始终显示在最前",
                "Keep the main window above others",
            ),
        ),
        (
            tr("隐藏时裁剪内存", "Trim memory when hidden"),
            tr(
                "收起到托盘后释放工作集",
                "Release working set after hiding to tray",
            ),
        ),
        (
            tr("默认启动页", "Default page"),
            tr(
                "启动 Velt 时首先打开的页面",
                "Page opened first when Velt launches",
            ),
        ),
    ]
}

fn draw_cat_hotkeys(ui: &mut VeltUi, _state: &AppState, ctx: &DetailCtx, y: &mut f32) {
    let mut cy = *y;
    let g = tr("全局快捷键", "Global hotkeys");
    if matches(ctx.q, g, "") {
        if ctx.visible(cy, GROUP_TITLE_H) {
            ui.painter.draw_text(
                g,
                Rect::new(ctx.x + 2.0, cy + 12.0, ctx.w - 4.0, 22.0),
                BASE_SEMI,
                TextAlign::Left,
                &ui.theme.text_1,
            );
        }
        cy += GROUP_TITLE_H;
        let card = Rect::new(ctx.x, cy, ctx.w, 4.0 * ROW_H);
        if ctx.visible(cy, card.h) {
            kit::card(ui, card);
        }
        let ss = &velt_core::i18n::strings().ui_settings;
        let slots = [
            (
                0u8,
                ss.hk_toggle_win_title,
                ss.hk_toggle_win_desc,
                ui.toggle_window_hotkey,
            ),
            (
                1u8,
                ss.hk_toggle_pill_title,
                ss.hk_toggle_pill_desc,
                ui.toggle_pill_hotkey,
            ),
            (
                2u8,
                ss.hk_clean_mem_title,
                ss.hk_clean_mem_desc,
                ui.memory_clean_hotkey,
            ),
            (3u8, ss.hk_hunter_title, ss.hk_hunter_desc, ui.hunter_hotkey),
        ];
        let mut fmt_buf = std::mem::take(&mut ui.fmt_buf);
        for (i, (slot, title, desc, hk)) in slots.iter().enumerate() {
            let ry = cy + i as f32 * ROW_H;
            if i > 0 && ctx.visible(ry, 1.0) {
                ui.painter.draw_line(
                    ctx.x + 16.0,
                    ry.floor() + 0.5,
                    ctx.x + ctx.w - 16.0,
                    ry.floor() + 0.5,
                    1.0,
                    &kit::alpha(ui.theme.border, 0.6),
                );
            }
            if !ctx.visible(ry, ROW_H) {
                continue;
            }
            row_text(
                ui,
                Rect::new(ctx.x + 16.0, ry, ctx.w - 32.0 - 236.0, ROW_H),
                title,
                desc,
            );
            let recording = ui.hotkey_recording && ui.hotkey_recording_slot == Some(*slot);
            fmt_buf.clear();
            if recording {
                fmt_buf.push_str(tr("按下新的组合键…", "Press new keys…"));
            } else if let Some(h) = hk {
                let _ = write!(fmt_buf, "{h}");
            } else {
                fmt_buf.push_str(tr("未设置", "Not set"));
            }
            let t = ui.theme;
            let key_r = Rect::new(ctx.x + ctx.w - 16.0 - 212.0, ry + 16.0, 156.0, 32.0);
            let khov = crate::themes::shared::kit::hovered(ui, key_r);
            ui.painter.fill_rounded_rect(
                key_r,
                4.0,
                if recording {
                    &t.subtle
                } else if khov {
                    &t.hover
                } else {
                    &t.subtle
                },
            );
            ui.painter.stroke_rounded_rect(
                key_r,
                4.0,
                if recording { 2.0 } else { 1.0 },
                if recording {
                    &t.accent
                } else if khov {
                    &t.text_3
                } else {
                    &t.control_line
                },
            );
            ui.painter.draw_text(
                fmt_buf.as_str(),
                key_r,
                BASE,
                TextAlign::Center,
                if recording || hk.is_some() {
                    &t.text_1
                } else {
                    &t.text_3
                },
            );
            ui.push_hit(key_r, UiAction::RecordGlobalHotkey(*slot));
            kit::button(
                ui,
                Rect::new(key_r.x + key_r.w + 8.0, key_r.y, 48.0, 32.0),
                tr("清除", "Clear"),
                None,
                kit::ButtonTone::Subtle,
                true,
                true,
                UiAction::ClearGlobalHotkey(*slot),
            );
        }
        ui.fmt_buf = fmt_buf;
        cy += card.h + 12.0;
    }

    let rows = window_rows();
    let n = rows.iter().filter(|(t, d)| row_visible(ctx, t, d)).count();
    if n > 0 {
        let g = tr("窗口行为", "Window behavior");
        if ctx.visible(cy, GROUP_TITLE_H) {
            ui.painter.draw_text(
                g,
                Rect::new(ctx.x + 2.0, cy + 12.0, ctx.w - 4.0, 22.0),
                BASE_SEMI,
                TextAlign::Left,
                &ui.theme.text_1,
            );
        }
        cy += GROUP_TITLE_H;
        let card = Rect::new(ctx.x, cy, ctx.w, n as f32 * ROW_H);
        if ctx.visible(cy, card.h) {
            kit::card(ui, card);
        }
        let mut ry = cy;
        let mut first = true;
        for (i, (title, desc)) in rows.iter().enumerate() {
            if !row_visible(ctx, title, desc) {
                continue;
            }
            if !first && ctx.visible(ry, 1.0) {
                ui.painter.draw_line(
                    ctx.x + 16.0,
                    ry.floor() + 0.5,
                    ctx.x + ctx.w - 16.0,
                    ry.floor() + 0.5,
                    1.0,
                    &kit::alpha(ui.theme.border, 0.6),
                );
            }
            first = false;
            match i {
                0 => {
                    let opts = [
                        tr("询问", "Ask"),
                        tr("留在托盘", "Tray"),
                        tr("退出", "Exit"),
                    ];
                    let sel = match ui.close_behavior {
                        CloseBehavior::Ask => 0,
                        CloseBehavior::MinimizeToTray => 1,
                        CloseBehavior::Exit => 2,
                    };
                    let w = kit::segmented_width(ui, &opts);
                    setting_row(ui, ctx, ry, title, desc, w, |ui, r| {
                        kit::segmented(ui, r.x, r.y + (r.h - 32.0) * 0.5, &opts, sel, |k| {
                            UiAction::SetCloseBehavior(match k {
                                0 => CloseBehavior::Ask,
                                1 => CloseBehavior::MinimizeToTray,
                                _ => CloseBehavior::Exit,
                            })
                        });
                    });
                }
                1 => {
                    let on = ui.esc_closes_window;
                    setting_row(ui, ctx, ry, title, desc, 40.0, |ui, r| {
                        switch_at(ui, r, on, UiAction::ToggleEscClosesWindow);
                    });
                }
                2 => {
                    let on = ui.always_on_top;
                    setting_row(ui, ctx, ry, title, desc, 40.0, |ui, r| {
                        switch_at(ui, r, on, UiAction::ToggleAlwaysOnTop);
                    });
                }
                3 => {
                    let on = ui.trim_on_tray_hide;
                    setting_row(ui, ctx, ry, title, desc, 40.0, |ui, r| {
                        switch_at(ui, r, on, UiAction::ToggleTrimOnTrayHide);
                    });
                }
                _ => {
                    let label = crate::ActiveTab::startup_label(ui.default_tab);
                    let w = kit::button_width(ui, label, None, true);
                    setting_row(ui, ctx, ry, title, desc, w, |ui, r| {
                        kit::button(
                            ui,
                            ctrl_r(r, w),
                            label,
                            None,
                            kit::ButtonTone::Standard,
                            false,
                            true,
                            UiAction::CycleDefaultTab,
                        );
                    });
                }
            }
            ry += ROW_H;
        }
        cy += card.h + 12.0;
    }
    *y = cy;
}

// ── Category 5: System ──────────────────────────────────────────────────────

fn system_perm_rows() -> [(&'static str, &'static str); 5] {
    let i18n = &velt_core::i18n::strings().onboarding;
    [
        (
            tr("运行权限", "Run privileges"),
            tr(
                "立即以管理员身份重新启动 Velt",
                "Restart Velt as administrator now",
            ),
        ),
        (
            tr("默认权限", "Default permission"),
            tr(
                "以普通用户或管理员身份运行 Velt",
                "Run Velt as standard user or administrator",
            ),
        ),
        (
            tr("开机启动", "Launch at startup"),
            tr(
                "关闭、标准启动或管理员启动",
                "Off, standard or elevated at sign-in",
            ),
        ),
        (
            tr("替代任务管理器", "Replace Task Manager"),
            tr(
                "接管系统任务管理器入口",
                "Take over the system Task Manager entry",
            ),
        ),
        (i18n.settings_rerun_title, i18n.settings_rerun_desc),
    ]
}

fn system_update_rows() -> [(&'static str, &'static str); 2] {
    [
        (
            tr("更新方式", "Update strategy"),
            tr(
                "启动时检查、自动安装或手动检查",
                "Check on launch, auto-install or manual",
            ),
        ),
        (
            tr("硬件加速", "Hardware acceleration"),
            tr("使用 GPU 渲染界面", "Render the interface on the GPU"),
        ),
    ]
}

fn draw_cat_system(ui: &mut VeltUi, _state: &AppState, ctx: &DetailCtx, y: &mut f32) {
    let ss = &velt_core::i18n::strings().ui_settings;
    let mut cy = *y;
    // Permissions & startup.
    let rows = system_perm_rows();
    let n = rows.iter().filter(|(t, d)| row_visible(ctx, t, d)).count();
    if n > 0 {
        let g = tr("权限与启动", "Permissions & startup");
        if ctx.visible(cy, GROUP_TITLE_H) {
            ui.painter.draw_text(
                g,
                Rect::new(ctx.x + 2.0, cy + 12.0, ctx.w - 4.0, 22.0),
                BASE_SEMI,
                TextAlign::Left,
                &ui.theme.text_1,
            );
        }
        cy += GROUP_TITLE_H;
        let card = Rect::new(ctx.x, cy, ctx.w, n as f32 * ROW_H);
        if ctx.visible(cy, card.h) {
            kit::card(ui, card);
        }
        let mut ry = cy;
        let mut first = true;
        for (i, (title, desc)) in rows.iter().enumerate() {
            if !row_visible(ctx, title, desc) {
                continue;
            }
            if !first && ctx.visible(ry, 1.0) {
                ui.painter.draw_line(
                    ctx.x + 16.0,
                    ry.floor() + 0.5,
                    ctx.x + ctx.w - 16.0,
                    ry.floor() + 0.5,
                    1.0,
                    &kit::alpha(ui.theme.border, 0.6),
                );
            }
            first = false;
            match i {
                0 => {
                    let l = tr("申请管理员权限", "Restart as admin");
                    let w = kit::button_width(ui, l, None, false);
                    ui.permission_status_rect =
                        Rect::new(ctx.x + 16.0, ry, (ctx.w - w - 48.0).max(1.0), ROW_H)
                            .intersect(ctx.viewport);
                    let status = if ui.is_elevated {
                        ss.perm_current_admin
                    } else {
                        ss.perm_current_standard
                    };
                    setting_row(
                        ui,
                        ctx,
                        ry,
                        title,
                        if ctx.q.is_empty() { status } else { desc },
                        w,
                        |ui, r| {
                            kit::button(
                                ui,
                                ctrl_r(r, w),
                                l,
                                None,
                                kit::ButtonTone::Standard,
                                false,
                                !ui.is_elevated,
                                UiAction::RequestElevation,
                            );
                        },
                    );
                }
                1 => {
                    let opts = [tr("普通", "Standard"), tr("管理员", "Admin")];
                    let sel = if ui.default_run_as_admin { 1 } else { 0 };
                    let w = kit::segmented_width(ui, &opts);
                    setting_row(ui, ctx, ry, title, desc, w, |ui, r| {
                        kit::segmented(ui, r.x, r.y + (r.h - 32.0) * 0.5, &opts, sel, |k| {
                            UiAction::SetDefaultRunAsAdmin(k == 1)
                        });
                    });
                }
                2 => {
                    let opts = [
                        tr("关闭", "Off"),
                        tr("标准", "Standard"),
                        tr("管理员", "Admin"),
                    ];
                    let sel = if matches!(ui.elevated_autostart, AutostartState::Enabled) {
                        2
                    } else if matches!(ui.launch_at_startup, AutostartState::Enabled) {
                        1
                    } else {
                        0
                    };
                    let w = kit::segmented_width(ui, &opts);
                    setting_row(ui, ctx, ry, title, desc, w, |ui, r| {
                        kit::segmented(ui, r.x, r.y + (r.h - 32.0) * 0.5, &opts, sel, |k| {
                            UiAction::SetAutostartStrategy(k as u8)
                        });
                    });
                }
                3 if ui.ifeo_state_known => {
                    let on = ui.ifeo_enabled;
                    setting_row(ui, ctx, ry, title, desc, 40.0, |ui, r| {
                        switch_at(ui, r, on, UiAction::SetIfeo(!on));
                    });
                }
                3 => {
                    let label = ui.ifeo_refresh_label();
                    let w = kit::button_width(ui, label, None, false);
                    let desc = velt_core::i18n::strings().app.settings_taskmgr_read_failed;
                    setting_row(ui, ctx, ry, title, desc, w, |ui, r| {
                        kit::button(
                            ui,
                            ctrl_r(r, w),
                            label,
                            None,
                            kit::ButtonTone::Standard,
                            false,
                            true,
                            UiAction::RefreshIfeo,
                        );
                    });
                }
                _ => {
                    let l = velt_core::i18n::strings().onboarding.settings_rerun_btn;
                    let w = kit::button_width(ui, l, None, false);
                    setting_row(ui, ctx, ry, title, desc, w, |ui, r| {
                        kit::button(
                            ui,
                            ctrl_r(r, w),
                            l,
                            None,
                            kit::ButtonTone::Standard,
                            false,
                            true,
                            UiAction::OpenOnboarding,
                        );
                    });
                }
            }
            ry += ROW_H;
        }
        cy += card.h + 12.0;
    }

    // Updates & performance.
    let rows = system_update_rows();
    let n = rows.iter().filter(|(t, d)| row_visible(ctx, t, d)).count();
    if n > 0 {
        let g = tr("更新与性能", "Updates & performance");
        if ctx.visible(cy, GROUP_TITLE_H) {
            ui.painter.draw_text(
                g,
                Rect::new(ctx.x + 2.0, cy + 12.0, ctx.w - 4.0, 22.0),
                BASE_SEMI,
                TextAlign::Left,
                &ui.theme.text_1,
            );
        }
        cy += GROUP_TITLE_H;
        let card = Rect::new(ctx.x, cy, ctx.w, n as f32 * ROW_H);
        if ctx.visible(cy, card.h) {
            kit::card(ui, card);
        }
        let mut ry = cy;
        let mut first = true;
        for (i, (title, desc)) in rows.iter().enumerate() {
            if !row_visible(ctx, title, desc) {
                continue;
            }
            if !first && ctx.visible(ry, 1.0) {
                ui.painter.draw_line(
                    ctx.x + 16.0,
                    ry.floor() + 0.5,
                    ctx.x + ctx.w - 16.0,
                    ry.floor() + 0.5,
                    1.0,
                    &kit::alpha(ui.theme.border, 0.6),
                );
            }
            first = false;
            match i {
                0 => {
                    let opts = [
                        tr("启动时检查", "On launch"),
                        tr("自动安装", "Auto"),
                        tr("手动", "Manual"),
                    ];
                    let sel = if ui.auto_update {
                        1
                    } else if ui.auto_check_update {
                        0
                    } else {
                        2
                    };
                    let w = kit::segmented_width(ui, &opts);
                    setting_row(ui, ctx, ry, title, desc, w, |ui, r| {
                        kit::segmented(ui, r.x, r.y + (r.h - 32.0) * 0.5, &opts, sel, |k| {
                            UiAction::SetUpdateStrategy(k as u8)
                        });
                    });
                }
                _ => {
                    let on = ui.painter.render_preference() != RenderPreference::Software;
                    setting_row(ui, ctx, ry, title, desc, 40.0, |ui, r| {
                        switch_at(ui, r, on, UiAction::ToggleHardwareAcceleration);
                    });
                }
            }
            ry += ROW_H;
        }
        cy += card.h + 12.0;
    }

    // Config file.
    let cfg_title = tr("配置文件", "Configuration file");
    if matches(ctx.q, cfg_title, "") {
        if ctx.visible(cy, GROUP_TITLE_H) {
            ui.painter.draw_text(
                cfg_title,
                Rect::new(ctx.x + 2.0, cy + 12.0, ctx.w - 4.0, 22.0),
                BASE_SEMI,
                TextAlign::Left,
                &ui.theme.text_1,
            );
        }
        cy += GROUP_TITLE_H;
        let card = Rect::new(ctx.x, cy, ctx.w, ROW_H);
        if ctx.visible(cy, ROW_H) {
            kit::card(ui, card);
            let row = Rect::new(ctx.x + 16.0, cy, ctx.w - 32.0, ROW_H);
            row_text(
                ui,
                Rect::new(row.x, row.y, row.w - 330.0, ROW_H),
                tr("配置导出与恢复", "Export & reset"),
                tr(
                    "导出当前全部设置，或从文件导入 / 恢复默认",
                    "Export all settings, import from a file or reset to defaults",
                ),
            );
            let l1 = tr("导出", "Export");
            let l2 = tr("导入", "Import");
            let l3 = tr("恢复默认", "Reset");
            let w1 = kit::button_width(ui, l1, None, false);
            let w2 = kit::button_width(ui, l2, None, false);
            let w3 = kit::button_width(ui, l3, None, false);
            let total = w1 + w2 + w3 + 16.0;
            let mut bx = row.x + row.w - total;
            kit::button(
                ui,
                Rect::new(bx, row.y + (ROW_H - 32.0) * 0.5, w1, 32.0),
                l1,
                None,
                kit::ButtonTone::Standard,
                false,
                true,
                UiAction::ExportSettingsJson,
            );
            bx += w1 + 8.0;
            kit::button(
                ui,
                Rect::new(bx, row.y + (ROW_H - 32.0) * 0.5, w2, 32.0),
                l2,
                None,
                kit::ButtonTone::Standard,
                false,
                true,
                UiAction::ImportSettingsJson,
            );
            bx += w2 + 8.0;
            kit::button(
                ui,
                Rect::new(bx, row.y + (ROW_H - 32.0) * 0.5, w3, 32.0),
                l3,
                None,
                kit::ButtonTone::Standard,
                false,
                true,
                UiAction::ResetSettingsDefault,
            );
        }
        cy += ROW_H + 12.0;
    }

    // Update center.
    if matches(ctx.q, ss.group_updates, "") {
        if ctx.visible(cy, GROUP_TITLE_H) {
            ui.painter.draw_text(
                ss.group_updates,
                Rect::new(ctx.x + 2.0, cy + 12.0, ctx.w - 4.0, 22.0),
                BASE_SEMI,
                TextAlign::Left,
                &ui.theme.text_1,
            );
        }
        cy += GROUP_TITLE_H;
        let is_avail = matches!(ui.update_status, UpdateStatus::Available { .. });
        let hero_h = 74.0_f32;
        let detail_h = if is_avail { 76.0_f32 } else { 0.0_f32 };
        let card = Rect::new(ctx.x, cy, ctx.w, hero_h + detail_h);
        if ctx.visible(cy, card.h) {
            kit::card(ui, card);
            let t = ui.theme;
            let badge = Rect::new(card.x + 16.0, card.y + (hero_h - 40.0) * 0.5, 40.0, 40.0);
            ui.painter
                .fill_rounded_rect(badge, RADIUS_XL, &kit::alpha(t.accent, 0.14));
            ui.painter
                .draw_text("V", badge, SECTION, TextAlign::Center, &t.accent);
            let btn_w = 124.0_f32;
            let btn_h = 34.0_f32;
            let btn_r = Rect::new(
                card.x + card.w - 16.0 - btn_w,
                card.y + (hero_h - btn_h) * 0.5,
                btn_w,
                btn_h,
            );
            let info_x = badge.x + badge.w + 14.0;
            let info_w = (btn_r.x - info_x - 12.0).max(80.0);
            let nav = &velt_core::i18n::strings().ui_nav;
            let mut title_buf = kit::StackFmt::<96>::new();
            let channel = match &ui.update_status {
                UpdateStatus::Available {
                    prerelease: Some(true),
                    ..
                } => ss.channel_beta,
                _ => ss.channel_stable,
            };
            let _ = write!(title_buf, "Velt v{} · {channel}", env!("CARGO_PKG_VERSION"));
            ui.painter.draw_text(
                title_buf.as_str(),
                Rect::new(info_x, card.y + 16.0, info_w, 20.0),
                BASE_SEMI,
                TextAlign::Left,
                &t.text_1,
            );
            let mut status_buf = kit::StackFmt::<200>::new();
            let mut status_color = &t.text_2;
            match &ui.update_status {
                UpdateStatus::Idle => {
                    let _ = write!(status_buf, "{}", ss.update_idle_desc);
                }
                UpdateStatus::Checking => {
                    let _ = write!(status_buf, "{}", ss.update_checking_desc);
                }
                UpdateStatus::UpToDate { .. } => {
                    let _ = write!(status_buf, "{}", ss.update_up_to_date_desc);
                }
                UpdateStatus::Available { latest_tag, .. } => {
                    let _ = write!(status_buf, "{}{latest_tag}", ss.update_found_prefix);
                    status_color = &t.text_1;
                }
                UpdateStatus::Downloading { latest_tag } => {
                    let _ = write!(status_buf, "{}{latest_tag}…", ss.update_downloading_prefix);
                    status_color = &t.text_1;
                }
                UpdateStatus::ReadyToRestart { latest_tag } => {
                    let _ = write!(
                        status_buf,
                        "{}{latest_tag}{}",
                        ss.update_ready_prefix, ss.update_ready_suffix
                    );
                    status_color = &t.text_1;
                }
                UpdateStatus::Error(err) => {
                    let _ = write!(status_buf, "{}{err}", ss.update_failed_prefix);
                    status_color = &t.danger;
                }
            }
            kit::draw_ellipsis(
                ui,
                status_buf.as_str(),
                Rect::new(info_x, card.y + 39.0, info_w, 18.0),
                SMALL,
                TextAlign::Left,
                status_color,
            );
            match &ui.update_status {
                UpdateStatus::Checking => {
                    kit::button(
                        ui,
                        btn_r,
                        ss.btn_checking,
                        None,
                        kit::ButtonTone::Standard,
                        false,
                        false,
                        UiAction::CheckForUpdates,
                    );
                }
                UpdateStatus::Downloading { .. } => {
                    kit::button(
                        ui,
                        btn_r,
                        nav.update_btn_downloading,
                        None,
                        kit::ButtonTone::Standard,
                        false,
                        false,
                        UiAction::CheckForUpdates,
                    );
                }
                UpdateStatus::ReadyToRestart { .. } => {
                    kit::button(
                        ui,
                        btn_r,
                        nav.update_btn_manual_install,
                        None,
                        kit::ButtonTone::Standard,
                        false,
                        false,
                        UiAction::CheckForUpdates,
                    );
                }
                UpdateStatus::Available {
                    download_url,
                    sha256sums_url,
                    ..
                } => {
                    let can_install = download_url.is_some() && sha256sums_url.is_some();
                    kit::button(
                        ui,
                        btn_r,
                        if can_install {
                            nav.update_btn_update_now
                        } else {
                            nav.update_btn_release_page
                        },
                        None,
                        kit::ButtonTone::Accent,
                        false,
                        true,
                        if can_install {
                            UiAction::InstallUpdate
                        } else {
                            UiAction::OpenReleasePage
                        },
                    );
                }
                _ => {
                    kit::button(
                        ui,
                        btn_r,
                        ss.btn_check_update,
                        None,
                        kit::ButtonTone::Standard,
                        false,
                        true,
                        UiAction::CheckForUpdates,
                    );
                }
            }
            if let UpdateStatus::Available {
                latest_tag,
                summary,
                skipped,
                ..
            } = &ui.update_status
            {
                let skipped = *skipped;
                let ry = card.y + hero_h;
                ui.painter.draw_line(
                    card.x + 16.0,
                    ry + 0.5,
                    card.x + card.w - 16.0,
                    ry + 0.5,
                    1.0,
                    &t.border,
                );
                let mut detail_buf = kit::StackFmt::<240>::new();
                let _ = write!(detail_buf, "v{} → {latest_tag}", env!("CARGO_PKG_VERSION"));
                let summary_txt = summary.trim();
                if !summary_txt.is_empty() {
                    let _ = write!(detail_buf, " · {summary_txt}");
                }
                let mut skip_buf = kit::StackFmt::<96>::new();
                if skipped {
                    let _ = write!(skip_buf, "{}{latest_tag}", ss.skipped_prefix);
                } else {
                    let _ = write!(skip_buf, "{}{latest_tag}", ss.skip_prefix);
                }
                kit::draw_ellipsis(
                    ui,
                    detail_buf.as_str(),
                    Rect::new(card.x + 16.0, ry + 10.0, card.w - 32.0, 20.0),
                    SMALL,
                    TextAlign::Left,
                    &t.text_2,
                );
                let action_y = ry + 40.0;
                let log_w = kit::button_width(ui, ss.btn_full_changelog, None, false);
                kit::button(
                    ui,
                    Rect::new(card.x + 16.0, action_y, log_w, 28.0),
                    ss.btn_full_changelog,
                    None,
                    kit::ButtonTone::Standard,
                    false,
                    true,
                    UiAction::OpenReleasePage,
                );
                let skip_w = (kit::button_width(ui, skip_buf.as_str(), None, true) + 12.0)
                    .min((card.w * 0.42).max(80.0));
                kit::button(
                    ui,
                    Rect::new(card.x + card.w - 16.0 - skip_w, action_y, skip_w, 28.0),
                    skip_buf.as_str(),
                    None,
                    kit::ButtonTone::Subtle,
                    true,
                    !skipped,
                    if skipped {
                        UiAction::None
                    } else {
                        UiAction::SkipUpdateVersion
                    },
                );
            }
        }
        cy += card.h + 12.0;
    }

    // About.
    let about_title = tr("关于", "About");
    if matches(ctx.q, about_title, "") {
        if ctx.visible(cy, GROUP_TITLE_H) {
            ui.painter.draw_text(
                about_title,
                Rect::new(ctx.x + 2.0, cy + 12.0, ctx.w - 4.0, 22.0),
                BASE_SEMI,
                TextAlign::Left,
                &ui.theme.text_1,
            );
        }
        cy += GROUP_TITLE_H;
        let card = Rect::new(ctx.x, cy, ctx.w, 56.0);
        if ctx.visible(cy, 56.0) {
            kit::card(ui, card);
            let mut b = kit::StackFmt::<32>::new();
            let _ = write!(b, "Velt {}", env!("CARGO_PKG_VERSION"));
            ui.painter.draw_text(
                b.as_str(),
                Rect::new(card.x + 16.0, card.y, card.w - 32.0, 56.0),
                BASE,
                TextAlign::Left,
                &ui.theme.text_1,
            );
            let l = tr("检查更新", "Check for updates");
            let w = kit::button_width(ui, l, None, false);
            kit::button(
                ui,
                Rect::new(card.x + card.w - 16.0 - w, card.y + 12.0, w, 32.0),
                l,
                None,
                kit::ButtonTone::Subtle,
                false,
                true,
                UiAction::CheckForUpdates,
            );
        }
        cy += 56.0 + 12.0;
    }
    *y = cy;
}
