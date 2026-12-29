//! Fluent "Services" page (prototype `fluent/Services.tsx`).

use std::fmt::Write as _;
use std::sync::Arc;

use crate::painter::{Rect, TextAlign};
use crate::themes::shared::kit::{self, BASE, Icon, SMALL, button_width, tr};
use crate::themes::shared::tokens::RADIUS_XL;
use crate::{ActiveTab, ContextTarget, FocusedInput, RClickRegion, UiAction, VeltUi};
use velt_core::{ServiceInfo, ServiceStartType, ServiceStatus};
use velt_state::AppState;

fn service_is_missed(s: &ServiceInfo) -> bool {
    matches!(
        s.start_type,
        ServiceStartType::Auto | ServiceStartType::AutoDelayed
    ) && s.status == ServiceStatus::Stopped
}

fn start_type_label(t: ServiceStartType) -> &'static str {
    match t {
        ServiceStartType::Auto => tr("自动", "Automatic"),
        ServiceStartType::AutoDelayed => tr("自动（延迟）", "Automatic (delayed)"),
        ServiceStartType::Manual => tr("手动", "Manual"),
        ServiceStartType::Disabled => tr("已禁用", "Disabled"),
        ServiceStartType::Boot => tr("引导", "Boot"),
        ServiceStartType::System => tr("系统", "System"),
        ServiceStartType::Unknown => "—",
    }
}

