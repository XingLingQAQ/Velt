//! Redesigned Velt+ Kernel page (prototype `src/pages/Kernel.tsx`) adapted across
//! all three themes (Velt Paper, WinUI 3 / Fluent, Neutral) and wired to live ETW
//! diagnostics, loaded kernel driver audit, and kernel pool tag telemetry.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::time::Instant;

use velt_core::plus::{DriverLatencyEntry, KernelDriverInfo, PoolTagInfo, etw_diag_flags};
use velt_core::{SignatureStatus, format_unix_local_hms_into};
use velt_state::AppState;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

use crate::components::text_input::InputSlot;
use crate::painter::{FontStyle, Rect, TextAlign};
use crate::plus::state::{
    KERNEL_DPC_LIMIT_US, KERNEL_TIMELINE_SPAN, KernelDriverSort, KernelEventKind, KernelEventTime,
    KernelTimelineSample, PlusDriverFilter, PlusKernelTab,
};
use crate::theme::ThemeStyle;
use crate::{ActiveTab, TextInputSpec, UiAction, VeltUi};

#[inline]
fn is_zh() -> bool {
    !velt_core::i18n::choose("1", "").is_empty()
}

#[inline]
fn tr(en: &'static str, zh: &'static str) -> &'static str {
    velt_core::i18n::choose(zh, en)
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
    if unix_secs == 0 {
        buf.clear();
        buf.push_str("--:--:--");
    } else {
        format_unix_local_hms_into(buf, unix_secs);
    }
}

#[derive(Clone, Copy)]
enum BtnTone {
    Ghost,
    Soft,
    Solid,
}

