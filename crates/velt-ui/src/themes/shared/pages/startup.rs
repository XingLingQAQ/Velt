//! Fluent "Startup apps" page (prototype `fluent/Startup.tsx`).

use crate::painter::{Rect, TextAlign};
use crate::themes::shared::kit::{self, BASE, Icon, SMALL, SMALL_MED, button, button_width, tr};
use crate::themes::shared::tokens::RADIUS_XL;
use crate::{ActiveTab, ContextTarget, RClickRegion, UiAction, VeltUi};
use velt_core::StartupSource;

pub(crate) fn draw(ui: &mut VeltUi, area: Rect) {
    let hit_start = ui.hit_regions.len();
    let dbl_start = ui.dbl_regions.len();
    let rclick_start = ui.rclick_regions.len();
    let t = ui.theme;
    let add_label = tr("添加启动项", "Add an app");
    let export_label = tr("导出 CSV", "Export CSV");
    let add_w = button_width(ui, add_label, Some(Icon::Plus), false);
    let export_w = button_width(ui, export_label, Some(Icon::Download), false);
    let add_r = Rect::new(area.x + area.w - 24.0 - add_w, area.y + 16.0, add_w, 32.0);
    let export_r = Rect::new(add_r.x - 8.0 - export_w, area.y + 16.0, export_w, 32.0);
    let content_y = kit::page_header(ui, area, tr("启动应用", "Startup apps"), None, add_r.h);
    button(
        ui,
        add_r,
        add_label,
        Some(Icon::Plus),
        kit::ButtonTone::Standard,
        false,
        true,
        UiAction::AddStartupItem,
    );
    button(
        ui,
        export_r,
        export_label,
        Some(Icon::Download),
        kit::ButtonTone::Standard,
        false,
        !ui.startups.is_empty(),
        UiAction::ExportCsv(ActiveTab::Startup),
    );

    // Boot estimate summary (same deterministic model as the Paper theme).
    let (ready, all_ready, slow_idx, slow_cost) = {
        let mut cursor = crate::tabs::startup::SHELL_SECS;
        let mut ready = crate::tabs::startup::SHELL_SECS;
        let mut all_cursor = crate::tabs::startup::SHELL_SECS;
        let mut all_ready = crate::tabs::startup::SHELL_SECS;
        let mut slow_idx: Option<usize> = None;
        let mut slow_cost = 0.0_f32;
        for (i, item) in ui.startups.iter().enumerate() {
            let cost = crate::tabs::startup::startup_cost_secs(item);
            if item.enabled {
                let to = cursor + cost;
                if to > ready {
                    ready = to;
                }
                cursor += cost * crate::tabs::startup::OVERLAP_RATIO;
                if cost > slow_cost {
                    slow_cost = cost;
                    slow_idx = Some(i);
                }
            }
            let all_to = all_cursor + cost;
            if all_to > all_ready {
                all_ready = all_to;
            }
            all_cursor += cost * crate::tabs::startup::OVERLAP_RATIO;
        }
        (ready, all_ready, slow_idx, slow_cost)
    };
    let saved = (all_ready - ready).max(0.0);
    let max_cost = ui
        .startups
        .iter()
        .map(crate::tabs::startup::startup_cost_secs)
        .fold(0.5_f32, f32::max);

    // Info bar: enabled / total + boot estimate.
    let count = ui.startups.len();
    let enabled = ui.startups.iter().filter(|s| s.enabled).count();
    let mut f = kit::StackFmt::<256>::new();
    use std::fmt::Write as _;
    if kit::is_en() {
        let _ = write!(
            f,
            "{enabled} of {count} startup apps are enabled. Ready about {ready:.1} s after sign-in."
        );
        if saved > 0.05 {
            let _ = write!(f, " Disabled apps save {saved:.1} s.");
        }
        if let Some(si) = slow_idx
            && let Some(item) = ui.startups.get(si)
        {
            let _ = write!(f, " Slowest: {} ({slow_cost:.1} s).", item.name);
        }
    } else {
        let _ = write!(
            f,
            "已启用 {enabled} 个启动项，共 {count} 个。登录后约 {ready:.1} 秒可以开始使用。"
        );
        if saved > 0.05 {
            let _ = write!(f, "关掉的程序省下了 {saved:.1} 秒。");
        }
        if let Some(si) = slow_idx
            && let Some(item) = ui.startups.get(si)
        {
            let _ = write!(f, "目前最慢的是 {}，要 {slow_cost:.1} 秒。", item.name);
        }
    }
    let info_r = Rect::new(area.x + 24.0, content_y, (area.w - 48.0).max(80.0), 40.0);
    kit::info_bar(ui, info_r, f.as_str(), kit::InfoTone::Info);

    let list_top = info_r.y + info_r.h + 12.0;
    let viewport = Rect::new(
        area.x + 24.0,
        list_top,
        (area.w - 48.0).max(80.0),
        (area.y + area.h - 16.0 - list_top).max(40.0),
    );
    let header_h = 40.0;
    let row_h = 48.0;
    let content_h = header_h + ui.startups.len() as f32 * row_h;
    let scroll = kit::begin_scroll(ui, viewport, content_h);

    let card_r = Rect::new(viewport.x, viewport.y, viewport.w, viewport.h);
    kit::card_fill(ui, card_r, RADIUS_XL);

    let wide = viewport.w >= 640.0;
    let name_w = if wide {
        (viewport.w * 0.56).max(160.0)
    } else {
        (viewport.w - 140.0).max(120.0)
    };
    let src_x = viewport.x + name_w;
    let status_w = 140.0;
    let status_x = viewport.x + viewport.w - status_w;

    let _clip = ui.painter.push_clip(viewport);
    // Sticky header.
    let head_r = Rect::new(viewport.x, viewport.y, viewport.w, header_h);
    ui.painter.fill_rounded_rect(
        Rect::new(head_r.x, head_r.y, head_r.w, head_r.h + 8.0),
        RADIUS_XL,
        &kit::mix(ui.theme.card, ui.theme.surface, 0.35),
    );
    ui.painter.draw_line(
        head_r.x,
        head_r.y + head_r.h - 0.5,
        head_r.x + head_r.w,
        head_r.y + head_r.h - 0.5,
        1.0,
        &t.border,
    );
    ui.painter.draw_text(
        tr("名称", "Name"),
        Rect::new(head_r.x + 16.0, head_r.y, name_w, header_h),
        SMALL,
        TextAlign::Left,
        &t.text_2,
    );
    if wide {
        ui.painter.draw_text(
            tr("来源", "Source"),
            Rect::new(src_x, head_r.y, 140.0, header_h),
            SMALL,
            TextAlign::Left,
            &t.text_2,
        );
    }
    ui.painter.draw_text(
        tr("状态", "Status"),
        Rect::new(status_x, head_r.y, status_w - 16.0, header_h),
        SMALL,
        TextAlign::Left,
        &t.text_2,
    );

    // Rows.
    let startups = std::mem::take(&mut ui.startups);
    let startup_exes = std::mem::take(&mut ui.startup_exes);
    let items_len = startups.len();
    let first = ((scroll / row_h).floor().max(0.0) as usize).saturating_sub(1);
    let visible = (viewport.h / row_h).ceil() as usize + 2;
    let row_end = (first + visible).min(items_len);
    for (i, item) in startups
        .iter()
        .enumerate()
        .skip(first)
        .take(row_end.saturating_sub(first))
    {
        let y = head_r.y + header_h + i as f32 * row_h - scroll;
        let rr = Rect::new(viewport.x, y.round(), viewport.w, row_h);
        let hov = kit::hovered(ui, rr);
        if hov {
            ui.painter.fill_rect(rr, &t.subtle);
        }
        let (enabled, source, name, id_key) = (
            item.enabled,
            item.source,
            item.name.as_str(),
            ui.startup_id_keys.get(i).cloned(),
        );
        if i + 1 < items_len {
            ui.painter.draw_line(
                rr.x + 16.0,
                rr.y + rr.h - 0.5,
                rr.x + rr.w - 16.0,
                rr.y + rr.h - 0.5,
                1.0,
                &t.border,
            );
        }
        // App icon / initial badge.
        let badge = Rect::new(rr.x + 16.0, rr.y + 14.0, 20.0, 20.0);
        ui.painter.fill_rounded_rect(badge, 4.0, &t.subtle);
        let exe = startup_exes.get(i).map(String::as_str).unwrap_or(name);
        ui.draw_process_icon(exe, badge);
        kit::draw_ellipsis(
            ui,
            name,
            Rect::new(rr.x + 46.0, rr.y, (name_w - 52.0).max(40.0), rr.h),
            BASE,
            TextAlign::Left,
            &t.text_1,
        );
        // Estimated boot contribution bar under the name.
        {
            let cost = crate::tabs::startup::startup_cost_secs(item);
            let bar_w = (name_w - 52.0).clamp(40.0, 96.0);
            let track = Rect::new(rr.x + 46.0, rr.y + rr.h - 8.0, bar_w, 3.0);
            ui.painter.fill_rounded_rect(track, 1.5, &t.subtle);
            let frac = (cost / max_cost).clamp(0.05, 1.0);
            let fill_c = if enabled { t.accent } else { t.text_3 };
            ui.painter.fill_rounded_rect(
                Rect::new(track.x, track.y, (bar_w * frac).max(2.0), 3.0),
                1.5,
                &kit::alpha(fill_c, if enabled { 0.9 } else { 0.45 }),
            );
        }
        if wide {
            let src = match source {
                StartupSource::StartupFolder => tr("启动文件夹", "Startup folder"),
                _ => tr("注册表", "Registry"),
            };
            ui.painter.draw_text(
                src,
                Rect::new(src_x, rr.y, 140.0, rr.h),
                SMALL,
                TextAlign::Left,
                &t.text_2,
            );
        }
        let sw_hit = Rect::new(status_x - 6.0, rr.y, 84.0, rr.h);
        kit::switch(ui, sw_hit, enabled, {
            match &id_key {
                Some(k) => UiAction::ToggleStartup(k.clone()),
                None => UiAction::None,
            }
        });
        ui.painter.draw_text(
            if enabled {
                tr("开", "On")
            } else {
                tr("关", "Off")
            },
            Rect::new(status_x + 40.0, rr.y, 40.0, rr.h),
            SMALL,
            TextAlign::Left,
            &t.text_2,
        );
        // Remove button appears on hover; protected items cannot be deleted.
        if hov
            && !velt_core::is_protected_startup_item(item)
            && let Some(k) = &id_key
        {
            let del_r = Rect::new(rr.x + rr.w - 36.0, rr.y + 10.0, 28.0, 28.0);
            kit::icon_button(
                ui,
                del_r,
                Icon::Delete,
                UiAction::RequestDeleteStartup(k.clone()),
            );
        }
        if let Some(k) = id_key {
            let title_start = ui.context_titles.len();
            let _ = write!(ui.context_titles, "{}", item.name);
            let title_end = ui.context_titles.len();
            ui.rclick_regions.push(RClickRegion {
                rect: rr,
                title: title_start..title_end,
                target: ContextTarget::Startup {
                    id: k,
                    enabled: item.enabled,
                    has_cmd: !item.command.is_empty(),
                    can_delete: !velt_core::is_protected_startup_item(item),
                },
            });
        }
        let _ = SMALL_MED;
    }
    ui.clip_regions_since(hit_start, dbl_start, rclick_start, viewport);
    ui.startups = startups;
    ui.startup_exes = startup_exes;
}
