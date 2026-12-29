//! Shared Velt+ pages and settings sections. Uses the active theme's tokens so
//! the same code renders in Velt Paper, Fluent and Neutral.

use std::fmt::Write as _;

use crate::painter::{FontStyle, Rect, TextAlign};
use crate::themes::ThemeStyle;
use crate::{InputSlot, TextInputSpec, UiAction, VeltUi};
use velt_core::plus::{PAWNIO_SETUP_SHA256, PostAlertAction, WebhookPreset, etw_diag_flags};
use velt_state::AppState;

/// Localizes a Velt+ label. Takes `(en, zh)` explicitly; prefer the canonical
/// `(zh, en)` order for new shared helpers.
#[inline]
pub(crate) fn tr_en_zh(en: &'static str, zh: &'static str) -> &'static str {
    velt_core::i18n::choose(zh, en)
}

fn radius(ui: &VeltUi) -> f32 {
    ui.theme.style().card_radius()
}

fn control_radius(ui: &VeltUi) -> f32 {
    ui.theme.style().control_radius()
}

fn hovered(ui: &VeltUi, r: Rect) -> bool {
    !ui.any_overlay_open() && !ui.col_menu_open && r.contains(ui.hover_pos.0, ui.hover_pos.1)
}

fn card(ui: &VeltUi, r: Rect) {
    let t = ui.theme;
    let fill = match t.style() {
        ThemeStyle::Paper => t.panel,
        ThemeStyle::Fluent => t.card,
        ThemeStyle::Neutral => t.surface,
    };
    ui.painter.fill_rounded_rect(r, radius(ui), &fill);
    ui.painter
        .stroke_rounded_rect(r, radius(ui), 1.0, &t.border);
}

fn chip(ui: &mut VeltUi, r: Rect, label: &str, active: bool, action: UiAction) {
    let t = ui.theme;
    let hov = hovered(ui, r);
    let (bg, fg, line) = if active {
        (t.accent_soft, t.accent, t.accent)
    } else if hov {
        (t.hover, t.text_1, t.border_strong)
    } else {
        (t.subtle, t.text_2, t.border)
    };
    ui.painter.fill_rounded_rect(r, control_radius(ui), &bg);
    ui.painter
        .stroke_rounded_rect(r, control_radius(ui), 1.0, &line);
    ui.painter
        .draw_text(label, r, FontStyle::Small, TextAlign::Center, &fg);
    ui.push_hit(r, action);
}

fn button(
    ui: &mut VeltUi,
    r: Rect,
    label: &str,
    primary: bool,
    enabled: bool,
    active: bool,
    action: UiAction,
) {
    let t = ui.theme;
    let hov = enabled && hovered(ui, r);
    let mut bg = if primary {
        if active || hov {
            t.accent
        } else {
            t.accent_soft
        }
    } else if active {
        t.track
    } else if hov {
        t.hover
    } else {
        t.subtle
    };
    let mut fg = if primary {
        if active || hov {
            t.accent_inv
        } else {
            t.accent
        }
    } else if active || hov {
        t.text_1
    } else {
        t.text_2
    };
    let mut line = if primary { t.accent } else { t.border };
    if !enabled {
        bg.a *= 0.45;
        fg.a *= 0.45;
        line.a *= 0.45;
    }
    ui.painter.fill_rounded_rect(r, control_radius(ui), &bg);
    ui.painter
        .stroke_rounded_rect(r, control_radius(ui), 1.0, &line);
    ui.painter
        .draw_text(label, r, FontStyle::Small, TextAlign::Center, &fg);
    if enabled {
        ui.push_hit(r, action);
    }
}

fn section_title(ui: &mut VeltUi, x: f32, y: f32, w: f32, title: &str, note: &str) -> f32 {
    let t = ui.theme;
    ui.painter.draw_text(
        title,
        Rect::new(x, y, (w - 8.0).max(80.0), 20.0),
        FontStyle::BodyMedium,
        TextAlign::Left,
        &t.text_1,
    );
    ui.painter.draw_text(
        note,
        Rect::new(x, y + 22.0, (w - 8.0).max(80.0), 18.0),
        FontStyle::Small,
        TextAlign::Left,
        &t.text_2,
    );
    y + 46.0
}

fn badge(
    ui: &mut VeltUi,
    x: f32,
    y: f32,
    text: &str,
    col: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
) -> f32 {
    let w = (ui.painter.measure_text_width(text, FontStyle::Small) + 18.0).max(40.0);
    let r = Rect::new(x, y, w, 22.0);
    let mut bg = col;
    bg.a = 0.14;
    ui.painter.fill_rounded_rect(r, 5.0, &bg);
    ui.painter.stroke_rounded_rect(r, 5.0, 1.0, &col);
    ui.painter
        .draw_text(text, r, FontStyle::Small, TextAlign::Center, &col);
    w
}

pub(super) fn text_input(
    ui: &mut VeltUi,
    r: Rect,
    input: InputSlot,
    text: &str,
    placeholder: &str,
    action: UiAction,
) {
    let t = ui.theme;
    let hov = hovered(ui, r);
    let focused = input
        .focused_input()
        .is_some_and(|focused_input| ui.is_input_focused(focused_input));
    ui.draw_text_input(TextInputSpec {
        rect: r,
        input,
        text,
        placeholder,
        font: FontStyle::Small,
        radius: control_radius(ui),
        bg: t.control,
        border: if hov || focused {
            t.accent
        } else {
            t.control_line
        },
        pad_left: 10.0,
        pad_right: 10.0,
        focused,
        alpha: 1.0,
        focus_action: Some(action),
        clear_action: None,
    });
}