fn button_width(ui: &VeltUi, label: &str) -> f32 {
    #[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
    if ui.theme.style() != ThemeStyle::Paper {
        return crate::themes::shared::kit::button_width(ui, label, None, true) + 4.0;
    }
    (ui.painter
        .measure_text_width(label, font_small(ui.theme.style()))
        + 20.0)
        .ceil()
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
    #[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
    if style != ThemeStyle::Paper {
        use crate::themes::shared::kit::{self, ButtonTone};
        let tone = match tone {
            BtnTone::Ghost => ButtonTone::Subtle,
            BtnTone::Soft => ButtonTone::Standard,
            BtnTone::Solid => ButtonTone::Accent,
        };
        kit::button(ui, r, label, None, tone, true, enabled, action);
        return;
    }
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
            } else {
                let c = if hov {
                    with_alpha(t.text_1, 0.88)
                } else {
                    t.text_1
                };
                (c, None, on_solid)
            }
        }
        BtnTone::Soft => {
            let bg = if hov { t.hover } else { t.control };
            (
                bg,
                Some(t.control_line),
                if enabled { t.text_1 } else { t.text_3 },
            )
        }
        BtnTone::Ghost => {
            let bg = if hov {
                t.hover
            } else {
                D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                }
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
    ui.painter
        .draw_text(label, r, font_small(style), TextAlign::Center, &fg);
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
    let samples = ui.plus.displayed_kernel_samples();
    if samples.len() < 3 || !samples.iter().any(|s| !s.top_dpc_driver.is_empty()) {
        if on {
            buf.push_str(tr("Waiting for the first samples", "正在等待第一批数据"));
        } else if !samples.is_empty() {
            buf.push_str(tr(
                "Trace paused · no DPC result yet",
                "追踪已暂停 · 尚无 DPC 结果",
            ));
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
    for s in samples {
        if s.top_dpc_us > KERNEL_DPC_LIMIT_US {
            over += 1;
        }
        if s.top_dpc_us >= peak_us {
            peak_us = s.top_dpc_us;
            peak_name = s.top_dpc_driver.as_str();
        }
    }
    let tail = if on {
        ""
    } else {
        tr(" (paused)", "（已暂停）")
    };
    let mut us_s = String::with_capacity(16);
    fmt_us(&mut us_s, peak_us);
    if over > 0 && !peak_name.is_empty() {
        if is_zh() {
            let _ = write!(buf, "{peak_name} 最久占住处理器 {us_s}，可能造成卡顿{tail}");
        } else {
            let _ = write!(
                buf,
                "{peak_name} held a core for up to {us_s}, which can cause stutter{tail}"
            );
        }
    } else if is_zh() {
        let _ = write!(buf, "DPC 峰值 {us_s}，未超过参考线{tail}");
    } else {
        let _ = write!(buf, "DPC peaked at {us_s}, below the reference line{tail}");
    }
}

pub(crate) fn draw_kernel(ui: &mut VeltUi, state: &AppState, area: Rect) {
    ui.plus.rendered_driver_file.clear();
    let t = ui.theme;
    let style = t.style();
    let allow_hover = !ui.any_overlay_open() && !ui.col_menu_open;
    let is_paper = style == ThemeStyle::Paper;
    let pad_x = if is_paper { 28.0 } else { 24.0 };
    let inner_w = (area.w - pad_x * 2.0).clamp(208.0, 1440.0);
    let inner_x = if is_paper {
        area.x + ((area.w - inner_w) * 0.5).floor()
    } else {
        area.x + pad_x
    };

    let mut verdict = String::with_capacity(128);
    build_verdict(ui, &mut verdict);
    let active_tab = ui.plus.kernel_tab;
    let tracing_controls = ui.plus.etw_running || !ui.plus.kernel_samples.is_empty();
    let empty_latency = active_tab == PlusKernelTab::Latency && !tracing_controls;
    if active_tab != PlusKernelTab::Latency {
        ui.plus.clear_kernel_event_hover();
        verdict = match active_tab {
            PlusKernelTab::Drivers => tr(
                "Inspect loaded drivers and their signatures",
                "查看已加载驱动及其签名",
            ),
            PlusKernelTab::Pools => tr(
                "Track memory held by kernel pool tags",
                "查看内核内存池标签的占用趋势",
            ),
            PlusKernelTab::Latency => unreachable!(),
        }
        .to_owned();
    }

    // ── Header + Verdict + Actions ────────────────────────────────────────
    let header_h = if is_paper { 67.0 } else { 76.0 };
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
    let tw = button_width(ui, toggle_lbl).max(84.0);
    let ew = button_width(ui, export_lbl).max(56.0);
    let rw = button_width(ui, reset_lbl).max(70.0);
    let show_toggle = tracing_controls || (!empty_latency && ui.plus.etw_busy);
    let show_extra = active_tab == PlusKernelTab::Latency
        && !ui.plus.kernel_samples.is_empty()
        && inner_w >= tw + ew + rw + 190.0;
    let actions_total_w = if show_extra {
        tw + ew + rw + 12.0
    } else if show_toggle {
        tw
    } else {
        0.0
    };

    let toggle_r = Rect::new(inner_x + inner_w - tw, btn_y, tw, btn_h);
    let export_r = Rect::new(toggle_r.x - 6.0 - ew, btn_y, ew, btn_h);
    let reset_r = Rect::new(export_r.x - 6.0 - rw, btn_y, rw, btn_h);

    if show_extra {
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
    }
    if show_toggle {
        draw_btn(
            ui,
            toggle_r,
            toggle_lbl,
            if ui.plus.etw_running {
                BtnTone::Soft
            } else {
                BtnTone::Solid
            },
            !ui.plus.etw_busy,
            allow_hover,
            UiAction::PlusToggleEtw,
        );
    }

    let title_w = inner_w - actions_total_w - 12.0;
    if is_paper {
        ui.painter.draw_text(
            if empty_latency {
                tr("Kernel", "内核")
            } else {
                &verdict
            },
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
            if empty_latency {
                tr(
                    "Driver latency, signatures and kernel memory",
                    "驱动延迟、签名与内核内存",
                )
            } else {
                &verdict
            },
            Rect::new(inner_x, area.y + 48.0, inner_w, 20.0),
            font_body(style),
            TextAlign::Left,
            &t.text_2,
        );
    }

    // ── KernelTabs: [延迟] [驱动 N] [内核内存] ─────────────────────────────
    let tabs_y = area.y + header_h + if is_paper { 10.0 } else { 4.0 };
    let tabs_h = 34.0;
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
    #[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
    if style != ThemeStyle::Paper {
        let labels = tab_defs.map(|(label, _)| (label, None));
        let index = tab_defs
            .iter()
            .position(|(_, tab)| *tab == active_tab)
            .unwrap_or(0);
        crate::themes::shared::kit::selector_tabs(ui, inner_x, tabs_y, &labels, index, |i| {
            UiAction::PlusSelectKernelTab(tab_defs[i].1)
        });
    }
    if is_paper {
        let mut tx = inner_x - 8.0;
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
                if selected {
                    font_body_med(style)
                } else {
                    font_body(style)
                },
                TextAlign::Center,
                if selected { &t.text_1 } else { &t.text_3 },
            );
            if selected {
                let ind_c = if style == ThemeStyle::Fluent {
                    t.accent
                } else {
                    t.text_1
                };
                ui.painter.fill_rounded_rect(
                    Rect::new(tr_r.x + 8.0, tr_r.y + tr_r.h - 2.5, tr_r.w - 16.0, 2.5),
                    1.25,
                    &ind_c,
                );
            }
            ui.push_hit(tr_r, UiAction::PlusSelectKernelTab(tab_val));
            tx += lw + 4.0;
        }
    }
    let line_y = (tabs_y + if is_paper { tabs_h } else { 40.0 }).round() + 0.5;
    ui.painter
        .draw_line(inner_x, line_y, inner_x + inner_w, line_y, 1.0, &t.border);

    // ── Scrollable Body ──────────────────────────────────────────────────
    let scroll_top = line_y + 12.0;
    let viewport = Rect::new(
        area.x,
        scroll_top,
        area.w,
        (area.y + area.h - 10.0 - scroll_top).max(60.0),
    );
    if active_tab == PlusKernelTab::Drivers {
        draw_drivers_tab(ui, inner_x, inner_w, viewport, allow_hover);
        return;
    }
    ui.list_scroll.viewport = viewport;
    let start_y = (viewport.y + 2.0 - ui.list_scroll.offset).round();
    let hit_start = ui.hit_regions.len();
    let dbl_start = ui.dbl_regions.len();
    let rclick_start = ui.rclick_regions.len();
    let clip = ui.painter.push_clip(viewport);

    let end_y = match active_tab {
        PlusKernelTab::Latency => {
            draw_latency_tab(ui, state, inner_x, start_y, inner_w, allow_hover)
        }
        PlusKernelTab::Drivers => unreachable!(),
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
    let paper = style == ThemeStyle::Paper;
    let gap = if paper { 16.0 } else { 12.0 };
    if ui.plus.kernel_samples.is_empty() && !ui.plus.etw_running {
        ui.plus.clear_kernel_event_hover();
        return draw_trace_empty(ui, x, y, w, allow_hover);
    }
    if let Some(err) = ui.plus.etw_error.clone() {
        let er = Rect::new(x, y, w, 34.0);
        ui.painter
            .fill_rounded_rect(er, 8.0, &with_alpha(t.danger, 0.10));
        ui.painter.draw_text(
            &err,
            Rect::new(x + 12.0, y, w - 24.0, 34.0),
            font_small(style),
            TextAlign::Left,
            &t.danger,
        );
        y += 44.0;
    }
    let samples = ui.plus.displayed_kernel_samples();
    let dpc = samples
        .iter()
        .filter(|s| !s.top_dpc_driver.is_empty())
        .max_by_key(|s| s.top_dpc_us);
    let isr = samples
        .iter()
        .filter(|s| !s.top_isr_driver.is_empty())
        .max_by_key(|s| s.top_isr_us);
    let over = samples
        .iter()
        .filter(|s| s.top_dpc_us > KERNEL_DPC_LIMIT_US)
        .count();
    let enough = samples.len() >= 3;
    let dpc_label = dpc
        .map(|s| s.top_dpc_driver.clone())
        .unwrap_or_else(|| "—".to_owned());
    let isr_label = isr
        .map(|s| s.top_isr_driver.clone())
        .unwrap_or_else(|| "—".to_owned());
    let dpc_val = enough.then(|| dpc.map(|s| s.top_dpc_us)).flatten();
    let isr_val = enough.then(|| isr.map(|s| s.top_isr_us)).flatten();
    let switch_val = samples
        .back()
        .filter(|s| enough && s.flags & etw_diag_flags::CSWITCH != 0)
        .map(|s| format!("{:.1}", s.cswitch_k_per_sec))
        .unwrap_or_else(|| "—".into());
    let val_and_unit = |v: Option<u64>| match v {
        Some(us) if us >= 1000 => (format!("{:.2}", us as f64 / 1000.0), "ms"),
        Some(us) => (us.to_string(), "µs"),
        None => ("—".into(), ""),
    };
    let stats = [
        (
            tr("Peak DPC · 60 s", "DPC 峰值 · 60 秒"),
            val_and_unit(dpc_val),
            dpc_label.as_str(),
            dpc_val.is_some_and(|us| us > KERNEL_DPC_LIMIT_US),
        ),
        (
            tr("Peak ISR · 60 s", "ISR 峰值 · 60 秒"),
            val_and_unit(isr_val),
            isr_label.as_str(),
            isr_val.is_some_and(|us| us > KERNEL_DPC_LIMIT_US),
        ),
        (
            tr("DPC over 500 µs", "DPC 超过 500 µs"),
            (
                if enough && dpc.is_some() {
                    over.to_string()
                } else {
                    "—".into()
                },
                "",
            ),
            tr("Collection windows", "超限采样窗口"),
            over > 0 && enough,
        ),
        (
            tr("Context switches", "上下文切换"),
            (switch_val, "k/s"),
            tr("Observed · latest window", "最新窗口 · 已采到"),
            false,
        ),
    ];
    let cols = if w >= 560.0 { 4 } else { 2 };
    let cw = (w - gap * (cols - 1) as f32) / cols as f32;
    let ch = if paper { 68.0 } else { 76.0 };
    let pad = if paper { 0.0 } else { 10.0 };
    for (i, (label, (v, unit), sub, warn)) in stats.iter().enumerate() {
        let r = Rect::new(
            x + (i % cols) as f32 * (cw + gap),
            y + (i / cols) as f32 * (ch + gap),
            cw,
            ch,
        );
        draw_box_bg(ui, r);
        let xx = r.x + pad;
        let yy = r.y + pad;
        let ww = r.w - 2.0 * pad;
        ui.painter.draw_text(
            label,
            Rect::new(xx, yy, ww, 16.0),
            font_small(style),
            TextAlign::Left,
            &t.text_2,
        );
        let kpi = if style == ThemeStyle::Fluent {
            FontStyle::FluentSection
        } else {
            FontStyle::KpiValue
        };
        let vw = ui.painter.measure_text_width(v, kpi);
        let fg = if *warn {
            t.amber
        } else if v == "—" {
            t.text_3
        } else {
            t.text_1
        };
        ui.painter.draw_text(
            v,
            Rect::new(xx, yy + 17.0, (vw + 4.0).min(ww), 28.0),
            kpi,
            TextAlign::Left,
            &fg,
        );
        if v != "—" && !unit.is_empty() && vw + 8.0 < ww {
            ui.painter.draw_text(
                unit,
                Rect::new(xx + vw + 6.0, yy + 24.0, ww - vw - 6.0, 16.0),
                font_small(style),
                TextAlign::Left,
                &t.text_3,
            );
        }
        ui.painter.draw_text(
            if !enough {
                tr("Collecting…", "采集中…")
            } else {
                sub
            },
            Rect::new(xx, yy + 45.0, ww, 16.0),
            font_small(style),
            TextAlign::Left,
            &t.text_3,
        );
    }
    y += 4.0 / cols as f32 * (ch + gap);
    let two_col = w >= 860.0;
    let side = if two_col {
        (w * 0.30).clamp(272.0, 336.0)
    } else {
        w
    };
    let left = if two_col { w - side - gap } else { w };
    let chart_end = draw_timeline_box(ui, x, y, left, allow_hover);
    if two_col {
        let tab_end = draw_latency_table_box(ui, state, x, chart_end + gap, left, allow_hover);
        let log_end = draw_live_events_box(ui, x + left + gap, y, side, allow_hover, true);
        tab_end.max(log_end)
    } else {
        let log_end = draw_live_events_box(ui, x, chart_end + gap, w, allow_hover, false);
        draw_latency_table_box(ui, state, x, log_end + gap, w, allow_hover)
    }
}

fn draw_trace_empty(ui: &mut VeltUi, x: f32, y: f32, w: f32, allow_hover: bool) -> f32 {
    let t = ui.theme;
    let style = t.style();
    let width = w.min(460.0);
    let start = x + (w - width) * 0.5;
    let top = y + ((ui.list_scroll.viewport.h - 258.0) * 0.35).clamp(8.0, 58.0);
    let error = ui.plus.etw_error.clone();
    let busy = ui.plus.etw_busy;
    let title = if busy {
        tr("Starting kernel trace…", "正在启动内核追踪…")
    } else if error.is_some() {
        tr("Couldn’t start the trace", "无法开始追踪")
    } else {
        tr("Find the driver behind the stutter", "找出拖慢电脑的驱动")
    };
    draw_box_bg(ui, Rect::new(start, top, width, 228.0));
    let mid = start + width * 0.5;
    let dot_y = top + 43.0;
    ui.painter.fill_rounded_rect(
        Rect::new(mid - 22.0, dot_y - 20.0, 44.0, 40.0),
        9.0,
        &t.subtle,
    );
    for (i, h) in [9.0, 18.0, 12.0, 24.0].into_iter().enumerate() {
        ui.painter.fill_rounded_rect(
            Rect::new(mid - 13.0 + i as f32 * 7.5, dot_y + 12.0 - h, 4.0, h),
            1.5,
            &t.text_2,
        );
    }
    ui.painter.draw_text(
        title,
        Rect::new(start + 12.0, top + 73.0, width - 24.0, 32.0),
        FontStyle::Headline,
        TextAlign::Center,
        &t.text_1,
    );
    let body = if error.is_some() {
        tr(
            "Check permissions or the Velt service, then retry.",
            "检查权限或 Velt 服务后重试。",
        )
    } else {
        tr(
            "Record how long drivers occupy the CPU.",
            "记录驱动占用处理器的时间。",
        )
    };
    ui.painter.draw_text(
        body,
        Rect::new(start + 16.0, top + 110.0, width - 32.0, 23.0),
        font_body(style),
        TextAlign::Center,
        &t.text_2,
    );
    let info = error.as_deref().unwrap_or(tr(
        "The chart fills as samples arrive over the next minute.",
        "采样将实时出现，约一分钟填满图表。",
    ));
    ui.painter.draw_text(
        info,
        Rect::new(start + 16.0, top + 135.0, width - 32.0, 23.0),
        font_small(style),
        TextAlign::Center,
        if error.is_some() {
            &t.danger
        } else {
            &t.text_3
        },
    );
    let label = if busy {
        tr("Starting…", "正在启动…")
    } else if error.is_some() {
        tr("Retry", "重试")
    } else {
        tr("Start trace", "开始追踪")
    };
    let bw = (button_width(ui, label) + 14.0).max(96.0);
    draw_btn(
        ui,
        Rect::new(mid - bw * 0.5, top + 175.0, bw, 32.0),
        label,
        BtnTone::Solid,
        !busy,
        allow_hover,
        UiAction::PlusToggleEtw,
    );
    top + 228.0
}

// Use a monotonic clock for chart positions and wall time only for labels.
fn timeline_interval(end: Instant, window_ms: u64, anchor: Instant) -> Option<(f32, f32)> {
    let span = KERNEL_TIMELINE_SPAN.as_secs_f32();
    let age = anchor.saturating_duration_since(end).as_secs_f32();
    if age >= span || window_ms == 0 {
        return None;
    }
    let end = 1.0 - age / span;
    Some(((end - window_ms as f32 / (span * 1_000.0)).max(0.0), end))
}

fn draw_timeline_box(ui: &mut VeltUi, x: f32, y: f32, w: f32, allow_hover: bool) -> f32 {
    let t = ui.theme;
    let style = t.style();
    let pad = if style == ThemeStyle::Paper {
        0.0
    } else {
        12.0
    };
    let chart_h = if ui.height < 850.0 { 112.0 } else { 152.0 };
    let pin = ui.plus.pinned_kernel_sample().map(|s| s.id);
    let focus = ui.plus.kernel_focus_driver.clone();
    let samples = ui.plus.displayed_kernel_samples();
    let anchor = samples.back().map(|s| s.end).unwrap_or_else(Instant::now);
    let bars: Vec<_> = samples
        .iter()
        .filter_map(|s| {
            let (start, end) = timeline_interval(s.end, s.window_ms, anchor)?;
            let focused_peak = focus.as_deref().and_then(|name| {
                s.drivers
                    .iter()
                    .filter(|d| d.driver_name.eq_ignore_ascii_case(name))
                    .map(|d| d.dpc_max_us)
                    .max()
            });
            Some((
                s.id,
                start,
                end,
                s.unix_secs,
                s.top_dpc_us,
                s.top_dpc_driver.clone(),
                focused_peak,
            ))
        })
        .collect();
    let total_h = pad * 2.0 + 55.0 + chart_h + 22.0;
    draw_box_bg(ui, Rect::new(x, y, w, total_h));
    let ix = x + pad;
    let iw = w - 2.0 * pad;
    let hy = y + pad;
    let back = tr("Resume live", "回到实时");
    let bw = button_width(ui, back);
    ui.painter.draw_text(
        tr("DPC latency · 60 s", "DPC 延迟 · 近 60 秒"),
        Rect::new(
            ix,
            hy,
            iw - if pin.is_some() { bw + 8.0 } else { 0.0 },
            24.0,
        ),
        font_section(style),
        TextAlign::Left,
        &t.text_1,
    );
    if pin.is_some() {
        draw_btn(
            ui,
            Rect::new(ix + iw - bw, hy, bw, 24.0),
            back,
            BtnTone::Soft,
            true,
            allow_hover,
            UiAction::PlusPinKernelSample(None),
        );
    }
    let axis = 56.0;
    let chart = Rect::new(ix + axis, hy + 55.0, iw - axis, chart_h);
    let base = chart.y + chart.h;
    let peak = bars.iter().map(|s| s.4).max().unwrap_or(0) as f32;
    let top = if peak <= 625.0 {
        625.0
    } else {
        let need = peak * 1.08;
        let power = 10_f32.powf(need.log10().floor());
        [1.0, 2.0, 5.0, 10.0]
            .into_iter()
            .map(|s| s * power)
            .find(|&v| v >= need)
            .unwrap_or(10.0 * power)
    };
    let py = |us: f32| base - chart_h * (us / top).clamp(0.0, 1.0);
    ui.painter
        .fill_rounded_rect(chart, 4.0, &with_alpha(t.text_1, 0.035));
    let mut ticks: Vec<f32> = vec![0.0, KERNEL_DPC_LIMIT_US as f32];
    for v in [250.0, top * 0.5, top] {
        if ticks.iter().all(|&a| (a - v).abs() * chart_h / top > 16.0) {
            ticks.push(v);
        }
    }
    let mut label = String::new();
    for tick in ticks {
        let at = py(tick);
        let is_limit = tick == KERNEL_DPC_LIMIT_US as f32;
        let c = if is_limit { t.amber } else { t.text_3 };
        if is_limit {
            draw_dashed_hline(ui, chart.x, chart.x + chart.w, at, &with_alpha(c, 0.72));
        } else if at < base || top < 3000.0 {
            ui.painter
                .draw_line(chart.x, at, chart.x + chart.w, at, 1.0, &t.border);
        }
        if tick == 0.0 && top > 3000.0 {
            continue;
        }
        fmt_us(&mut label, tick as u64);
        ui.painter.draw_text(
            &label,
            Rect::new(ix, at - 8.0, axis - 6.0, 16.0),
            font_small(style),
            TextAlign::Right,
            &c,
        );
    }
    let hovered = if allow_hover && chart.contains(ui.hover_pos.0, ui.hover_pos.1) {
        let at = (ui.hover_pos.0 - chart.x) / chart.w;
        bars.iter().rposition(|s| (s.1..=s.2).contains(&at))
    } else {
        None
    };
    let pinned = bars.iter().position(|s| Some(s.0) == pin);
    for (i, (id, a, b, _, us, driver, focused)) in bars.iter().enumerate() {
        let px = chart.x + a * chart.w;
        let pw = (b - a) * chart.w;
        let selected = Some(i) == pinned;
        if selected || Some(i) == hovered {
            let shade = with_alpha(t.text_1, if selected { 0.15 } else { 0.07 });
            ui.painter
                .fill_rect(Rect::new(px, chart.y, pw, chart_h), &shade);
        }
        let by = py(*us as f32).min(base - 2.0);
        let pad = (pw * 0.13).min(1.5);
        let bw = (pw - pad * 2.0).max(0.5);
        if !driver.is_empty() {
            let c = if *us > KERNEL_DPC_LIMIT_US {
                t.amber
            } else if selected {
                t.text_1
            } else {
                with_alpha(t.text_1, if focus.is_some() { 0.16 } else { 0.38 })
            };
            ui.painter
                .fill_rounded_rect(Rect::new(px + pad, by, bw, base - by), 2.0, &c);
            if let Some(us) = focused.filter(|&n| n > 0) {
                let fy = py(us as f32);
                ui.painter.fill_rounded_rect(
                    Rect::new(px + pad, fy, bw, base - fy),
                    2.0,
                    &t.text_1,
                );
            }
        }
        if selected {
            ui.painter
                .fill_circle(px + pw * 0.5, by.max(chart.y + 3.0), 3.0, &t.text_1);
        }
        ui.push_hit(
            Rect::new(px, chart.y, pw, chart_h),
            UiAction::PlusPinKernelSample(Some(*id)),
        );
    }
    let sub_y = hy + 26.0;
    let sub_w = iw * if focus.is_some() { 0.59 } else { 1.0 };
    if let Some(i) = pinned.or(hovered) {
        let s = &bars[i];
        let mut value = String::new();
        fmt_hms_from_unix(&mut label, s.3);
        if s.5.is_empty() {
            value.push('—');
        } else {
            fmt_us(&mut value, s.4);
        }
        let _ = write!(label, "  ·  {value}");
        if !s.5.is_empty() {
            let _ = write!(label, "  ·  {}", s.5);
        }
        let c = if pin.is_some() { t.text_1 } else { t.text_2 };
        ui.painter.draw_text(
            &label,
            Rect::new(ix, sub_y, sub_w, 20.0),
            font_small(style),
            TextAlign::Left,
            &c,
        );
    } else if !ui.plus.kernel_has_inspected && focus.is_none() && !bars.is_empty() {
        ui.painter.draw_text(
            tr(
                "Select a bar to inspect its samples",
                "点一根柱子，查看那一刻",
            ),
            Rect::new(ix, sub_y, iw, 20.0),
            font_small(style),
            TextAlign::Left,
            &t.text_3,
        );
    }
    if let Some(name) = focus {
        let chip = Rect::new(ix + iw * 0.60, sub_y, iw * 0.40, 20.0);
        ui.painter.fill_rounded_rect(chip, 5.0, &t.control);
        ui.painter.draw_text(
            &name,
            Rect::new(chip.x + 6.0, chip.y, chip.w - 26.0, chip.h),
            font_small(style),
            TextAlign::Left,
            &t.text_1,
        );
        ui.painter.draw_text(
            "×",
            Rect::new(chip.x + chip.w - 20.0, chip.y, 20.0, chip.h),
            font_body(style),
            TextAlign::Center,
            &t.text_2,
        );
        ui.push_hit(chip, UiAction::PlusFocusKernelDriver(None));
    }
    if bars.iter().all(|s| s.5.is_empty()) {
        let msg = if ui.plus.etw_running {
            tr("Waiting for DPC samples", "等待 DPC 采样")
        } else {
            tr("No DPC samples", "暂无 DPC 采样")
        };
        ui.painter.draw_text(
            msg,
            Rect::new(chart.x, chart.y + chart_h * 0.45, chart.w, 22.0),
            font_small(style),
            TextAlign::Center,
            &t.text_2,
        );
    }
    for (p, msg, align) in [
        (0.0, tr("60 s ago", "60 秒前"), TextAlign::Left),
        (0.5, "−30 s", TextAlign::Center),
        (
            1.0,
            if pin.is_some() || !ui.plus.etw_running {
                tr("Last sample", "末次采样")
            } else {
                tr("Now", "现在")
            },
            TextAlign::Right,
        ),
    ] {
        let px = chart.x + (chart.w - 80.0) * p;
        ui.painter.draw_text(
            msg,
            Rect::new(px, base + 5.0, 80.0, 16.0),
            font_small(style),
            align,
            &t.text_3,
        );
    }
    y + total_h
}

// The snapshot has a bounded driver list. Counts below are observed rates,
// not an assertion that an omitted driver had no activity.
fn summarize_drivers<'a>(
    samples: impl Iterator<Item = &'a KernelTimelineSample>,
) -> (Vec<DriverLatencyEntry>, f64) {
    let mut rows: HashMap<(&str, u64), DriverLatencyEntry> = HashMap::new();
    let mut ms = 0u64;
    for sample in samples {
        ms = ms.saturating_add(sample.window_ms);
        for d in &sample.drivers {
            // ETW normally resolves addresses to names; keep unknown routines distinct.
            let key = (
                d.driver_name.as_str(),
                if d.driver_name.starts_with('<') {
                    d.routine_address
                } else {
                    0
                },
            );
            rows.entry(key)
                .and_modify(|r| {
                    r.dpc_max_us = r.dpc_max_us.max(d.dpc_max_us);
                    r.isr_max_us = r.isr_max_us.max(d.isr_max_us);
                    r.dpc_count = r.dpc_count.saturating_add(d.dpc_count);
                    r.isr_count = r.isr_count.saturating_add(d.isr_count);
                    r.dpc_total_us = r.dpc_total_us.saturating_add(d.dpc_total_us);
                    r.isr_total_us = r.isr_total_us.saturating_add(d.isr_total_us);
                })
                .or_insert_with(|| d.clone());
        }
    }
    let mut rows: Vec<_> = rows.into_values().collect();
    rows.sort_unstable_by(|a, b| {
        b.dpc_max_us
            .cmp(&a.dpc_max_us)
            .then_with(|| b.isr_max_us.cmp(&a.isr_max_us))
            .then_with(|| a.driver_name.cmp(&b.driver_name))
            .then_with(|| a.routine_address.cmp(&b.routine_address))
    });
    (rows, ms as f64 / 1000.0)
}

