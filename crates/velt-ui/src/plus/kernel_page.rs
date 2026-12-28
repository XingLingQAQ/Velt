//! Redesigned Velt+ Kernel page (prototype `src/pages/Kernel.tsx`) adapted across
//! all three themes (Velt Paper, WinUI 3 / Fluent, Neutral) and wired to live ETW
//! diagnostics, loaded kernel driver audit, and kernel pool tag telemetry.

use std::fmt::Write as _;

use velt_core::plus::{KernelDriverInfo, PoolTagInfo, etw_diag_flags};
use velt_core::SignatureStatus;
use velt_state::AppState;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

use crate::components::text_input::InputSlot;
use crate::painter::{FontStyle, Rect, TextAlign};
use crate::plus::state::{
    KERNEL_DPC_LIMIT_US, KERNEL_TIMELINE_SPAN, KernelTimelineSample, PlusDriverFilter,
    PlusKernelTab,
};
use crate::theme::ThemeStyle;
use crate::{ActiveTab, UiAction, VeltUi};

use super::pages::text_input;

#[inline]
fn is_zh() -> bool {
    !velt_core::i18n::choose("1", "").is_empty()
}

#[inline]
fn tr(en: &'static str, zh: &'static str) -> &'static str {
    velt_core::i18n::choose(zh, en)
}

#[inline]
fn rgb_white() -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 1.0,
    }
}

#[inline]
fn on_ink(ui: &VeltUi) -> D2D1_COLOR_F {
    // High-contrast foreground on top of `t.text_1` fills (light ink on dark, dark bg on light).
    ui.theme.surface
}

#[inline]
fn with_alpha(c: D2D1_COLOR_F, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: c.r,
        g: c.g,
        b: c.b,
        a: (c.a * a).clamp(0.0, 1.0),
    }
}

#[inline]
fn card_radius(style: ThemeStyle) -> f32 {
    match style {
        ThemeStyle::Neutral => 12.0,
        ThemeStyle::Fluent => 8.0,
        ThemeStyle::Paper => 8.0,
    }
}

#[inline]
fn font_section(style: ThemeStyle) -> FontStyle {
    match style {
        ThemeStyle::Fluent => FontStyle::FluentBaseSemi,
        ThemeStyle::Neutral => FontStyle::NeutralSmSemi,
        ThemeStyle::Paper => FontStyle::BodyMedium,
    }
}

#[inline]
fn font_body(style: ThemeStyle) -> FontStyle {
    match style {
        ThemeStyle::Fluent => FontStyle::FluentBase,
        ThemeStyle::Neutral => FontStyle::NeutralSm,
        ThemeStyle::Paper => FontStyle::Body,
    }
}

#[inline]
fn font_body_med(style: ThemeStyle) -> FontStyle {
    match style {
        ThemeStyle::Fluent => FontStyle::FluentBaseMed,
        ThemeStyle::Neutral => FontStyle::NeutralSmMed,
        ThemeStyle::Paper => FontStyle::BodyMedium,
    }
}

#[inline]
fn font_small(style: ThemeStyle) -> FontStyle {
    match style {
        ThemeStyle::Fluent => FontStyle::FluentSmall,
        ThemeStyle::Neutral => FontStyle::FluentSmall,
        ThemeStyle::Paper => FontStyle::Small,
    }
}

fn fmt_us(buf: &mut String, us: u64) {
    buf.clear();
    if us >= 1000 {
        let _ = write!(buf, "{:.2} ms", us as f64 / 1000.0);
    } else {
        let _ = write!(buf, "{us} µs");
    }
}

fn fmt_size_bytes(buf: &mut String, bytes: u64) {
    buf.clear();
    let kb = bytes / 1024;
    if kb >= 1024 {
        let _ = write!(buf, "{:.1} MB", bytes as f64 / (1024.0 * 1024.0));
    } else {
        let _ = write!(buf, "{kb} KB");
    }
}

fn fmt_hms_from_unix(buf: &mut String, unix_secs: u64) {
    buf.clear();
    if unix_secs == 0 {
        buf.push_str("--:--:--");
        return;
    }
    // Convert unix_secs to local HH:MM:SS using existing velt_core helper if available,
    // otherwise simple UTC+0 fallback (extract last 8 chars from YYYY-MM-DD HH:MM:SS).
    let mut tmp = String::with_capacity(24);
    velt_core::format_unix_local_into(&mut tmp, unix_secs);
    if tmp.len() >= 8 {
        buf.push_str(&tmp[tmp.len() - 8..]);
    } else {
        let s = unix_secs % 86_400;
        let _ = write!(buf, "{:02}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60);
    }
}

#[derive(Clone, Copy)]
enum BtnTone {
    Ghost,
    Soft,
    Solid,
}

fn draw_btn(
    ui: &mut VeltUi,
    r: Rect,
    label: &str,
    tone: BtnTone,
    enabled: bool,
    allow_hover: bool,
    action: UiAction,
) {
    let t = ui.theme;
    let style = t.style();
    let hov = enabled && allow_hover && r.contains(ui.hover_pos.0, ui.hover_pos.1);
    let rad = match style {
        ThemeStyle::Fluent => 4.0,
        ThemeStyle::Neutral => 8.0,
        ThemeStyle::Paper => 7.0,
    };
    let on_solid = on_ink(ui);
    let (bg, border, fg) = match tone {
        BtnTone::Solid => {
            if !enabled {
                (t.subtle, Some(t.border), t.text_3)
            } else if style == ThemeStyle::Neutral {
                let c = if hov { with_alpha(t.text_1, 0.86) } else { t.text_1 };
                (c, None, on_solid)
            } else {
                let c = if hov { with_alpha(t.accent, 0.88) } else { t.accent };
                (c, None, rgb_white())
            }
        }
        BtnTone::Soft => {
            let bg = if hov { t.hover } else { t.control };
            (bg, Some(t.control_line), if enabled { t.text_1 } else { t.text_3 })
        }
        BtnTone::Ghost => {
            let bg = if hov {
                t.hover
            } else {
                D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }
            };
            (bg, None, if enabled { t.text_2 } else { t.text_3 })
        }
    };
    if bg.a > 0.001 {
        ui.painter.fill_rounded_rect(r, rad, &bg);
    }
    if let Some(bc) = border {
        ui.painter.stroke_rounded_rect(r, rad, 1.0, &bc);
    }
    ui.painter.draw_text(
        label,
        r,
        font_small(style),
        TextAlign::Center,
        &fg,
    );
    if enabled {
        ui.push_hit(r, action);
    }
}

fn draw_box_bg(ui: &mut VeltUi, r: Rect) {
    let t = ui.theme;
    if t.style() != ThemeStyle::Paper {
        let rad = card_radius(t.style());
        ui.painter.fill_rounded_rect(r, rad, &t.card);
        ui.painter.stroke_rounded_rect(r, rad, 1.0, &t.card_line);
    }
}

fn draw_dashed_hline(ui: &mut VeltUi, x0: f32, x1: f32, y: f32, color: &D2D1_COLOR_F) {
    let mut cx = x0;
    let dash = 5.0;
    let gap = 4.0;
    let yy = y.round() + 0.5;
    while cx < x1 {
        let nx = (cx + dash).min(x1);
        ui.painter.draw_line(cx, yy, nx, yy, 1.0, color);
        cx += dash + gap;
    }
}

fn driver_is_risk(d: &KernelDriverInfo) -> bool {
    matches!(
        d.signature_status,
        Some(SignatureStatus::Unsigned | SignatureStatus::Invalid(_))
    )
}

fn driver_is_microsoft(d: &KernelDriverInfo) -> bool {
    d.signer
        .as_deref()
        .is_some_and(|s| s.to_ascii_lowercase().contains("microsoft"))
}

fn driver_risk_copy(d: &KernelDriverInfo) -> Option<(&'static str, &'static str, &'static str)> {
    match d.signature_status {
        Some(SignatureStatus::Unsigned) => Some((
            tr("Unsigned", "未签名"),
            tr(
                "No valid Authenticode digital signature was found on this kernel module.",
                "未在此内核模块上检测到有效的数字签名，无法验证来源。",
            ),
            tr(
                "If you did not install it intentionally, update or remove the software that ships it.",
                "如果不是你自己安装的，建议更新或卸载附带它的软件，重启后不再加载。",
            ),
        )),
        Some(SignatureStatus::Invalid(_)) => Some((
            tr("Invalid signature", "签名无效"),
            tr(
                "The module's digital signature failed integrity verification or may have been altered.",
                "该驱动的数字签名校验失败，文件可能已损坏或被篡改。",
            ),
            tr(
                "Reinstall the driver from the hardware vendor's official installer and run a security scan.",
                "建议从硬件厂商官网重新安装该驱动并进行安全扫描。",
            ),
        )),
        _ => None,
    }
}

fn build_verdict(ui: &VeltUi, buf: &mut String) {
    buf.clear();
    let on = ui.plus.etw_running;
    if ui.plus.kernel_samples.is_empty() {
        if on {
            buf.push_str(tr("Waiting for the first samples", "正在等待第一批数据"));
        } else {
            buf.push_str(tr(
                "Start tracing to find the driver behind the stutter",
                "开始追踪，找出拖慢电脑的驱动",
            ));
        }
        return;
    }

    let mut peak_us = 0u64;
    let mut peak_name = "";
    let mut over = 0usize;
    for s in &ui.plus.kernel_samples {
        if s.top_dpc_us > KERNEL_DPC_LIMIT_US {
            over += 1;
        }
        if s.top_dpc_us >= peak_us {
            peak_us = s.top_dpc_us;
            peak_name = s.top_dpc_driver.as_str();
        }
    }
    let tail = if on { "" } else { tr(" (paused)", "（已暂停）") };
    let mut us_s = String::with_capacity(16);
    fmt_us(&mut us_s, peak_us);
    if over > 0 && !peak_name.is_empty() {
        if is_zh() {
            let _ = write!(
                buf,
                "{peak_name} 最久占住处理器 {us_s}，可能造成卡顿{tail}"
            );
        } else {
            let _ = write!(
                buf,
                "{peak_name} held a core for up to {us_s}, which can cause stutter{tail}"
            );
        }
    } else if is_zh() {
        let _ = write!(buf, "驱动响应正常，近一分钟最高延迟 {us_s}{tail}");
    } else {
        let _ = write!(buf, "Drivers are responsive, peak latency {us_s}{tail}");
    }
}

