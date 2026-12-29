//! Neutral "Settings" page (prototype `src/neutral/Settings.tsx`):
//! Fluent page header + search, left category rail with grey glider, right
//! fx-card groups reusing the full Velt settings implementation.

use crate::painter::{Rect, TextAlign};
use crate::themes::neutral::state::ease;
use crate::themes::neutral::tokens::RADIUS_NAV;
use crate::themes::shared::kit::{self, NSM, NSM_MED, SMALL, alpha, tr};
use crate::{UiAction, VeltUi};
use velt_state::AppState;

pub(crate) fn draw(ui: &mut VeltUi, state: &AppState, area: Rect) {
    let t = ui.theme;
    let w = ui.width;
    let en = kit::is_en();

    let inner_x = area.x + 24.0;
    let inner_w = (area.w - 48.0).max(120.0);
    let content_w = inner_w.min(1024.0);
    let content_x = inner_x + ((inner_w - content_w) * 0.5).floor();
    let header_area = Rect::new(content_x - 24.0, area.y, content_w + 48.0, area.h);

    // ── Page header: title + note + search box (aligned with content_w) ──
    let search_w = 240.0_f32.min((content_w - 220.0).max(150.0));
    let search_r = Rect::new(
        content_x + content_w - search_w,
        area.y + 15.0,
        search_w,
        34.0,
    );
    let mut content_y = kit::page_header(
        ui,
        header_area,
        tr("设置", "Settings"),
        Some(tr(
            "改动立即生效，并自动保存",
            "Changes apply right away and save themselves",
        )),
        34.0,
    );
    let search_txt = std::mem::take(&mut ui.settings_search);
    kit::text_box(
        ui,
        search_r,
        search_txt.as_str(),
        tr("查找设置", "Find a setting"),
        crate::FocusedInput::SettingsSearch,
        UiAction::FocusSettingsSearch,
        Some(UiAction::ClearSettingsSearch),
    );
    ui.settings_search = search_txt;

    if let Some(msg) = ui.settings_warning {
        let ss = &velt_core::i18n::strings().ui_settings;
        let warn_r = Rect::new(content_x, content_y + 8.0, content_w, 38.0);
        ui.painter
            .fill_rounded_rect(warn_r, RADIUS_NAV, &alpha(t.danger, 0.08));
        ui.painter
            .stroke_rounded_rect(warn_r, RADIUS_NAV, 1.0, &alpha(t.danger, 0.32));
        let btn_w = 72.0;
        let btn_y = warn_r.y + 4.0;
        let export_x = warn_r.x + warn_r.w - 8.0 - btn_w;
        let retry_x = export_x - 8.0 - btn_w;
        ui.painter.draw_text(
            msg,
            Rect::new(
                warn_r.x + 12.0,
                warn_r.y,
                (retry_x - warn_r.x - 20.0).max(60.0),
                warn_r.h,
            ),
            SMALL,
            TextAlign::Left,
            &t.danger,
        );
        kit::button(
            ui,
            Rect::new(retry_x, btn_y, btn_w, 30.0),
            ss.btn_retry,
            None,
            kit::ButtonTone::Standard,
            false,
            true,
            UiAction::RetrySettingsSave,
        );
        kit::button(
            ui,
            Rect::new(export_x, btn_y, btn_w, 30.0),
            ss.btn_export,
            None,
            kit::ButtonTone::Standard,
            false,
            true,
            UiAction::ExportSettingsJson,
        );
        content_y = warn_r.y + warn_r.h + 4.0;
    }

    let cats = [
        (
            tr("外观", "Appearance"),
            tr("外观与排版", "Appearance & typography"),
        ),
        (
            tr("桌面浮窗", "Desktop widget"),
            tr("桌面浮窗", "Desktop widget"),
        ),
        (
            tr("任务栏", "Taskbar"),
            tr("状态栏与托盘", "Taskbar & tray"),
        ),
        (
            tr("监控与规则", "Monitoring"),
            tr("监控与自动化", "Monitoring & automation"),
        ),
        (
            tr("快捷键与窗口", "Shortcuts & window"),
            tr("快捷键与交互", "Shortcuts & interaction"),
        ),
        (tr("系统", "System"), tr("系统与配置", "System & config")),
    ];
    let active = ui.settings_category.min(cats.len() - 1);
    let find = !ui.settings_search.trim().is_empty();
    if ui.neutral.last_settings_find != find {
        ui.neutral.last_settings_find = find;
        ui.neutral.settings_anim = 0.0;
    }
    if !find && ui.neutral.last_settings_cat != active {
        ui.neutral.last_settings_cat = active;
        ui.neutral.settings_anim = 0.0;
    }
    let _ = cats[active].1;

    let slim = w < 900.0;
    let content_top = content_y + 12.0;
    let bottom = area.y + area.h - 16.0;

    let (right_x, right_y, right_w) = if slim {
        // Wrapping category strip so narrow viewports never clip or overflow.
        let strip_y = content_top;
        let btn_h = 32.0_f32;
        let gap_x = 4.0_f32;
        let gap_y = 4.0_f32;
        let mut rects = [Rect::default(); 6];
        let mut bx = content_x;
        let mut by = strip_y;
        let max_x = content_x + content_w;
        for (i, (name, _)) in cats.iter().enumerate() {
            let bw = (ui.painter.measure_text_width(name, NSM) + 22.0)
                .ceil()
                .clamp(48.0, content_w);
            if bx > content_x && bx + bw > max_x {
                bx = content_x;
                by += btn_h + gap_y;
            }
            rects[i] = Rect::new(bx, by, bw, btn_h);
            bx += bw + gap_x;
        }
        let strip_h = (by + btn_h) - strip_y;
        let strip_clip = ui
            .painter
            .push_clip(Rect::new(content_x, strip_y, content_w, strip_h));
        if !find {
            let ar = rects[active];
            ui.painter.fill_rounded_rect(
                Rect::new(ar.x, ar.y + 1.0, ar.w, ar.h - 2.0),
                RADIUS_NAV,
                &t.track,
            );
        }
        for (i, (name, _)) in cats.iter().enumerate() {
            let br = rects[i];
            let on = !find && i == active;
            let hov = kit::hovered(ui, br);
            let fg = if on || hov { t.text_1 } else { t.text_2 };
            ui.painter.draw_text(
                name,
                br,
                if on { NSM_MED } else { NSM },
                TextAlign::Center,
                &fg,
            );
            ui.push_hit(br, UiAction::NeutralSettingsCat(i));
        }
        drop(strip_clip);
        (content_x, strip_y + strip_h + 14.0, content_w)
    } else {
        let left_w = 176.0_f32;
        let gap = 32.0_f32;
        let nav_y = content_top;
        // Smooth sliding glider behind active category.
        if !ui.neutral.settings_glider_init {
            ui.neutral.settings_glider_y = active as f32 * 36.0;
            ui.neutral.settings_glider_init = true;
        }
        if !find {
            let gy = nav_y + ui.neutral.settings_glider_y;
            ui.painter.fill_rounded_rect(
                Rect::new(content_x, gy, left_w, 34.0),
                RADIUS_NAV,
                &t.track,
            );
        }
        for (i, (name, _)) in cats.iter().enumerate() {
            let br = Rect::new(content_x, nav_y + i as f32 * 36.0, left_w, 34.0);
            let on = !find && i == active;
            let hov = kit::hovered(ui, br);
            let fg = if on || hov { t.text_1 } else { t.text_2 };
            ui.painter.draw_text(
                name,
                Rect::new(br.x + 12.0, br.y, (br.w - 20.0).max(20.0), br.h),
                if on { NSM_MED } else { NSM },
                TextAlign::Left,
                &fg,
            );
            ui.push_hit(br, UiAction::NeutralSettingsCat(i));
        }
        let _ = en;
        (
            content_x + left_w + gap,
            content_top,
            (content_w - left_w - gap).max(120.0),
        )
    };

    let viewport = Rect::new(
        right_x,
        right_y,
        (area.x + area.w - right_x).max(right_w),
        (bottom - right_y).max(80.0),
    );
    ui.list_scroll.viewport = viewport;
    let hit_start = ui.hit_regions.len();
    let dbl_start = ui.dbl_regions.len();
    let rclick_start = ui.rclick_regions.len();
    let input_start = ui.text_input_rects.len();
    let reveal_rules = std::mem::take(&mut ui.settings_reveal_rules)
        && !find
        && active == crate::tabs::settings::SETTINGS_CAT_MONITORING;
    let clip = ui.painter.push_clip(viewport);

    let anim = ease(ui.neutral.settings_anim.clamp(0.0, 1.0));
    let dy = ((1.0 - anim) * 12.0).round();

    for pass in 0..2 {
        ui.permission_status_rect = None;
        ui.metric_order_card = None;
        #[cfg(test)]
        ui.settings_row_bounds.borrow_mut().clear();
        let offset = ui.list_scroll.offset;
        let mut page = Rect::new(right_x, viewport.y + dy - offset, right_w, 0.0);
        if find {
            ui.draw_neutral_settings_search(&mut page, state);
        } else {
            ui.draw_neutral_settings_groups(active, &mut page, state);
        }
        ui.list_scroll.content_h = page.y + 28.0 - (viewport.y - offset);
        if reveal_rules
            && pass == 0
            && let Some(input) = ui.hit_regions[hit_start..]
                .iter()
                .find(|hit| hit.action == UiAction::FocusRuleInput)
        {
            ui.list_scroll.offset =
                (offset + input.rect.y - viewport.y - 28.0).clamp(0.0, ui.list_scroll.max_scroll());
            ui.list_scroll.target = ui.list_scroll.offset;
        }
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
    ui.clear_permission_focus();
}