fn draw_latency_group(
    ui: &mut VeltUi,
    right: f32,
    y: f32,
    tabs: &[&str; 2],
    by_proc: bool,
    hover: bool,
) -> f32 {
    #[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
    if ui.theme.style() != ThemeStyle::Paper {
        use crate::themes::shared::kit;
        let w = kit::segmented_width(ui, tabs);
        kit::segmented(ui, right - w, y, tabs, usize::from(by_proc), |i| {
            UiAction::PlusSetKernelLatencyGroup(i != 0)
        });
        return w;
    }
    let widths = tabs.map(|s| ui.painter.measure_text_width(s, FontStyle::Small) + 20.0);
    let w = widths[0] + widths[1] + 4.0;
    let mut x = right - w;
    for (i, label) in tabs.iter().enumerate() {
        draw_btn(
            ui,
            Rect::new(x, y + 1.0, widths[i], 28.0),
            label,
            if (i != 0) == by_proc {
                BtnTone::Soft
            } else {
                BtnTone::Ghost
            },
            true,
            hover,
            UiAction::PlusSetKernelLatencyGroup(i != 0),
        );
        x += widths[i] + 4.0;
    }
    w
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
    let pad = if style == ThemeStyle::Paper {
        0.0
    } else {
        12.0
    };
    let ix = x + pad;
    let iw = w - 2.0 * pad;
    let by_proc = ui.plus.kernel_latency_by_process;
    let pinned = ui.plus.pinned_kernel_sample();
    let is_pinned = pinned.is_some();
    let samples = ui.plus.displayed_kernel_samples();
    let (mut drivers, seconds) = if by_proc {
        (Vec::new(), 0.0)
    } else if is_pinned {
        summarize_drivers(pinned.into_iter())
    } else {
        summarize_drivers(samples.iter())
    };
    drivers.truncate(12);
    let mut processes = if by_proc {
        pinned
            .or(samples.back())
            .map(|s| s.processes.clone())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    processes.sort_unstable_by_key(|p| {
        (
            std::cmp::Reverse(p.context_switches),
            std::cmp::Reverse(p.hard_faults),
            p.pid,
        )
    });
    processes.truncate(12);
    let active_flags = pinned.or(samples.back()).map_or(0, |s| s.flags);
    let proc_seconds = pinned
        .or(samples.back())
        .map_or(1.0, |s| s.window_ms as f64 / 1000.0);
    let focus = ui.plus.kernel_focus_driver.clone();
    let row_count = if by_proc {
        processes.len()
    } else {
        drivers.len()
    };
    let row_h = 35.0;
    let rows_h = (row_count as f32 * row_h).max(48.0);
    let total_h = 2.0 * pad + 61.0 + rows_h;
    draw_box_bg(ui, Rect::new(x, y, w, total_h));
    let top = y + pad;
    let tabs = [tr("Drivers", "驱动"), tr("Processes", "进程")];
    let seg_w = draw_latency_group(ui, ix + iw, top, &tabs, by_proc, allow_hover);
    let title = if by_proc {
        if is_pinned {
            tr("Processes · selected window", "进程 · 所选时段")
        } else {
            tr("Processes · latest window", "进程 · 最新时段")
        }
    } else if is_pinned {
        tr("Drivers · selected window", "驱动 · 所选时段")
    } else {
        tr("Driver peaks · 60 s", "驱动峰值 · 近 60 秒")
    };
    ui.painter.draw_text(
        title,
        Rect::new(ix, top + 2.0, (iw - seg_w - 8.0).max(0.0), 28.0),
        font_section(style),
        TextAlign::Left,
        &t.text_1,
    );
    let ty = top + 34.0;
    let rows_y = top + 61.0;
    let ly = rows_y - 1.0;
    ui.painter.draw_line(ix, ly, ix + iw, ly, 1.0, &t.border);
    if row_count == 0 {
        ui.painter.draw_text(
            tr("No samples for this period", "此时段没有采样"),
            Rect::new(ix, rows_y + 6.0, iw, 32.0),
            font_small(style),
            TextAlign::Center,
            &t.text_3,
        );
        return y + total_h;
    }
    let font = font_small(style);
    let mut buf = String::new();
    if by_proc {
        let narrow = iw < 330.0;
        let mut defs = vec![(
            0,
            tr("Switch / s", "切换 / 秒"),
            etw_diag_flags::CSWITCH,
            78.0,
        )];
        defs.push((
            1,
            tr("Faults / s", "缺页 / 秒"),
            etw_diag_flags::HARD_FAULTS,
            if narrow { 67.0 } else { 74.0 },
        ));
        if iw >= 400.0 {
            defs.extend([
                (2, tr("File ops", "文件操作"), etw_diag_flags::FILE_IO, 66.0),
                (
                    3,
                    tr("Net bytes", "网络流量"),
                    etw_diag_flags::NETWORK,
                    68.0,
                ),
                (
                    4,
                    tr("Registry ops", "注册表操作"),
                    etw_diag_flags::REGISTRY,
                    78.0,
                ),
            ]);
        }
        defs.retain(|d| active_flags & d.2 != 0);
        let mut at = ix + iw - defs.iter().map(|d| d.3).sum::<f32>();
        let name_w = at - ix;
        ui.painter.draw_text(
            tr("Process", "进程"),
            Rect::new(ix, ty, name_w, 24.0),
            font,
            TextAlign::Left,
            &t.text_3,
        );
        for &(_, title, _, cw) in &defs {
            ui.painter.draw_text(
                title,
                Rect::new(at, ty, cw, 24.0),
                font,
                TextAlign::Right,
                &t.text_3,
            );
            at += cw;
        }
        for (i, p) in processes.iter().enumerate() {
            let ry = rows_y + i as f32 * row_h;
            let rr = Rect::new(ix, ry, iw, row_h);
            let live = (!is_pinned)
                .then(|| {
                    state
                        .latest
                        .as_ref()
                        .and_then(|s| s.processes.iter().find(|r| r.pid == p.pid))
                })
                .flatten();
            if live.is_some() && allow_hover && rr.contains(ui.hover_pos.0, ui.hover_pos.1) {
                ui.painter.fill_rounded_rect(rr, 6.0, &t.hover);
            }
            let pid = format!("PID {}", p.pid);
            let name = live.map_or(pid.as_str(), |p| p.name.as_str());
            ui.painter.draw_text(
                name,
                Rect::new(ix, ry, name_w - 5.0, row_h),
                font_body(style),
                TextAlign::Left,
                &t.text_1,
            );
            let mut at = ix + name_w;
            for &(which, _, _, cw) in &defs {
                buf.clear();
                match which {
                    0 | 1 => {
                        let n = if which == 0 {
                            p.context_switches
                        } else {
                            p.hard_faults
                        };
                        let _ = write!(buf, "{:.0}", n as f64 / proc_seconds);
                    }
                    2 => {
                        let _ = write!(buf, "{}", p.file_ops);
                    }
                    3 => fmt_size_bytes(&mut buf, p.net_bytes),
                    _ => {
                        let _ = write!(buf, "{}", p.registry_ops);
                    }
                }
                ui.painter.draw_text(
                    &buf,
                    Rect::new(at, ry, cw, row_h),
                    FontStyle::SmallMono,
                    TextAlign::Right,
                    &t.text_2,
                );
                at += cw;
            }
            if live.is_some() {
                ui.push_hit(rr, UiAction::PlusJumpToProcess(p.pid));
            }
        }
    } else {
        let show_rate = iw >= 420.0;
        let show_meter = iw >= 490.0;
        let metric_w = if iw >= 360.0 { 85.0 } else { 62.0 };
        let rate_w = if show_rate { 86.0 } else { 0.0 };
        let meter_w = if show_meter { 86.0 } else { 0.0 };
        let name_w = iw - 2.0 * metric_w - rate_w - meter_w;
        let meter_x = ix + name_w;
        let dpc_x = meter_x + meter_w;
        let isr_x = dpc_x + metric_w;
        let rate_x = isr_x + metric_w;
        for (title, bx, cw, align) in [
            (tr("Driver", "驱动"), ix, name_w, TextAlign::Left),
            ("DPC / 500 µs", meter_x, meter_w, TextAlign::Left),
            ("DPC", dpc_x, metric_w, TextAlign::Right),
            ("ISR", isr_x, metric_w, TextAlign::Right),
            (
                tr("Observed / s", "采到 / 秒"),
                rate_x,
                rate_w,
                TextAlign::Right,
            ),
        ] {
            if cw > 0.0 {
                ui.painter
                    .draw_text(title, Rect::new(bx, ty, cw, 24.0), font, align, &t.text_3);
            }
        }
        for (i, d) in drivers.iter().enumerate() {
            let ry = rows_y + i as f32 * row_h;
            let rr = Rect::new(ix, ry, iw, row_h);
            if focus
                .as_deref()
                .is_some_and(|f| f.eq_ignore_ascii_case(&d.driver_name))
            {
                ui.painter.fill_rounded_rect(rr, 6.0, &t.subtle);
            } else if allow_hover && rr.contains(ui.hover_pos.0, ui.hover_pos.1) {
                ui.painter.fill_rounded_rect(rr, 6.0, &t.hover);
            }
            ui.painter.draw_text(
                &d.driver_name,
                Rect::new(ix, ry, name_w - 8.0, row_h),
                font_body_med(style),
                TextAlign::Left,
                &t.text_1,
            );
            let over = d.dpc_max_us > KERNEL_DPC_LIMIT_US;
            if show_meter && d.dpc_count > 0 {
                let mr = Rect::new(meter_x, ry + row_h * 0.5 - 2.0, meter_w - 12.0, 4.0);
                ui.painter.fill_rounded_rect(mr, 2.0, &t.subtle);
                let fill = (d.dpc_max_us as f32 / KERNEL_DPC_LIMIT_US as f32).min(1.0);
                let c = if over {
                    t.amber
                } else {
                    with_alpha(t.text_1, 0.55)
                };
                if fill > 0.0 {
                    ui.painter
                        .fill_rounded_rect(Rect::new(mr.x, mr.y, mr.w * fill, mr.h), 2.0, &c);
                }
            }
            for (count, us, bx, c) in [
                (
                    d.dpc_count,
                    d.dpc_max_us,
                    dpc_x,
                    if over { t.amber } else { t.text_1 },
                ),
                (
                    d.isr_count,
                    d.isr_max_us,
                    isr_x,
                    if d.isr_max_us > KERNEL_DPC_LIMIT_US {
                        t.amber
                    } else {
                        t.text_2
                    },
                ),
            ] {
                if count == 0 {
                    buf.clear();
                    buf.push('—');
                } else {
                    fmt_us(&mut buf, us);
                }
                ui.painter.draw_text(
                    &buf,
                    Rect::new(bx, ry, metric_w, row_h),
                    FontStyle::SmallMono,
                    TextAlign::Right,
                    &c,
                );
            }
            if show_rate && seconds > 0.0 {
                buf.clear();
                let _ = write!(
                    buf,
                    "{:.0}",
                    d.dpc_count.saturating_add(d.isr_count) as f64 / seconds
                );
                ui.painter.draw_text(
                    &buf,
                    Rect::new(rate_x, ry, rate_w, row_h),
                    FontStyle::SmallMono,
                    TextAlign::Right,
                    &t.text_2,
                );
            }
            ui.push_hit(
                rr,
                UiAction::PlusFocusKernelDriver(Some(d.driver_name.clone())),
            );
        }
    }
    y + total_h
}

fn draw_live_events_box(
    ui: &mut VeltUi,
    x: f32,
    y: f32,
    w: f32,
    allow_hover: bool,
    side_by_side: bool,
) -> f32 {
    let t = ui.theme;
    let style = t.style();
    let pad = if style == ThemeStyle::Paper {
        0.0
    } else {
        12.0
    };
    let ix = x + pad;
    let iw = w - pad * 2.0;
    let defs = [
        (etw_diag_flags::DPC, "DPC"),
        (etw_diag_flags::INTERRUPT, "ISR"),
        (etw_diag_flags::CSWITCH, tr("Switches", "切换")),
        (etw_diag_flags::HARD_FAULTS, tr("Faults", "硬缺页")),
        (etw_diag_flags::PROCESS, tr("Lifecycle", "进退")),
        (etw_diag_flags::FILE_IO, tr("File I/O", "文件 I/O")),
        (etw_diag_flags::REGISTRY, tr("Registry", "注册表")),
        (etw_diag_flags::NETWORK, tr("Network", "网络")),
        (etw_diag_flags::PROFILE, tr("Profile", "采样")),
    ];
    let show_capture_types = !ui.plus.etw_running && !ui.plus.etw_busy;
    let mut chips = Vec::new();
    let mut cx = ix;
    let mut cy = y + pad + 52.0;
    if show_capture_types {
        for (flag, label) in defs {
            let cw = ui.painter.measure_text_width(label, font_small(style)) + 16.0;
            if cx > ix && cx + cw > ix + iw {
                cx = ix;
                cy += 28.0;
            }
            chips.push((flag, label, Rect::new(cx, cy, cw, 24.0)));
            cx += cw + 4.0;
        }
        cy += 30.0;
    }
    let list_y = if show_capture_types {
        cy
    } else {
        y + pad + 51.0
    };
    let limit = if ui.plus.kernel_events_expanded {
        200
    } else if side_by_side {
        12
    } else {
        5
    };
    let row_h = 42.0;
    let event_area =
        |count: usize| Rect::new(ix, list_y, iw, (count.min(limit) as f32 * row_h).max(58.0));
    let list_r = event_area(ui.plus.kernel_events().0.len());
    let hovered = allow_hover
        && list_r.contains(ui.hover_pos.0, ui.hover_pos.1)
        && ui
            .list_scroll
            .viewport
            .contains(ui.hover_pos.0, ui.hover_pos.1);
    ui.plus.set_kernel_events_hovered(hovered);
    ui.plus.kernel_events_rect = Some(event_area(ui.plus.kernel_events().0.len()));
    let (events, held) = ui.plus.kernel_events();
    let count = events.len();
    let can_expand = count > if side_by_side { 12 } else { 5 };
    let end = list_y
        + (count.min(limit) as f32 * row_h).max(58.0)
        + pad
        + if can_expand { 32.0 } else { 0.0 };
    // Draw the immutable event snapshot first; actions are registered after we release its borrow.
    let panel = Rect::new(x, y, w, end - y);
    if style != ThemeStyle::Paper {
        ui.painter
            .fill_rounded_rect(panel, card_radius(style), &t.card);
        ui.painter
            .stroke_rounded_rect(panel, card_radius(style), 1.0, &t.card_line);
    }
    ui.painter.draw_text(
        tr("Live events", "实时事件"),
        Rect::new(ix, y + pad, iw, 22.0),
        font_section(style),
        TextAlign::Left,
        &t.text_1,
    );
    let sub = if let Some(n) = held {
        Cow::Owned(if is_zh() {
            format!("已停住 · 新增 {n} 条")
        } else {
            format!("Held · {n} new")
        })
    } else if show_capture_types {
        Cow::Borrowed(tr("Sources for next trace", "下次追踪采集类型"))
    } else {
        Cow::Borrowed(tr(
            "Peaks, hard faults and process changes",
            "延迟尖峰、硬缺页和进程进退",
        ))
    };
    ui.painter.draw_text(
        &sub,
        Rect::new(ix, y + pad + 24.0, iw, 18.0),
        font_small(style),
        TextAlign::Left,
        &t.text_2,
    );
    for (flag, label, r) in chips.iter().copied() {
        let on = ui.plus.etw_flags & flag != 0;
        if on || (allow_hover && r.contains(ui.hover_pos.0, ui.hover_pos.1)) {
            ui.painter
                .fill_rounded_rect(r, 5.0, if on { &t.control } else { &t.hover });
        }
        ui.painter.draw_text(
            label,
            r,
            font_small(style),
            TextAlign::Center,
            if on { &t.text_1 } else { &t.text_3 },
        );
    }
    let first = ((ui.list_scroll.viewport.y - list_y) / row_h)
        .floor()
        .max(0.0) as usize;
    let last = ((ui.list_scroll.viewport.y + ui.list_scroll.viewport.h - list_y) / row_h)
        .ceil()
        .max(0.0) as usize;
    let mut time = String::new();
    let mut detail = String::new();
    for (i, event) in events.iter().take(limit).enumerate().take(last).skip(first) {
        let ry = list_y + i as f32 * row_h;
        let sep = ry.round() + 0.5;
        ui.painter.draw_line(ix, sep, ix + iw, sep, 1.0, &t.border);
        time.clear();
        match event.time {
            KernelEventTime::WindowEnd(s) => fmt_hms_from_unix(&mut time, s),
            KernelEventTime::SinceTraceStart(t) => {
                let millis = t.max(0) / 10_000;
                let _ = write!(
                    time,
                    "+{:02}:{:02}.{:03}",
                    millis / 60_000,
                    millis / 1_000 % 60,
                    millis % 1_000
                );
            }
        }
        let time_w = ui.painter.measure_text_width(&time, FontStyle::SmallMono) + 4.0;
        detail.clear();
        let hot = match event.kind {
            KernelEventKind::Dpc(us) | KernelEventKind::Isr(us) => {
                let mut value = String::new();
                fmt_us(&mut value, us);
                let kind = if matches!(event.kind, KernelEventKind::Dpc(_)) {
                    "DPC"
                } else {
                    "ISR"
                };
                let _ = write!(detail, "{kind} {} · {value}", tr("peak", "峰值"));
                true
            }
            KernelEventKind::Process { pid, start } => {
                let label = if start {
                    tr("Started", "启动")
                } else {
                    tr("Exited", "退出")
                };
                let _ = write!(detail, "{label} · PID {pid}");
                false
            }
            KernelEventKind::HardFaults(count) => {
                let _ = write!(detail, "{} · {count}", tr("Hard faults", "硬缺页"));
                true
            }
        };
        ui.painter.draw_text(
            &event.subject,
            Rect::new(ix, ry + 4.0, iw - time_w - 8.0, 18.0),
            font_body_med(style),
            TextAlign::Left,
            if hot { &t.amber } else { &t.text_1 },
        );
        ui.painter.draw_text(
            &time,
            Rect::new(ix + iw - time_w, ry + 4.0, time_w, 18.0),
            FontStyle::SmallMono,
            TextAlign::Right,
            &t.text_3,
        );
        ui.painter.draw_text(
            &detail,
            Rect::new(ix, ry + 22.0, iw, 16.0),
            font_small(style),
            TextAlign::Left,
            &t.text_2,
        );
    }
    if count == 0 {
        ui.painter.draw_text(
            tr("No events to report", "暂无需要报告的事件"),
            Rect::new(ix, list_y + 12.0, iw, 28.0),
            font_small(style),
            TextAlign::Left,
            &t.text_3,
        );
    }
    for (flag, _, r) in chips {
        ui.push_hit(r, UiAction::PlusToggleEtwFlag(flag));
    }
    if can_expand {
        let label = if ui.plus.kernel_events_expanded {
            tr("Show fewer", "收起事件").to_owned()
        } else if is_zh() {
            format!("查看全部 {count} 条")
        } else {
            format!("Show all {count}")
        };
        let bw = button_width(ui, &label);
        draw_btn(
            ui,
            Rect::new(ix, end - pad - 28.0, bw, 26.0),
            &label,
            BtnTone::Soft,
            true,
            allow_hover,
            UiAction::PlusToggleKernelEvents,
        );
    }
    end
}

// ─────────────────────────────────────────────────────────────────────────────

// Tab 2: Drivers (Filter + Search + List + Right Detail Panel with Risk & Copy)
// ─────────────────────────────────────────────────────────────────────────────

fn driver_bucket(d: &KernelDriverInfo) -> u8 {
    if driver_is_risk(d) {
        0
    } else if driver_is_microsoft(d) {
        2
    } else {
        1
    }
}

fn draw_drivers_tab(ui: &mut VeltUi, x: f32, w: f32, viewport: Rect, allow_hover: bool) {
    let t = ui.theme;
    let style = t.style();
    let paper = style == ThemeStyle::Paper;
    let gap = if paper { 20.0 } else { 12.0 };
    let pad = if paper { 0.0 } else { 12.0 };
    let full_clip = ui.painter.push_clip(viewport);
    let full_hits = (
        ui.hit_regions.len(),
        ui.dbl_regions.len(),
        ui.rclick_regions.len(),
    );
    let mut y = viewport.y + 2.0;
    if let Some(err) = ui.plus.audit_error.clone() {
        ui.painter
            .fill_rounded_rect(Rect::new(x, y, w, 32.0), 6.0, &with_alpha(t.danger, 0.10));
        ui.painter.draw_text(
            &err,
            Rect::new(x + 8.0, y, w - 16.0, 32.0),
            font_small(style),
            TextAlign::Left,
            &t.danger,
        );
        y += 38.0;
    }
    let flt = ui.plus.driver_filter;
    let q = ui.plus.driver_search.trim().to_lowercase();
    let mut counts = [0usize; 3];
    for d in &ui.plus.drivers {
        counts[usize::from(driver_bucket(d))] += 1;
    }
    let mut drivers: Vec<_> = ui
        .plus
        .drivers
        .iter()
        .filter(|d| {
            let keep = match flt {
                PlusDriverFilter::All => true,
                PlusDriverFilter::Unsigned => driver_bucket(d) == 0,
                PlusDriverFilter::ThirdParty => driver_bucket(d) == 1,
                PlusDriverFilter::Microsoft => driver_bucket(d) == 2,
            };
            keep && (q.is_empty()
                || d.name.to_lowercase().contains(&q)
                || d.path.to_lowercase().contains(&q)
                || d.signer
                    .as_deref()
                    .is_some_and(|s| s.to_lowercase().contains(&q)))
        })
        .map(|d| (d.name.to_lowercase(), d.clone()))
        .collect();
    let sort = ui.plus.kernel_driver_sort;
    drivers.sort_unstable_by(|(an, a), (bn, b)| {
        let grouped = if sort == KernelDriverSort::Priority {
            driver_bucket(a).cmp(&driver_bucket(b))
        } else {
            std::cmp::Ordering::Equal
        };
        grouped
            .then_with(|| {
                if sort == KernelDriverSort::NameDescending {
                    bn.cmp(an)
                } else {
                    an.cmp(bn)
                }
            })
            .then_with(|| a.path.cmp(&b.path))
    });
    let selected_index = ui
        .plus
        .kernel_selected_driver
        .as_deref()
        .and_then(|n| drivers.iter().position(|(_, d)| d.name == n))
        .or_else(|| (!drivers.is_empty()).then_some(0));
    let selected = selected_index.map(|i| &drivers[i].1);
    let selected_name = selected.map(|d| d.name.clone());
    if ui.plus.kernel_selected_driver != selected_name {
        ui.plus.kernel_selected_driver = selected_name;
        ui.plus.kernel_driver_reveal_selection = true;
        ui.plus.reset_kernel_driver_detail_scroll();
    }
    let wide = w >= 760.0;
    let narrow_detail = !wide && ui.plus.kernel_driver_detail_open && selected.is_some();
    let was_wide = ui.plus.kernel_driver_detail_scroll.viewport.w > 0.0;
    if narrow_detail {
        if was_wide {
            ui.plus.kernel_driver_list_offset = ui.list_scroll.offset;
        }
        let bh = 30.0;
        let back = tr("‹ Back to drivers", "‹ 返回驱动列表");
        let bw = button_width(ui, back);
        draw_btn(
            ui,
            Rect::new(x, y, bw, bh),
            back,
            BtnTone::Soft,
            true,
            allow_hover,
            UiAction::PlusCloseKernelDriver,
        );
        let detail_top = y + bh + 8.0;
        let vr = Rect::new(
            x,
            detail_top,
            w + 8.0,
            (viewport.y + viewport.h - detail_top).max(0.0),
        );
        ui.plus.reset_kernel_driver_detail_scroll();
        ui.list_scroll.viewport = vr;
        let height = driver_detail_height(ui, selected.unwrap(), w);
        ui.list_scroll.content_h = height;
        if ui.plus.kernel_driver_reveal_selection || was_wide {
            ui.list_scroll.reset();
            ui.plus.kernel_driver_reveal_selection = false;
        }
        ui.clamp_list_scroll(vr.h, height);
        let start = detail_top - ui.list_scroll.offset;
        let hits = (
            ui.hit_regions.len(),
            ui.dbl_regions.len(),
            ui.rclick_regions.len(),
        );
        let clip = ui.painter.push_clip(vr);
        draw_driver_detail_box(ui, selected.unwrap(), x, start, w, allow_hover);
        drop(clip);
        ui.clip_regions_since(hits.0, hits.1, hits.2, vr);
        drop(full_clip);
        ui.clip_regions_since(full_hits.0, full_hits.1, full_hits.2, viewport);
        return;
    }
    let filter_data = [
        (
            tr("All", "全部"),
            ui.plus.drivers.len(),
            PlusDriverFilter::All,
        ),
        (
            tr("At risk", "有风险"),
            counts[0],
            PlusDriverFilter::Unsigned,
        ),
        (
            tr("Third-party", "第三方"),
            counts[1],
            PlusDriverFilter::ThirdParty,
        ),
        ("Microsoft", counts[2], PlusDriverFilter::Microsoft),
    ];
    let labels = filter_data.map(|(n, count, _)| format!("{n} {count}"));
    let base_widths = labels.each_ref().map(|s| button_width(ui, s));
    let filters_w = base_widths.iter().sum::<f32>() + 12.0;
    let inline = w >= filters_w + 248.0;
    let tool_h = if inline { 32.0 } else { 68.0 };
    let filter_w = if inline { filters_w } else { w };
    let shrink = (filter_w / filters_w).min(1.0);
    let mut bx = x;
    for (i, label) in labels.iter().enumerate() {
        let cw = base_widths[i] * shrink;
        let active = filter_data[i].2 == flt;
        draw_btn(
            ui,
            Rect::new(bx, y, cw, 32.0),
            label,
            if active {
                BtnTone::Soft
            } else {
                BtnTone::Ghost
            },
            true,
            allow_hover,
            UiAction::PlusSelectDriverFilter(filter_data[i].2),
        );
        bx += cw + 4.0 * shrink;
    }
    let toolbar_y = if inline { y } else { y + 36.0 };
    let refresh = tr("Refresh", "刷新");
    let refresh_w = button_width(ui, refresh);
    let ref_r = Rect::new(x + w - refresh_w, toolbar_y, refresh_w, 32.0);
    draw_btn(
        ui,
        ref_r,
        if ui.plus.audit_loading {
            "…"
        } else {
            refresh
        },
        BtnTone::Soft,
        !ui.plus.audit_loading,
        allow_hover,
        UiAction::PlusRefreshAudit,
    );
    let search_w = if inline {
        (w - filters_w - refresh_w - 18.0).min(260.0)
    } else {
        w - refresh_w - 8.0
    };
    let search = Rect::new(ref_r.x - 8.0 - search_w, toolbar_y, search_w, 32.0);
    let value = std::mem::take(&mut ui.plus.driver_search);
    let active = ui.is_input_focused(crate::FocusedInput::PlusDriverSearch);
    ui.draw_text_input(TextInputSpec {
        rect: search,
        input: InputSlot::PlusDriverSearch,
        text: &value,
        placeholder: tr("Search drivers", "搜索驱动"),
        font: font_small(style),
        radius: 6.0,
        bg: t.control,
        border: if active { t.focus } else { t.control_line },
        pad_left: 28.0,
        pad_right: 8.0,
        focused: active,
        alpha: 1.0,
        focus_action: Some(UiAction::PlusFocusDriverSearch),
        clear_action: (!value.is_empty()).then_some((
            UiAction::PlusClearDriverSearch,
            crate::components::widgets::CloseBtnStyle::Ghost,
            allow_hover,
        )),
    });
    ui.plus.driver_search = value;
    let mx = search.x + 13.0;
    let my = search.y + 14.0;
    ui.painter.stroke_circle(mx, my, 4.0, 1.3, &t.text_3);
    ui.painter
        .draw_line(mx + 3.0, my + 3.0, mx + 7.0, my + 7.0, 1.3, &t.text_3);
    y += tool_h + 12.0;

    let detail_w = if wide && selected.is_some() {
        (w * 0.37).clamp(310.0, 400.0)
    } else {
        0.0
    };
    let list_w = if detail_w > 0.0 {
        w - detail_w - gap
    } else {
        w
    };
    let avail_h = (viewport.y + viewport.h - y).max(1.0);
    let panel = Rect::new(x, y, list_w, avail_h);
    draw_box_bg(ui, panel);
    let left = x + pad;
    let iw = list_w - 2.0 * pad - 8.0;
    let status_w = if iw >= 390.0 { 108.0 } else { 78.0 };
    let size_w = if iw >= 270.0 { 66.0 } else { 0.0 };
    let name_w = iw - status_w - size_w - 4.0;
    let mut heading = tr("Driver", "驱动").to_owned();
    if sort == KernelDriverSort::Name {
        heading.push_str(" ↑");
    } else if sort == KernelDriverSort::NameDescending {
        heading.push_str(" ↓");
    }
    let count = if is_zh() {
        format!("{} 项", drivers.len())
    } else {
        format!("{} results", drivers.len())
    };
    let title_r = Rect::new(left, y + 3.0, name_w, 30.0);
    if allow_hover && title_r.contains(ui.hover_pos.0, ui.hover_pos.1) {
        ui.painter.fill_rounded_rect(title_r, 4.0, &t.hover);
    }
    ui.painter.draw_text(
        &heading,
        title_r,
        font_body_med(style),
        TextAlign::Left,
        &t.text_1,
    );
    ui.push_hit(title_r, UiAction::PlusSortKernelDrivers);
    ui.painter.draw_text(
        &count,
        Rect::new(left + name_w, y + 3.0, status_w + size_w + 4.0, 30.0),
        font_small(style),
        TextAlign::Right,
        &t.text_3,
    );
    let row_top = y + 36.0;
    ui.painter
        .draw_line(left, row_top, left + iw, row_top, 1.0, &t.border);
    let list = Rect::new(
        x,
        row_top + 1.0,
        list_w + if wide && detail_w > 0.0 { 0.0 } else { 6.0 },
        (avail_h - 37.0).max(0.0),
    );
    let rh = 40.0;
    ui.list_scroll.viewport = list;
    ui.list_scroll.content_h = drivers.len() as f32 * rh;
    if ui.plus.kernel_driver_reveal_selection {
        if let Some(i) = selected_index {
            let top = i as f32 * rh;
            if top < ui.list_scroll.offset || top + rh > ui.list_scroll.offset + list.h {
                ui.list_scroll.offset = (top + rh - list.h).max(0.0).min(top);
                ui.list_scroll.target = ui.list_scroll.offset;
            }
        }
        ui.plus.kernel_driver_reveal_selection = false;
    }
    ui.clamp_list_scroll(list.h, ui.list_scroll.content_h);
    let hits = (
        ui.hit_regions.len(),
        ui.dbl_regions.len(),
        ui.rclick_regions.len(),
    );
    let clip = ui.painter.push_clip(list);
    if drivers.is_empty() {
        let msg = if ui.plus.audit_loading {
            tr("Reading loaded drivers…", "正在读取已加载的驱动…")
        } else {
            tr("No matching drivers", "没有匹配的驱动")
        };
        ui.painter.draw_text(
            msg,
            Rect::new(left, list.y + 18.0, iw, 28.0),
            font_body(style),
            TextAlign::Center,
            &t.text_3,
        );
    } else {
        let first = (ui.list_scroll.offset / rh).floor() as usize;
        let last = ((ui.list_scroll.offset + list.h) / rh).ceil() as usize;
        let mut buf = String::new();
        for (i, (_, d)) in drivers.iter().enumerate().take(last).skip(first) {
            let ry = list.y + i as f32 * rh - ui.list_scroll.offset;
            let rr = Rect::new(left - 4.0, ry, iw + 8.0, rh);
            let is_sel = selected_index == Some(i) && (wide || ui.plus.kernel_driver_detail_open);
            if is_sel
                || (allow_hover
                    && list.contains(ui.hover_pos.0, ui.hover_pos.1)
                    && rr.contains(ui.hover_pos.0, ui.hover_pos.1))
            {
                ui.painter
                    .fill_rounded_rect(rr, 6.0, if is_sel { &t.subtle } else { &t.hover });
            }
            if is_sel {
                ui.painter.fill_rounded_rect(
                    Rect::new(left - 2.0, ry + 9.0, 2.0, rh - 18.0),
                    1.0,
                    &t.focus,
                );
            }
            ui.painter.draw_text(
                &d.name,
                Rect::new(left + 5.0, ry, name_w - 12.0, rh),
                font_body_med(style),
                TextAlign::Left,
                &t.text_1,
            );
            let (signature, color) = if let Some((label, _, _)) = driver_risk_copy(d) {
                (label, t.danger)
            } else if driver_is_microsoft(d) {
                ("Microsoft", t.text_3)
            } else if d.signature_status == Some(SignatureStatus::Verified) {
                (tr("Third-party", "第三方"), t.text_2)
            } else {
                (tr("Unknown", "未知"), t.text_3)
            };
            ui.painter.draw_text(
                signature,
                Rect::new(left + name_w, ry, status_w, rh),
                font_small(style),
                TextAlign::Right,
                &color,
            );
            if size_w > 0.0 {
                fmt_size_bytes(&mut buf, d.image_size as u64);
                ui.painter.draw_text(
                    &buf,
                    Rect::new(left + iw - size_w, ry, size_w, rh),
                    FontStyle::SmallMono,
                    TextAlign::Right,
                    &t.text_3,
                );
            }
            ui.push_hit(rr, UiAction::PlusSelectKernelDriver(d.name.clone()));
        }
    }
    drop(clip);
    ui.clip_regions_since(hits.0, hits.1, hits.2, list);
    if let Some(d) = selected.filter(|_| detail_w > 0.0) {
        let detail_x = x + list_w + gap;
        let vr = Rect::new(detail_x, y, detail_w + 6.0, avail_h);
        let height = driver_detail_height(ui, d, detail_w);
        let scroll = &mut ui.plus.kernel_driver_detail_scroll;
        scroll.viewport = vr;
        scroll.content_h = height;
        scroll.clamp(avail_h, height);
        let start = y - scroll.offset;
        let hits = (
            ui.hit_regions.len(),
            ui.dbl_regions.len(),
            ui.rclick_regions.len(),
        );
        let clip = ui.painter.push_clip(vr);
        draw_driver_detail_box(ui, d, detail_x, start, detail_w, allow_hover);
        drop(clip);
        ui.clip_regions_since(hits.0, hits.1, hits.2, vr);
        ui.plus.kernel_driver_detail_scroll.thumb = Rect::default();
        ui.plus
            .kernel_driver_detail_scroll
            .draw_scrollbar(&ui.painter, t, ui.hover_pos);
    } else {
        ui.plus.reset_kernel_driver_detail_scroll();
    }
    drop(full_clip);
    ui.clip_regions_since(full_hits.0, full_hits.1, full_hits.2, viewport);
}

// Driver descriptions are a few short sentences. Use the same measured lines
// for layout and paint so a longer translation or font scale extends the card.
fn wrap_copy(ui: &VeltUi, text: &str, width: f32, font: FontStyle) -> Vec<String> {
    let mut lines = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let rest = &text[start..];
        if ui.painter.measure_text_width(rest, font) <= width {
            lines.push(rest.to_owned());
            break;
        }
        let mut fit = rest.chars().next().unwrap().len_utf8();
        let mut space = None;
        for (i, c) in rest.char_indices().skip(1) {
            if ui.painter.measure_text_width(&rest[..i], font) > width {
                break;
            }
            fit = i;
            if c.is_whitespace() {
                space = Some(i);
            }
        }
        let cut = space.unwrap_or(fit);
        lines.push(rest[..cut].to_owned());
        start += rest[..cut].len() + (rest[cut..].len() - rest[cut..].trim_start().len());
    }
    lines
}