pub(crate) fn draw(ui: &mut VeltUi, state: &AppState, area: Rect) {
    let t = ui.theme;
    // Cache one Arc<str> per service row (allocation only when the list changes).
    if ui.service_name_keys.len() != ui.services.len() {
        ui.service_name_keys.clear();
        ui.service_name_keys.reserve(ui.services.len());
        for s in &ui.services {
            ui.service_name_keys.push(Arc::from(s.name.as_str()));
        }
    }

    let total = ui.services.len();
    let running = ui
        .services
        .iter()
        .filter(|s| s.status == ServiceStatus::Running)
        .count();
    let stopped = ui
        .services
        .iter()
        .filter(|s| s.status == ServiceStatus::Stopped)
        .count();
    let missed = ui.services.iter().filter(|s| service_is_missed(s)).count();

    // Selected service info.
    let picked_idx = ui.fluent.selected_service.as_ref().and_then(|sel| {
        ui.services
            .iter()
            .position(|s| s.name.as_str() == sel.as_ref())
    });
    let has_picked = picked_idx.is_some();
    let (busy, is_running, is_stopped) = picked_idx.map_or((false, false, false), |i| {
        let s = &ui.services[i];
        (
            matches!(
                s.status,
                ServiceStatus::StartPending | ServiceStatus::StopPending
            ) || ui.service_start_pending(&s.name),
            s.status == ServiceStatus::Running,
            s.status == ServiceStatus::Stopped,
        )
    });

    let picked_key: Option<Arc<str>> =
        picked_idx.and_then(|i| ui.service_name_keys.get(i).cloned());

    // Header action buttons (right aligned).
    let start_l = tr("启动", "Start");
    let stop_l = tr("停止", "Stop");
    let restart_l = tr("重新启动", "Restart");
    let w_start = button_width(ui, start_l, Some(Icon::Play), false);
    let w_stop = button_width(ui, stop_l, Some(Icon::Stop), false);
    let w_restart = button_width(ui, restart_l, Some(Icon::Restart), false);
    let export_l = tr("导出 CSV", "Export CSV");
    let w_export = button_width(ui, export_l, Some(Icon::Download), false);
    let gap = 4.0;
    let right = area.x + area.w - 24.0;
    let title = tr("服务", "Services");
    let mut content_y = kit::page_header(ui, area, title, None, 32.0);
    let title_style = if kit::is_neutral(ui) {
        kit::NTITLE
    } else {
        kit::TITLE
    };
    let title_end = area.x + 24.0 + ui.painter.measure_text_width(title, title_style);
    let actions_w = w_start + w_stop + w_restart + w_export + 2.0 * gap + 8.0;
    let by = if right - actions_w < title_end + 12.0 {
        content_y += 42.0;
        content_y - 42.0
    } else {
        area.y + 16.0
    };
    let restart_r = Rect::new(right - w_restart, by, w_restart, 32.0);
    let stop_r = Rect::new(restart_r.x - gap - w_stop, by, w_stop, 32.0);
    let start_r = Rect::new(stop_r.x - gap - w_start, by, w_start, 32.0);
    let export_r = Rect::new(start_r.x - 8.0 - w_export, by, w_export, 32.0);

    kit::button(
        ui,
        export_r,
        export_l,
        Some(Icon::Download),
        kit::ButtonTone::Subtle,
        false,
        total > 0,
        UiAction::ExportCsv(ActiveTab::Services),
    );

    let start_action = picked_key
        .as_ref()
        .map_or(UiAction::None, |k| UiAction::StartService(k.clone()));
    let stop_action = picked_key
        .as_ref()
        .map_or(UiAction::None, |k| UiAction::ToggleService(k.clone()));
    let restart_action = picked_key
        .as_ref()
        .map_or(UiAction::None, |k| UiAction::RestartService(k.clone()));
    kit::button(
        ui,
        start_r,
        start_l,
        Some(Icon::Play),
        kit::ButtonTone::Subtle,
        false,
        has_picked && !busy && is_stopped,
        start_action,
    );
    kit::button(
        ui,
        stop_r,
        stop_l,
        Some(Icon::Stop),
        kit::ButtonTone::Subtle,
        false,
        has_picked && !busy && is_running,
        stop_action,
    );
    kit::button(
        ui,
        restart_r,
        restart_l,
        Some(Icon::Restart),
        kit::ButtonTone::Subtle,
        false,
        has_picked && !busy && !is_stopped,
        restart_action,
    );

    // Filter bar: selector tabs left, search right.
    let bar_y = content_y - 2.0;
    let view = ui.fluent.service_view.min(3) as usize;
    let tabs: [(&str, Option<u32>); 4] = [
        (tr("全部", "All"), Some(total as u32)),
        (tr("正在运行", "Running"), Some(running as u32)),
        (tr("已停止", "Stopped"), Some(stopped as u32)),
        (tr("需留意", "Needs attention"), Some(missed as u32)),
    ];
    let selector = kit::selector_tabs(ui, area.x + 20.0, bar_y, &tabs, view, |i| {
        UiAction::FluentServiceView(i as u8)
    });
    let mut list_top = bar_y + 44.0;
    if ui.is_neutral() || ui.search_rect.w == 0.0 {
        let search_w = 240.0_f32.min((area.w * 0.4).max(140.0));
        let search_x = area.x + area.w - 24.0 - search_w;
        let search_y = if search_x < selector.x + selector.w + 10.0 {
            bar_y + 44.0
        } else {
            bar_y + 4.0
        };
        let search_r = Rect::new(search_x, search_y, search_w, 32.0);
        kit::text_box(
            ui,
            search_r,
            state.search_query.as_str(),
            tr("搜索服务", "Search services"),
            FocusedInput::Search,
            UiAction::FocusSearch,
            Some(UiAction::ClearSearch),
        );
        list_top = list_top.max(search_r.y + search_r.h + 4.0);
    }
    let header_h = 40.0;
    let row_h = 48.0;

    // Filtered indices cached in `ui.cached_svc_indices` (no per-frame cap or allocation).
    let mut indices = std::mem::take(&mut ui.cached_svc_indices);
    let q = state.search_query.as_str();
    let cache_hit = ui
        .svc_cache_key
        .as_ref()
        .is_some_and(|k| k.0 == total && k.1 == view as u8 && k.2.as_str() == q);
    if !cache_hit {
        indices.clear();
        for (i, s) in ui.services.iter().enumerate() {
            let pass = match view {
                1 => s.status == ServiceStatus::Running,
                2 => s.status == ServiceStatus::Stopped,
                3 => service_is_missed(s),
                _ => true,
            };
            if pass && velt_state::service_matches_query(s, q) {
                indices.push(i);
            }
        }
        // Pin needs-attention services to the top, matching the Paper theme.
        indices.sort_by_key(|&i| u8::from(!service_is_missed(&ui.services[i])));
        ui.svc_cache_key = Some((total, view as u8, q.to_owned()));
    }
    let count = indices.len();
    let content_h = header_h
        + if count == 0 {
            88.0
        } else {
            count as f32 * row_h
        };
    let viewport = Rect::new(
        area.x + 24.0,
        list_top,
        (area.w - 48.0).max(80.0),
        (area.y + area.h - 16.0 - list_top).max(40.0).min(content_h),
    );
    let wide = viewport.w >= 760.0;
    let slim = viewport.w < 520.0;
    let scroll = kit::begin_scroll(ui, viewport, content_h);

    let card_r = Rect::new(viewport.x, viewport.y, viewport.w, viewport.h);
    kit::card_fill(ui, card_r, RADIUS_XL);
    let _clip = ui.painter.push_clip(viewport);

    // Grid columns.
    let action_w = button_width(ui, start_l, None, false) + 20.0;
    let warn_label = tr("应运行，已停止", "Expected to run · stopped");
    let status_w = ui.painter.measure_text_width(warn_label, SMALL).ceil() + 32.0;
    let start_w = if slim { 0.0 } else { 136.0 };
    let start_x = viewport.x + viewport.w - action_w - start_w;
    let status_x = start_x - status_w;
    let name_w = if wide {
        viewport.w * 0.34
    } else {
        (status_x - viewport.x).max(0.0)
    };
    let desc_x = viewport.x + name_w;

    // Sticky header.
    let head_r = Rect::new(viewport.x, viewport.y, viewport.w, header_h);
    ui.painter
        .fill_rect(head_r, &kit::mix(ui.theme.card, ui.theme.surface, 0.35));
    ui.painter.draw_line(
        head_r.x,
        head_r.y + header_h - 0.5,
        head_r.x + head_r.w,
        head_r.y + header_h - 0.5,
        1.0,
        &t.border,
    );
    ui.painter.draw_text(
        tr("名称", "Name"),
        Rect::new(
            head_r.x + 16.0,
            head_r.y,
            (name_w - 16.0).max(0.0),
            header_h,
        ),
        SMALL,
        TextAlign::Left,
        &t.text_2,
    );
    if wide {
        ui.painter.draw_text(
            tr("描述", "Description"),
            Rect::new(
                desc_x,
                head_r.y,
                (status_x - desc_x - 12.0).max(40.0),
                header_h,
            ),
            SMALL,
            TextAlign::Left,
            &t.text_2,
        );
    }
    ui.painter.draw_text(
        tr("状态", "Status"),
        Rect::new(status_x, head_r.y, status_w, header_h),
        SMALL,
        TextAlign::Left,
        &t.text_2,
    );
    if !slim {
        ui.painter.draw_text(
            tr("启动类型", "Startup type"),
            Rect::new(start_x, head_r.y, start_w - 16.0, header_h),
            SMALL,
            TextAlign::Left,
            &t.text_2,
        );
    }

    let hit_start = ui.hit_regions.len();
    let dbl_start = ui.dbl_regions.len();
    let rclick_start = ui.rclick_regions.len();
    let body = Rect::new(
        viewport.x,
        viewport.y + header_h,
        viewport.w,
        (viewport.h - header_h).max(0.0),
    );
    let _body_clip = ui.painter.push_clip(body);
    // Rows.
    let first = ((scroll - header_h).max(0.0) / row_h).floor() as usize;
    let visible = (viewport.h / row_h).ceil() as usize + 2;
    let selected_sel = ui.fluent.selected_service.clone();
    let row_end = (first + visible).min(count);
    let now = ui.animation_time();
    for (pos, &idx) in indices
        .iter()
        .enumerate()
        .skip(first)
        .take(row_end.saturating_sub(first))
    {
        let y = viewport.y + header_h + pos as f32 * row_h - scroll;
        let rr = Rect::new(viewport.x, y.round(), viewport.w, row_h);
        if rr.y + rr.h < viewport.y + header_h || rr.y > viewport.y + viewport.h {
            continue;
        }
        let key = ui.service_name_keys.get(idx).cloned();
        let selected = key
            .as_ref()
            .is_some_and(|k| selected_sel.as_ref().is_some_and(|s| s == k));
        let hov = rr.intersect(body).is_some_and(|r| kit::hovered(ui, r));
        if selected {
            ui.painter.fill_rect(rr, &t.accent_soft);
            ui.painter.fill_rounded_rect(
                Rect::new(rr.x + 2.0, rr.y + rr.h * 0.25, 3.0, rr.h * 0.5),
                2.0,
                &t.accent,
            );
        } else if hov {
            ui.painter.fill_rect(rr, &t.subtle);
        }
        let s = &ui.services[idx];
        let warn = service_is_missed(s);
        let name = if s.display_name.is_empty() {
            s.name.as_str()
        } else {
            s.display_name.as_str()
        };
        kit::draw_ellipsis(
            ui,
            name,
            Rect::new(rr.x + 16.0, rr.y + 5.0, (name_w - 24.0).max(0.0), 20.0),
            BASE,
            TextAlign::Left,
            &t.text_1,
        );
        kit::draw_ellipsis(
            ui,
            &s.name,
            Rect::new(rr.x + 16.0, rr.y + 25.0, (name_w - 24.0).max(0.0), 16.0),
            SMALL,
            TextAlign::Left,
            &t.text_2,
        );
        if wide {
            kit::draw_ellipsis(
                ui,
                &s.description,
                Rect::new(desc_x, rr.y, (status_x - desc_x - 12.0).max(40.0), row_h),
                SMALL,
                TextAlign::Left,
                &t.text_2,
            );
        }
        // Status.
        let sy = rr.y + row_h * 0.5;
        let pending = ui.service_start_pending(&s.name);
        let status = if pending {
            ServiceStatus::StartPending
        } else {
            s.status
        };
        let (status_text, status_col) = match status {
            ServiceStatus::Running => (tr("正在运行", "Running"), t.text_1),
            ServiceStatus::Stopped if warn => (warn_label, t.amber),
            ServiceStatus::Stopped => (tr("已停止", "Stopped"), t.text_3),
            ServiceStatus::Paused => (tr("已暂停", "Paused"), t.text_1),
            ServiceStatus::StartPending => (tr("正在启动", "Starting"), t.text_1),
            ServiceStatus::StopPending => (tr("正在停止", "Stopping"), t.text_1),
            ServiceStatus::Other(_) => (tr("未知", "Unknown"), t.text_2),
        };
        let dot_x = status_x + 4.0;
        if warn && !pending {
            kit::draw_icon(
                ui,
                Icon::Glyph(crate::painter::UiGlyph::Warning),
                Rect::new(dot_x, sy - 7.0, 14.0, 14.0),
                t.amber,
            );
        } else if matches!(
            status,
            ServiceStatus::StartPending | ServiceStatus::StopPending
        ) {
            if sy + 6.0 > body.y && sy - 6.0 < body.y + body.h {
                ui.draw_service_progress(dot_x + 6.0, sy, now);
            }
        } else if s.status == ServiceStatus::Running {
            let p = ui.service_running_mark(&s.name, now);
            let color = kit::mix(t.accent, t.ok, p);
            ui.painter.fill_circle(dot_x + 5.0, sy, 4.0, &color);
        } else {
            ui.painter
                .stroke_circle(dot_x + 4.0, sy, 3.5, 1.2, &t.text_3);
        }
        ui.painter.draw_text(
            status_text,
            Rect::new(status_x + 22.0, rr.y, status_w - 24.0, row_h),
            SMALL,
            TextAlign::Left,
            &status_col,
        );
        if !slim {
            ui.painter.draw_text(
                start_type_label(s.start_type),
                Rect::new(start_x, rr.y, start_w - 16.0, row_h),
                SMALL,
                TextAlign::Left,
                &t.text_2,
            );
        }
        if let Some(k) = key {
            let title_start = ui.context_titles.len();
            let _ = write!(ui.context_titles, "{}", s.display_name);
            if ui.context_titles.len() == title_start {
                let _ = write!(ui.context_titles, "{}", s.name);
            }
            let title_end = ui.context_titles.len();
            ui.rclick_regions.push(RClickRegion {
                rect: rr,
                title: title_start..title_end,
                target: ContextTarget::Service {
                    name: k.clone(),
                    running: s.status == ServiceStatus::Running,
                },
            });
            let can_start = warn && !pending;
            ui.push_hit(rr, UiAction::FluentSelectService(k.clone()));
            if can_start {
                kit::button(
                    ui,
                    Rect::new(
                        rr.x + rr.w - action_w + 2.0,
                        rr.y + 10.0,
                        action_w - 14.0,
                        28.0,
                    ),
                    start_l,
                    None,
                    kit::ButtonTone::Standard,
                    false,
                    true,
                    UiAction::StartService(k),
                );
            }
        }
    }
    if count == 0 {
        ui.painter.draw_text(
            tr("没有匹配的服务", "No matching services"),
            body,
            BASE,
            TextAlign::Center,
            &t.text_2,
        );
    }
    ui.clip_regions_since(hit_start, dbl_start, rclick_start, body);
    ui.cached_svc_indices = indices;
}