fn service_status_line(
    ui: &VeltUi,
) -> (
    &'static str,
    windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
) {
    let t = ui.theme;
    if ui.plus.service_status.privileged_pipe_ok {
        (
            tr_en_zh("VeltService: Connected", "VeltService：已连接"),
            t.success,
        )
    } else if ui.plus.service_status.readonly_pipe_ok {
        (
            tr_en_zh("VeltService: Read-Only", "VeltService：只读连接"),
            t.amber,
        )
    } else {
        (tr_en_zh("Direct User-Mode", "用户态直连"), t.text_2)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Kernel page (ETW live diagnostics + driver / pool audit)
// Theme-native design across Velt Paper, WinUI 3 (Fluent), and Neutral (shadcn)
// ─────────────────────────────────────────────────────────────────────────────

fn kernel_card(ui: &VeltUi, r: Rect) {
    let t = ui.theme;
    let rad = match t.style() {
        ThemeStyle::Paper => 10.0,
        ThemeStyle::Fluent => 8.0,
        ThemeStyle::Neutral => 12.0,
    };
    let (fill, line) = match t.style() {
        ThemeStyle::Paper => (t.panel, t.border),
        ThemeStyle::Fluent => (t.card, t.card_line),
        ThemeStyle::Neutral => (t.card, t.card_line),
    };
    if t.style() == ThemeStyle::Paper {
        ui.painter.draw_shadow_rounded_rect(r, rad, 0.14);
    }
    ui.painter.fill_rounded_rect(r, rad, &fill);
    ui.painter.stroke_rounded_rect(r, rad, 1.0, &line);
}

fn kernel_badge(
    ui: &VeltUi,
    x: f32,
    y: f32,
    text: &str,
    col: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
    with_dot: bool,
) -> f32 {
    let dot_space = if with_dot { 12.0 } else { 0.0 };
    let tw = ui.painter.measure_text_width(text, FontStyle::Small);
    let w = (tw + 18.0 + dot_space).max(46.0);
    let r = Rect::new(x, y, w, 24.0);
    let mut bg = col;
    bg.a = 0.12;
    let mut bd = col;
    bd.a = 0.36;
    ui.painter.fill_rounded_rect(r, 12.0, &bg);
    ui.painter.stroke_rounded_rect(r, 12.0, 1.0, &bd);
    if with_dot {
        ui.painter
            .fill_circle(r.x + 11.0, r.y + r.h * 0.5, 3.2, &col);
    }
    ui.painter.draw_text(
        text,
        Rect::new(
            r.x + 9.0 + dot_space,
            r.y,
            (r.w - 14.0 - dot_space).max(16.0),
            r.h,
        ),
        FontStyle::Small,
        TextAlign::Left,
        &col,
    );
    w
}

fn kernel_kpi_card(
    ui: &VeltUi,
    r: Rect,
    label: &str,
    value: &str,
    sub: &str,
    accent: Option<windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F>,
) {
    let t = ui.theme;
    kernel_card(ui, r);
    if let Some(col) = accent {
        ui.painter.fill_rounded_rect(
            Rect::new(r.x + 1.0, r.y + 12.0, 3.0, (r.h - 24.0).max(16.0)),
            1.5,
            &col,
        );
    }
    let tx = r.x + 16.0;
    let tw = (r.w - 28.0).max(40.0);
    ui.painter.draw_text(
        label,
        Rect::new(tx, r.y + 11.0, tw, 16.0),
        FontStyle::Small,
        TextAlign::Left,
        &t.text_3,
    );
    let val_col = accent.unwrap_or(t.text_1);
    ui.painter.draw_text(
        value,
        Rect::new(tx, r.y + 30.0, tw, 28.0),
        FontStyle::KpiValue,
        TextAlign::Left,
        &val_col,
    );
    ui.painter.draw_text(
        sub,
        Rect::new(tx, r.y + 60.0, tw, 16.0),
        FontStyle::Small,
        TextAlign::Left,
        &t.text_2,
    );
}

fn kernel_segmented<const N: usize>(
    ui: &mut VeltUi,
    x: f32,
    y: f32,
    h: f32,
    items: [(&str, UiAction, bool); N],
) -> f32 {
    let t = ui.theme;
    let pad = 3.0;
    let mut widths = [0.0_f32; N];
    let mut total_w = pad * 2.0;
    for (i, (label, _, _)) in items.iter().enumerate() {
        let bw = (ui.painter.measure_text_width(label, FontStyle::Small) + 26.0).max(92.0);
        widths[i] = bw;
        total_w += bw;
    }
    let rad = match t.style() {
        ThemeStyle::Neutral => 8.0,
        ThemeStyle::Fluent => 6.0,
        ThemeStyle::Paper => 8.0,
    };
    let track = Rect::new(x, y, total_w, h);
    ui.painter.fill_rounded_rect(track, rad, &t.subtle);
    ui.painter.stroke_rounded_rect(track, rad, 1.0, &t.border);

    let mut cx = x + pad;
    for (i, (label, act, active)) in items.into_iter().enumerate() {
        let bw = widths[i];
        let br = Rect::new(cx, y + pad, bw, h - pad * 2.0);
        let hov = hovered(ui, br);
        if active {
            let fill = match t.style() {
                ThemeStyle::Paper => t.panel,
                ThemeStyle::Fluent | ThemeStyle::Neutral => t.card,
            };
            ui.painter
                .fill_rounded_rect(br, (rad - 2.0).max(4.0), &fill);
            ui.painter
                .stroke_rounded_rect(br, (rad - 2.0).max(4.0), 1.0, &t.border);
        } else if hov {
            ui.painter
                .fill_rounded_rect(br, (rad - 2.0).max(4.0), &t.hover);
        }
        ui.painter.draw_text(
            label,
            br,
            FontStyle::Small,
            TextAlign::Center,
            if active || hov { &t.text_1 } else { &t.text_2 },
        );
        ui.push_hit(br, act);
        cx += bw;
    }
    total_w
}

fn kernel_error_banner(ui: &VeltUi, x: f32, y: f32, w: f32, msg: &str) -> f32 {
    let t = ui.theme;
    let r = Rect::new(x, y, w, 38.0);
    let mut bg = t.danger;
    bg.a = 0.10;
    let mut bd = t.danger;
    bd.a = 0.35;
    ui.painter.fill_rounded_rect(r, 8.0, &bg);
    ui.painter.stroke_rounded_rect(r, 8.0, 1.0, &bd);
    ui.painter
        .fill_circle(r.x + 16.0, r.y + r.h * 0.5, 4.0, &t.danger);
    ui.painter.draw_text(
        msg,
        Rect::new(r.x + 28.0, r.y, (r.w - 40.0).max(40.0), r.h),
        FontStyle::Small,
        TextAlign::Left,
        &t.danger,
    );
    y + 48.0
}

fn kernel_empty_card(
    ui: &mut VeltUi,
    x: f32,
    y: f32,
    w: f32,
    title: &str,
    desc: &str,
    cta: Option<(&str, UiAction, bool)>,
) -> f32 {
    let t = ui.theme;
    let h = if cta.is_some() { 156.0 } else { 114.0 };
    let r = Rect::new(x, y, w, h);
    kernel_card(ui, r);
    ui.painter.draw_text(
        title,
        Rect::new(r.x + 24.0, r.y + 28.0, (r.w - 48.0).max(80.0), 22.0),
        FontStyle::BodyMedium,
        TextAlign::Center,
        &t.text_1,
    );
    ui.painter.draw_text(
        desc,
        Rect::new(r.x + 24.0, r.y + 56.0, (r.w - 48.0).max(80.0), 34.0),
        FontStyle::Small,
        TextAlign::Center,
        &t.text_2,
    );
    if let Some((lbl, act, enabled)) = cta {
        let bw = (ui.painter.measure_text_width(lbl, FontStyle::Small) + 34.0).max(132.0);
        let br = Rect::new(r.x + (r.w - bw) * 0.5, r.y + 102.0, bw, 32.0);
        button(ui, br, lbl, true, enabled, false, act);
    }
    y + h + 12.0
}

fn format_latency_into(buf: &mut String, us: u64) {
    buf.clear();
    if us == 0 {
        buf.push('—');
    } else if us < 1000 {
        let _ = write!(buf, "{us} µs");
    } else if us < 100_000 {
        let _ = write!(buf, "{:.2} ms", us as f64 / 1000.0);
    } else {
        let _ = write!(buf, "{:.1} ms", us as f64 / 1000.0);
    }
}

fn format_signed_bytes_into(buf: &mut String, delta: i64) {
    buf.clear();
    if delta == 0 {
        buf.push('—');
        return;
    }
    let sign = if delta > 0 { '+' } else { '-' };
    let abs = delta.unsigned_abs();
    if abs >= 1 << 30 {
        let _ = write!(buf, "{sign}{:.2} GB", abs as f64 / (1u64 << 30) as f64);
    } else if abs >= 1 << 20 {
        let _ = write!(buf, "{sign}{:.2} MB", abs as f64 / (1u64 << 20) as f64);
    } else if abs >= 1 << 10 {
        let _ = write!(buf, "{sign}{:.1} KB", abs as f64 / 1024.0);
    } else {
        let _ = write!(buf, "{sign}{abs} B");
    }
}

pub(crate) fn draw_kernel(ui: &mut VeltUi, state: &AppState, area: Rect) {
    super::kernel_page::draw_kernel(ui, state, area);
}

#[allow(dead_code)]
fn draw_kernel_legacy(ui: &mut VeltUi, state: &AppState, area: Rect) {
    let t = ui.theme;
    let allow_hover = !ui.any_overlay_open() && !ui.col_menu_open;
    let style = t.style();
    let inner_w = (area.w - 48.0).clamp(240.0, 1280.0);
    let inner_x = area.x + ((area.w - inner_w) * 0.5).floor();

    // ── Header band ──────────────────────────────────────────────────────
    let header_h = if style == ThemeStyle::Paper {
        82.0
    } else {
        74.0
    };
    if style == ThemeStyle::Paper {
        let hdr = Rect::new(area.x, area.y, area.w, header_h);
        ui.painter.fill_vertical_gradient(hdr, &t.sky_top, &t.sky);
        ui.painter.draw_line(
            area.x,
            area.y + header_h - 0.5,
            area.x + area.w,
            area.y + header_h - 0.5,
            1.0,
            &t.border,
        );
    }
    let title_y = area.y
        + if style == ThemeStyle::Paper {
            16.0
        } else {
            14.0
        };
    let title_font = match style {
        ThemeStyle::Fluent => FontStyle::FluentTitle,
        ThemeStyle::Neutral => FontStyle::NeutralTitle,
        ThemeStyle::Paper => FontStyle::Headline,
    };
    ui.painter.draw_text(
        tr_en_zh("Kernel", "内核"),
        Rect::new(inner_x, title_y, 220.0, 34.0),
        title_font,
        TextAlign::Left,
        &t.text_1,
    );
    ui.painter.draw_text(
        tr_en_zh(
            "Real-time ETW latency diagnostics · signed driver & kernel pool audit",
            "实时 ETW 内核延迟诊断 · 驱动签名与内核内存池审计",
        ),
        Rect::new(inner_x, title_y + 34.0, (inner_w * 0.62).max(160.0), 18.0),
        FontStyle::Small,
        TextAlign::Left,
        &t.text_2,
    );

    // Right-aligned live VeltService status pill.
    let (svc_txt, svc_col) = service_status_line(ui);
    let svc_w = ui.painter.measure_text_width(svc_txt, FontStyle::Small) + 30.0;
    kernel_badge(
        ui,
        inner_x + inner_w - svc_w,
        title_y + 6.0,
        svc_txt,
        svc_col,
        true,
    );

    // ── Mode switch + primary action bar ─────────────────────────────────
    let bar_y = area.y + header_h + 12.0;
    let is_audit = matches!(ui.plus.section, crate::PlusSection::KernelAudit);
    kernel_segmented(
        ui,
        inner_x,
        bar_y,
        34.0,
        [
            (
                tr_en_zh("Live ETW Diagnostics", "实时 ETW 诊断"),
                UiAction::PlusSelectSection(crate::PlusSection::EtwDiag),
                !is_audit,
            ),
            (
                tr_en_zh("Driver & Pool Audit", "驱动与内存池审计"),
                UiAction::PlusSelectSection(crate::PlusSection::KernelAudit),
                is_audit,
            ),
        ],
    );

    if !is_audit {
        let refresh_w = 78.0;
        let toggle_lbl = if ui.plus.etw_running {
            tr_en_zh("Stop ETW", "停止 ETW")
        } else {
            tr_en_zh("Start ETW", "开始 ETW 采集")
        };
        let toggle_w =
            (ui.painter.measure_text_width(toggle_lbl, FontStyle::Small) + 28.0).max(114.0);
        let rr = Rect::new(inner_x + inner_w - refresh_w, bar_y + 1.0, refresh_w, 32.0);
        button(
            ui,
            rr,
            if ui.plus.etw_busy {
                tr_en_zh("Working...", "处理中…")
            } else {
                tr_en_zh("Refresh", "刷新")
            },
            false,
            !ui.plus.etw_busy && ui.plus.etw_running,
            false,
            UiAction::PlusRefreshEtw,
        );
        let tr_r = Rect::new(rr.x - 8.0 - toggle_w, bar_y + 1.0, toggle_w, 32.0);
        button(
            ui,
            tr_r,
            toggle_lbl,
            !ui.plus.etw_running,
            !ui.plus.etw_busy,
            ui.plus.etw_running,
            UiAction::PlusToggleEtw,
        );
        if ui.plus.etw_running {
            let lt = tr_en_zh("ETW Live · 30s watchdog", "ETW 采集中 · 30s 超时保护");
            let lw = ui.painter.measure_text_width(lt, FontStyle::Small) + 30.0;
            if tr_r.x - 10.0 - lw > inner_x + 300.0 {
                kernel_badge(ui, tr_r.x - 10.0 - lw, bar_y + 5.0, lt, t.success, true);
            }
        }
    } else {
        let lbl = if ui.plus.audit_loading {
            tr_en_zh("Scanning...", "扫描中…")
        } else {
            tr_en_zh("Refresh Snapshot", "刷新快照")
        };
        let rw = (ui.painter.measure_text_width(lbl, FontStyle::Small) + 28.0).max(96.0);
        button(
            ui,
            Rect::new(inner_x + inner_w - rw, bar_y + 1.0, rw, 32.0),
            lbl,
            false,
            !ui.plus.audit_loading,
            false,
            UiAction::PlusRefreshAudit,
        );
    }

    // ── Scrollable content viewport (outer gutter keeps scrollbar clear) ─
    let scroll_top = bar_y + 46.0;
    let viewport = Rect::new(
        area.x,
        scroll_top,
        area.w,
        (area.y + area.h - 12.0 - scroll_top).max(60.0),
    );
    ui.list_scroll.viewport = viewport;
    let start_y = (viewport.y + 2.0 - ui.list_scroll.offset).round();
    let hit_start = ui.hit_regions.len();
    let dbl_start = ui.dbl_regions.len();
    let rclick_start = ui.rclick_regions.len();
    let clip = ui.painter.push_clip(viewport);
    let end_y = if is_audit {
        draw_kernel_audit(ui, inner_x, start_y, inner_w, allow_hover)
    } else {
        draw_kernel_etw(ui, state, inner_x, start_y, inner_w, allow_hover)
    };
    let content_h = (end_y - start_y + 24.0).max(viewport.h);
    ui.list_scroll.content_h = content_h;
    ui.clamp_list_scroll(viewport.h, content_h);
    drop(clip);
    ui.clip_regions_since(hit_start, dbl_start, rclick_start, viewport);
}

fn draw_kernel_etw(
    ui: &mut VeltUi,
    state: &AppState,
    x: f32,
    mut y: f32,
    w: f32,
    allow_hover: bool,
) -> f32 {
    let t = ui.theme;
    let mut buf = std::mem::take(&mut ui.fmt_buf);
    let etw_view = ui.plus.etw_view;
    let etw_running = ui.plus.etw_running;
    let etw_busy = ui.plus.etw_busy;

    // ── 4 KPI summary cards ──────────────────────────────────────────────
    let kpi_cols = if w >= 740.0 { 4 } else { 2 };
    let kpi_gap = 12.0_f32;
    let kpi_w = ((w - kpi_gap * (kpi_cols - 1) as f32) / kpi_cols as f32).max(120.0);
    let kpi_h = 84.0_f32;
    let snapshot = ui.plus.etw_snapshot.take();
    {
        let mut v0 = String::new();
        let mut s0 = String::new();
        let mut v1 = String::new();
        let mut s1 = String::new();
        let mut v2 = String::new();
        let mut s2 = String::new();
        let mut v3 = String::new();
        let mut s3 = String::new();
        let (acc1, acc3) = if let Some(snap) = snapshot.as_ref() {
            let _ = write!(v0, "{}", snap.total_events);
            let _ = write!(
                s0,
                "{} · {} ms",
                tr_en_zh("Window", "统计窗口"),
                snap.window_ms
            );
            let peak = snap
                .dpc_isr_top
                .iter()
                .max_by_key(|d| d.dpc_max_us.max(d.isr_max_us));
            let peak_us = peak.map_or(0, |d| d.dpc_max_us.max(d.isr_max_us));
            format_latency_into(&mut v1, peak_us);
            if let Some(p) = peak {
                s1.push_str(&p.driver_name);
            } else {
                s1.push_str(tr_en_zh("No latency spikes", "暂无延迟尖峰"));
            }
            let _ = write!(
                v2,
                "{} / {}",
                snap.dpc_isr_top.len(),
                snap.process_activity_top.len()
            );
            s2.push_str(tr_en_zh(
                "Drivers · active processes",
                "驱动数 · 活跃进程数",
            ));
            let _ = write!(v3, "{}", snap.events_lost);
            s3.push_str(if snap.events_lost == 0 {
                tr_en_zh("Zero buffer drops", "零事件丢弃")
            } else {
                tr_en_zh("ETW buffer overrun", "缓冲区存在丢弃")
            });
            let lat_col = if peak_us >= 2_000 {
                Some(t.danger)
            } else if peak_us >= 500 {
                Some(t.amber)
            } else if peak_us > 0 {
                Some(t.success)
            } else {
                None
            };
            let lost_col = if snap.events_lost > 0 {
                Some(t.danger)
            } else {
                Some(t.success)
            };
            (lat_col, lost_col)
        } else {
            v0.push('—');
            s0.push_str(tr_en_zh("Idle · click Start ETW", "未启动 · 点击开始采集"));
            v1.push('—');
            s1.push_str(tr_en_zh("DPC / ISR peak latency", "DPC / ISR 峰值耗时"));
            v2.push('—');
            s2.push_str(tr_en_zh(
                "Drivers · active processes",
                "驱动数 · 活跃进程数",
            ));
            v3.push('0');
            s3.push_str(tr_en_zh("No events dropped", "无丢弃"));
            (None, None)
        };
        let cards = [
            (
                tr_en_zh("Captured Events", "采集事件数"),
                v0.as_str(),
                s0.as_str(),
                None,
            ),
            (
                tr_en_zh("Peak DPC / ISR", "峰值 DPC / ISR"),
                v1.as_str(),
                s1.as_str(),
                acc1,
            ),
            (
                tr_en_zh("Active Entities", "活跃驱动 / 进程"),
                v2.as_str(),
                s2.as_str(),
                None,
            ),
            (
                tr_en_zh("Events Lost", "丢弃事件"),
                v3.as_str(),
                s3.as_str(),
                acc3,
            ),
        ];
        for (i, (lbl, val, sub, acc)) in cards.into_iter().enumerate() {
            let col = i % kpi_cols;
            let row = i / kpi_cols;
            let r = Rect::new(
                x + col as f32 * (kpi_w + kpi_gap),
                y + row as f32 * (kpi_h + kpi_gap),
                kpi_w,
                kpi_h,
            );
            kernel_kpi_card(ui, r, lbl, val, sub, acc);
        }
        let rows = if kpi_cols == 4 { 1 } else { 2 };
        y += rows as f32 * kpi_h + (rows - 1) as f32 * kpi_gap + 12.0;
    }

    // ── Error banner if present ──────────────────────────────────────────
    let etw_error = ui.plus.etw_error.take();
    if let Some(err) = etw_error.as_deref() {
        y = kernel_error_banner(ui, x, y, w, err);
    }

    // ── Control card: ETW providers + sub-view selector ──────────────────
    let flags: [(&'static str, u32); 9] = [
        ("DPC", etw_diag_flags::DPC),
        ("ISR", etw_diag_flags::INTERRUPT),
        ("CSWITCH", etw_diag_flags::CSWITCH),
        ("FAULTS", etw_diag_flags::HARD_FAULTS),
        ("PROC", etw_diag_flags::PROCESS),
        ("FILE", etw_diag_flags::FILE_IO),
        ("REG", etw_diag_flags::REGISTRY),
        ("NET", etw_diag_flags::NETWORK),
        ("PROF", etw_diag_flags::PROFILE),
    ];
    let pad = 16.0;
    let inner_w = (w - pad * 2.0).max(160.0);
    // Pre-measure chip rows so card height fits cleanly on narrow windows.
    let mut chip_rows = 1usize;
    let mut probe_x = 0.0_f32;
    for (name, _) in flags {
        let cw = (ui.painter.measure_text_width(name, FontStyle::Small) + 24.0).max(52.0);
        if probe_x > 0.0 && probe_x + cw > inner_w {
            probe_x = 0.0;
            chip_rows += 1;
        }
        probe_x += cw + 6.0;
    }
    let ctrl_h = 36.0 + chip_rows as f32 * 30.0 + 14.0 + 46.0;
    let ctrl_r = Rect::new(x, y, w, ctrl_h);
    kernel_card(ui, ctrl_r);

    let mut cy = y + 12.0;
    ui.painter.draw_text(
        tr_en_zh("ETW Kernel Providers", "ETW 内核采集提供程序"),
        Rect::new(x + pad, cy, 240.0, 18.0),
        FontStyle::Small,
        TextAlign::Left,
        &t.text_2,
    );
    if etw_running {
        ui.painter.draw_text(
            tr_en_zh("Changes apply on next start", "切换后需重新开始采集生效"),
            Rect::new(x + pad + 200.0, cy, (inner_w - 200.0).max(80.0), 18.0),
            FontStyle::Small,
            TextAlign::Right,
            &t.text_3,
        );
    }
    cy += 24.0;
    let mut fx = x + pad;
    for (name, flag) in flags {
        let cw = (ui.painter.measure_text_width(name, FontStyle::Small) + 24.0).max(52.0);
        if fx > x + pad && fx + cw > x + pad + inner_w {
            fx = x + pad;
            cy += 30.0;
        }
        let active = (ui.plus.etw_flags & flag) != 0;
        chip(
            ui,
            Rect::new(fx, cy, cw, 24.0),
            name,
            active,
            UiAction::PlusToggleEtwFlag(flag),
        );
        fx += cw + 6.0;
    }
    cy += 34.0;
    ui.painter
        .draw_line(x + 1.0, cy, x + w - 1.0, cy, 1.0, &t.border);
    cy += 10.0;
    kernel_segmented(
        ui,
        x + pad,
        cy,
        30.0,
        [
            (
                tr_en_zh("Driver Latency (DPC/ISR)", "驱动延迟 DPC/ISR"),
                UiAction::PlusSelectEtwView(crate::PlusEtwView::Drivers),
                etw_view == crate::PlusEtwView::Drivers,
            ),
            (
                tr_en_zh("Process IO & Faults", "进程 IO 与缺页"),
                UiAction::PlusSelectEtwView(crate::PlusEtwView::Processes),
                etw_view == crate::PlusEtwView::Processes,
            ),
            (
                tr_en_zh("Lifecycle", "进程生命周期"),
                UiAction::PlusSelectEtwView(crate::PlusEtwView::Lifecycle),
                etw_view == crate::PlusEtwView::Lifecycle,
            ),
        ],
    );
    y = ctrl_r.y + ctrl_r.h + 12.0;

    // ── Table card or empty state ────────────────────────────────────────
    let Some(snap) = snapshot.as_ref() else {
        ui.plus.etw_error = etw_error;
        let end_y = if etw_running {
            kernel_empty_card(
                ui,
                x,
                y,
                w,
                tr_en_zh("Capturing live ETW events...", "正在等待首批 ETW 内核事件…"),
                tr_en_zh(
                    "Kernel trace session is active. Latency and IO tables will populate on the next tick.",
                    "内核跟踪会话已启动，下一采样周期将自动填充延迟与 IO 数据。",
                ),
                None,
            )
        } else {
            kernel_empty_card(
                ui,
                x,
                y,
                w,
                tr_en_zh(
                    "Ready to capture kernel telemetry",
                    "准备就绪，可随时开启实时内核采集",
                ),
                tr_en_zh(
                    "Select providers above and start a bounded 30-second ETW session to inspect DPC/ISR latency, hard faults, and process lifecycle.",
                    "在上方勾选需要监听的提供程序，点击开始即可启动带 30 秒自动保护的 ETW 会话，定位驱动延迟与进程 IO。",
                ),
                Some((
                    tr_en_zh("Start ETW Capture", "开始 ETW 采集"),
                    UiAction::PlusToggleEtw,
                    !etw_busy,
                )),
            )
        };
        ui.fmt_buf = buf;
        return end_y;
    };

    let row_h = 34.0_f32;
    let head_h = 34.0_f32;
    match etw_view {
        crate::PlusEtwView::Drivers => {
            let rows = snap.dpc_isr_top.len().min(50);
            if rows == 0 {
                y = kernel_empty_card(
                    ui,
                    x,
                    y,
                    w,
                    tr_en_zh(
                        "No DPC/ISR driver samples yet",
                        "暂未捕获到驱动 DPC/ISR 样本",
                    ),
                    tr_en_zh(
                        "Ensure DPC or ISR providers are enabled and wait a moment for kernel interrupts.",
                        "请确认已启用 DPC 或 ISR 提供程序，稍候片刻即可看到各驱动延迟排行。",
                    ),
                    None,
                );
            } else {
                let tbl_r = Rect::new(x, y, w, head_h + rows as f32 * row_h + 4.0);
                kernel_card(ui, tbl_r);
                let cols: [(&str, f32, TextAlign); 7] = [
                    (tr_en_zh("Driver", "驱动名称"), 0.28, TextAlign::Left),
                    (tr_en_zh("DPC #", "DPC 次数"), 0.10, TextAlign::Right),
                    (tr_en_zh("DPC Total", "DPC 总耗时"), 0.14, TextAlign::Right),
                    (tr_en_zh("DPC Max", "DPC 峰值"), 0.13, TextAlign::Right),
                    (tr_en_zh("ISR #", "ISR 次数"), 0.10, TextAlign::Right),
                    (tr_en_zh("ISR Total", "ISR 总耗时"), 0.13, TextAlign::Right),
                    (tr_en_zh("ISR Max", "ISR 峰值"), 0.12, TextAlign::Right),
                ];
                let mut ry = table_header_aligned(ui, x + 1.0, y + 1.0, w - 2.0, head_h, &cols);
                let max_lat = snap
                    .dpc_isr_top
                    .iter()
                    .map(|d| d.dpc_max_us.max(d.isr_max_us))
                    .max()
                    .unwrap_or(1)
                    .max(1);
                for d in snap.dpc_isr_top.iter().take(rows) {
                    let row_peak = d.dpc_max_us.max(d.isr_max_us);
                    let peak = row_peak == max_lat && max_lat > 1;
                    let rr = Rect::new(x + 1.0, ry, w - 2.0, row_h);
                    if peak {
                        let mut fill = t.accent;
                        fill.a = 0.08;
                        ui.painter.fill_rect(rr, &fill);
                        ui.painter.fill_rounded_rect(
                            Rect::new(rr.x + 1.0, rr.y + 5.0, 3.0, rr.h - 10.0),
                            1.5,
                            &t.accent,
                        );
                    } else if allow_hover && hovered(ui, rr) {
                        ui.painter.fill_rect(rr, &t.subtle);
                    }
                    let mut cx = x + 1.0;
                    let tw = w - 2.0;
                    draw_cell_aligned(
                        ui,
                        &d.driver_name,
                        cx,
                        ry,
                        tw * cols[0].1,
                        row_h,
                        if peak { t.accent } else { t.text_1 },
                        FontStyle::Small,
                        TextAlign::Left,
                    );
                    cx += tw * cols[0].1;

                    let nums: [(u64, bool, f32); 6] = [
                        (d.dpc_count, false, cols[1].1),
                        (d.dpc_total_us, true, cols[2].1),
                        (d.dpc_max_us, true, cols[3].1),
                        (d.isr_count, false, cols[4].1),
                        (d.isr_total_us, true, cols[5].1),
                        (d.isr_max_us, true, cols[6].1),
                    ];
                    for (ci, (val, is_us, frac)) in nums.into_iter().enumerate() {
                        let cw = tw * frac;
                        if is_us && (ci == 2 || ci == 5) && val > 0 {
                            let ratio = (val as f32 / max_lat as f32).clamp(0.06, 1.0);
                            let bw = ((cw - 14.0) * ratio).max(4.0);
                            let mut bar_c = if val >= 2_000 {
                                t.danger
                            } else if val >= 500 {
                                t.amber
                            } else {
                                t.accent
                            };
                            bar_c.a = 0.14;
                            ui.painter.fill_rounded_rect(
                                Rect::new(cx + cw - 8.0 - bw, ry + 6.0, bw, row_h - 12.0),
                                4.0,
                                &bar_c,
                            );
                        }
                        if is_us {
                            format_latency_into(&mut buf, val);
                        } else {
                            buf.clear();
                            let _ = write!(buf, "{val}");
                        }
                        let col = if is_us && (ci == 2 || ci == 5) && val >= 2_000 {
                            t.danger
                        } else if is_us && (ci == 2 || ci == 5) && val >= 500 {
                            t.amber
                        } else if peak {
                            t.accent
                        } else {
                            t.text_1
                        };
                        draw_cell_aligned(
                            ui,
                            &buf,
                            cx,
                            ry,
                            cw,
                            row_h,
                            col,
                            FontStyle::SmallMono,
                            TextAlign::Right,
                        );
                        cx += cw;
                    }
                    row_divider(ui, x + 1.0, ry + row_h, w - 2.0);
                    ry += row_h;
                }
                y = tbl_r.y + tbl_r.h + 12.0;
            }
        }
        crate::PlusEtwView::Processes => {
            let rows = snap.process_activity_top.len().min(64);
            if rows == 0 {
                y = kernel_empty_card(
                    ui,
                    x,
                    y,
                    w,
                    tr_en_zh(
                        "No process activity captured yet",
                        "暂未捕获到进程 IO 与缺页活动",
                    ),
                    tr_en_zh(
                        "Enable CSWITCH, FAULTS, FILE, REG, or NET providers to observe per-process activity.",
                        "开启 CSWITCH / FAULTS / FILE / REG / NET 提供程序即可观察各进程内核开销。",
                    ),
                    None,
                );
            } else {
                let tbl_r = Rect::new(x, y, w, head_h + rows as f32 * row_h + 4.0);
                kernel_card(ui, tbl_r);
                let cols: [(&str, f32, TextAlign); 7] = [
                    (
                        tr_en_zh("Process / PID", "进程 / PID"),
                        0.24,
                        TextAlign::Left,
                    ),
                    (tr_en_zh("CSwitch", "上下文切换"), 0.13, TextAlign::Right),
                    (tr_en_zh("Hard Faults", "硬缺页"), 0.12, TextAlign::Right),
                    (tr_en_zh("File IO", "文件 IO"), 0.12, TextAlign::Right),
                    (tr_en_zh("Registry", "注册表"), 0.12, TextAlign::Right),
                    (tr_en_zh("Network", "网络流量"), 0.15, TextAlign::Right),
                    (tr_en_zh("Profile", "采样样本"), 0.12, TextAlign::Right),
                ];
                let mut ry = table_header_aligned(ui, x + 1.0, y + 1.0, w - 2.0, head_h, &cols);
                let procs = state
                    .latest
                    .as_ref()
                    .map(|s| s.processes.as_slice())
                    .unwrap_or(&[]);
                for p in snap.process_activity_top.iter().take(rows) {
                    let rr = Rect::new(x + 1.0, ry, w - 2.0, row_h);
                    if allow_hover && hovered(ui, rr) {
                        ui.painter.fill_rect(rr, &t.subtle);
                    }
                    let mut cx = x + 1.0;
                    let tw = w - 2.0;
                    buf.clear();
                    if let Some(found) = procs.iter().find(|pr| pr.pid == p.pid) {
                        let _ = write!(buf, "{} ({})", found.name, p.pid);
                    } else {
                        let _ = write!(buf, "PID {}", p.pid);
                    }
                    draw_cell_aligned(
                        ui,
                        &buf,
                        cx,
                        ry,
                        tw * cols[0].1,
                        row_h,
                        t.text_1,
                        FontStyle::Small,
                        TextAlign::Left,
                    );
                    cx += tw * cols[0].1;
                    for (ci, (val, frac)) in [
                        (p.context_switches, cols[1].1),
                        (p.hard_faults, cols[2].1),
                        (p.file_ops, cols[3].1),
                        (p.registry_ops, cols[4].1),
                        (p.net_bytes, cols[5].1),
                        (p.profile_samples, cols[6].1),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        if ci == 4 {
                            format_bytes_into(&mut buf, val);
                        } else {
                            buf.clear();
                            let _ = write!(buf, "{val}");
                        }
                        draw_cell_aligned(
                            ui,
                            &buf,
                            cx,
                            ry,
                            tw * frac,
                            row_h,
                            if val > 0 { t.text_1 } else { t.text_3 },
                            FontStyle::SmallMono,
                            TextAlign::Right,
                        );
                        cx += tw * frac;
                    }
                    row_divider(ui, x + 1.0, ry + row_h, w - 2.0);
                    ry += row_h;
                }
                y = tbl_r.y + tbl_r.h + 12.0;
            }
        }
        crate::PlusEtwView::Lifecycle => {
            let rows = snap.recent_process_events.len().min(64);
            if rows == 0 {
                y = kernel_empty_card(
                    ui,
                    x,
                    y,
                    w,
                    tr_en_zh(
                        "No process start/exit events yet",
                        "暂未捕获到进程创建或退出事件",
                    ),
                    tr_en_zh(
                        "Enable the PROC provider to trace process creation and exit events in real time.",
                        "启用 PROC 提供程序即可实时追踪系统内进程的创建与退出轨迹。",
                    ),
                    None,
                );
            } else {
                let tbl_r = Rect::new(x, y, w, head_h + rows as f32 * row_h + 4.0);
                kernel_card(ui, tbl_r);
                let cols: [(&str, f32, TextAlign); 5] = [
                    (tr_en_zh("Time (ms)", "时间戳 (ms)"), 0.16, TextAlign::Right),
                    (tr_en_zh("Event", "事件"), 0.12, TextAlign::Left),
                    (tr_en_zh("PID", "PID"), 0.10, TextAlign::Right),
                    (tr_en_zh("PPID", "父 PID"), 0.10, TextAlign::Right),
                    (tr_en_zh("Image", "映像名称"), 0.52, TextAlign::Left),
                ];
                let mut ry = table_header_aligned(ui, x + 1.0, y + 1.0, w - 2.0, head_h, &cols);
                for e in snap.recent_process_events.iter().rev().take(rows) {
                    let rr = Rect::new(x + 1.0, ry, w - 2.0, row_h);
                    if allow_hover && hovered(ui, rr) {
                        ui.painter.fill_rect(rr, &t.subtle);
                    }
                    let mut cx = x + 1.0;
                    let tw = w - 2.0;
                    buf.clear();
                    let _ = write!(buf, "{}", e.timestamp_100ns / 10_000);
                    draw_cell_aligned(
                        ui,
                        &buf,
                        cx,
                        ry,
                        tw * cols[0].1,
                        row_h,
                        t.text_3,
                        FontStyle::SmallMono,
                        TextAlign::Right,
                    );
                    cx += tw * cols[0].1;
                    let (lbl, col) = if e.is_start {
                        (tr_en_zh("START", "启动"), t.success)
                    } else {
                        (tr_en_zh("EXIT", "退出"), t.amber)
                    };
                    kernel_badge(ui, cx + 8.0, ry + 5.0, lbl, col, false);
                    cx += tw * cols[1].1;
                    buf.clear();
                    let _ = write!(buf, "{}", e.pid);
                    draw_cell_aligned(
                        ui,
                        &buf,
                        cx,
                        ry,
                        tw * cols[2].1,
                        row_h,
                        t.text_2,
                        FontStyle::SmallMono,
                        TextAlign::Right,
                    );
                    cx += tw * cols[2].1;
                    buf.clear();
                    let _ = write!(buf, "{}", e.parent_pid);
                    draw_cell_aligned(
                        ui,
                        &buf,
                        cx,
                        ry,
                        tw * cols[3].1,
                        row_h,
                        t.text_2,
                        FontStyle::SmallMono,
                        TextAlign::Right,
                    );
                    cx += tw * cols[3].1;
                    draw_cell_aligned(
                        ui,
                        &e.image_name,
                        cx,
                        ry,
                        tw * cols[4].1,
                        row_h,
                        t.text_1,
                        FontStyle::Small,
                        TextAlign::Left,
                    );
                    row_divider(ui, x + 1.0, ry + row_h, w - 2.0);
                    ry += row_h;
                }
                y = tbl_r.y + tbl_r.h + 12.0;
            }
        }
    }
    ui.plus.etw_snapshot = snapshot;
    ui.plus.etw_error = etw_error;
    ui.fmt_buf = buf;
    y + 8.0
}

fn draw_kernel_audit(ui: &mut VeltUi, x: f32, mut y: f32, w: f32, allow_hover: bool) -> f32 {
    let t = ui.theme;
    let audit_view = ui.plus.audit_view;
    let driver_filter = ui.plus.driver_filter;
    let audit_loading = ui.plus.audit_loading;
    let mut buf = std::mem::take(&mut ui.fmt_buf);

    let audit_error = ui.plus.audit_error.take();
    let drivers = std::mem::take(&mut ui.plus.drivers);
    let pool_tags = std::mem::take(&mut ui.plus.pool_tags);
    let pool_deltas = std::mem::take(&mut ui.plus.pool_deltas);
    let big_pools = std::mem::take(&mut ui.plus.big_pools);

    // ── 4 KPI summary cards ──────────────────────────────────────────────
    let unsigned_n = drivers
        .iter()
        .filter(|d| {
            !matches!(
                d.signature_status,
                Some(velt_core::SignatureStatus::Verified)
            )
        })
        .count();
    let third_party_n = drivers
        .iter()
        .filter(|d| driver_matches(d, crate::PlusDriverFilter::ThirdParty))
        .count();
    let ms_n = drivers
        .iter()
        .filter(|d| driver_matches(d, crate::PlusDriverFilter::Microsoft))
        .count();
    let total_pool_bytes: u64 = pool_tags.iter().map(|p| p.total_used_bytes()).sum();
    let growing_n = pool_deltas
        .iter()
        .filter(|d| d.total_delta_bytes > 0)
        .count();
    let top_grow = pool_deltas.iter().find(|d| d.total_delta_bytes > 0);

    let kpi_cols = if w >= 740.0 { 4 } else { 2 };
    let kpi_gap = 12.0_f32;
    let kpi_w = ((w - kpi_gap * (kpi_cols - 1) as f32) / kpi_cols as f32).max(120.0);
    let kpi_h = 84.0_f32;
    {
        let mut v0 = String::new();
        let mut s0 = String::new();
        let mut v1 = String::new();
        let mut s1 = String::new();
        let mut v2 = String::new();
        let mut s2 = String::new();
        let mut v3 = String::new();
        let mut s3 = String::new();

        if drivers.is_empty() {
            v0.push('—');
            s0.push_str(tr_en_zh("Click Refresh to scan", "点击刷新扫描已加载驱动"));
            v1.push('—');
            s1.push_str(tr_en_zh("Signature audit pending", "待校验签名状态"));
        } else {
            let _ = write!(v0, "{}", drivers.len());
            let _ = write!(
                s0,
                "{} {} · {} {}",
                tr_en_zh("MS", "微软"),
                ms_n,
                tr_en_zh("3rd", "第三方"),
                third_party_n
            );
            let _ = write!(v1, "{unsigned_n}");
            s1.push_str(if unsigned_n == 0 {
                tr_en_zh("All drivers verified", "全部驱动均已通过签名校验")
            } else {
                tr_en_zh("Unsigned or unverified", "未签名或无法校验")
            });
        }
        if pool_tags.is_empty() {
            v2.push('—');
            s2.push_str(tr_en_zh("Switch to Pool Tag view", "切换至 Pool Tag 查看"));
        } else {
            format_bytes_into(&mut v2, total_pool_bytes);
            let _ = write!(
                s2,
                "{} {}",
                pool_tags.len(),
                tr_en_zh("active tags", "个活跃标签")
            );
        }
        if let Some(top) = top_grow {
            let _ = write!(v3, "{growing_n}");
            format_signed_bytes_into(&mut buf, top.total_delta_bytes);
            let _ = write!(s3, "{} {}", top.tag, buf);
        } else {
            v3.push_str(if pool_deltas.is_empty() { "—" } else { "0" });
            s3.push_str(if pool_deltas.is_empty() {
                tr_en_zh("Refresh twice to diff", "刷新两次即可对比泄漏增量")
            } else {
                tr_en_zh("No growing pool tags", "暂无持续增长的标签")
            });
        }
        let u_acc = if drivers.is_empty() {
            None
        } else if unsigned_n == 0 {
            Some(t.success)
        } else {
            Some(t.amber)
        };
        let g_acc = if growing_n > 0 { Some(t.danger) } else { None };
        let cards = [
            (
                tr_en_zh("Loaded Drivers", "已加载驱动"),
                v0.as_str(),
                s0.as_str(),
                None,
            ),
            (
                tr_en_zh("Unsigned / Unverified", "未签名 / 异常"),
                v1.as_str(),
                s1.as_str(),
                u_acc,
            ),
            (
                tr_en_zh("Kernel Pool Total", "内核内存池总计"),
                v2.as_str(),
                s2.as_str(),
                None,
            ),
            (
                tr_en_zh("Growing Pool Tags", "增长中 Pool Tag"),
                v3.as_str(),
                s3.as_str(),
                g_acc,
            ),
        ];
        for (i, (lbl, val, sub, acc)) in cards.into_iter().enumerate() {
            let col = i % kpi_cols;
            let row = i / kpi_cols;
            let r = Rect::new(
                x + col as f32 * (kpi_w + kpi_gap),
                y + row as f32 * (kpi_h + kpi_gap),
                kpi_w,
                kpi_h,
            );
            kernel_kpi_card(ui, r, lbl, val, sub, acc);
        }
        let rows = if kpi_cols == 4 { 1 } else { 2 };
        y += rows as f32 * kpi_h + (rows - 1) as f32 * kpi_gap + 12.0;
    }

    if let Some(err) = audit_error.as_deref() {
        y = kernel_error_banner(ui, x, y, w, err);
    }

    // ── Control card: audit sub-views + driver signature filter pills ────
    let pad = 16.0;
    let show_filters = audit_view == crate::PlusAuditView::Drivers;
    let ctrl_h = if show_filters { 92.0 } else { 54.0 };
    let ctrl_r = Rect::new(x, y, w, ctrl_h);
    kernel_card(ui, ctrl_r);
    kernel_segmented(
        ui,
        x + pad,
        y + 11.0,
        32.0,
        [
            (
                tr_en_zh("Loaded Drivers", "已加载驱动"),
                UiAction::PlusSelectAuditView(crate::PlusAuditView::Drivers),
                audit_view == crate::PlusAuditView::Drivers,
            ),
            (
                tr_en_zh("Pool Tag Delta", "Pool Tag 增量"),
                UiAction::PlusSelectAuditView(crate::PlusAuditView::PoolTags),
                audit_view == crate::PlusAuditView::PoolTags,
            ),
            (
                tr_en_zh("Big Pool", "Big Pool 大块分配"),
                UiAction::PlusSelectAuditView(crate::PlusAuditView::BigPools),
                audit_view == crate::PlusAuditView::BigPools,
            ),
        ],
    );

    if show_filters {
        ui.painter
            .draw_line(x + 1.0, y + 52.0, x + w - 1.0, y + 52.0, 1.0, &t.border);
        let filters = [
            (
                tr_en_zh("All", "全部"),
                drivers.len(),
                crate::PlusDriverFilter::All,
            ),
            (
                tr_en_zh("Unsigned", "未签名"),
                unsigned_n,
                crate::PlusDriverFilter::Unsigned,
            ),
            (
                tr_en_zh("Third-party", "第三方"),
                third_party_n,
                crate::PlusDriverFilter::ThirdParty,
            ),
            (
                tr_en_zh("Microsoft", "微软"),
                ms_n,
                crate::PlusDriverFilter::Microsoft,
            ),
        ];
        let mut fx = x + pad;
        let fy = y + 60.0;
        for (label, count, filter) in filters {
            buf.clear();
            let _ = write!(buf, "{label} ({count})");
            let bw = (ui.painter.measure_text_width(&buf, FontStyle::Small) + 22.0).max(74.0);
            chip(
                ui,
                Rect::new(fx, fy, bw, 24.0),
                &buf,
                driver_filter == filter,
                UiAction::PlusSelectDriverFilter(filter),
            );
            fx += bw + 6.0;
        }
    }
    y = ctrl_r.y + ctrl_r.h + 12.0;

    let row_h = 34.0_f32;
    let head_h = 34.0_f32;
    let is_en = velt_core::i18n::is_en();
    match audit_view {
        crate::PlusAuditView::Drivers => {
            let matched_count = drivers
                .iter()
                .filter(|d| driver_matches(d, driver_filter))
                .take(96)
                .count();
            if matched_count == 0 {
                y = kernel_empty_card(
                    ui,
                    x,
                    y,
                    w,
                    if audit_loading {
                        tr_en_zh(
                            "Scanning loaded kernel drivers...",
                            "正在枚举已加载内核驱动与签名…",
                        )
                    } else if drivers.is_empty() {
                        tr_en_zh("No driver snapshot yet", "尚未获取驱动快照")
                    } else {
                        tr_en_zh(
                            "No drivers match this filter",
                            "当前筛选条件下没有匹配的驱动",
                        )
                    },
                    if drivers.is_empty() {
                        tr_en_zh(
                            "Click Refresh Snapshot to enumerate all loaded kernel modules and verify Authenticode signatures.",
                            "点击刷新快照即可枚举系统已加载的全部内核模块并校验数字签名。",
                        )
                    } else {
                        tr_en_zh(
                            "Try switching back to All drivers to inspect the complete module list.",
                            "可切换回“全部”查看完整的已加载驱动列表。",
                        )
                    },
                    if drivers.is_empty() {
                        Some((
                            tr_en_zh("Scan Drivers", "立即扫描驱动"),
                            UiAction::PlusRefreshAudit,
                            !audit_loading,
                        ))
                    } else {
                        None
                    },
                );
            } else {
                let tbl_r = Rect::new(x, y, w, head_h + matched_count as f32 * row_h + 4.0);
                kernel_card(ui, tbl_r);
                let cols: [(&str, f32, TextAlign); 6] = [
                    (tr_en_zh("Driver", "驱动名称"), 0.21, TextAlign::Left),
                    (tr_en_zh("Signature", "签名状态"), 0.13, TextAlign::Left),
                    (tr_en_zh("Signer", "签名者"), 0.17, TextAlign::Left),
                    (tr_en_zh("Size", "大小"), 0.09, TextAlign::Right),
                    (tr_en_zh("Base", "基址"), 0.15, TextAlign::Right),
                    (tr_en_zh("Path", "路径"), 0.25, TextAlign::Left),
                ];
                let mut ry = table_header_aligned(ui, x + 1.0, y + 1.0, w - 2.0, head_h, &cols);
                for d in drivers
                    .iter()
                    .filter(|d| driver_matches(d, driver_filter))
                    .take(96)
                {
                    let rr = Rect::new(x + 1.0, ry, w - 2.0, row_h);
                    if allow_hover && hovered(ui, rr) {
                        ui.painter.fill_rect(rr, &t.subtle);
                    }
                    let mut cx = x + 1.0;
                    let tw = w - 2.0;
                    draw_cell_aligned(
                        ui,
                        &d.name,
                        cx,
                        ry,
                        tw * cols[0].1,
                        row_h,
                        t.text_1,
                        FontStyle::Small,
                        TextAlign::Left,
                    );
                    cx += tw * cols[0].1;
                    let (sig_txt, sig_col) = match d.signature_status {
                        Some(velt_core::SignatureStatus::Verified) => {
                            (tr_en_zh("Signed", "已签名"), t.success)
                        }
                        Some(velt_core::SignatureStatus::Invalid(_)) => {
                            (tr_en_zh("Invalid", "签名无效"), t.danger)
                        }
                        Some(_) => (tr_en_zh("Unsigned", "未签名"), t.amber),
                        None => (tr_en_zh("Unknown", "未知"), t.text_3),
                    };
                    kernel_badge(ui, cx + 6.0, ry + 5.0, sig_txt, sig_col, false);
                    cx += tw * cols[1].1;
                    draw_cell_aligned(
                        ui,
                        d.signer.as_deref().unwrap_or("—"),
                        cx,
                        ry,
                        tw * cols[2].1,
                        row_h,
                        t.text_2,
                        FontStyle::Small,
                        TextAlign::Left,
                    );
                    cx += tw * cols[2].1;
                    format_bytes_into(&mut buf, d.image_size as u64);
                    draw_cell_aligned(
                        ui,
                        &buf,
                        cx,
                        ry,
                        tw * cols[3].1,
                        row_h,
                        t.text_2,
                        FontStyle::SmallMono,
                        TextAlign::Right,
                    );
                    cx += tw * cols[3].1;
                    buf.clear();
                    let _ = write!(buf, "0x{:X}", d.image_base);
                    draw_cell_aligned(
                        ui,
                        &buf,
                        cx,
                        ry,
                        tw * cols[4].1,
                        row_h,
                        t.text_3,
                        FontStyle::SmallMono,
                        TextAlign::Right,
                    );
                    cx += tw * cols[4].1;
                    draw_cell_aligned(
                        ui,
                        &d.path,
                        cx,
                        ry,
                        tw * cols[5].1,
                        row_h,
                        t.text_2,
                        FontStyle::Small,
                        TextAlign::Left,
                    );
                    row_divider(ui, x + 1.0, ry + row_h, w - 2.0);
                    ry += row_h;
                }
                y = tbl_r.y + tbl_r.h + 12.0;
            }
        }
        crate::PlusAuditView::PoolTags => {
            let rows = pool_tags.len().min(96);
            if rows == 0 {
                y = kernel_empty_card(
                    ui,
                    x,
                    y,
                    w,
                    if audit_loading {
                        tr_en_zh(
                            "Querying kernel pool tags...",
                            "正在读取内核 Pool Tag 占用…",
                        )
                    } else {
                        tr_en_zh("No pool tag snapshot yet", "暂无 Pool Tag 快照")
                    },
                    tr_en_zh(
                        "Refresh twice to compute byte-accurate kernel memory deltas and spot leaking pool tags.",
                        "连续刷新两次即可计算精确到字节的内核内存池增量，快速定位内核泄漏。",
                    ),
                    Some((
                        tr_en_zh("Query Pool Tags", "读取 Pool Tag"),
                        UiAction::PlusRefreshAudit,
                        !audit_loading,
                    )),
                );
            } else {
                let tbl_r = Rect::new(x, y, w, head_h + rows as f32 * row_h + 4.0);
                kernel_card(ui, tbl_r);
                let cols: [(&str, f32, TextAlign); 5] = [
                    (tr_en_zh("Pool Tag", "Pool Tag"), 0.18, TextAlign::Left),
                    (tr_en_zh("Paged", "分页池"), 0.20, TextAlign::Right),
                    (tr_en_zh("Non-paged", "非分页池"), 0.20, TextAlign::Right),
                    (tr_en_zh("Total Used", "总占用"), 0.22, TextAlign::Right),
                    (
                        tr_en_zh("Snapshot Delta", "快照增量"),
                        0.20,
                        TextAlign::Right,
                    ),
                ];
                let mut ry = table_header_aligned(ui, x + 1.0, y + 1.0, w - 2.0, head_h, &cols);
                let max_used = pool_tags
                    .iter()
                    .take(rows)
                    .map(|p| p.total_used_bytes())
                    .max()
                    .unwrap_or(1)
                    .max(1);
                let delta_for = |tag: &str| -> i64 {
                    pool_deltas
                        .iter()
                        .find(|d| d.tag == tag)
                        .map_or(0, |d| d.total_delta_bytes)
                };
                for p in pool_tags.iter().take(rows) {
                    let rr = Rect::new(x + 1.0, ry, w - 2.0, row_h);
                    if allow_hover && hovered(ui, rr) {
                        ui.painter.fill_rect(rr, &t.subtle);
                    }
                    let mut cx = x + 1.0;
                    let tw = w - 2.0;
                    draw_cell_aligned(
                        ui,
                        &p.tag,
                        cx,
                        ry,
                        tw * cols[0].1,
                        row_h,
                        t.text_1,
                        FontStyle::SmallMono,
                        TextAlign::Left,
                    );
                    cx += tw * cols[0].1;
                    format_bytes_into(&mut buf, p.paged_used_bytes);
                    draw_cell_aligned(
                        ui,
                        &buf,
                        cx,
                        ry,
                        tw * cols[1].1,
                        row_h,
                        t.text_2,
                        FontStyle::SmallMono,
                        TextAlign::Right,
                    );
                    cx += tw * cols[1].1;
                    format_bytes_into(&mut buf, p.non_paged_used_bytes);
                    draw_cell_aligned(
                        ui,
                        &buf,
                        cx,
                        ry,
                        tw * cols[2].1,
                        row_h,
                        t.text_2,
                        FontStyle::SmallMono,
                        TextAlign::Right,
                    );
                    cx += tw * cols[2].1;

                    let used = p.total_used_bytes();
                    let ucw = tw * cols[3].1;
                    let ratio = (used as f32 / max_used as f32).clamp(0.04, 1.0);
                    let bw = ((ucw - 16.0) * ratio).max(4.0);
                    let mut bar_c = t.accent;
                    bar_c.a = 0.12;
                    ui.painter.fill_rounded_rect(
                        Rect::new(cx + ucw - 8.0 - bw, ry + 6.0, bw, row_h - 12.0),
                        4.0,
                        &bar_c,
                    );
                    format_bytes_into(&mut buf, used);
                    draw_cell_aligned(
                        ui,
                        &buf,
                        cx,
                        ry,
                        ucw,
                        row_h,
                        t.text_1,
                        FontStyle::SmallMono,
                        TextAlign::Right,
                    );
                    cx += ucw;

                    let delta = delta_for(&p.tag);
                    format_signed_bytes_into(&mut buf, delta);
                    let col = if delta > 0 {
                        t.danger
                    } else if delta < 0 {
                        t.success
                    } else {
                        t.text_3
                    };
                    draw_cell_aligned(
                        ui,
                        &buf,
                        cx,
                        ry,
                        tw * cols[4].1,
                        row_h,
                        col,
                        FontStyle::SmallMono,
                        TextAlign::Right,
                    );
                    row_divider(ui, x + 1.0, ry + row_h, w - 2.0);
                    ry += row_h;
                }
                y = tbl_r.y + tbl_r.h + 12.0;
            }
        }
        crate::PlusAuditView::BigPools => {
            let rows = big_pools.len().min(96);
            if rows == 0 {
                y = kernel_empty_card(
                    ui,
                    x,
                    y,
                    w,
                    if audit_loading {
                        tr_en_zh(
                            "Querying big pool allocations...",
                            "正在枚举 Big Pool 大块内核分配…",
                        )
                    } else {
                        tr_en_zh("No big pool entries yet", "暂无 Big Pool 大块分配数据")
                    },
                    tr_en_zh(
                        "Inspects single kernel pool allocations larger than one page (4 KB+).",
                        "展示单次分配超过一页（4 KB 及以上）的内核大块内存分配记录。",
                    ),
                    Some((
                        tr_en_zh("Query Big Pools", "读取 Big Pool"),
                        UiAction::PlusRefreshAudit,
                        !audit_loading,
                    )),
                );
            } else {
                let tbl_r = Rect::new(x, y, w, head_h + rows as f32 * row_h + 4.0);
                kernel_card(ui, tbl_r);
                let cols: [(&str, f32, TextAlign); 4] = [
                    (tr_en_zh("Pool Tag", "Pool Tag"), 0.20, TextAlign::Left),
                    (
                        tr_en_zh("Virtual Address", "内核虚拟地址"),
                        0.32,
                        TextAlign::Left,
                    ),
                    (
                        tr_en_zh("Allocation Size", "分配大小"),
                        0.24,
                        TextAlign::Right,
                    ),
                    (tr_en_zh("Pool Type", "内存池类型"), 0.24, TextAlign::Left),
                ];
                let mut ry = table_header_aligned(ui, x + 1.0, y + 1.0, w - 2.0, head_h, &cols);
                let max_sz = big_pools
                    .iter()
                    .take(rows)
                    .map(|b| b.size_bytes)
                    .max()
                    .unwrap_or(1)
                    .max(1);
                for b in big_pools.iter().take(rows) {
                    let rr = Rect::new(x + 1.0, ry, w - 2.0, row_h);
                    if allow_hover && hovered(ui, rr) {
                        ui.painter.fill_rect(rr, &t.subtle);
                    }
                    let mut cx = x + 1.0;
                    let tw = w - 2.0;
                    draw_cell_aligned(
                        ui,
                        &b.tag,
                        cx,
                        ry,
                        tw * cols[0].1,
                        row_h,
                        t.text_1,
                        FontStyle::SmallMono,
                        TextAlign::Left,
                    );
                    cx += tw * cols[0].1;
                    buf.clear();
                    let _ = write!(buf, "0x{:016X}", b.virtual_address);
                    draw_cell_aligned(
                        ui,
                        &buf,
                        cx,
                        ry,
                        tw * cols[1].1,
                        row_h,
                        t.text_2,
                        FontStyle::SmallMono,
                        TextAlign::Left,
                    );
                    cx += tw * cols[1].1;
                    let scw = tw * cols[2].1;
                    let ratio = (b.size_bytes as f32 / max_sz as f32).clamp(0.04, 1.0);
                    let bw = ((scw - 16.0) * ratio).max(4.0);
                    let mut bar_c = if b.non_paged { t.amber } else { t.accent };
                    bar_c.a = 0.14;
                    ui.painter.fill_rounded_rect(
                        Rect::new(cx + scw - 8.0 - bw, ry + 6.0, bw, row_h - 12.0),
                        4.0,
                        &bar_c,
                    );
                    format_bytes_into(&mut buf, b.size_bytes);
                    draw_cell_aligned(
                        ui,
                        &buf,
                        cx,
                        ry,
                        scw,
                        row_h,
                        t.text_1,
                        FontStyle::SmallMono,
                        TextAlign::Right,
                    );
                    cx += scw;
                    let (pt_lbl, pt_col) = if b.non_paged {
                        (if is_en { "Non-paged" } else { "非分页" }, t.amber)
                    } else {
                        (if is_en { "Paged" } else { "分页" }, t.text_2)
                    };
                    kernel_badge(ui, cx + 10.0, ry + 5.0, pt_lbl, pt_col, false);
                    row_divider(ui, x + 1.0, ry + row_h, w - 2.0);
                    ry += row_h;
                }
                y = tbl_r.y + tbl_r.h + 12.0;
            }
        }
    }
    ui.plus.audit_error = audit_error;
    ui.plus.drivers = drivers;
    ui.plus.pool_tags = pool_tags;
    ui.plus.pool_deltas = pool_deltas;
    ui.plus.big_pools = big_pools;
    ui.fmt_buf = buf;
    y + 8.0
}

fn driver_matches(d: &velt_core::plus::KernelDriverInfo, filter: crate::PlusDriverFilter) -> bool {
    let signed = matches!(
        d.signature_status,
        Some(velt_core::SignatureStatus::Verified)
    );
    let ms = d
        .signer
        .as_deref()
        .is_some_and(|s| s.to_ascii_lowercase().contains("microsoft"));
    match filter {
        crate::PlusDriverFilter::All => true,
        crate::PlusDriverFilter::Unsigned => !signed,
        crate::PlusDriverFilter::ThirdParty => signed && !ms,
        crate::PlusDriverFilter::Microsoft => signed && ms,
    }
}

fn table_header_aligned(
    ui: &VeltUi,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    cols: &[(&str, f32, TextAlign)],
) -> f32 {
    let t = ui.theme;
    ui.painter.fill_rect(Rect::new(x, y, w, h), &t.subtle);
    ui.painter
        .draw_line(x, y + h - 0.5, x + w, y + h - 0.5, 1.0, &t.border);
    let mut cx = x;
    for &(label, frac, align) in cols {
        let cw = w * frac;
        ui.painter.draw_text(
            label,
            Rect::new(cx + 10.0, y, (cw - 20.0).max(16.0), h),
            FontStyle::Small,
            align,
            &t.text_2,
        );
        cx += cw;
    }
    y + h
}

#[allow(clippy::too_many_arguments)]
fn draw_cell_aligned(
    ui: &VeltUi,
    text: &str,
    cx: f32,
    y: f32,
    cw: f32,
    rh: f32,
    col: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
    font: FontStyle,
    align: TextAlign,
) {
    let r = Rect::new(cx + 10.0, y, (cw - 20.0).max(10.0), rh);
    let clip = ui.painter.push_clip(r);
    ui.painter.draw_text(text, r, font, align, &col);
    drop(clip);
}

fn row_divider(ui: &VeltUi, x: f32, y: f32, w: f32) {
    let mut c = ui.theme.border;
    c.a *= 0.55;
    ui.painter.draw_line(x, y, x + w, y, 1.0, &c);
}

fn format_bytes_into(buf: &mut String, bytes: u64) {
    buf.clear();
    if bytes >= 1 << 30 {
        let _ = write!(buf, "{:.1} GB", bytes as f64 / (1u64 << 30) as f64);
    } else if bytes >= 1 << 20 {
        let _ = write!(buf, "{:.1} MB", bytes as f64 / (1u64 << 20) as f64);
    } else if bytes >= 1 << 10 {
        let _ = write!(buf, "{:.1} KB", bytes as f64 / 1024.0);
    } else {
        let _ = write!(buf, "{bytes} B");
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Settings: Drivers & background service
// ─────────────────────────────────────────────────────────────────────────────

pub(crate) fn draw_infrastructure_section(ui: &mut VeltUi, x: f32, y: f32, w: f32) -> f32 {
    let t = ui.theme;
    let y = section_title(
        ui,
        x,
        y,
        w,
        tr_en_zh("Drivers & Background Service", "驱动与后台服务"),
        tr_en_zh(
            "Optional signed PawnIO driver for low-level driver status detection and VeltService for UAC-free privileged operations.",
            "可选 PawnIO 官方签名驱动用于底层驱动状态检测；VeltService 后台提权服务实现免 UAC 的句柄强关、ETW 与深度清理。",
        ),
    );
    let gap = 12.0;
    let stack = w < 720.0;
    let cw = if stack { w } else { (w - gap) * 0.5 };
    let ch = 178.0;
    let left = Rect::new(x, y, cw, ch);
    let right = if stack {
        Rect::new(x, y + ch + gap, cw, ch)
    } else {
        Rect::new(x + cw + gap, y, cw, ch)
    };

    // VeltService card.
    card(ui, left);
    let svc_priv = ui.plus.service_status.privileged_pipe_ok;
    let svc_ro = ui.plus.service_status.readonly_pipe_ok;
    let (svc_badge, svc_col) = if svc_priv {
        (tr_en_zh("Connected", "已连接"), t.success)
    } else if svc_ro {
        (tr_en_zh("Read-only", "只读通道"), t.amber)
    } else {
        (tr_en_zh("Not running", "未运行"), t.text_3)
    };
    ui.painter.draw_text(
        tr_en_zh("VeltService Engine", "VeltService 后台服务"),
        Rect::new(left.x + 18.0, left.y + 16.0, left.w - 140.0, 22.0),
        FontStyle::BodyMedium,
        TextAlign::Left,
        &t.text_1,
    );
    let bw = ui.painter.measure_text_width(svc_badge, FontStyle::Small) + 20.0;
    badge(
        ui,
        left.x + left.w - bw - 16.0,
        left.y + 15.0,
        svc_badge,
        svc_col,
    );
    ui.painter.draw_text(
        tr_en_zh(
            "LocalSystem privileged pipe · read-only telemetry pipe",
            "LocalSystem 特权管道 · 只读遥测管道",
        ),
        Rect::new(left.x + 18.0, left.y + 46.0, left.w - 36.0, 18.0),
        FontStyle::Small,
        TextAlign::Left,
        &t.text_2,
    );
    let mut sb = std::mem::take(&mut ui.fmt_buf);
    sb.clear();
    let _ = write!(
        sb,
        "{}: {}  ·  {}: {}",
        tr_en_zh("Read-only", "只读管道"),
        if svc_ro {
            tr_en_zh("OK", "已连接")
        } else {
            "—"
        },
        tr_en_zh("Privileged", "特权管道"),
        if svc_priv {
            tr_en_zh("OK", "已连接")
        } else {
            "—"
        }
    );
    if let Some(v) = ui.plus.service_status.protocol_version {
        let _ = write!(sb, "  ·  IPC v{v}");
    }
    if let Some(err) = ui.plus.service_status.last_error.as_deref() {
        sb.clear();
        let _ = write!(sb, "{err}");
    }
    ui.painter.draw_text(
        sb.as_str(),
        Rect::new(left.x + 18.0, left.y + 70.0, left.w - 36.0, 20.0),
        FontStyle::SmallMono,
        TextAlign::Left,
        &t.text_3,
    );
    ui.fmt_buf = sb;
    let btn_y = left.y + ch - 48.0;
    let btn_w = ((left.w - 36.0 - 8.0) * 0.5).clamp(96.0, 170.0);
    let install_r = Rect::new(left.x + 18.0, btn_y, btn_w, 30.0);
    button(
        ui,
        install_r,
        if ui.plus.service_busy {
            tr_en_zh("Working...", "处理中…")
        } else if svc_ro || svc_priv {
            tr_en_zh("Reinstall & Start", "重装并启动")
        } else {
            tr_en_zh("Install Service", "安装后台服务")
        },
        !svc_priv,
        !ui.plus.service_busy,
        false,
        UiAction::PlusInstallService,
    );
    if svc_ro || svc_priv {
        let un_r = Rect::new(install_r.x + install_r.w + 8.0, btn_y, btn_w, 30.0);
        button(
            ui,
            un_r,
            if ui.plus.service_busy {
                tr_en_zh("Working...", "处理中…")
            } else {
                tr_en_zh("Uninstall", "卸载服务")
            },
            false,
            !ui.plus.service_busy,
            false,
            UiAction::PlusUninstallService,
        );
    }

    // PawnIO card.
    card(ui, right);
    let installed = ui.plus.pawnio_status.as_ref().is_some_and(|p| p.installed);
    let running = ui
        .plus
        .pawnio_status
        .as_ref()
        .is_some_and(|p| p.installed && p.driver_running);
    let (p_badge, p_col) = if running {
        (tr_en_zh("Verified", "已就绪"), t.success)
    } else if installed {
        (tr_en_zh("Stopped", "已停止"), t.amber)
    } else {
        (tr_en_zh("Not installed", "未安装"), t.text_3)
    };
    ui.painter.draw_text(
        tr_en_zh("PawnIO Hardware Driver", "PawnIO 硬件传感器驱动"),
        Rect::new(right.x + 18.0, right.y + 16.0, right.w - 140.0, 22.0),
        FontStyle::BodyMedium,
        TextAlign::Left,
        &t.text_1,
    );
    let pbw = ui.painter.measure_text_width(p_badge, FontStyle::Small) + 20.0;
    badge(
        ui,
        right.x + right.w - pbw - 16.0,
        right.y + 15.0,
        p_badge,
        p_col,
    );
    ui.painter.draw_text(
        tr_en_zh(
            "Official signed driver (SHA-256 verified) for low-level driver status detection. GPU telemetry is read from NVML / ADL2 / IGCL.",
            "官方签名驱动（自动 SHA-256 校验），用于底层驱动状态检测；GPU 温度与功耗由 NVML / ADL2 / IGCL 读取。",
        ),
        Rect::new(right.x + 18.0, right.y + 46.0, right.w - 36.0, 36.0),
        FontStyle::Small,
        TextAlign::Left,
        &t.text_2,
    );
    let sha_preview = &PAWNIO_SETUP_SHA256[..PAWNIO_SETUP_SHA256.len().min(24)];
    let mut hb = std::mem::take(&mut ui.fmt_buf);
    hb.clear();
    if let Some(progress) = ui.plus.pawnio_progress.as_deref() {
        let _ = write!(hb, "{progress}");
    } else {
        let _ = write!(hb, "SHA-256 {sha_preview}…");
    }
    ui.painter.draw_text(
        hb.as_str(),
        Rect::new(right.x + 18.0, right.y + 86.0, right.w - 36.0, 18.0),
        FontStyle::SmallMono,
        TextAlign::Left,
        &t.text_3,
    );
    ui.fmt_buf = hb;
    let p_btn_y = right.y + ch - 48.0;
    let p_btn = Rect::new(right.x + 18.0, p_btn_y, btn_w, 30.0);
    button(
        ui,
        p_btn,
        if ui.plus.pawnio_busy {
            tr_en_zh("Installing...", "安装中…")
        } else if installed {
            tr_en_zh("Reinstall PawnIO", "重新安装 PawnIO")
        } else {
            tr_en_zh("Download & Install", "一键下载并安装")
        },
        !installed,
        !ui.plus.pawnio_busy,
        false,
        UiAction::PlusInstallPawnIo,
    );
    if installed {
        let ur = Rect::new(p_btn.x + p_btn.w + 8.0, p_btn_y, btn_w, 30.0);
        button(
            ui,
            ur,
            if ui.plus.pawnio_busy {
                tr_en_zh("Working...", "处理中…")
            } else {
                tr_en_zh("Uninstall", "卸载驱动")
            },
            false,
            !ui.plus.pawnio_busy,
            false,
            UiAction::PlusUninstallPawnIo,
        );
    }
    let end = if stack { right.y + ch } else { left.y + ch };
    end + 16.0
}

// ─────────────────────────────────────────────────────────────────────────────
// Settings: Away mode & completion alerts
// ─────────────────────────────────────────────────────────────────────────────

const WEBHOOK_PRESETS: [WebhookPreset; 8] = [
    WebhookPreset::GenericJson,
    WebhookPreset::Discord,
    WebhookPreset::Slack,
    WebhookPreset::Telegram,
    WebhookPreset::Bark,
    WebhookPreset::Ntfy,
    WebhookPreset::Feishu,
    WebhookPreset::WeCom,
];

fn away_action_items() -> [(PostAlertAction, &'static str); 5] {
    [
        (PostAlertAction::None, tr_en_zh("None", "无")),
        (PostAlertAction::LockWorkstation, tr_en_zh("Lock", "锁屏")),
        (PostAlertAction::Sleep, tr_en_zh("Sleep", "睡眠")),
        (PostAlertAction::Hibernate, tr_en_zh("Hibernate", "休眠")),
        (PostAlertAction::Shutdown, tr_en_zh("Shutdown", "关机")),
    ]
}

fn away_preset_rows(ui: &VeltUi, inner_w: f32) -> usize {
    let mut px = 0.0_f32;
    let mut rows = 1usize;
    for preset in WEBHOOK_PRESETS {
        let cw = (ui
            .painter
            .measure_text_width(preset_label(preset), FontStyle::Small)
            + 18.0)
            .max(56.0);
        if px > 0.0 && px + cw > inner_w {
            rows += 1;
            px = 0.0;
        }
        px += cw + 4.0;
    }
    rows
}

fn away_action_rows(ui: &VeltUi, inner_w: f32) -> usize {
    let mut px = 0.0_f32;
    let mut rows = 1usize;
    for (_, label) in away_action_items() {
        let aw = (ui.painter.measure_text_width(label, FontStyle::Small) + 18.0).max(48.0);
        if px > 0.0 && px + aw > inner_w {
            rows += 1;
            px = 0.0;
        }
        px += aw + 4.0;
    }
    rows
}

/// Exact height used by `draw_away_section`; shared with scroll height estimates.
#[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
pub(crate) fn away_section_height(ui: &VeltUi, w: f32) -> f32 {
    let inner_w = (w - 32.0).max(200.0);
    let preset_rows = away_preset_rows(ui, inner_w) as f32;
    let action_rows = away_action_rows(ui, inner_w) as f32;
    let card1_h = 236.0 + (preset_rows - 1.0) * 28.0;
    let card2_h = 173.0 + (action_rows - 1.0) * 28.0;
    let rule_rows = ui.plus.alert_rules.len().max(1) as f32;
    let c3_h = 54.0 + rule_rows * 34.0;
    46.0 + card1_h + 12.0 + card2_h + 12.0 + c3_h + 16.0
}

pub(crate) fn draw_away_section(ui: &mut VeltUi, x: f32, y: f32, w: f32) -> f32 {
    let t = ui.theme;
    let mut y = section_title(
        ui,
        x,
        y,
        w,
        tr_en_zh("Away Mode & Completion Alerts", "离开模式与完成告警"),
        tr_en_zh(
            "Idle detection, DPAPI-encrypted webhooks, completion rules and optional power actions.",
            "空闲检测、DPAPI 加密 Webhook、完成/阈值规则与触发后的电源联动。",
        ),
    );
    let pad = 16.0;
    let inner_w = (w - pad * 2.0).max(200.0);

    // Card 1: Away mode + webhook.
    let webhook_presets = WEBHOOK_PRESETS;
    let preset_rows = away_preset_rows(ui, inner_w);
    let card1_h = 236.0 + (preset_rows.saturating_sub(1)) as f32 * 28.0;
    let c1 = Rect::new(x, y, w, card1_h);
    card(ui, c1);
    let ix = c1.x + pad;
    let mut iy = c1.y + 14.0;
    ui.painter.draw_text(
        tr_en_zh("Away Mode", "离开模式"),
        Rect::new(ix, iy, 160.0, 20.0),
        FontStyle::BodyMedium,
        TextAlign::Left,
        &t.text_1,
    );
    let (state_txt, state_col) = if ui.plus.away_enabled {
        if ui.plus.is_away {
            (tr_en_zh("AWAY · active", "已离开 · 告警生效"), t.accent)
        } else {
            (tr_en_zh("Armed · watching", "监控中"), t.success)
        }
    } else {
        (tr_en_zh("Off", "未启用"), t.text_3)
    };
    badge(ui, ix + 170.0, iy, state_txt, state_col);
    let toggle_lbl = if ui.plus.away_enabled {
        tr_en_zh("Disable", "关闭离开模式")
    } else {
        tr_en_zh("Enable Away Mode", "启用离开模式")
    };
    let toggle_w = 138.0;
    button(
        ui,
        Rect::new(c1.x + c1.w - pad - toggle_w, iy - 3.0, toggle_w, 28.0),
        toggle_lbl,
        !ui.plus.away_enabled,
        true,
        ui.plus.away_enabled,
        UiAction::PlusToggleAwayEngine,
    );
    iy += 30.0;
    let mut info = std::mem::take(&mut ui.fmt_buf);
    info.clear();
    let _ = write!(
        info,
        "{}: {:.0}s  ·  {}: {:.0}s",
        tr_en_zh("Idle now", "当前空闲"),
        ui.plus.idle_ms as f64 / 1000.0,
        tr_en_zh("Threshold", "空闲阈值"),
        ui.plus.away_threshold_secs as f64
    );
    ui.painter.draw_text(
        info.as_str(),
        Rect::new(ix, iy, inner_w, 18.0),
        FontStyle::SmallMono,
        TextAlign::Left,
        &t.text_3,
    );
    ui.fmt_buf = info;
    iy += 26.0;
    ui.painter.draw_text(
        tr_en_zh("Idle threshold", "空闲判定阈值"),
        Rect::new(ix, iy, 120.0, 18.0),
        FontStyle::Small,
        TextAlign::Left,
        &t.text_2,
    );
    let mut tx = ix + 128.0;
    for (secs, label) in [
        (60u64, "1m"),
        (300u64, "5m"),
        (900u64, "15m"),
        (1800u64, "30m"),
    ] {
        chip(
            ui,
            Rect::new(tx, iy - 3.0, 52.0, 24.0),
            label,
            ui.plus.away_threshold_secs == secs,
            UiAction::PlusSetAwayThreshold(secs),
        );
        tx += 56.0;
    }
    iy += 34.0;
    ui.painter.draw_text(
        tr_en_zh("Webhook preset (8 providers)", "Webhook 预设（8 种）"),
        Rect::new(ix, iy, 200.0, 18.0),
        FontStyle::Small,
        TextAlign::Left,
        &t.text_2,
    );
    iy += 24.0;
    let mut px = ix;
    for preset in webhook_presets {
        let label = preset_label(preset);
        let cw = (ui.painter.measure_text_width(label, FontStyle::Small) + 18.0).max(56.0);
        if px > ix && px + cw > ix + inner_w {
            px = ix;
            iy += 28.0;
        }
        chip(
            ui,
            Rect::new(px, iy, cw, 23.0),
            label,
            ui.plus.webhook_preset == preset,
            UiAction::PlusSelectWebhookPreset(preset),
        );
        px += cw + 4.0;
    }
    let url_y = c1.y + 158.0 + (preset_rows.saturating_sub(1)) as f32 * 28.0;
    let test_w = 88.0;
    let input_w = (inner_w - test_w - 6.0).max(80.0);
    let url_r = Rect::new(ix, url_y, input_w, 30.0);
    let url_text = std::mem::take(&mut ui.plus.webhook_url);
    text_input(
        ui,
        url_r,
        InputSlot::PlusWebhookUrl,
        &url_text,
        tr_en_zh(
            "Paste webhook URL (stored encrypted with DPAPI)",
            "粘贴 Webhook 地址（使用 DPAPI 加密保存）",
        ),
        UiAction::PlusFocusWebhookUrl,
    );
    ui.plus.webhook_url = url_text;
    let test_r = Rect::new(url_r.x + url_r.w + 6.0, url_y, test_w, 30.0);
    button(
        ui,
        test_r,
        if ui.plus.webhook_testing {
            tr_en_zh("Sending...", "发送中…")
        } else {
            tr_en_zh("Test", "测试推送")
        },
        false,
        !ui.plus.webhook_testing,
        false,
        UiAction::PlusTestWebhook,
    );
    let status = ui.plus.webhook_status.take();
    if let Some(status) = status.as_deref() {
        ui.painter.draw_text(
            status,
            Rect::new(ix, c1.y + card1_h - 24.0, inner_w, 16.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
    }
    ui.plus.webhook_status = status;
    y = c1.y + card1_h + 12.0;

    // Card 2: Add rule builder.
    let action_rows = away_action_rows(ui, inner_w);
    let rule_card_h = 173.0 + (action_rows.saturating_sub(1)) as f32 * 28.0;
    let c2 = Rect::new(x, y, w, rule_card_h);
    card(ui, c2);
    let mut ry = c2.y + 12.0;
    ui.painter.draw_text(
        tr_en_zh("Add Alert Rule", "新增告警规则"),
        Rect::new(c2.x + pad, ry, 200.0, 20.0),
        FontStyle::BodyMedium,
        TextAlign::Left,
        &t.text_1,
    );
    ry += 30.0;
    let kinds = [
        (
            tr_en_zh("Process exit", "进程退出"),
            crate::PlusRuleDraftKind::ProcessExit,
        ),
        (
            tr_en_zh("Low load", "低负载"),
            crate::PlusRuleDraftKind::LowLoad,
        ),
        (
            tr_en_zh("High temp", "高温"),
            crate::PlusRuleDraftKind::HighTemp,
        ),
        (
            tr_en_zh("High memory", "高内存"),
            crate::PlusRuleDraftKind::HighMemory,
        ),
    ];
    let mut kx = c2.x + pad;
    for (label, kind) in kinds {
        let kw = (ui.painter.measure_text_width(label, FontStyle::Small) + 22.0).max(76.0);
        chip(
            ui,
            Rect::new(kx, ry, kw, 25.0),
            label,
            ui.plus.rule_draft_kind == kind,
            UiAction::PlusSelectRuleKind(kind),
        );
        kx += kw + 4.0;
    }
    ry += 33.0;
    let placeholder = match ui.plus.rule_draft_kind {
        crate::PlusRuleDraftKind::ProcessExit => tr_en_zh("Process name or PID", "进程名或 PID"),
        crate::PlusRuleDraftKind::LowLoad => tr_en_zh("Max CPU % (0-100)", "CPU 上限 %（0-100）"),
        crate::PlusRuleDraftKind::HighTemp => {
            tr_en_zh("Min temp °C (30-125)", "温度下限 °C（30-125）")
        }
        crate::PlusRuleDraftKind::HighMemory => {
            tr_en_zh("Min memory % (1-100)", "内存下限 %（1-100）")
        }
    };
    let add_w = 100.0;
    let target_w = (inner_w - add_w - 8.0).max(100.0);
    let target_r = Rect::new(c2.x + pad, ry, target_w, 30.0);
    let target_text = std::mem::take(&mut ui.plus.rule_draft_target);
    text_input(
        ui,
        target_r,
        InputSlot::PlusRuleTarget,
        &target_text,
        placeholder,
        UiAction::PlusFocusRuleTarget,
    );
    ui.plus.rule_draft_target = target_text;
    let add_r = Rect::new(c2.x + c2.w - pad - add_w, ry, add_w, 30.0);
    button(
        ui,
        add_r,
        tr_en_zh("Add Rule", "添加规则"),
        true,
        true,
        false,
        UiAction::PlusAddAlertRule,
    );
    let action_label_y = c2.y + 113.0;
    ui.painter.draw_text(
        tr_en_zh("After trigger", "触发后动作"),
        Rect::new(c2.x + pad, action_label_y, inner_w, 18.0),
        FontStyle::Small,
        TextAlign::Left,
        &t.text_2,
    );
    let actions = away_action_items();
    let mut ax = c2.x + pad;
    let mut ay = c2.y + 135.0;
    for (act, label) in actions {
        let aw = (ui.painter.measure_text_width(label, FontStyle::Small) + 18.0).max(48.0);
        if ax > c2.x + pad && ax + aw > c2.x + c2.w - pad {
            ax = c2.x + pad;
            ay += 28.0;
        }
        chip(
            ui,
            Rect::new(ax, ay, aw, 26.0),
            label,
            ui.plus.rule_draft_action == act,
            UiAction::PlusSelectPostAction(act),
        );
        ax += aw + 4.0;
    }
    y = c2.y + rule_card_h + 12.0;

    // Card 3: existing rules.
    let rules_len = ui.plus.alert_rules.len();
    let rule_rows = rules_len as f32;
    let c3_h = 54.0 + rule_rows.max(1.0) * 34.0;
    let c3 = Rect::new(x, y, w, c3_h);
    card(ui, c3);
    ui.painter.draw_text(
        tr_en_zh("Active Rules", "已配置规则"),
        Rect::new(c3.x + pad, c3.y + 14.0, 200.0, 20.0),
        FontStyle::BodyMedium,
        TextAlign::Left,
        &t.text_1,
    );
    let mut ry = c3.y + 44.0;
    let rules = std::mem::take(&mut ui.plus.alert_rules);
    if rules.is_empty() {
        ui.painter.draw_text(
            tr_en_zh("No alert rules yet.", "暂无告警规则。"),
            Rect::new(c3.x + pad, ry, inner_w, 24.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_2,
        );
    } else {
        for rule in &rules {
            let rr = Rect::new(c3.x + pad - 4.0, ry, inner_w + 8.0, 32.0);
            if hovered(ui, rr) {
                ui.painter.fill_rounded_rect(rr, 5.0, &t.subtle);
            }
            let mut rb = std::mem::take(&mut ui.fmt_buf);
            rb.clear();
            rb.push_str(&rule.name);
            rb.push_str(" · ");
            rb.push_str(rule_kind_label(&rule.kind));
            if rule.post_action != PostAlertAction::None {
                rb.push_str(" · ");
                rb.push_str(post_action_label(rule.post_action));
            }
            ui.painter.draw_text(
                rb.as_str(),
                Rect::new(rr.x + 8.0, ry, (rr.w - 190.0).max(80.0), 32.0),
                FontStyle::Small,
                TextAlign::Left,
                if rule.enabled { &t.text_1 } else { &t.text_3 },
            );
            ui.fmt_buf = rb;
            let en_r = Rect::new(rr.x + rr.w - 174.0, ry + 3.0, 80.0, 26.0);
            button(
                ui,
                en_r,
                if rule.enabled {
                    tr_en_zh("On", "启用")
                } else {
                    tr_en_zh("Off", "关闭")
                },
                false,
                true,
                rule.enabled,
                UiAction::PlusToggleAlertRule(rule.id),
            );
            let rm_r = Rect::new(rr.x + rr.w - 88.0, ry + 3.0, 80.0, 26.0);
            button(
                ui,
                rm_r,
                tr_en_zh("Remove", "删除"),
                false,
                true,
                false,
                UiAction::PlusRemoveAlertRule(rule.id),
            );
            ry += 34.0;
        }
    }
    ui.plus.alert_rules = rules;
    c3.y + c3_h + 16.0
}

fn preset_label(p: WebhookPreset) -> &'static str {
    match p {
        WebhookPreset::GenericJson => "JSON",
        WebhookPreset::Discord => "Discord",
        WebhookPreset::Slack => "Slack",
        WebhookPreset::Telegram => "Telegram",
        WebhookPreset::Bark => "Bark",
        WebhookPreset::Ntfy => "ntfy",
        WebhookPreset::Feishu => "Feishu",
        WebhookPreset::WeCom => "WeCom",
    }
}

pub(crate) fn rule_kind_label(kind: &velt_core::plus::AlertRuleKind) -> &'static str {
    use velt_core::plus::AlertRuleKind as K;
    match kind {
        K::ProcessExit { .. } => tr_en_zh("Process exit", "进程退出"),
        K::LowLoadSustained { .. } => tr_en_zh("Low load", "低负载"),
        K::HighTemperatureSustained { .. } => tr_en_zh("High temperature", "高温"),
        K::HighMemorySustained { .. } => tr_en_zh("High memory", "高内存"),
    }
}

fn post_action_label(a: PostAlertAction) -> &'static str {
    match a {
        PostAlertAction::None => tr_en_zh("None", "无"),
        PostAlertAction::LockWorkstation => tr_en_zh("Lock", "锁屏"),
        PostAlertAction::Sleep => tr_en_zh("Sleep", "睡眠"),
        PostAlertAction::Hibernate => tr_en_zh("Hibernate", "休眠"),
        PostAlertAction::Shutdown => tr_en_zh("Shutdown", "关机"),
    }
}

/// Lightweight PPL / WinTcb badge label for a protected process.
pub(crate) fn protection_badge(
    prot: &velt_core::plus::ProcessProtectionInfo,
) -> Option<(&'static str, &'static str, bool)> {
    use velt_core::plus::{ProtectionSigner, ProtectionType};
    let prefix = match prot.protection_type {
        ProtectionType::None => return None,
        ProtectionType::ProtectedLight => "PPL",
        ProtectionType::Protected => "PP",
        ProtectionType::Unknown(_) => "Prot",
    };
    let signer = match prot.signer {
        ProtectionSigner::WinTcb => "WinTcb",
        ProtectionSigner::Antimalware => "Antimalware",
        ProtectionSigner::Windows => "Windows",
        ProtectionSigner::Lsa => "Lsa",
        ProtectionSigner::WinSystem => "WinSystem",
        ProtectionSigner::CodeGen => "CodeGen",
        ProtectionSigner::Authenticode => "Authenticode",
        ProtectionSigner::App => "App",
        ProtectionSigner::None | ProtectionSigner::Unknown(_) => "Kernel",
    };
    Some((
        prefix,
        signer,
        prot.protection_type == ProtectionType::Protected,
    ))
}

#[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
pub(crate) fn protection_badge_width(
    ui: &mut VeltUi,
    badge: (&'static str, &'static str, bool),
    font: FontStyle,
) -> f32 {
    let mut buf = std::mem::take(&mut ui.fmt_buf);
    buf.clear();
    let _ = write!(buf, "{}·{}", badge.0, badge.1);
    let width = (ui.painter.measure_text_width(buf.as_str(), font) + 12.0).max(44.0);
    ui.fmt_buf = buf;
    width
}

#[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
pub(crate) fn draw_protection_badge(
    ui: &mut VeltUi,
    r: Rect,
    badge: (&'static str, &'static str, bool),
    font: FontStyle,
) {
    let mut buf = std::mem::take(&mut ui.fmt_buf);
    buf.clear();
    let _ = write!(buf, "{}·{}", badge.0, badge.1);
    let col = if badge.2 {
        ui.theme.danger
    } else {
        ui.theme.amber
    };
    let mut bg = col;
    bg.a = 0.12;
    ui.painter.fill_rounded_rect(r, 4.0, &bg);
    ui.painter.stroke_rounded_rect(r, 4.0, 1.0, &col);
    ui.painter
        .draw_text(buf.as_str(), r, font, TextAlign::Center, &col);
    ui.fmt_buf = buf;
}

const ADVANCED_HEADER_H: f32 = 44.0;
const ADVANCED_ROW_H: f32 = 56.0;

fn memory_list_items() -> [(&'static str, &'static str, u8); 4] {
    [
        (
            tr_en_zh("Clear standby list", "清空待机列表"),
            tr_en_zh(
                "Releases cached pages Windows keeps for reuse.",
                "释放 Windows 留待复用的缓存页。",
            ),
            4,
        ),
        (
            tr_en_zh("Clear low-priority standby", "清空低优先级待机"),
            tr_en_zh(
                "Releases only the lowest-priority cached pages.",
                "只释放最低优先级的缓存页。",
            ),
            5,
        ),
        (
            tr_en_zh("Flush modified pages", "刷新已修改页"),
            tr_en_zh(
                "Writes modified pages back to storage.",
                "将已修改的页面写回存储。",
            ),
            3,
        ),
        (
            tr_en_zh("Combine identical pages", "合并相同页面"),
            tr_en_zh(
                "Lets Windows share identical memory pages.",
                "让 Windows 共享内容相同的内存页。",
            ),
            130,
        ),
    ]
}

pub(crate) fn memory_list_strip_height(ui: &VeltUi) -> f32 {
    ADVANCED_HEADER_H
        + if ui.plus.memory_advanced_open {
            4.0 * ADVANCED_ROW_H
        } else {
            0.0
        }
}

/// One-shot Velt+ memory-list actions. Opening the section never runs a command.
pub(crate) fn draw_memory_list_strip(ui: &mut VeltUi, x: f32, y: f32, w: f32, viewport: Rect) {
    let title_font = FontStyle::BodyMedium;
    let small = FontStyle::Small;
    let open = ui.plus.memory_advanced_open;
    let r = Rect::new(x, y, w, memory_list_strip_height(ui));
    if r.y + r.h <= viewport.y || r.y >= viewport.y + viewport.h {
        return;
    }
    let t = ui.theme;
    card(ui, r);
    let head = Rect::new(x, y, w, ADVANCED_HEADER_H);
    let title = tr_en_zh("Advanced", "高级");
    let title_w = ui.painter.measure_text_width(title, title_font).ceil() + 8.0;
    ui.painter.draw_text(
        title,
        Rect::new(x + 16.0, y, title_w, head.h),
        title_font,
        TextAlign::Left,
        &t.text_1,
    );
    ui.painter.draw_text(
        tr_en_zh("Memory lists", "内存列表"),
        Rect::new(x + 20.0 + title_w, y, (w - title_w - 66.0).max(0.0), head.h),
        small,
        TextAlign::Left,
        &t.text_2,
    );
    crate::components::widgets::draw_chevron_t(
        &ui.painter,
        Rect::new(x + w - 37.0, y, 22.0, head.h),
        f32::from(open),
        if hovered(ui, head) {
            t.text_1
        } else {
            t.text_2
        },
    );
    ui.push_hit(head, UiAction::TogglePlusMemoryAdvanced);
    if !open {
        return;
    }

    let run = tr_en_zh("Run", "执行");
    let running = tr_en_zh("Running…", "执行中…");
    let button_w = ui
        .painter
        .measure_text_width(running, small)
        .max(ui.painter.measure_text_width(run, small))
        .ceil()
        + 24.0;
    for (i, (label, desc, code)) in memory_list_items().into_iter().enumerate() {
        let ry = y + ADVANCED_HEADER_H + i as f32 * ADVANCED_ROW_H;
        if ry + ADVANCED_ROW_H <= viewport.y || ry >= viewport.y + viewport.h {
            continue;
        }
        ui.painter
            .draw_line(x + 12.0, ry + 0.5, x + w - 12.0, ry + 0.5, 1.0, &t.border);
        let tw = (w - button_w - 46.0).max(0.0);
        ui.painter.draw_text(
            label,
            Rect::new(x + 16.0, ry + 7.0, tw, 22.0),
            FontStyle::Body,
            TextAlign::Left,
            &t.text_1,
        );
        ui.painter.draw_text(
            desc,
            Rect::new(x + 16.0, ry + 29.0, tw, 19.0),
            small,
            TextAlign::Left,
            &t.text_2,
        );
        let pending = ui.plus.memory_running[i];
        let button = Rect::new(x + w - button_w - 16.0, ry + 14.0, button_w, 28.0);
        if pending {
            ui.painter
                .draw_text(running, button, small, TextAlign::Center, &t.text_3);
        } else {
            ui.draw_outline_btn(
                button,
                run,
                false,
                false,
                UiAction::PlusMemoryListCommand(code),
            );
        }
    }
}