struct DriverDetailLayout {
    risk: Option<(&'static str, Vec<String>, Vec<String>)>,
    line_h: f32,
    risk_h: f32,
    in_etw: bool,
    height: f32,
}

fn driver_detail_layout(ui: &VeltUi, d: &KernelDriverInfo, w: f32) -> DriverDetailLayout {
    let style = ui.theme.style();
    let pad = if style == ThemeStyle::Paper {
        0.0
    } else {
        14.0
    };
    let line_h = (15.0 * ui.painter.font_scale()).ceil();
    let details_w = w - 2.0 * pad - 20.0;
    let risk = driver_risk_copy(d).map(|(label, why, todo)| {
        (
            label,
            wrap_copy(ui, why, details_w, font_small(style)),
            wrap_copy(ui, todo, details_w, font_small(style)),
        )
    });
    let risk_h = risk.as_ref().map_or(0.0, |(_, why, todo)| {
        42.0 + line_h * (why.len() + todo.len()) as f32
    });
    let in_etw = ui
        .plus
        .kernel_samples
        .iter()
        .any(|s| s.drivers.iter().any(|r| r.driver_name == d.name));
    let height = 2.0 * pad + 54.0 + risk_h + if in_etw { 36.0 } else { 0.0 } + 6.0 * 48.0;
    DriverDetailLayout {
        risk,
        line_h,
        risk_h,
        in_etw,
        height,
    }
}

fn driver_detail_height(ui: &VeltUi, d: &KernelDriverInfo, w: f32) -> f32 {
    driver_detail_layout(ui, d, w).height
}

fn draw_driver_detail_box(
    ui: &mut VeltUi,
    d: &KernelDriverInfo,
    x: f32,
    y: f32,
    w: f32,
    allow_hover: bool,
) {
    let t = ui.theme;
    let style = t.style();
    let pad = if style == ThemeStyle::Paper {
        0.0
    } else {
        14.0
    };
    let ix = x + pad;
    let iw = w - 2.0 * pad;
    let layout = driver_detail_layout(ui, d, w);
    draw_box_bg(ui, Rect::new(x, y, w, layout.height));
    let mut cy = y + pad;
    let font = font_small(style);
    ui.painter.draw_text(
        &d.name,
        Rect::new(ix, cy, iw, 26.0),
        FontStyle::Headline,
        TextAlign::Left,
        &t.text_1,
    );
    ui.painter.draw_text(
        tr("Loaded kernel module", "已加载的内核模块"),
        Rect::new(ix, cy + 30.0, iw, 18.0),
        font,
        TextAlign::Left,
        &t.text_2,
    );
    cy += 54.0;
    if let Some((tag, why, todo)) = layout.risk {
        let area = Rect::new(ix, cy, iw, layout.risk_h - 8.0);
        ui.painter
            .fill_rounded_rect(area, 7.0, &with_alpha(t.danger, 0.09));
        ui.painter.draw_text(
            tag,
            Rect::new(ix + 10.0, cy + 7.0, iw - 20.0, 20.0),
            font_body_med(style),
            TextAlign::Left,
            &t.danger,
        );
        let mut ty = cy + 28.0;
        for (lines, color) in [(why, &t.text_1), (todo, &t.text_2)] {
            for line in lines {
                ui.painter.draw_text(
                    &line,
                    Rect::new(ix + 10.0, ty, iw - 20.0, layout.line_h),
                    font,
                    TextAlign::Left,
                    color,
                );
                ty += layout.line_h;
            }
            ty += 3.0;
        }
        cy += layout.risk_h;
    }
    if layout.in_etw {
        let label = tr("See latency", "查看延迟");
        let bw = button_width(ui, label);
        draw_btn(
            ui,
            Rect::new(ix, cy, bw, 28.0),
            label,
            BtnTone::Soft,
            true,
            allow_hover,
            UiAction::PlusFocusKernelDriver(Some(d.name.clone())),
        );
        cy += 36.0;
    }
    let signature = match d.signature_status {
        Some(SignatureStatus::Verified) if driver_is_microsoft(d) => {
            tr("Microsoft signed", "Microsoft 签名")
        }
        Some(SignatureStatus::Verified) => tr("Verified signature", "已验证签名"),
        Some(SignatureStatus::Unsigned) => tr("Unsigned", "未签名"),
        Some(SignatureStatus::Invalid(_)) => tr("Invalid signature", "签名无效"),
        Some(SignatureStatus::Unknown) | None => tr("Unknown", "未知"),
    };
    let mut sz = String::new();
    fmt_size_bytes(&mut sz, d.image_size as u64);
    let address = if d.image_base == 0 {
        "—".to_owned()
    } else {
        format!("0x{:016X}", d.image_base)
    };
    let order = format!("#{}  ·  {sz}", d.load_order_index);
    ui.plus.rendered_driver_file.clone_from(&d.path);
    let (digest, digest_ready) = if d.path.is_empty() {
        ("—", false)
    } else {
        match ui.plus.driver_file_digests.get(&d.path) {
            Some(Ok(value)) => (value.as_str(), true),
            Some(Err(message)) => (message.as_str(), false),
            None => (tr("Calculating…", "计算中…"), false),
        }
    };
    let digest = digest.to_owned();
    let values = [
        (tr("Signature", "签名状态"), signature, false, false),
        (
            tr("Signer", "签名者"),
            d.signer.as_deref().unwrap_or("—"),
            false,
            false,
        ),
        (
            tr("File", "文件位置"),
            if d.path.is_empty() { "—" } else { &d.path },
            !d.path.is_empty(),
            true,
        ),
        (
            tr("File SHA-256", "文件 SHA-256"),
            digest.as_str(),
            digest_ready,
            digest_ready,
        ),
        (
            tr("Load address", "加载地址"),
            address.as_str(),
            d.image_base != 0,
            true,
        ),
        (
            tr("Load order · size", "加载顺序 · 大小"),
            order.as_str(),
            false,
            false,
        ),
    ];
    for (index, (title, value, copy, mono)) in values.into_iter().enumerate() {
        ui.painter.draw_line(ix, cy, ix + iw, cy, 1.0, &t.border);
        let copy_label = tr("Copy", "复制");
        let bw = if copy {
            button_width(ui, copy_label)
        } else {
            0.0
        };
        ui.painter.draw_text(
            title,
            Rect::new(ix, cy + 4.0, iw - bw, 17.0),
            font,
            TextAlign::Left,
            &t.text_3,
        );
        ui.painter.draw_text(
            &if copy && (index == 2 || index == 3) {
                middle_ellipsis(ui, value, FontStyle::SmallMono, iw - bw - 8.0)
            } else {
                std::borrow::Cow::Borrowed(value)
            },
            Rect::new(ix, cy + 22.0, iw - bw - 4.0, 20.0),
            if mono {
                FontStyle::SmallMono
            } else {
                font_body(style)
            },
            TextAlign::Left,
            &if index == 3 && !digest_ready {
                t.text_2
            } else {
                t.text_1
            },
        );
        if copy {
            draw_btn(
                ui,
                Rect::new(ix + iw - bw, cy + 11.0, bw, 27.0),
                copy_label,
                BtnTone::Ghost,
                true,
                allow_hover,
                UiAction::PlusCopyKernelText(value.to_owned()),
            );
        }
        cy += 48.0;
    }
}

fn middle_ellipsis<'a>(
    ui: &VeltUi,
    text: &'a str,
    font: FontStyle,
    width: f32,
) -> std::borrow::Cow<'a, str> {
    use std::borrow::Cow;
    if ui.painter.measure_text_width(text, font) <= width {
        return Cow::Borrowed(text);
    }
    let offsets: Vec<_> = text
        .char_indices()
        .map(|(i, _)| i)
        .chain(std::iter::once(text.len()))
        .collect();
    let count = offsets.len() - 1;
    let mut low = 0;
    let mut high = count;
    let shorten = |keep| {
        let head = keep / 2;
        let tail = keep - head;
        format!(
            "{}…{}",
            &text[..offsets[head]],
            &text[offsets[count - tail]..]
        )
    };
    while high - low > 1 {
        let mid = (low + high) / 2;
        if ui.painter.measure_text_width(&shorten(mid), font) <= width {
            low = mid;
        } else {
            high = mid;
        }
    }
    Cow::Owned(shorten(low))
}