pub(crate) fn draw_kernel(ui: &mut VeltUi, state: &AppState, area: Rect) {
    let t = ui.theme;
    let style = t.style();
    let allow_hover = !ui.any_overlay_open() && !ui.col_menu_open;
    let is_paper = style == ThemeStyle::Paper;
    let pad_x = if is_paper { 28.0 } else { 24.0 };
    let inner_w = (area.w - pad_x * 2.0).clamp(240.0, 1440.0);
    let inner_x = if is_paper {
        area.x + ((area.w - inner_w) * 0.5).floor()
    } else {
        area.x + pad_x
    };

    let mut verdict = String::with_capacity(128);
    build_verdict(ui, &mut verdict);

    // ── Header + Verdict + Actions ────────────────────────────────────────
    let header_h = if is_paper { 66.0 } else { 76.0 };
    if is_paper {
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

    // Right-aligned KernelActions: [重新统计] [导出] [开始追踪 / 暂停追踪]
    let btn_h = 30.0;
    let btn_y = area.y + if is_paper { 18.0 } else { 16.0 };
    let toggle_lbl = if ui.plus.etw_busy {
        tr("Working...", "处理中…")
    } else if ui.plus.etw_running {
        tr("Pause", "暂停追踪")
    } else {
        tr("Start", "开始追踪")
    };
    let reset_lbl = tr("Reset", "重新统计");
    let export_lbl = tr("Export", "导出");
    let tw = (ui.painter.measure_text_width(toggle_lbl, font_small(style)) + 26.0).max(84.0);
    let ew = (ui.painter.measure_text_width(export_lbl, font_small(style)) + 20.0).max(56.0);
    let rw = (ui.painter.measure_text_width(reset_lbl, font_small(style)) + 20.0).max(70.0);
    let actions_total_w = tw + ew + rw + 12.0;

    let toggle_r = Rect::new(inner_x + inner_w - tw, btn_y, tw, btn_h);
    let export_r = Rect::new(toggle_r.x - 6.0 - ew, btn_y, ew, btn_h);
    let reset_r = Rect::new(export_r.x - 6.0 - rw, btn_y, rw, btn_h);

    draw_btn(
        ui,
        reset_r,
        reset_lbl,
        BtnTone::Ghost,
        !ui.plus.kernel_samples.is_empty() || ui.plus.etw_snapshot.is_some(),
        allow_hover,
        UiAction::PlusResetKernelStats,
    );
    draw_btn(
        ui,
        export_r,
        export_lbl,
        BtnTone::Ghost,
        !ui.plus.kernel_samples.is_empty(),
        allow_hover,
        UiAction::ExportCsv(ActiveTab::Kernel),
    );
    draw_btn(
        ui,
        toggle_r,
        toggle_lbl,
        if ui.plus.etw_running { BtnTone::Soft } else { BtnTone::Solid },
        !ui.plus.etw_busy,
        allow_hover,
        UiAction::PlusToggleEtw,
    );

    let title_w = (inner_w - actions_total_w - 16.0).max(120.0);
    if is_paper {
        ui.painter.draw_text(
            &verdict,
            Rect::new(inner_x, area.y + 18.0, title_w, 30.0),
            FontStyle::Headline,
            TextAlign::Left,
            &t.text_1,
        );
    } else {
        let title_font = if style == ThemeStyle::Neutral {
            FontStyle::NeutralTitle
        } else {
            FontStyle::FluentTitle
        };
        ui.painter.draw_text(
            tr("Kernel", "内核"),
            Rect::new(inner_x, area.y + 12.0, title_w, 34.0),
            title_font,
            TextAlign::Left,
            &t.text_1,
        );
        ui.painter.draw_text(
            &verdict,
            Rect::new(inner_x, area.y + 48.0, inner_w, 20.0),
            font_body(style),
            TextAlign::Left,
            &t.text_2,
        );
    }

    // ── KernelTabs: [延迟] [驱动 N] [内核内存] ─────────────────────────────
    let tabs_y = area.y + header_h + if is_paper { 10.0 } else { 4.0 };
    let tabs_h = 34.0;
    let active_tab = ui.plus.kernel_tab;
    let drv_count = ui.plus.drivers.len();
    let mut drv_tab_lbl = String::with_capacity(24);
    if drv_count > 0 {
        let _ = write!(drv_tab_lbl, "{} {drv_count}", tr("Drivers", "驱动"));
    } else {
        drv_tab_lbl.push_str(tr("Drivers", "驱动"));
    }

    let tab_defs: [(&str, PlusKernelTab); 3] = [
        (tr("Latency", "延迟"), PlusKernelTab::Latency),
        (&drv_tab_lbl, PlusKernelTab::Drivers),
        (tr("Kernel memory", "内核内存"), PlusKernelTab::Pools),
    ];
    let mut tx = inner_x;
    for (lbl, tab_val) in tab_defs {
        let lw = ui.painter.measure_text_width(lbl, font_body_med(style)) + 20.0;
        let tr_r = Rect::new(tx, tabs_y, lw, tabs_h);
        let selected = active_tab == tab_val;
        let hov = allow_hover && tr_r.contains(ui.hover_pos.0, ui.hover_pos.1);
        if hov && !selected {
            ui.painter.fill_rounded_rect(
                Rect::new(tr_r.x, tr_r.y + 3.0, tr_r.w, tr_r.h - 6.0),
                6.0,
                &t.hover,
            );
        }
        ui.painter.draw_text(
            lbl,
            tr_r,
            if selected { font_body_med(style) } else { font_body(style) },
            TextAlign::Center,
            if selected { &t.text_1 } else { &t.text_3 },
        );
        if selected {
            let ind_c = if style == ThemeStyle::Fluent { t.accent } else { t.text_1 };
            ui.painter.fill_rounded_rect(
                Rect::new(tr_r.x + 8.0, tr_r.y + tr_r.h - 2.5, tr_r.w - 16.0, 2.5),
                1.25,
                &ind_c,
            );
        }
        ui.push_hit(tr_r, UiAction::PlusSelectKernelTab(tab_val));
        tx += lw + 4.0;
    }
    let line_y = (tabs_y + tabs_h).round() + 0.5;
    ui.painter
        .draw_line(inner_x, line_y, inner_x + inner_w, line_y, 1.0, &t.border);

    // ── Scrollable Body ──────────────────────────────────────────────────
    let scroll_top = tabs_y + tabs_h + 12.0;
    let viewport = Rect::new(
        area.x,
        scroll_top,
        area.w,
        (area.y + area.h - 10.0 - scroll_top).max(60.0),
    );
    ui.list_scroll.viewport = viewport;
    let start_y = (viewport.y + 2.0 - ui.list_scroll.offset).round();
    let hit_start = ui.hit_regions.len();
    let dbl_start = ui.dbl_regions.len();
    let rclick_start = ui.rclick_regions.len();
    let clip = ui.painter.push_clip(viewport);

    let end_y = match active_tab {
        PlusKernelTab::Latency => draw_latency_tab(ui, state, inner_x, start_y, inner_w, allow_hover),
        PlusKernelTab::Drivers => draw_drivers_tab(ui, inner_x, start_y, inner_w, allow_hover),
        PlusKernelTab::Pools => draw_pools_tab(ui, inner_x, start_y, inner_w, allow_hover),
    };

    let content_h = (end_y - start_y + 28.0).max(viewport.h);
    ui.list_scroll.content_h = content_h;
    ui.clamp_list_scroll(viewport.h, content_h);
    drop(clip);
    ui.clip_regions_since(hit_start, dbl_start, rclick_start, viewport);
}

// ─────────────────────────────────────────────────────────────────────────────
// Tab 1: Latency (4 Stats + 60s Timeline + Slowest Drivers / Busiest Processes + Live Events)
// ─────────────────────────────────────────────────────────────────────────────

fn draw_latency_tab(
    ui: &mut VeltUi,
    state: &AppState,
    x: f32,
    mut y: f32,
    w: f32,
    allow_hover: bool,
) -> f32 {
    let t = ui.theme;
    let style = t.style();
    let is_paper = style == ThemeStyle::Paper;
    let gap = if is_paper { 24.0 } else { 12.0 };

    // Optional error strip
    if let Some(err) = ui.plus.etw_error.clone() {
        let er = Rect::new(x, y, w, 34.0);
        ui.painter
            .fill_rounded_rect(er, 8.0, &with_alpha(t.danger, 0.10));
        ui.painter.draw_text(
            &err,
            Rect::new(er.x + 12.0, er.y, er.w - 24.0, er.h),
            font_small(style),
            TextAlign::Left,
            &t.danger,
        );
        y += 44.0;
    }

    // ── 4 KPI Stat Cards ─────────────────────────────────────────────────
    let mut peak_dpc = 0u64;
    let mut peak_dpc_drv = String::new();
    let mut peak_isr = 0u64;
    let mut peak_isr_drv = String::new();
    let mut over_cnt = 0usize;
    for s in &ui.plus.kernel_samples {
        if s.top_dpc_us > KERNEL_DPC_LIMIT_US {
            over_cnt += 1;
        }
        if s.top_dpc_us >= peak_dpc {
            peak_dpc = s.top_dpc_us;
            peak_dpc_drv = s.top_dpc_driver.clone();
        }
        if s.top_isr_us >= peak_isr {
            peak_isr = s.top_isr_us;
            peak_isr_drv = s.top_isr_driver.clone();
        }
    }
    let cswitch_k = ui
        .plus
        .kernel_samples
        .back()
        .map_or(0.0, |s| s.cswitch_k_per_sec);

    let cols = if w >= 720.0 { 4 } else { 2 };
    let stat_gap_x = if is_paper { 28.0 } else { 12.0 };
    let stat_gap_y = if is_paper { 16.0 } else { 12.0 };
    let card_w = ((w - stat_gap_x * (cols - 1) as f32) / cols as f32).max(120.0);
    let card_h = if is_paper { 72.0 } else { 90.0 };
    let pad = if is_paper { 0.0 } else { 14.0 };

    let mut v0 = String::with_capacity(16);
    let _ = write!(v0, "{peak_dpc}");
    let mut v1 = String::with_capacity(16);
    let _ = write!(v1, "{peak_isr}");
    let mut v2 = String::with_capacity(16);
    let _ = write!(v2, "{over_cnt}");
    let mut v3 = String::with_capacity(16);
    let _ = write!(v3, "{cswitch_k:.1}");

    let stats_data = [
        (
            tr("Peak DPC", "最高 DPC 延迟"),
            v0.as_str(),
            "µs",
            if peak_dpc_drv.is_empty() { "—" } else { peak_dpc_drv.as_str() },
            peak_dpc > KERNEL_DPC_LIMIT_US,
        ),
        (
            tr("Peak ISR", "最高 ISR 延迟"),
            v1.as_str(),
            "µs",
            if peak_isr_drv.is_empty() { "—" } else { peak_isr_drv.as_str() },
            false,
        ),
        (
            tr("Over the limit", "超过警戒线"),
            v2.as_str(),
            if over_cnt == 1 { tr("time", "次") } else { tr("times", "次") },
            tr("Last minute", "近一分钟"),
            over_cnt > 0,
        ),
        (
            tr("Context switches", "上下文切换"),
            v3.as_str(),
            "k/s",
            tr("How often threads swap", "线程轮换的频率"),
            false,
        ),
    ];

    for (i, &(label, val, unit, sub, warn)) in stats_data.iter().enumerate() {
        let col = i % cols;
        let row = i / cols;
        let r = Rect::new(
            x + col as f32 * (card_w + stat_gap_x),
            y + row as f32 * (card_h + stat_gap_y),
            card_w,
            card_h,
        );
        draw_box_bg(ui, r);
        ui.painter.draw_text(
            label,
            Rect::new(r.x + pad, r.y + pad, r.w - pad * 2.0, 16.0),
            font_small(style),
            TextAlign::Left,
            &t.text_2,
        );
        let val_col = if warn { t.amber } else { t.text_1 };
        let vw = ui.painter.measure_text_width(val, FontStyle::KpiValue);
        ui.painter.draw_text(
            val,
            Rect::new(r.x + pad, r.y + pad + 18.0, vw + 4.0, 28.0),
            FontStyle::KpiValue,
            TextAlign::Left,
            &val_col,
        );
        ui.painter.draw_text(
            unit,
            Rect::new(r.x + pad + vw + 6.0, r.y + pad + 27.0, 56.0, 16.0),
            font_small(style),
            TextAlign::Left,
            &t.text_3,
        );
        ui.painter.draw_text(
            sub,
            Rect::new(r.x + pad, r.y + pad + 48.0, r.w - pad * 2.0, 16.0),
            font_small(style),
            TextAlign::Left,
            &t.text_3,
        );
    }
    let stat_rows = (4 + cols - 1) / cols;
    y += stat_rows as f32 * card_h + (stat_rows - 1) as f32 * stat_gap_y + gap;

    // ── Main 2-Column Area (Left: Timeline + Driver/Process table, Right: Live Events)
    let two_col = w >= 960.0;
    let events_w = if two_col { 336.0 } else { w };
    let col_gap = if is_paper { 40.0 } else { 12.0 };
    let left_w = if two_col { w - events_w - col_gap } else { w };

    let mut left_y = draw_timeline_box(ui, x, y, left_w, allow_hover);
    left_y += gap;
    left_y = draw_latency_table_box(ui, state, x, left_y, left_w, allow_hover);

    let events_x = if two_col { x + left_w + col_gap } else { x };
    let events_y = if two_col { y } else { left_y + gap };
    let right_end = draw_live_events_box(ui, state, events_x, events_y, events_w, allow_hover);

    left_y.max(right_end)
}

fn draw_timeline_box(ui: &mut VeltUi, x: f32, y: f32, w: f32, allow_hover: bool) -> f32 {
    let t = ui.theme;
    let style = t.style();
    let is_paper = style == ThemeStyle::Paper;
    let pad = if is_paper { 0.0 } else { 16.0 };
    let chart_h = 152.0;
    let total_h = pad * 2.0 + 32.0 + 26.0 + chart_h + 22.0;
    let box_r = Rect::new(x, y, w, total_h);
    draw_box_bg(ui, box_r);

    let ix = x + pad;
    let iw = (w - pad * 2.0).max(120.0);
    let hy = y + pad;

    // Header: title + dashed limit hint + right-side "回到实时" or hint
    let title = tr("DPC latency, last minute", "最近一分钟的 DPC 延迟");
    let tw = ui.painter.measure_text_width(title, font_section(style));
    ui.painter.draw_text(
        title,
        Rect::new(ix, hy, tw + 4.0, 24.0),
        font_section(style),
        TextAlign::Left,
        &t.text_1,
    );
    let hint_limit = tr(
        "Dashed: 500 µs, stutter likely above",
        "虚线 500 µs，超过可能卡顿",
    );
    let limit_x = ix + tw + 12.0;
    if limit_x + 120.0 < ix + iw {
        ui.painter.draw_text(
            hint_limit,
            Rect::new(limit_x, hy + 4.0, (ix + iw - limit_x - 120.0).max(40.0), 18.0),
            font_small(style),
            TextAlign::Left,
            &t.amber,
        );
    }

    if ui.plus.kernel_pin_sample.is_some() {
        let back_lbl = tr("Back to live", "回到实时");
        let bw = (ui.painter.measure_text_width(back_lbl, font_small(style)) + 22.0).max(74.0);
        draw_btn(
            ui,
            Rect::new(ix + iw - bw, hy - 1.0, bw, 26.0),
            back_lbl,
            BtnTone::Soft,
            true,
            allow_hover,
            UiAction::PlusPinKernelSample(None),
        );
    } else {
        let right_hint = tr("Click a bar to inspect that moment", "点一根柱子，查看那一刻");
        ui.painter.draw_text(
            right_hint,
            Rect::new(ix + iw - 210.0, hy + 4.0, 210.0, 18.0),
            font_small(style),
            TextAlign::Right,
            &t.text_3,
        );
    }

    // Chart area
    let chart_r = Rect::new(ix, hy + 56.0, iw, chart_h);
    let base_y = (chart_r.y + chart_r.h).round() + 0.5;
    ui.painter
        .draw_line(chart_r.x, base_y, chart_r.x + chart_r.w, base_y, 1.0, &t.border);

    let max_sample = ui
        .plus
        .kernel_samples
        .iter()
        .map(|s| s.top_dpc_us)
        .max()
        .unwrap_or(0);
    let top_us = ((max_sample as f32).max(KERNEL_DPC_LIMIT_US as f32 * 1.3) * 1.08).clamp(650.0, 5000.0);

    // Dashed 500 µs limit line
    let limit_y = chart_r.y + chart_r.h * (1.0 - (KERNEL_DPC_LIMIT_US as f32 / top_us));
    draw_dashed_hline(ui, chart_r.x, chart_r.x + chart_r.w, limit_y, &with_alpha(t.amber, 0.65));

    let samples: Vec<KernelTimelineSample> = ui.plus.kernel_samples.iter().cloned().collect();
    let count = samples.len();
    let lead = KERNEL_TIMELINE_SPAN.saturating_sub(count);
    let slot_w = chart_r.w / KERNEL_TIMELINE_SPAN as f32;
    let bar_pad = (slot_w * 0.14).clamp(0.5, 1.5);
    let focus_drv = ui.plus.kernel_focus_driver.clone();
    let pin_id = ui.plus.kernel_pin_sample;

    let mut hovered_idx: Option<usize> = None;
    if allow_hover && chart_r.contains(ui.hover_pos.0, ui.hover_pos.1) && count > 0 {
        let slot = ((ui.hover_pos.0 - chart_r.x) / slot_w).floor() as isize;
        let idx = slot - lead as isize;
        if idx >= 0 && (idx as usize) < count {
            hovered_idx = Some(idx as usize);
        }
    }
    let active_idx = hovered_idx.or_else(|| pin_id.and_then(|p| samples.iter().position(|s| s.id == p)));

    for (i, s) in samples.iter().enumerate() {
        let slot = i + lead;
        let bx = chart_r.x + slot as f32 * slot_w + bar_pad;
        let bw = (slot_w - bar_pad * 2.0).max(2.0);
        let clamped_v = (s.top_dpc_us as f32).min(top_us);
        let bh = ((clamped_v / top_us) * chart_r.h).max(if s.top_dpc_us > 0 { 3.0 } else { 1.5 });
        let by = chart_r.y + chart_r.h - bh;
        let is_spot = active_idx == Some(i);
        let is_over = s.top_dpc_us > KERNEL_DPC_LIMIT_US;
        let mut col = if is_over {
            t.amber
        } else if is_spot {
            t.text_1
        } else {
            with_alpha(t.text_1, 0.22)
        };
        if focus_drv.is_some() && !is_spot {
            col = with_alpha(col, 0.45);
        }
        ui.painter.fill_rounded_rect(Rect::new(bx, by, bw, bh), 2.5, &col);

        // If a driver is focused, highlight that driver's DPC share inside the bar.
        if let Some(ref fdrv) = focus_drv
            && let Some(entry) = s.drivers.iter().find(|d| d.driver_name == *fdrv)
            && entry.dpc_max_us > 0
        {
            let fh = (((entry.dpc_max_us as f32).min(top_us) / top_us) * chart_r.h).max(2.0);
            ui.painter.fill_rounded_rect(
                Rect::new(bx, chart_r.y + chart_r.h - fh, bw, fh),
                2.5,
                &t.text_1,
            );
        }

        // Full-height hit target for clicking to pin/inspect this moment.
        ui.push_hit(
            Rect::new(chart_r.x + slot as f32 * slot_w, chart_r.y, slot_w, chart_r.h),
            UiAction::PlusPinKernelSample(Some(s.id)),
        );
    }

    if count == 0 {
        let msg = if ui.plus.etw_running {
            tr("Collecting live kernel DPC samples...", "正在采集实时内核 DPC 数据…")
        } else {
            tr("Click Start above to record 60-second DPC latency", "点击右上角「开始追踪」记录近一分钟 DPC 延迟")
        };
        ui.painter.draw_text(
            msg,
            Rect::new(chart_r.x, chart_r.y + chart_r.h * 0.42, chart_r.w, 22.0),
            font_small(style),
            TextAlign::Center,
            &t.text_3,
        );
    }

    // Floating tooltip pill for hovered or pinned sample
    if let Some(idx) = active_idx
        && let Some(s) = samples.get(idx)
    {
        let mut tbuf = String::with_capacity(64);
        let mut hms = String::with_capacity(12);
        let mut us_s = String::with_capacity(16);
        fmt_hms_from_unix(&mut hms, s.unix_secs);
        fmt_us(&mut us_s, s.top_dpc_us);
        let drv = if s.top_dpc_driver.is_empty() { "—" } else { s.top_dpc_driver.as_str() };
        let _ = write!(tbuf, "{hms} · {drv} · {us_s}");
        let pill_w = ui.painter.measure_text_width(&tbuf, font_small(style)) + 16.0;
        let spot_x = chart_r.x + (idx + lead) as f32 * slot_w + slot_w * 0.5;
        let px = (spot_x - pill_w * 0.5).clamp(chart_r.x, (chart_r.x + chart_r.w - pill_w).max(chart_r.x));
        let pill_r = Rect::new(px, chart_r.y - 26.0, pill_w, 22.0);
        let tip_fg = on_ink(ui);
        ui.painter.fill_rounded_rect(pill_r, 6.0, &t.text_1);
        ui.painter.draw_text(&tbuf, pill_r, font_small(style), TextAlign::Center, &tip_fg);
    }

    // Footer time labels
    let fy = chart_r.y + chart_r.h + 5.0;
    ui.painter.draw_text(
        tr("60 s ago", "60 秒前"),
        Rect::new(chart_r.x, fy, 100.0, 16.0),
        font_small(style),
        TextAlign::Left,
        &t.text_3,
    );
    ui.painter.draw_text(
        tr("Now", "现在"),
        Rect::new(chart_r.x + chart_r.w - 80.0, fy, 80.0, 16.0),
        font_small(style),
        TextAlign::Right,
        &t.text_3,
    );

    y + total_h
}

fn draw_latency_table_box(
    ui: &mut VeltUi,
    state: &AppState,
    x: f32,
    y: f32,
    w: f32,
    allow_hover: bool,
) -> f32 {
    let t = ui.theme;
    let style = t.style();
    let is_paper = style == ThemeStyle::Paper;
    let pad = if is_paper { 0.0 } else { 16.0 };
    let ix = x + pad;
    let iw = (w - pad * 2.0).max(160.0);
    let by_proc = ui.plus.kernel_latency_by_process;

    let pinned_sample = ui
        .plus
        .kernel_pin_sample
        .and_then(|pid| ui.plus.kernel_samples.iter().find(|s| s.id == pid))
        .cloned();
    let snap = ui.plus.etw_snapshot.clone();
    let win_secs = snap
        .as_ref()
        .map_or(1.0_f64, |s| (s.window_ms.max(100) as f64) / 1000.0);

    // Prepare row count to size the card cleanly before painting background.
    let driver_rows: Vec<velt_core::plus::DriverLatencyEntry> = if !by_proc {
        let mut list = if let Some(ref ps) = pinned_sample {
            ps.drivers.clone()
        } else if let Some(ref s) = snap {
            s.dpc_isr_top.clone()
        } else {
            Vec::new()
        };
        list.sort_by_key(|d| std::cmp::Reverse(d.dpc_max_us));
        list.truncate(12);
        list
    } else {
        Vec::new()
    };

    let proc_rows: Vec<(u32, String, u64, u64)> = if by_proc {
        snap.as_ref()
            .map(|s| {
                let mut rows: Vec<(u32, String, u64, u64)> = s
                    .process_activity_top
                    .iter()
                    .map(|p| {
                        let name = state
                            .latest
                            .as_ref()
                            .and_then(|st| st.processes.iter().find(|pr| pr.pid == p.pid))
                            .map_or_else(|| format!("PID {}", p.pid), |pr| pr.name.to_string());
                        let sw_rate = (p.context_switches as f64 / win_secs).round() as u64;
                        let flt_rate = (p.hard_faults as f64 / win_secs).round() as u64;
                        (p.pid, name, sw_rate, flt_rate)
                    })
                    .collect();
                rows.sort_by_key(|r| std::cmp::Reverse(r.2));
                rows.truncate(10);
                rows
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    let row_h = 42.0;
    let row_count = if by_proc { proc_rows.len() } else { driver_rows.len() };
    let body_h = if row_count == 0 { 68.0 } else { row_count as f32 * row_h };
    let footer_h = if !by_proc && row_count > 0 { 26.0 } else { 0.0 };
    let total_h = pad * 2.0 + 36.0 + 32.0 + body_h + footer_h;
    draw_box_bg(ui, Rect::new(x, y, w, total_h));

    let hy = y + pad;
    let heading = if by_proc {
        tr("Busiest processes", "哪个进程切换最多")
    } else {
        tr("Slowest drivers", "哪个驱动最慢")
    };
    ui.painter.draw_text(
        heading,
        Rect::new(ix, hy + 2.0, (iw - 140.0).max(80.0), 24.0),
        font_section(style),
        TextAlign::Left,
        &t.text_1,
    );

    // Segmented control: [驱动] [进程]
    let seg_w = 112.0;
    let seg_r = Rect::new(ix + iw - seg_w, hy, seg_w, 26.0);
    ui.painter.fill_rounded_rect(seg_r, 7.0, &t.subtle);
    let half = (seg_w - 4.0) * 0.5;
    for (idx, (lbl, val)) in [
        (tr("Drivers", "驱动"), false),
        (tr("Processes", "进程"), true),
    ]
    .iter()
    .enumerate()
    {
        let sr = Rect::new(seg_r.x + 2.0 + idx as f32 * half, seg_r.y + 2.0, half, 22.0);
        let active = by_proc == *val;
        if active {
            ui.painter.fill_rounded_rect(sr, 5.0, &t.card);
            ui.painter.stroke_rounded_rect(sr, 5.0, 1.0, &t.border);
        }
        ui.painter.draw_text(
            lbl,
            sr,
            font_small(style),
            TextAlign::Center,
            if active { &t.text_1 } else { &t.text_3 },
        );
        ui.push_hit(sr, UiAction::PlusSetKernelLatencyGroup(*val));
    }

    // Table header
    let th_y = hy + 36.0;
    let th_h = 30.0;
    let wide = iw >= 580.0;
    if !by_proc {
        let rate_w = if wide { 82.0 } else { 0.0 };
        let isr_w = 80.0;
        let dpc_w = 90.0;
        let dist_w = if wide { 110.0 } else { 0.0 };
        let name_w = (iw - rate_w - isr_w - dpc_w - dist_w).max(100.0);

        ui.painter.draw_text(
            tr("Driver", "驱动"),
            Rect::new(ix, th_y, name_w, th_h),
            font_small(style),
            TextAlign::Left,
            &t.text_3,
        );
        if wide {
            ui.painter.draw_text(
                tr("Distribution", "延迟分布"),
                Rect::new(ix + name_w, th_y, dist_w, th_h),
                font_small(style),
                TextAlign::Left,
                &t.text_3,
            );
        }
        let dpc_x = ix + name_w + dist_w;
        ui.painter.draw_text(
            if pinned_sample.is_some() {
                tr("DPC then", "当时 DPC")
            } else {
                tr("Peak DPC", "最高 DPC")
            },
            Rect::new(dpc_x, th_y, dpc_w, th_h),
            font_small(style),
            TextAlign::Right,
            &t.text_3,
        );
        ui.painter.draw_text(
            if pinned_sample.is_some() {
                tr("ISR then", "当时 ISR")
            } else {
                tr("Peak ISR", "最高 ISR")
            },
            Rect::new(dpc_x + dpc_w, th_y, isr_w, th_h),
            font_small(style),
            TextAlign::Right,
            &t.text_3,
        );
        if wide {
            ui.painter.draw_text(
                tr("Per second", "每秒次数"),
                Rect::new(dpc_x + dpc_w + isr_w, th_y, rate_w, th_h),
                font_small(style),
                TextAlign::Right,
                &t.text_3,
            );
        }
        let ly = (th_y + th_h).round() + 0.5;
        ui.painter.draw_line(ix, ly, ix + iw, ly, 1.0, &t.border);

        let mut ry = th_y + th_h + 2.0;
        let max_dpc = driver_rows.iter().map(|d| d.dpc_max_us).max().unwrap_or(1).max(1);
        let focus = ui.plus.kernel_focus_driver.clone();
        let mut sbuf = String::with_capacity(32);

        for d in &driver_rows {
            let rr = Rect::new(ix - 6.0, ry, iw + 12.0, row_h);
            let is_focus = focus.as_deref() == Some(d.driver_name.as_str());
            let hov = allow_hover && rr.contains(ui.hover_pos.0, ui.hover_pos.1);
            if is_focus {
                ui.painter.fill_rounded_rect(rr, 8.0, &t.subtle);
            } else if hov {
                ui.painter.fill_rounded_rect(rr, 8.0, &t.hover);
            }

            ui.painter.draw_text(
                &d.driver_name,
                Rect::new(ix, ry + 5.0, name_w - 8.0, 18.0),
                font_body_med(style),
                TextAlign::Left,
                &t.text_1,
            );
            sbuf.clear();
            let _ = write!(sbuf, "0x{:016X}", d.routine_address);
            ui.painter.draw_text(
                &sbuf,
                Rect::new(ix, ry + 22.0, name_w - 8.0, 15.0),
                FontStyle::SmallMono,
                TextAlign::Left,
                &t.text_3,
            );

            if wide {
                // 6-bin mini intensity bar reflecting DPC max & avg distribution
                let bx = ix + name_w;
                let avg_us = d.dpc_total_us.checked_div(d.dpc_count).unwrap_or(0);
                let bins = [32u64, 64, 128, 256, 512, 1024];
                let bw = 12.0;
                for (bi, &lim) in bins.iter().enumerate() {
                    let hit = d.dpc_max_us >= lim / 2;
                    let intensity = if d.dpc_max_us >= lim {
                        1.0_f32
                    } else if avg_us >= lim / 2 {
                        0.65
                    } else if hit {
                        0.35
                    } else {
                        0.1
                    };
                    let bh = (intensity * 20.0 * (d.dpc_max_us as f32 / max_dpc as f32).sqrt()).clamp(2.0, 22.0);
                    let col = if bi == 5 && d.dpc_max_us > KERNEL_DPC_LIMIT_US {
                        t.amber
                    } else {
                        with_alpha(t.text_1, 0.35)
                    };
                    ui.painter.fill_rounded_rect(
                        Rect::new(bx + bi as f32 * (bw + 2.0), ry + 30.0 - bh, bw, bh),
                        2.0,
                        &col,
                    );
                }
            }

            fmt_us(&mut sbuf, d.dpc_max_us);
            let dpc_col = if d.dpc_max_us > KERNEL_DPC_LIMIT_US { t.amber } else { t.text_1 };
            ui.painter.draw_text(
                &sbuf,
                Rect::new(dpc_x, ry, dpc_w, row_h),
                font_body_med(style),
                TextAlign::Right,
                &dpc_col,
            );

            fmt_us(&mut sbuf, d.isr_max_us);
            ui.painter.draw_text(
                &sbuf,
                Rect::new(dpc_x + dpc_w, ry, isr_w, row_h),
                font_body(style),
                TextAlign::Right,
                &t.text_2,
            );

            if wide {
                let rate = ((d.dpc_count + d.isr_count) as f64 / win_secs).round() as u64;
                sbuf.clear();
                let _ = write!(sbuf, "{rate}");
                ui.painter.draw_text(
                    &sbuf,
                    Rect::new(dpc_x + dpc_w + isr_w, ry, rate_w, row_h),
                    font_body(style),
                    TextAlign::Right,
                    &t.text_2,
                );
            }

            ui.push_hit(rr, UiAction::PlusFocusKernelDriver(Some(d.driver_name.clone())));
            ry += row_h;
        }

        if driver_rows.is_empty() {
            ui.painter.draw_text(
                tr("No driver latency samples yet", "还没有驱动延迟数据，开始追踪后会实时显示"),
                Rect::new(ix, th_y + th_h + 22.0, iw, 22.0),
                font_small(style),
                TextAlign::Center,
                &t.text_3,
            );
        } else {
            ui.painter.draw_text(
                tr(
                    "Click a driver to mark its share on the timeline.",
                    "点一个驱动，在时间轴上标出它占的部分。",
                ),
                Rect::new(ix, ry + 6.0, iw, 18.0),
                font_small(style),
                TextAlign::Left,
                &t.text_3,
            );
        }
    } else {
        // Process table
        let flt_w = 92.0;
        let sw_w = 104.0;
        let name_w = (iw - flt_w - sw_w).max(100.0);
        ui.painter.draw_text(
            tr("Process", "进程"),
            Rect::new(ix, th_y, name_w, th_h),
            font_small(style),
            TextAlign::Left,
            &t.text_3,
        );
        ui.painter.draw_text(
            tr("Switches / s", "切换 / 秒"),
            Rect::new(ix + name_w, th_y, sw_w, th_h),
            font_small(style),
            TextAlign::Right,
            &t.text_3,
        );
        ui.painter.draw_text(
            tr("Faults / s", "缺页 / 秒"),
            Rect::new(ix + name_w + sw_w, th_y, flt_w, th_h),
            font_small(style),
            TextAlign::Right,
            &t.text_3,
        );
        let ly = (th_y + th_h).round() + 0.5;
        ui.painter.draw_line(ix, ly, ix + iw, ly, 1.0, &t.border);

        let mut ry = th_y + th_h + 2.0;
        let mut sbuf = String::with_capacity(32);
        for (pid, name, sw_rate, flt_rate) in &proc_rows {
            let rr = Rect::new(ix - 6.0, ry, iw + 12.0, row_h);
            let hov = allow_hover && rr.contains(ui.hover_pos.0, ui.hover_pos.1);
            if hov {
                ui.painter.fill_rounded_rect(rr, 8.0, &t.hover);
            }
            ui.painter.draw_text(
                name,
                Rect::new(ix, ry + 5.0, name_w - 8.0, 18.0),
                font_body_med(style),
                TextAlign::Left,
                &t.text_1,
            );
            sbuf.clear();
            let _ = write!(sbuf, "PID {pid}");
            ui.painter.draw_text(
                &sbuf,
                Rect::new(ix, ry + 22.0, name_w - 8.0, 15.0),
                font_small(style),
                TextAlign::Left,
                &t.text_3,
            );
            sbuf.clear();
            let _ = write!(sbuf, "{sw_rate}");
            ui.painter.draw_text(
                &sbuf,
                Rect::new(ix + name_w, ry, sw_w, row_h),
                font_body_med(style),
                TextAlign::Right,
                &t.text_1,
            );
            sbuf.clear();
            let _ = write!(sbuf, "{flt_rate}");
            ui.painter.draw_text(
                &sbuf,
                Rect::new(ix + name_w + sw_w, ry, flt_w, row_h),
                font_body(style),
                TextAlign::Right,
                &t.text_2,
            );
            ui.push_hit(rr, UiAction::PlusJumpToProcess(*pid));
            ry += row_h;
        }
        if proc_rows.is_empty() {
            ui.painter.draw_text(
                tr("No process switch activity yet", "还没有进程切换数据"),
                Rect::new(ix, th_y + th_h + 22.0, iw, 22.0),
                font_small(style),
                TextAlign::Center,
                &t.text_3,
            );
        }
    }

    y + total_h
}

fn draw_live_events_box(
    ui: &mut VeltUi,
    state: &AppState,
    x: f32,
    y: f32,
    w: f32,
    allow_hover: bool,
) -> f32 {
    let t = ui.theme;
    let style = t.style();
    let is_paper = style == ThemeStyle::Paper;
    let pad = if is_paper { 0.0 } else { 16.0 };
    let ix = x + pad;
    let iw = (w - pad * 2.0).max(140.0);

    let flag_defs: [(u32, &'static str); 9] = [
        (etw_diag_flags::DPC, "DPC"),
        (etw_diag_flags::INTERRUPT, "ISR"),
        (etw_diag_flags::CSWITCH, tr("CSwitch", "切换")),
        (etw_diag_flags::HARD_FAULTS, tr("Faults", "硬缺页")),
        (etw_diag_flags::PROCESS, tr("Process", "进程")),
        (etw_diag_flags::FILE_IO, tr("Disk I/O", "磁盘 I/O")),
        (etw_diag_flags::REGISTRY, tr("Registry", "注册表")),
        (etw_diag_flags::NETWORK, tr("Network", "网络")),
        (etw_diag_flags::PROFILE, tr("Profile", "采样")),
    ];

    // Measure wrapped chip rows first
    let mut cx = 0.0_f32;
    let mut chip_rows = 1usize;
    for &(_, lbl) in &flag_defs {
        let cw = ui.painter.measure_text_width(lbl, font_small(style)) + 16.0;
        if cx > 0.0 && cx + cw > iw {
            chip_rows += 1;
            cx = 0.0;
        }
        cx += cw + 4.0;
    }
    let chips_h = chip_rows as f32 * 28.0;

    // Build real event entries from snapshot (filtered by active flags)
    let active_flags = ui.plus.etw_flags;
    let mut events: Vec<(String, String, String, bool)> = Vec::new();
    let mut hms = String::with_capacity(12);
    let now_unix = ui.plus.kernel_samples.back().map_or(0, |s| s.unix_secs);
    fmt_hms_from_unix(&mut hms, now_unix);

    if let Some(ref snap) = ui.plus.etw_snapshot {
        // 1. DPC / ISR spikes
        for d in snap.dpc_isr_top.iter().take(6) {
            if (active_flags & etw_diag_flags::DPC) != 0 && d.dpc_max_us > 0 {
                let mut u = String::new();
                fmt_us(&mut u, d.dpc_max_us);
                events.push((
                    d.driver_name.clone(),
                    format!("DPC · {u} ({}×)", d.dpc_count),
                    hms.clone(),
                    d.dpc_max_us > KERNEL_DPC_LIMIT_US,
                ));
            }
            if (active_flags & etw_diag_flags::INTERRUPT) != 0 && d.isr_max_us > 0 {
                let mut u = String::new();
                fmt_us(&mut u, d.isr_max_us);
                events.push((
                    d.driver_name.clone(),
                    format!("ISR · {u} ({}×)", d.isr_count),
                    hms.clone(),
                    d.isr_max_us > KERNEL_DPC_LIMIT_US,
                ));
            }
        }
        // 2. Real process lifecycle events
        if (active_flags & etw_diag_flags::PROCESS) != 0 {
            for ev in snap.recent_process_events.iter().rev().take(10) {
                let what = if ev.is_start {
                    format!(
                        "{} · {} PID {} (PPID {})",
                        tr("Process", "进程"),
                        tr("Started", "启动"),
                        ev.pid,
                        ev.parent_pid
                    )
                } else {
                    format!(
                        "{} · {} PID {}",
                        tr("Process", "进程"),
                        tr("Exited", "退出"),
                        ev.pid
                    )
                };
                events.push((ev.image_name.clone(), what, hms.clone(), false));
            }
        }
        // 3. Real process activity bursts (Disk I/O, Hard Faults, Network, Registry, CSwitch)
        for p in snap.process_activity_top.iter().take(6) {
            let pname = state
                .latest
                .as_ref()
                .and_then(|st| st.processes.iter().find(|pr| pr.pid == p.pid))
                .map_or_else(|| format!("PID {}", p.pid), |pr| pr.name.to_string());
            if (active_flags & etw_diag_flags::HARD_FAULTS) != 0 && p.hard_faults > 0 {
                events.push((
                    pname.clone(),
                    format!("{} · {} {}", tr("Faults", "硬缺页"), p.hard_faults, tr("pages", "次")),
                    hms.clone(),
                    p.hard_faults >= 50,
                ));
            }
            if (active_flags & etw_diag_flags::FILE_IO) != 0 && p.file_ops > 0 {
                events.push((
                    pname.clone(),
                    format!("{} · {} ops", tr("Disk I/O", "磁盘 I/O"), p.file_ops),
                    hms.clone(),
                    false,
                ));
            }
            if (active_flags & etw_diag_flags::NETWORK) != 0 && p.net_bytes > 0 {
                let mut sb = String::new();
                fmt_size_bytes(&mut sb, p.net_bytes);
                events.push((
                    pname.clone(),
                    format!("{} · {sb}", tr("Network", "网络")),
                    hms.clone(),
                    false,
                ));
            }
            if (active_flags & etw_diag_flags::REGISTRY) != 0 && p.registry_ops > 0 {
                events.push((
                    pname.clone(),
                    format!("{} · {} ops", tr("Registry", "注册表"), p.registry_ops),
                    hms.clone(),
                    false,
                ));
            }
        }
    }
    events.truncate(12);

    let ev_row_h = 46.0;
    let list_h = if events.is_empty() {
        110.0
    } else {
        (events.len() as f32 * ev_row_h).max(160.0)
    };
    let total_h = pad * 2.0 + 30.0 + chips_h + 10.0 + list_h;
    let box_r = Rect::new(x, y, w, total_h);
    draw_box_bg(ui, box_r);

    let hy = y + pad;
    ui.painter.draw_text(
        tr("Live events", "实时事件"),
        Rect::new(ix, hy, iw * 0.55, 24.0),
        font_section(style),
        TextAlign::Left,
        &t.text_1,
    );

    let list_top = hy + 30.0 + chips_h + 8.0;
    let list_r = Rect::new(ix, list_top, iw, list_h);
    if allow_hover && list_r.contains(ui.hover_pos.0, ui.hover_pos.1) && !events.is_empty() {
        ui.painter.draw_text(
            tr("Held while you read", "已停住，移开继续"),
            Rect::new(ix + iw * 0.45, hy + 4.0, iw * 0.55, 18.0),
            font_small(style),
            TextAlign::Right,
            &t.text_3,
        );
    }

    // Draw wrapped flag filter chips
    let mut cx = ix;
    let mut cy = hy + 30.0;
    for &(bit, lbl) in &flag_defs {
        let cw = ui.painter.measure_text_width(lbl, font_small(style)) + 16.0;
        if cx > ix && cx + cw > ix + iw {
            cx = ix;
            cy += 28.0;
        }
        let cr = Rect::new(cx, cy, cw, 24.0);
        let on = (active_flags & bit) != 0;
        let hov = allow_hover && cr.contains(ui.hover_pos.0, ui.hover_pos.1);
        if on {
            ui.painter.fill_rounded_rect(cr, 6.0, &t.subtle);
        } else if hov {
            ui.painter.fill_rounded_rect(cr, 6.0, &t.hover);
        }
        ui.painter.draw_text(
            lbl,
            cr,
            if on { font_body_med(style) } else { font_small(style) },
            TextAlign::Center,
            if on { &t.text_1 } else { &t.text_3 },
        );
        ui.push_hit(cr, UiAction::PlusToggleEtwFlag(bit));
        cx += cw + 4.0;
    }

    // Top hairline above event list
    let ly = list_top.round() + 0.5;
    ui.painter.draw_line(ix, ly, ix + iw, ly, 1.0, &t.border);

    if events.is_empty() {
        ui.painter.draw_text(
            tr(
                "No events yet. Choose what to collect above.",
                "还没有事件，先在上方选择要采集的类型",
            ),
            Rect::new(ix, list_top + 38.0, iw, 24.0),
            font_small(style),
            TextAlign::Center,
            &t.text_3,
        );
    } else {
        let mut ey = list_top + 2.0;
        for (who, what, ts, hot) in &events {
            let who_col = if *hot { t.amber } else { t.text_1 };
            ui.painter.draw_text(
                who,
                Rect::new(ix, ey + 6.0, (iw - 66.0).max(60.0), 18.0),
                font_body_med(style),
                TextAlign::Left,
                &who_col,
            );
            ui.painter.draw_text(
                ts,
                Rect::new(ix + iw - 62.0, ey + 7.0, 62.0, 16.0),
                font_small(style),
                TextAlign::Right,
                &t.text_3,
            );
            ui.painter.draw_text(
                what,
                Rect::new(ix, ey + 24.0, iw, 16.0),
                font_small(style),
                TextAlign::Left,
                &t.text_2,
            );
            ey += ev_row_h;
            let sep_y = ey.round() + 0.5;
            ui.painter
                .draw_line(ix, sep_y, ix + iw, sep_y, 1.0, &t.border);
        }
    }

    y + total_h
}

// ─────────────────────────────────────────────────────────────────────────────
// Tab 2: Drivers (Filter + Search + List + Right Detail Panel with Risk & Copy)
// ─────────────────────────────────────────────────────────────────────────────

fn draw_drivers_tab(ui: &mut VeltUi, x: f32, mut y: f32, w: f32, allow_hover: bool) -> f32 {
    let t = ui.theme;
    let style = t.style();
    let is_paper = style == ThemeStyle::Paper;
    let pad = if is_paper { 0.0 } else { 16.0 };

    if let Some(err) = ui.plus.audit_error.clone() {
        let er = Rect::new(x, y, w, 34.0);
        ui.painter
            .fill_rounded_rect(er, 8.0, &with_alpha(t.danger, 0.10));
        ui.painter.draw_text(
            &err,
            Rect::new(er.x + 12.0, er.y, er.w - 24.0, er.h),
            font_small(style),
            TextAlign::Left,
            &t.danger,
        );
        y += 44.0;
    }

    let drivers: Vec<KernelDriverInfo> = ui.plus.drivers.clone();
    let risk_cnt = drivers.iter().filter(|d| driver_is_risk(d)).count();
    let ms_cnt = drivers.iter().filter(|d| driver_is_microsoft(d)).count();
    let third_cnt = drivers
        .iter()
        .filter(|d| !driver_is_risk(d) && !driver_is_microsoft(d))
        .count();

    let flt = ui.plus.driver_filter;
    let q = ui.plus.driver_search.trim().to_ascii_lowercase();
    let filtered: Vec<&KernelDriverInfo> = drivers
        .iter()
        .filter(|d| {
            let pass_flt = match flt {
                PlusDriverFilter::All => true,
                PlusDriverFilter::Unsigned => driver_is_risk(d),
                PlusDriverFilter::ThirdParty => !driver_is_risk(d) && !driver_is_microsoft(d),
                PlusDriverFilter::Microsoft => driver_is_microsoft(d),
            };
            if !pass_flt {
                return false;
            }
            if q.is_empty() {
                return true;
            }
            d.name.to_ascii_lowercase().contains(&q)
                || d.path.to_ascii_lowercase().contains(&q)
                || d.signer
                    .as_deref()
                    .is_some_and(|s| s.to_ascii_lowercase().contains(&q))
        })
        .collect();

    let selected_name = ui
        .plus
        .kernel_selected_driver
        .clone()
        .or_else(|| filtered.first().map(|d| d.name.clone()));
    let selected_drv = selected_name
        .as_deref()
        .and_then(|name| drivers.iter().find(|d| d.name == name))
        .or_else(|| filtered.first().copied());

    let wide = w >= 880.0;
    let col_gap = if is_paper { 40.0 } else { 12.0 };
    let detail_w = if wide { 340.0 } else { w };
    let list_w = if wide { w - detail_w - col_gap } else { w };

    let visible_max = 60usize;
    let shown = filtered.len().min(visible_max);
    let row_h = 46.0;
    let list_inner_h = if ui.plus.audit_loading && drivers.is_empty() {
        96.0
    } else if shown == 0 {
        96.0
    } else {
        shown as f32 * row_h
    };
    let list_card_h = pad * 2.0 + 44.0 + list_inner_h + 8.0;
    draw_box_bg(ui, Rect::new(x, y, list_w, list_card_h));

    let ix = x + pad;
    let iw = (list_w - pad * 2.0).max(160.0);
    let bar_y = y + pad;

    // Filter segmented bar
    let mut lbl_risk = String::with_capacity(20);
    let _ = write!(lbl_risk, "{} {risk_cnt}", tr("At risk", "有风险"));
    let mut lbl_third = String::with_capacity(20);
    let _ = write!(lbl_third, "{} {third_cnt}", tr("Third-party", "第三方"));
    let mut lbl_ms = String::with_capacity(20);
    let _ = write!(lbl_ms, "Microsoft {ms_cnt}");

    let seg_opts: [(&str, PlusDriverFilter); 4] = [
        (tr("All", "全部"), PlusDriverFilter::All),
        (&lbl_risk, PlusDriverFilter::Unsigned),
        (&lbl_third, PlusDriverFilter::ThirdParty),
        (&lbl_ms, PlusDriverFilter::Microsoft),
    ];
    let mut sx = ix;
    let seg_total_w: f32 = seg_opts
        .iter()
        .map(|(l, _)| ui.painter.measure_text_width(l, font_small(style)) + 16.0)
        .sum::<f32>()
        + 4.0;
    ui.painter
        .fill_rounded_rect(Rect::new(sx, bar_y, seg_total_w, 28.0), 7.0, &t.subtle);
    sx += 2.0;
    for (lbl, val) in seg_opts {
        let sw = ui.painter.measure_text_width(lbl, font_small(style)) + 16.0;
        let sr = Rect::new(sx, bar_y + 2.0, sw, 24.0);
        let active = flt == val;
        if active {
            ui.painter.fill_rounded_rect(sr, 5.0, &t.card);
            ui.painter.stroke_rounded_rect(sr, 5.0, 1.0, &t.border);
        }
        ui.painter.draw_text(
            lbl,
            sr,
            font_small(style),
            TextAlign::Center,
            if active { &t.text_1 } else { &t.text_3 },
        );
        ui.push_hit(sr, UiAction::PlusSelectDriverFilter(val));
        sx += sw;
    }

    // Right side: Search input + Refresh button
    let ref_w = 56.0;
    let search_w = (iw - seg_total_w - ref_w - 18.0).clamp(110.0, 196.0);
    let ref_r = Rect::new(ix + iw - ref_w, bar_y, ref_w, 28.0);
    draw_btn(
        ui,
        ref_r,
        if ui.plus.audit_loading { tr("...", "…") } else { tr("Refresh", "刷新") },
        BtnTone::Ghost,
        !ui.plus.audit_loading,
        allow_hover,
        UiAction::PlusRefreshAudit,
    );
    let search_r = Rect::new(ref_r.x - 6.0 - search_w, bar_y, search_w, 28.0);
    let search_val = std::mem::take(&mut ui.plus.driver_search);
    text_input(
        ui,
        search_r,
        InputSlot::PlusDriverSearch,
        &search_val,
        tr("Search drivers", "搜索驱动"),
        UiAction::PlusFocusDriverSearch,
    );
    ui.plus.driver_search = search_val;

    let sep_y = (bar_y + 38.0).round() + 0.5;
    ui.painter
        .draw_line(ix, sep_y, ix + iw, sep_y, 1.0, &t.border);

    let mut ry = bar_y + 42.0;
    let mut sz_buf = String::with_capacity(16);
    if ui.plus.audit_loading && drivers.is_empty() {
        ui.painter.draw_text(
            tr("Enumerating loaded kernel drivers...", "正在枚举已加载的内核驱动…"),
            Rect::new(ix, ry + 26.0, iw, 22.0),
            font_small(style),
            TextAlign::Center,
            &t.text_3,
        );
    } else if shown == 0 {
        ui.painter.draw_text(
            tr("No matching drivers", "没有匹配的驱动"),
            Rect::new(ix, ry + 26.0, iw, 22.0),
            font_small(style),
            TextAlign::Center,
            &t.text_3,
        );
    } else {
        for d in filtered.iter().take(visible_max) {
            let rr = Rect::new(ix - 6.0, ry, iw + 12.0, row_h);
            let is_sel = selected_drv.is_some_and(|sd| sd.name == d.name);
            let hov = allow_hover && rr.contains(ui.hover_pos.0, ui.hover_pos.1);
            if is_sel {
                ui.painter.fill_rounded_rect(rr, 8.0, &t.subtle);
            } else if hov {
                ui.painter.fill_rounded_rect(rr, 8.0, &t.hover);
            }

            let size_w = 64.0;
            let badge_w = 150.0;
            let name_w = (iw - size_w - badge_w - 12.0).max(100.0);

            ui.painter.draw_text(
                &d.name,
                Rect::new(ix, ry + 6.0, name_w, 18.0),
                font_body_med(style),
                TextAlign::Left,
                &t.text_1,
            );
            ui.painter.draw_text(
                &d.path,
                Rect::new(ix, ry + 24.0, name_w, 15.0),
                font_small(style),
                TextAlign::Left,
                &t.text_3,
            );

            if let Some((tag, _, _)) = driver_risk_copy(d) {
                ui.painter.draw_text(
                    tag,
                    Rect::new(ix + name_w + 6.0, ry, badge_w, row_h),
                    font_small(style),
                    TextAlign::Right,
                    &t.danger,
                );
            } else {
                let signer = d.signer.as_deref().unwrap_or("—");
                ui.painter.draw_text(
                    signer,
                    Rect::new(ix + name_w + 6.0, ry, badge_w, row_h),
                    font_small(style),
                    TextAlign::Right,
                    &t.text_2,
                );
            }

            fmt_size_bytes(&mut sz_buf, d.image_size as u64);
            ui.painter.draw_text(
                &sz_buf,
                Rect::new(ix + iw - size_w, ry, size_w, row_h),
                font_small(style),
                TextAlign::Right,
                &t.text_3,
            );

            ui.push_hit(rr, UiAction::PlusSelectKernelDriver(d.name.clone()));
            ry += row_h;
        }
    }

    // ── Right Detail Panel ───────────────────────────────────────────────
    let detail_x = if wide { x + list_w + col_gap } else { x };
    let detail_y = if wide { y } else { y + list_card_h + 12.0 };
    let detail_end = if let Some(d) = selected_drv {
        draw_driver_detail_box(ui, d, detail_x, detail_y, detail_w, allow_hover)
    } else {
        detail_y
    };

    (y + list_card_h).max(detail_end)
}

fn draw_driver_detail_box(
    ui: &mut VeltUi,
    d: &KernelDriverInfo,
    x: f32,
    y: f32,
    w: f32,
    allow_hover: bool,
) -> f32 {
    let t = ui.theme;
    let style = t.style();
    let is_paper = style == ThemeStyle::Paper;
    let pad = if is_paper { 0.0 } else { 16.0 };
    let ix = x + pad;
    let iw = (w - pad * 2.0).max(160.0);

    let risk = driver_risk_copy(d);
    let in_etw = ui
        .plus
        .etw_snapshot
        .as_ref()
        .is_some_and(|s| s.dpc_isr_top.iter().any(|e| e.driver_name == d.name));

    let risk_h = if risk.is_some() { 94.0 } else { 0.0 };
    let actions_h = if in_etw { 38.0 } else { 0.0 };
    let rows_h = 5.0 * 50.0;
    let total_h = pad * 2.0 + 48.0 + risk_h + actions_h + rows_h + 8.0;
    draw_box_bg(ui, Rect::new(x, y, w, total_h));

    let mut cy = y + pad;
    ui.painter.draw_text(
        &d.name,
        Rect::new(ix, cy, iw, 24.0),
        FontStyle::Headline,
        TextAlign::Left,
        &t.text_1,
    );
    cy += 24.0;
    ui.painter.draw_text(
        d.signer.as_deref().unwrap_or(tr("Kernel module", "内核模块")),
        Rect::new(ix, cy, iw, 18.0),
        font_small(style),
        TextAlign::Left,
        &t.text_2,
    );
    cy += 24.0;

    if let Some((tag, why, todo)) = risk {
        let rr = Rect::new(ix, cy, iw, 82.0);
        ui.painter
            .fill_rounded_rect(rr, 8.0, &with_alpha(t.danger, 0.09));
        ui.painter.draw_text(
            tag,
            Rect::new(rr.x + 10.0, rr.y + 8.0, rr.w - 20.0, 18.0),
            font_body_med(style),
            TextAlign::Left,
            &t.danger,
        );
        ui.painter.draw_text(
            why,
            Rect::new(rr.x + 10.0, rr.y + 28.0, rr.w - 20.0, 22.0),
            font_small(style),
            TextAlign::Left,
            &t.text_1,
        );
        ui.painter.draw_text(
            todo,
            Rect::new(rr.x + 10.0, rr.y + 52.0, rr.w - 20.0, 22.0),
            font_small(style),
            TextAlign::Left,
            &t.text_2,
        );
        cy += 94.0;
    }

    if in_etw {
        let lbl = tr("See latency", "查看延迟");
        let bw = (ui.painter.measure_text_width(lbl, font_small(style)) + 22.0).max(82.0);
        draw_btn(
            ui,
            Rect::new(ix, cy, bw, 28.0),
            lbl,
            BtnTone::Soft,
            true,
            allow_hover,
            UiAction::PlusFocusKernelDriver(Some(d.name.clone())),
        );
        cy += 38.0;
    }

    let sig_status = match d.signature_status {
        Some(SignatureStatus::Verified) if driver_is_microsoft(d) => {
            tr("Microsoft signed", "Microsoft 官方签名")
        }
        Some(SignatureStatus::Verified) => tr("Verified", "已验证有效签名"),
        Some(SignatureStatus::Unsigned) => tr("Unsigned", "未签名"),
        Some(SignatureStatus::Invalid(_)) => tr("Invalid", "签名无效"),
        Some(SignatureStatus::Unknown) | None => tr("Unknown", "未知"),
    };
    let mut sz = String::new();
    fmt_size_bytes(&mut sz, d.image_size as u64);
    let addr_val = format!("0x{:016X} · {sz}", d.image_base);
    let order_val = format!("#{}", d.load_order_index);

    let kv_rows: [(&str, &str, bool); 5] = [
        (tr("Signer", "签名者"), d.signer.as_deref().unwrap_or("—"), false),
        (tr("Signature", "签名状态"), sig_status, false),
        (tr("File", "文件位置"), d.path.as_str(), true),
        (tr("Load address", "加载地址"), addr_val.as_str(), true),
        (tr("Load order", "加载顺序"), order_val.as_str(), false),
    ];

    for (lbl, val, can_copy) in kv_rows {
        let ly = cy.round() + 0.5;
        ui.painter.draw_line(ix, ly, ix + iw, ly, 1.0, &t.border);
        let copy_w = if can_copy { 48.0 } else { 0.0 };
        ui.painter.draw_text(
            lbl,
            Rect::new(ix, cy + 7.0, iw - copy_w, 16.0),
            font_small(style),
            TextAlign::Left,
            &t.text_3,
        );
        ui.painter.draw_text(
            val,
            Rect::new(ix, cy + 24.0, iw - copy_w - 4.0, 18.0),
            if can_copy { FontStyle::SmallMono } else { font_body(style) },
            TextAlign::Left,
            &t.text_1,
        );
        if can_copy {
            draw_btn(
                ui,
                Rect::new(ix + iw - 44.0, cy + 12.0, 44.0, 24.0),
                tr("Copy", "复制"),
                BtnTone::Ghost,
                true,
                allow_hover,
                UiAction::PlusCopyKernelText(val.to_owned()),
            );
        }
        cy += 50.0;
    }

    y + total_h
}

// ─────────────────────────────────────────────────────────────────────────────
// Tab 3: Kernel Memory / Pools (Stacked Distribution Bar + Sparkline Table)
// ─────────────────────────────────────────────────────────────────────────────

fn draw_pools_tab(ui: &mut VeltUi, x: f32, mut y: f32, w: f32, allow_hover: bool) -> f32 {
    let t = ui.theme;
    let style = t.style();
    let is_paper = style == ThemeStyle::Paper;
    let pad = if is_paper { 0.0 } else { 16.0 };
    let gap = if is_paper { 24.0 } else { 12.0 };

    if let Some(err) = ui.plus.audit_error.clone() {
        let er = Rect::new(x, y, w, 34.0);
        ui.painter
            .fill_rounded_rect(er, 8.0, &with_alpha(t.danger, 0.10));
        ui.painter.draw_text(
            &err,
            Rect::new(er.x + 12.0, er.y, er.w - 24.0, er.h),
            font_small(style),
            TextAlign::Left,
            &t.danger,
        );
        y += 44.0;
    }

    let pools: Vec<PoolTagInfo> = ui.plus.pool_tags.iter().take(48).cloned().collect();
    let mut delta_map = std::collections::HashMap::new();
    for d in &ui.plus.pool_deltas {
        delta_map.insert(d.tag.clone(), d.total_delta_bytes);
    }

    let total_nonpaged_mb: f64 = pools
        .iter()
        .map(|p| p.non_paged_used_bytes as f64 / (1024.0 * 1024.0))
        .sum();
    let total_paged_mb: f64 = pools
        .iter()
        .map(|p| p.paged_used_bytes as f64 / (1024.0 * 1024.0))
        .sum();
    let total_mb = (total_nonpaged_mb + total_paged_mb).max(0.01);

    // ── Top Summary Bar Card ─────────────────────────────────────────────
    let top_h = pad * 2.0 + 72.0;
    draw_box_bg(ui, Rect::new(x, y, w, top_h));
    let ix = x + pad;
    let iw = (w - pad * 2.0).max(160.0);
    let hy = y + pad;

    let mut head_buf = String::with_capacity(48);
    if is_zh() {
        let _ = write!(head_buf, "这些标签共占 {:.0} MB", total_nonpaged_mb + total_paged_mb);
    } else {
        let _ = write!(
            head_buf,
            "{:.0} MB across these tags",
            total_nonpaged_mb + total_paged_mb
        );
    }
    ui.painter.draw_text(
        &head_buf,
        Rect::new(ix, hy, iw * 0.5, 24.0),
        font_section(style),
        TextAlign::Left,
        &t.text_1,
    );

    // Legend + Refresh
    let ref_w = 56.0;
    draw_btn(
        ui,
        Rect::new(ix + iw - ref_w, hy - 2.0, ref_w, 26.0),
        if ui.plus.audit_loading { tr("...", "…") } else { tr("Refresh", "刷新") },
        BtnTone::Ghost,
        !ui.plus.audit_loading,
        allow_hover,
        UiAction::PlusRefreshAudit,
    );
    let mut leg_buf = String::with_capacity(64);
    let _ = write!(
        leg_buf,
        "{} {:.0} MB   ·   {} {:.0} MB",
        tr("Nonpaged", "常驻内存"),
        total_nonpaged_mb,
        tr("Paged", "可换出"),
        total_paged_mb
    );
    ui.painter.draw_text(
        &leg_buf,
        Rect::new(ix + iw * 0.35, hy + 3.0, iw * 0.65 - ref_w - 8.0, 18.0),
        font_small(style),
        TextAlign::Right,
        &t.text_2,
    );

    // Stacked proportional bar (top 14 tags)
    let bar_r = Rect::new(ix, hy + 34.0, iw, 32.0);
    ui.painter.fill_rounded_rect(bar_r, 8.0, &t.subtle);
    let mut seg_x = bar_r.x;
    let bar_items: Vec<&PoolTagInfo> = pools.iter().take(16).collect();
    let bar_sum: f64 = bar_items
        .iter()
        .map(|p| p.total_used_bytes() as f64 / (1024.0 * 1024.0))
        .sum::<f64>()
        .max(total_mb.min(0.01));
    let mut hover_tip: Option<(f32, String)> = None;
    for p in bar_items {
        let mb = p.total_used_bytes() as f64 / (1024.0 * 1024.0);
        let frac = (mb / bar_sum) as f32;
        let sw = (frac * bar_r.w - 1.5).max(0.0);
        if sw < 2.0 {
            continue;
        }
        let sr = Rect::new(seg_x, bar_r.y, sw, bar_r.h);
        let delta_mb = *delta_map.get(p.tag.as_str()).unwrap_or(&0) as f64 / (1024.0 * 1024.0);
        let is_hot = delta_mb > 2.0;
        let mostly_paged = p.paged_used_bytes > p.non_paged_used_bytes;
        let bg = if is_hot {
            t.amber
        } else if mostly_paged {
            with_alpha(t.text_1, 0.24)
        } else {
            with_alpha(t.text_1, 0.72)
        };
        let fg = if is_hot {
            rgb_white()
        } else if !mostly_paged {
            on_ink(ui)
        } else {
            t.text_1
        };
        ui.painter.fill_rounded_rect(sr, 4.0, &bg);
        if frac > 0.065 && sw > 36.0 {
            ui.painter
                .draw_text(&p.tag, sr, font_small(style), TextAlign::Center, &fg);
        }
        if allow_hover && sr.contains(ui.hover_pos.0, ui.hover_pos.1) {
            hover_tip = Some((seg_x + sw * 0.5, format!("{} · {:.1} MB", p.tag, mb)));
        }
        seg_x += sw + 1.5;
        if seg_x >= bar_r.x + bar_r.w {
            break;
        }
    }
    if let Some((cx, tip)) = hover_tip {
        let tw = ui.painter.measure_text_width(&tip, font_small(style)) + 16.0;
        let tx = (cx - tw * 0.5).clamp(bar_r.x, (bar_r.x + bar_r.w - tw).max(bar_r.x));
        let tr_r = Rect::new(tx, bar_r.y - 24.0, tw, 20.0);
        let tip_fg = on_ink(ui);
        ui.painter.fill_rounded_rect(tr_r, 5.0, &t.text_1);
        ui.painter
            .draw_text(&tip, tr_r, font_small(style), TextAlign::Center, &tip_fg);
    }

    y += top_h + gap;

    // ── Bottom Table Card ("谁在占用") ────────────────────────────────────
    let growing_only = ui.plus.pool_growing_only;
    let list: Vec<&PoolTagInfo> = pools
        .iter()
        .filter(|p| {
            if !growing_only {
                return true;
            }
            let d = *delta_map.get(p.tag.as_str()).unwrap_or(&0);
            d > 512 * 1024 // > 0.5 MB growth
        })
        .take(30)
        .collect();

    let row_h = 46.0;
    let body_h = if list.is_empty() { 84.0 } else { list.len() as f32 * row_h };
    let table_card_h = pad * 2.0 + 36.0 + 32.0 + body_h;
    draw_box_bg(ui, Rect::new(x, y, w, table_card_h));

    let hy2 = y + pad;
    ui.painter.draw_text(
        tr("What holds it", "谁在占用"),
        Rect::new(ix, hy2 + 2.0, 200.0, 24.0),
        font_section(style),
        TextAlign::Left,
        &t.text_1,
    );

    // Checkbox: 只看持续增长
    let cb_lbl = tr("Growing only", "只看持续增长");
    let cb_w = ui.painter.measure_text_width(cb_lbl, font_small(style)) + 26.0;
    let cb_r = Rect::new(ix + iw - cb_w, hy2 + 2.0, cb_w, 24.0);
    let box_sq = Rect::new(cb_r.x, cb_r.y + 4.0, 16.0, 16.0);
    if growing_only {
        let chk_fg = rgb_white();
        ui.painter.fill_rounded_rect(box_sq, 4.0, &t.accent);
        ui.painter.draw_text("✓", box_sq, font_small(style), TextAlign::Center, &chk_fg);
    } else {
        ui.painter.stroke_rounded_rect(box_sq, 4.0, 1.0, &t.border);
    }
    ui.painter.draw_text(
        cb_lbl,
        Rect::new(cb_r.x + 22.0, cb_r.y, cb_w - 22.0, 24.0),
        font_small(style),
        TextAlign::Left,
        &t.text_2,
    );
    ui.push_hit(cb_r, UiAction::PlusTogglePoolGrowingOnly);

    // Table columns
    let wide = iw >= 660.0;
    let th_y = hy2 + 36.0;
    let th_h = 30.0;
    let tag_w = 64.0;
    let delta_w = if wide { 104.0 } else { 0.0 };
    let used_w = 96.0;
    let spark_w = if wide { 112.0 } else { 0.0 };
    let desc_w = (iw - tag_w - delta_w - used_w - spark_w).max(100.0);

    ui.painter.draw_text(
        tr("Tag", "标签"),
        Rect::new(ix, th_y, tag_w, th_h),
        font_small(style),
        TextAlign::Left,
        &t.text_3,
    );
    ui.painter.draw_text(
        tr("Type & allocations", "类型与分配数"),
        Rect::new(ix + tag_w, th_y, desc_w, th_h),
        font_small(style),
        TextAlign::Left,
        &t.text_3,
    );
    if wide {
        ui.painter.draw_text(
            tr("Trend", "近期趋势"),
            Rect::new(ix + tag_w + desc_w, th_y, spark_w, th_h),
            font_small(style),
            TextAlign::Left,
            &t.text_3,
        );
    }
    let used_x = ix + tag_w + desc_w + spark_w;
    ui.painter.draw_text(
        tr("Used", "占用"),
        Rect::new(used_x, th_y, used_w, th_h),
        font_small(style),
        TextAlign::Right,
        &t.text_3,
    );
    if wide {
        ui.painter.draw_text(
            tr("Change", "变化"),
            Rect::new(used_x + used_w, th_y, delta_w, th_h),
            font_small(style),
            TextAlign::Right,
            &t.text_3,
        );
    }
    let sep = (th_y + th_h).round() + 0.5;
    ui.painter.draw_line(ix, sep, ix + iw, sep, 1.0, &t.border);

    let mut ry = th_y + th_h + 2.0;
    let mut sbuf = String::with_capacity(48);
    if list.is_empty() {
        let empty_msg = if ui.plus.audit_loading {
            tr("Loading kernel pool tags...", "正在读取内核内存池标签…")
        } else if growing_only {
            tr("Nothing is growing", "没有持续增长的标签")
        } else {
            tr("No pool tag data available", "暂无内核内存池数据")
        };
        ui.painter.draw_text(
            empty_msg,
            Rect::new(ix, ry + 26.0, iw, 22.0),
            font_small(style),
            TextAlign::Center,
            &t.text_3,
        );
    } else {
        for p in list {
            let rr = Rect::new(ix - 6.0, ry, iw + 12.0, row_h);
            if allow_hover && rr.contains(ui.hover_pos.0, ui.hover_pos.1) {
                ui.painter.fill_rounded_rect(rr, 8.0, &t.hover);
            }
            ui.painter.draw_text(
                &p.tag,
                Rect::new(ix, ry, tag_w, row_h),
                FontStyle::Mono,
                TextAlign::Left,
                &t.text_1,
            );
            let kind = if p.non_paged_used_bytes >= p.paged_used_bytes {
                tr("Nonpaged pool", "常驻内存池")
            } else {
                tr("Paged pool", "可换出内存池")
            };
            ui.painter.draw_text(
                kind,
                Rect::new(ix + tag_w, ry + 6.0, desc_w - 8.0, 18.0),
                font_body(style),
                TextAlign::Left,
                &t.text_1,
            );
            let allocs = p.paged_allocs.saturating_add(p.non_paged_allocs);
            let frees = p.paged_frees.saturating_add(p.non_paged_frees);
            sbuf.clear();
            let _ = write!(
                sbuf,
                "{}: {}  ·  {}: {}",
                tr("Allocs", "分配"),
                allocs,
                tr("Frees", "释放"),
                frees
            );
            ui.painter.draw_text(
                &sbuf,
                Rect::new(ix + tag_w, ry + 24.0, desc_w - 8.0, 15.0),
                font_small(style),
                TextAlign::Left,
                &t.text_3,
            );

            let delta_bytes = *delta_map.get(p.tag.as_str()).unwrap_or(&0);
            let delta_mb = delta_bytes as f64 / (1024.0 * 1024.0);
            let is_hot = delta_mb > 1.0;

            if wide {
                let sp_r = Rect::new(ix + tag_w + desc_w, ry + 11.0, 88.0, 24.0);
                let sp_col = if is_hot { t.amber } else { t.text_3 };
                if let Some(hist) = ui.plus.pool_history.get(&p.tag)
                    && hist.len() >= 2
                {
                    let lo = hist.iter().copied().fold(f32::INFINITY, f32::min);
                    let hi = hist.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                    let range = (hi - lo).max(lo * 0.015).max(0.05);
                    let n = hist.len() - 1;
                    let mut prev: Option<(f32, f32)> = None;
                    for (hi_idx, &v) in hist.iter().enumerate() {
                        let px = sp_r.x + (hi_idx as f32 / n as f32) * sp_r.w;
                        let py = sp_r.y + sp_r.h - 2.0 - ((v - lo) / range) * (sp_r.h - 4.0);
                        if let Some((x0, y0)) = prev {
                            ui.painter.draw_line(x0, y0, px, py, 1.4, &sp_col);
                        }
                        prev = Some((px, py));
                    }
                } else {
                    let my = sp_r.y + sp_r.h * 0.5;
                    ui.painter
                        .draw_line(sp_r.x, my, sp_r.x + sp_r.w, my, 1.2, &with_alpha(t.text_3, 0.45));
                }
            }

            let mb = p.total_used_bytes() as f64 / (1024.0 * 1024.0);
            sbuf.clear();
            let _ = write!(sbuf, "{mb:.1} MB");
            ui.painter.draw_text(
                &sbuf,
                Rect::new(used_x, ry, used_w, row_h),
                font_body_med(style),
                TextAlign::Right,
                &t.text_1,
            );

            if wide {
                sbuf.clear();
                let d_col = if is_hot { t.amber } else { t.text_2 };
                if delta_mb.abs() < 0.1 {
                    sbuf.push_str(tr("Steady", "基本不变"));
                } else if delta_mb > 0.0 {
                    let _ = write!(sbuf, "+{delta_mb:.1} MB");
                } else {
                    let _ = write!(sbuf, "−{:.1} MB", delta_mb.abs());
                }
                ui.painter.draw_text(
                    &sbuf,
                    Rect::new(used_x + used_w, ry, delta_w, row_h),
                    if is_hot { font_body_med(style) } else { font_body(style) },
                    TextAlign::Right,
                    &d_col,
                );
            }

            ry += row_h;
        }
    }

    y + table_card_h
}