// ─────────────────────────────────────────────────────────────────────────────

// Tab 3: Kernel Memory / Pools (Stacked Distribution Bar + Sparkline Table)
// ─────────────────────────────────────────────────────────────────────────────

fn pool_purpose(tag: &str) -> &'static str {
    match tag {
        "Ntff" => tr("NTFS file records", "NTFS 文件记录"),
        "File" => tr("File objects", "文件对象"),
        "MmSt" => tr("Memory section metadata", "内存映射区元数据"),
        _ => tr("Unknown purpose", "未知用途"),
    }
}

fn draw_pool_trend(
    ui: &VeltUi,
    r: Rect,
    history: Option<&super::state::PoolHistory>,
    growing: bool,
    detailed: bool,
) {
    let t = ui.theme;
    let f = font_small(t.style());
    let message = if let Some(h) = history.filter(|h| h.recent.len() >= 2) {
        let low = h.recent.iter().min().copied().unwrap();
        let high = h.recent.iter().max().copied().unwrap();
        let range = high - low;
        if range >= 104_858 {
            let c = if growing { t.amber } else { t.text_2 };
            let count = (h.recent.len() - 1) as f32;
            let points = h.recent.iter().enumerate().map(|(i, &bytes)| {
                (
                    r.x + r.w * i as f32 / count,
                    r.y + r.h - 3.0 - (r.h - 6.0) * (bytes - low) as f32 / range as f32,
                )
            });
            if detailed {
                ui.painter.fill_rounded_rect(r, 5.0, &t.subtle);
            }
            let mut previous = None;
            for (x, y) in points {
                if let Some((px, py)) = previous {
                    ui.painter.draw_line(px, py, x, y, 1.5, &c);
                }
                previous = Some((x, y));
            }
            return;
        }
        tr("Steady", "基本不变")
    } else {
        tr("Collecting…", "采集中…")
    };
    ui.painter.draw_text(
        message,
        r,
        f,
        if detailed {
            TextAlign::Center
        } else {
            TextAlign::Left
        },
        &t.text_3,
    );
}

fn draw_pools_tab(ui: &mut VeltUi, x: f32, mut y: f32, w: f32, allow_hover: bool) -> f32 {
    let t = ui.theme;
    let style = t.style();
    let paper = style == ThemeStyle::Paper;
    let pad = if paper { 0.0 } else { 12.0 };
    let gap = if paper { 16.0 } else { 12.0 };
    let ix = x + pad;
    let iw = w - 2.0 * pad;
    let font = font_small(style);
    if let Some(err) = ui.plus.audit_error.clone() {
        ui.painter
            .fill_rounded_rect(Rect::new(x, y, w, 32.0), 6.0, &with_alpha(t.danger, 0.10));
        ui.painter.draw_text(
            &err,
            Rect::new(x + 10.0, y, w - 20.0, 32.0),
            font,
            TextAlign::Left,
            &t.danger,
        );
        y += 40.0;
    }
    let pools: Vec<PoolTagInfo> = ui.plus.pool_tags.iter().take(48).cloned().collect();
    let histories = ui.plus.pool_history.clone();
    let growing = |tag: &str| histories.get(tag).and_then(|h| h.growing()) == Some(true);
    let total_count = pools.len();
    let np_bytes: u64 = pools
        .iter()
        .map(|p| p.non_paged_used_bytes)
        .fold(0, u64::saturating_add);
    let p_bytes: u64 = pools
        .iter()
        .map(|p| p.paged_used_bytes)
        .fold(0, u64::saturating_add);
    let bytes = np_bytes.saturating_add(p_bytes);
    let head = if pools.is_empty() {
        tr("Pool usage", "内核池占用").to_owned()
    } else if is_zh() {
        format!(
            "占用最多的 {total_count} 个标签 · {:.1} MB",
            bytes as f64 / 1048576.0
        )
    } else {
        format!(
            "Top {total_count} tags · {:.1} MB",
            bytes as f64 / 1048576.0
        )
    };
    let mut legend: Vec<_> = pools
        .iter()
        .filter(|p| p.total_used_bytes() > 0)
        .take(6)
        .map(|p| (p.tag.as_str(), p.total_used_bytes(), growing(&p.tag)))
        .collect();
    let used = legend.iter().map(|p| p.1).fold(0, u64::saturating_add);
    if bytes > used {
        legend.push((tr("Other", "其他"), bytes - used, false));
    }
    let mut lx = ix;
    let mut line = 0;
    let legend: Vec<_> = legend
        .into_iter()
        .enumerate()
        .map(|(i, (name, n, hot))| {
            let color = if hot {
                t.amber
            } else {
                with_alpha(t.text_1, [0.85, 0.63, 0.47, 0.37, 0.29, 0.21, 0.13][i])
            };
            let label = format!("{name}  {:.1} MB", n as f64 / 1048576.0);
            let cw = ui.painter.measure_text_width(&label, font) + 27.0;
            if lx + cw > ix + iw && lx > ix {
                lx = ix;
                line += 1;
            }
            let x = lx;
            lx += cw;
            (label, n, color, x, line, cw)
        })
        .collect();
    let overview_h = 2.0 * pad
        + if bytes > 0 {
            81.0 + 19.0 * (line + 1) as f32
        } else {
            56.0
        };
    draw_box_bg(ui, Rect::new(x, y, w, overview_h));
    let top = y + pad;
    let refresh = tr("Refresh", "刷新");
    let rw = button_width(ui, refresh);
    draw_btn(
        ui,
        Rect::new(ix + iw - rw, top, rw, 27.0),
        if ui.plus.audit_loading {
            "…"
        } else {
            refresh
        },
        BtnTone::Soft,
        !ui.plus.audit_loading,
        allow_hover,
        UiAction::PlusRefreshAudit,
    );
    ui.painter.draw_text(
        &head,
        Rect::new(ix, top, iw - rw - 8.0, 27.0),
        font_section(style),
        TextAlign::Left,
        &t.text_1,
    );
    let usage = if pools.is_empty() {
        "—".to_owned()
    } else {
        format!(
            "{} {:.1} MB  ·  {} {:.1} MB",
            tr("Nonpaged", "非分页"),
            np_bytes as f64 / 1048576.0,
            tr("Paged", "分页"),
            p_bytes as f64 / 1048576.0
        )
    };
    ui.painter.draw_text(
        &usage,
        Rect::new(ix, top + 29.0, iw, 18.0),
        font,
        TextAlign::Left,
        &t.text_2,
    );
    if bytes > 0 {
        let bar = Rect::new(ix, top + 52.0, iw, 18.0);
        ui.painter.fill_rounded_rect(bar, 4.0, &t.subtle);
        let clip = ui.painter.push_clip(bar);
        let mut left = ix;
        for (_, n, color, ..) in &legend {
            let width = (*n as f64 / bytes as f64 * iw as f64) as f32;
            if width > 0.0 {
                ui.painter.fill_rect(
                    Rect::new(left, bar.y, width - (width * 0.1).min(1.0), bar.h),
                    color,
                );
            }
            left += width;
        }
        drop(clip);
        for (label, _, color, lx, line, cw) in legend {
            let ly = top + 77.0 + 19.0 * line as f32;
            ui.painter
                .fill_rounded_rect(Rect::new(lx, ly + 5.0, 8.0, 8.0), 2.0, &color);
            ui.painter.draw_text(
                &label,
                Rect::new(lx + 12.0, ly, cw - 14.0, 18.0),
                font,
                TextAlign::Left,
                &t.text_2,
            );
        }
    }
    y += overview_h + gap;
    let only = ui.plus.pool_growing_only;
    let rows: Vec<_> = pools.iter().filter(|p| !only || growing(&p.tag)).collect();
    let expanded = ui.plus.kernel_open_pool.clone();
    let can_expand = rows.iter().any(|p| expanded.as_deref() == Some(&p.tag));
    let detail_h = if iw < 430.0 { 180.0 } else { 132.0 };
    let base_h = 43.0;
    let rows_h = (rows.len() as f32 * base_h).max(66.0) + if can_expand { detail_h } else { 0.0 };
    let panel_h = 2.0 * pad + 64.0 + rows_h;
    draw_box_bg(ui, Rect::new(x, y, w, panel_h));
    let top = y + pad;
    let label = tr("Growing only", "只看持续增长");
    let cw = ui.painter.measure_text_width(label, font) + 27.0;
    ui.painter.draw_text(
        tr("Pool tags", "内存池标签"),
        Rect::new(ix, top, iw - cw - 8.0, 26.0),
        font_section(style),
        TextAlign::Left,
        &t.text_1,
    );
    let cbr = Rect::new(ix + iw - cw, top, cw, 26.0);
    let check = Rect::new(cbr.x, cbr.y + 5.0, 16.0, 16.0);
    #[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
    if style != ThemeStyle::Paper {
        crate::themes::shared::kit::checkbox(ui, check, only);
    }
    if paper {
        if only {
            ui.painter.fill_rounded_rect(check, 4.0, &t.text_1);
            ui.painter
                .draw_text("✓", check, font, TextAlign::Center, &on_ink(ui));
        } else {
            ui.painter.stroke_rounded_rect(check, 4.0, 1.0, &t.text_3);
        }
    }
    ui.painter.draw_text(
        label,
        Rect::new(cbr.x + 22.0, cbr.y, cw - 22.0, 26.0),
        font,
        TextAlign::Left,
        &t.text_2,
    );
    ui.push_hit(cbr, UiAction::PlusTogglePoolGrowingOnly);
    let show_trend = iw >= 420.0;
    let show_delta = iw >= 560.0;
    let tw = 60.0;
    let mw = 81.0;
    let sw = if show_trend { 96.0 } else { 0.0 };
    let delta_label = tr("Since first seen", "自首次采样");
    let dw = if show_delta {
        (ui.painter.measure_text_width(delta_label, font) + 18.0).max(104.0)
    } else {
        0.0
    };
    let twx = ix + iw - mw - sw - dw;
    let usage_x = twx + sw;
    let delta_x = usage_x + mw;
    for (label, at, width, align) in [
        (tr("Tag", "标签"), ix, tw, TextAlign::Left),
        (
            tr("Purpose", "用途"),
            ix + tw,
            twx - ix - tw,
            TextAlign::Left,
        ),
        (tr("Trend", "近期趋势"), twx, sw, TextAlign::Left),
        (tr("Used", "占用"), usage_x, mw, TextAlign::Right),
        (delta_label, delta_x, dw, TextAlign::Right),
    ] {
        if width > 0.0 {
            ui.painter.draw_text(
                label,
                Rect::new(at, top + 34.0, width, 25.0),
                font,
                align,
                &t.text_3,
            );
        }
    }
    ui.painter
        .draw_line(ix, top + 61.0, ix + iw, top + 61.0, 1.0, &t.border);
    let mut ry = top + 64.0;
    let screen_bottom = ui.list_scroll.viewport.y + ui.list_scroll.viewport.h;
    let screen_top = ui.list_scroll.viewport.y;
    if rows.is_empty() {
        let msg = if ui.plus.audit_loading {
            tr("Reading kernel pool tags…", "正在读取内核内存池标签…")
        } else if only && !pools.is_empty() && histories.values().all(|h| h.growing().is_none()) {
            tr(
                "Collecting enough samples to detect a trend…",
                "正在收集用于判断趋势的采样…",
            )
        } else if only && !pools.is_empty() {
            tr("No steadily growing tags", "没有持续增长的标签")
        } else {
            tr("No pool tag data", "暂无内核内存池数据")
        };
        ui.painter.draw_text(
            msg,
            Rect::new(ix, ry + 12.0, iw, 35.0),
            font,
            TextAlign::Center,
            &t.text_3,
        );
    }
    for p in rows {
        let open = expanded.as_deref() == Some(&p.tag);
        let h = base_h + if open { detail_h } else { 0.0 };
        if ry + h < screen_top || ry > screen_bottom {
            ry += h;
            continue;
        }
        let rr = Rect::new(ix, ry, iw, base_h);
        let hot = growing(&p.tag);
        let history = histories.get(&p.tag);
        let fg = if hot { t.amber } else { t.text_1 };
        if open || (allow_hover && rr.contains(ui.hover_pos.0, ui.hover_pos.1)) {
            ui.painter
                .fill_rounded_rect(rr, 6.0, if open { &t.subtle } else { &t.hover });
        }
        ui.painter.draw_text(
            if open { "⌄" } else { "›" },
            Rect::new(ix, ry, 13.0, base_h),
            font,
            TextAlign::Center,
            &t.text_3,
        );
        ui.painter.draw_text(
            &p.tag,
            Rect::new(ix + 15.0, ry, tw - 17.0, base_h),
            FontStyle::SmallMono,
            TextAlign::Left,
            &fg,
        );
        let type_label = match (p.paged_used_bytes > 0, p.non_paged_used_bytes > 0) {
            (true, true) => tr("Paged + nonpaged", "分页与非分页"),
            (true, false) => tr("Paged", "分页"),
            (false, true) => tr("Nonpaged", "非分页"),
            _ => "—",
        };
        let description_w = twx - ix - tw - 6.0;
        ui.painter.draw_text(
            pool_purpose(&p.tag),
            Rect::new(ix + tw, ry + 3.0, description_w, 19.0),
            font_body_med(style),
            TextAlign::Left,
            &t.text_1,
        );
        ui.painter.draw_text(
            type_label,
            Rect::new(ix + tw, ry + 22.0, description_w, 16.0),
            font,
            TextAlign::Left,
            &t.text_3,
        );
        if show_trend {
            draw_pool_trend(
                ui,
                Rect::new(twx, ry + 11.0, sw - 12.0, 21.0),
                history,
                hot,
                false,
            );
        }
        let mut usage = String::new();
        fmt_size_bytes(&mut usage, p.total_used_bytes());
        ui.painter.draw_text(
            &usage,
            Rect::new(usage_x, ry, mw, base_h),
            FontStyle::SmallMono,
            TextAlign::Right,
            &t.text_1,
        );
        if show_delta {
            let text = history
                .and_then(|h| h.change_mib())
                .map(|n| {
                    if n.abs() < 0.05 {
                        "0 MB".to_owned()
                    } else {
                        format!("{n:+.1} MB")
                    }
                })
                .unwrap_or_else(|| "—".into());
            ui.painter.draw_text(
                &text,
                Rect::new(delta_x, ry, dw, base_h),
                FontStyle::SmallMono,
                TextAlign::Right,
                &fg,
            );
        }
        ui.push_hit(rr, UiAction::PlusTogglePoolTag(p.tag.clone()));
        if open {
            let dy = ry + base_h;
            let inner = Rect::new(ix, dy, iw, detail_h - 5.0);
            ui.painter
                .fill_rounded_rect(inner, 6.0, &with_alpha(t.text_1, 0.045));
            let side = iw >= 430.0;
            let cw = if side { (iw - 32.0) * 0.5 } else { iw - 20.0 };
            for (i, (name, used, alloc, free)) in [
                (
                    tr("Paged", "分页"),
                    p.paged_used_bytes,
                    p.paged_allocs,
                    p.paged_frees,
                ),
                (
                    tr("Nonpaged", "非分页"),
                    p.non_paged_used_bytes,
                    p.non_paged_allocs,
                    p.non_paged_frees,
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let dx = ix + 10.0 + if side { i as f32 * (cw + 12.0) } else { 0.0 };
                let ty = dy + 7.0 + if side { 0.0 } else { i as f32 * 46.0 };
                fmt_size_bytes(&mut usage, used);
                let title = format!("{name} · {usage}");
                ui.painter.draw_text(
                    &title,
                    Rect::new(dx, ty, cw, 20.0),
                    font_body_med(style),
                    TextAlign::Left,
                    &t.text_1,
                );
                let info = format!(
                    "{} {alloc}  ·  {} {free}",
                    tr("Allocated", "分配"),
                    tr("Freed", "释放")
                );
                ui.painter.draw_text(
                    &info,
                    Rect::new(dx, ty + 21.0, cw, 19.0),
                    font,
                    TextAlign::Left,
                    &t.text_2,
                );
            }
            let graph_y = dy + if side { 65.0 } else { 112.0 };
            let count = history.map_or(0, |h| h.recent.len());
            let caption = if is_zh() {
                format!("近期占用 · {count} 次采样")
            } else {
                format!("Recent usage · {count} samples")
            };
            ui.painter.draw_text(
                &caption,
                Rect::new(ix + 10.0, graph_y - 17.0, iw - 20.0, 17.0),
                font,
                TextAlign::Left,
                &t.text_3,
            );
            draw_pool_trend(
                ui,
                Rect::new(ix + 10.0, graph_y, iw - 20.0, 54.0),
                history,
                hot,
                true,
            );
        }
        ry += h;
    }
    y + panel_h
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use velt_core::plus::EtwDiagSnapshot;

    #[test]
    fn timeline_uses_elapsed_time_and_keeps_missing_windows_blank() {
        let start = Instant::now();
        let anchor = start + Duration::from_secs(70);
        assert!(timeline_interval(start, 800, anchor).is_none());
        assert!(timeline_interval(anchor, 0, anchor).is_none());
        let (a, b) = timeline_interval(start + Duration::from_secs(12), 3000, anchor).unwrap();
        assert_eq!(a, 0.0);
        assert!((b - 2.0 / 60.0).abs() < 1e-6);
        let (c, d) = timeline_interval(anchor, 900, anchor).unwrap();
        assert_eq!(d, 1.0);
        assert!(((d - c) * 60.0 - 0.9).abs() < 1e-5);
        assert!(c - b > 0.9);
    }

    #[test]
    fn driver_summary_counts_measured_seconds_and_keeps_peaks() {
        let mut state = crate::PlusUiState::default();
        let start = Instant::now();
        for (i, (ms, peak)) in [(700, 780), (1900, 530), (400, 0)].into_iter().enumerate() {
            state.push_etw_snapshot_at(
                EtwDiagSnapshot {
                    active: true,
                    active_flags: etw_diag_flags::DPC,
                    window_ms: ms,
                    dpc_isr_top: (peak > 0)
                        .then(|| DriverLatencyEntry {
                            driver_name: "driver.sys".into(),
                            routine_address: 0x1234 + i as u64,
                            dpc_count: 5,
                            dpc_total_us: peak + 40,
                            dpc_max_us: peak,
                            isr_count: 0,
                            isr_total_us: 0,
                            isr_max_us: 0,
                        })
                        .into_iter()
                        .collect(),
                    ..EtwDiagSnapshot::inactive()
                },
                start + Duration::from_secs(20 * i as u64),
                i as u64,
            );
        }
        let (rows, seconds) = summarize_drivers(state.displayed_kernel_samples().iter());
        assert_eq!(seconds, 3.0);
        assert_eq!(rows.len(), 1);
        assert_eq!(
            (rows[0].dpc_count, rows[0].dpc_max_us, rows[0].dpc_total_us),
            (10, 780, 1390)
        );
    }
}
