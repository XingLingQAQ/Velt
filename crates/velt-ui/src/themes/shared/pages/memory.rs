//! Fluent "Memory cleanup" page (prototype `fluent/Memory.tsx`).

use std::fmt::Write as _;

use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

use crate::painter::{Rect, TextAlign};
use crate::themes::shared::kit::{self, BASE, BASE_SEMI, Icon, SECTION, SMALL, tr};
use crate::themes::shared::tokens::RADIUS_XL;
use crate::{UiAction, VeltUi, format_mem_unit_into};
use velt_core::{MemoryCleanTargets, MemoryOverview, format_unix_local_into};

fn estimate_target_bytes(ov: &MemoryOverview) -> [u64; 6] {
    let active = ov.phys_used_bytes.saturating_sub(
        ov.kernel_paged_bytes
            .saturating_add(ov.kernel_nonpaged_bytes),
    );
    let standby = ov.system_cache_bytes;
    let modified = ov.kernel_paged_bytes / 3;
    [
        active / 8,
        standby / 3,
        standby,
        standby / 5,
        modified,
        active / 24,
    ]
}

fn selected_reclaim(targets: &MemoryCleanTargets, est: &[u64; 6]) -> u64 {
    let mut sum = 0u64;
    if targets.working_sets {
        sum = sum.saturating_add(est[0]);
    }
    if targets.low_priority_standby && !targets.standby_list {
        sum = sum.saturating_add(est[1]);
    }
    if targets.standby_list {
        sum = sum.saturating_add(est[2]);
    }
    if targets.system_file_cache {
        sum = sum.saturating_add(est[3]);
    }
    if targets.modified_page_list {
        sum = sum.saturating_add(est[4]);
    }
    if targets.combine_pages {
        sum = sum.saturating_add(est[5]);
    }
    sum
}

fn paint_color(c: D2D1_COLOR_F, tone: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: c.r,
        g: c.g,
        b: c.b,
        a: c.a * tone,
    }
}

pub(crate) fn draw(ui: &mut VeltUi, area: Rect) {
    let hit_start = ui.hit_regions.len();
    let dbl_start = ui.dbl_regions.len();
    let rclick_start = ui.rclick_regions.len();
    let t = ui.theme;
    let ov = ui.memory_overview;
    let total = ov.phys_total_bytes.max(1);
    let used = ov.phys_used_bytes.min(total);
    let used_pct = used as f32 / total as f32 * 100.0;
    let est = estimate_target_bytes(&ov);
    let reclaim = selected_reclaim(&ui.mem_targets, &est).min(used);
    let busy = ui.mem_clean_phase == 1;

    let mut hotkey_note = kit::StackFmt::<48>::new();
    let note = if let Some(hotkey) = ui.memory_clean_hotkey {
        let ms = &velt_core::i18n::strings().ui_memory;
        let _ = write!(hotkey_note, "{}{hotkey}", ms.hotkey_prefix);
        Some(hotkey_note.as_str())
    } else {
        None
    };
    let content_y = kit::page_header(ui, area, tr("内存清理", "Memory cleanup"), note, 0.0);
    let content_x = area.x + 24.0;
    let content_w = (area.w - 48.0).max(80.0);

    // Layout measurements for scrolling content.
    let stacked_clean = content_w < 760.0;
    let top_h = if stacked_clean { 252.0_f32 } else { 176.0_f32 };
    let cols_two = content_w >= 1140.0;
    let col_w = if cols_two {
        ((content_w - 16.0) * 0.5).floor()
    } else {
        content_w
    };
    let row_h = 56.0;
    let target_gap = 4.0;
    let left_h: f32 = 32.0 + 6.0 * row_h + 5.0 * target_gap;
    let setting_h = 68.0;
    let log_h = 44.0;
    let logs = ui.mem_clean_logs.len().min(5) as f32;
    let right_h = 28.0 + setting_h * 2.0 + 4.0 + 28.0 + logs * log_h + 4.0;
    let below_h = if cols_two {
        left_h.max(right_h)
    } else {
        left_h + 16.0 + right_h
    };
    #[cfg(feature = "plus")]
    let plus_alloc = crate::plus::pages::memory_list_strip_height(ui, content_w) + 14.0;
    #[cfg(not(feature = "plus"))]
    let plus_alloc = 0.0_f32;
    let content_h = top_h + 20.0 + below_h + 16.0 + plus_alloc;

    let viewport = Rect::new(
        content_x,
        content_y,
        content_w,
        (area.y + area.h - 8.0 - content_y).max(60.0),
    );
    let scroll = kit::begin_scroll(ui, viewport, content_h);
    let fmt_buf = std::mem::take(&mut ui.fmt_buf);
    let mut fmt_buf = fmt_buf;
    let _clip = ui.painter.push_clip(viewport);

    let mut y = viewport.y - scroll;
    #[cfg(feature = "plus")]
    {
        y = crate::plus::pages::draw_memory_list_strip(ui, content_x, y.round(), content_w);
    }

    // ── Top hero card ───────────────────────────────────────────────────────
    let top_r = Rect::new(content_x, y.round(), content_w, top_h);
    if top_r.y + top_r.h > viewport.y - 2.0 && top_r.y < viewport.y + viewport.h + 2.0 {
        kit::card(ui, top_r);
        // 128px ring gauge.
        let ring_r = Rect::new(top_r.x + 28.0, top_r.y + 24.0, 128.0, 128.0);
        kit::ring_gauge(
            ui,
            ring_r,
            used as f32 / total as f32,
            8.0,
            t.track,
            t.accent,
        );
        let mut pf = kit::StackFmt::<16>::new();
        let _ = write!(pf, "{used_pct:.0}%");
        ui.painter.draw_text(
            pf.as_str(),
            Rect::new(ring_r.x, ring_r.y + 44.0, ring_r.w, 30.0),
            SECTION,
            TextAlign::Center,
            &t.text_1,
        );
        ui.painter.draw_text(
            tr("已使用", "in use"),
            Rect::new(ring_r.x, ring_r.y + 74.0, ring_r.w, 18.0),
            SMALL,
            TextAlign::Center,
            &t.text_2,
        );
        // Middle: headline + segmented bar + legend.
        let mid_x = ring_r.x + ring_r.w + 32.0;
        let btns_w = if content_w >= 760.0 { 204.0 } else { 0.0 };
        let mid_w = (top_r.x + top_r.w - 24.0 - btns_w - mid_x).max(180.0);
        let mut hf = kit::StackFmt::<80>::new();
        let mut used_buf = kit::StackFmt::<24>::new();
        {
            let s = format_mem_unit_into(&mut fmt_buf, used, ui.byte_unit);
            let _ = write!(used_buf, "{s}");
        }
        let total_s = format_mem_unit_into(&mut fmt_buf, total, ui.byte_unit);
        if kit::is_en() {
            let _ = write!(hf, "{} of {total_s}", used_buf.as_str());
        } else {
            let _ = write!(hf, "{}，共 {total_s}", used_buf.as_str());
        }
        ui.painter.draw_text(
            hf.as_str(),
            Rect::new(mid_x, top_r.y + 24.0, mid_w, 28.0),
            SECTION,
            TextAlign::Left,
            &t.text_1,
        );
        let bar_r = Rect::new(mid_x, top_r.y + 64.0, mid_w, 8.0);
        ui.painter.fill_rounded_rect(bar_r, 4.0, &t.track);
        let parts = [
            (used, 1.0_f32),
            (ov.kernel_paged_bytes / 3, 0.62),
            (ov.system_cache_bytes, 0.28),
        ];
        let mut sx = bar_r.x;
        for (bytes, tone) in parts {
            let w = (bytes as f32 / total as f32 * bar_r.w).max(0.0);
            if w > 0.5 {
                ui.painter.fill_rounded_rect(
                    Rect::new(sx, bar_r.y, (w - 0.5).max(0.5), bar_r.h),
                    4.0,
                    &paint_color(t.accent, tone),
                );
                sx += w;
            }
        }
        // Legend (4 entries: in use / modified / standby / free).
        let legend: [(&str, u64, f32); 4] = [
            (tr("使用中", "In use"), used, 1.0),
            (tr("已修改", "Modified"), ov.kernel_paged_bytes / 3, 0.62),
            (tr("备用", "Standby"), ov.system_cache_bytes, 0.28),
            (tr("可用", "Free"), total.saturating_sub(used), 0.0),
        ];
        let mut lx = mid_x;
        for (name, bytes, tone) in legend {
            let ly = top_r.y + 92.0;
            if tone > 0.0 {
                ui.painter
                    .fill_circle(lx + 4.0, ly + 8.0, 4.0, &paint_color(t.accent, tone));
            } else {
                ui.painter
                    .stroke_circle(lx + 4.0, ly + 8.0, 4.0, 1.0, &t.text_3);
            }
            ui.painter.draw_text(
                name,
                Rect::new(lx + 14.0, ly, 90.0, 16.0),
                SMALL,
                TextAlign::Left,
                &t.text_2,
            );
            let vs = format_mem_unit_into(&mut fmt_buf, bytes, ui.byte_unit);
            ui.painter.draw_text(
                vs,
                Rect::new(lx, ly + 20.0, 110.0, 20.0),
                BASE_SEMI,
                TextAlign::Left,
                &t.text_1,
            );
            lx += 128.0;
            if lx + 120.0 > mid_x + mid_w {
                break;
            }
        }
        // Right: accent clean button (stacks below on narrow windows).
        let btn_r = if stacked_clean {
            Rect::new(
                top_r.x + 24.0,
                top_r.y + 180.0,
                (content_w - 48.0).min(280.0),
                36.0,
            )
        } else {
            Rect::new(
                top_r.x + top_r.w - 24.0 - 176.0,
                top_r.y + 48.0,
                176.0,
                36.0,
            )
        };
        {
            let mut bf = kit::StackFmt::<64>::new();
            if busy {
                let _ = write!(bf, "{}", tr("正在清理…", "Cleaning…"));
            } else {
                let rs = format_mem_unit_into(&mut fmt_buf, reclaim, ui.byte_unit);
                if kit::is_en() {
                    let _ = write!(bf, "Free about {rs}");
                } else {
                    let _ = write!(bf, "清理约 {rs}");
                }
            }
            let label = bf.as_str();
            kit::button(
                ui,
                btn_r,
                label,
                if busy {
                    None
                } else {
                    Some(Icon::Glyph(crate::painter::UiGlyph::Leaf))
                },
                kit::ButtonTone::Accent,
                false,
                !busy,
                UiAction::CleanMemoryCustom,
            );
            ui.painter.draw_text(
                tr("不会结束任何程序", "No apps will be closed"),
                Rect::new(btn_r.x, btn_r.y + 42.0, btn_r.w, 18.0),
                SMALL,
                TextAlign::Center,
                &t.text_2,
            );
        }
    }
    y += top_h + 20.0;

    // ── Left column: what to clean ──────────────────────────────────────────
    let left_x = content_x;
    let left_y = y;
    if left_y + left_h > viewport.y - 2.0 && left_y < viewport.y + viewport.h + 2.0 {
        // Heading + preset dropdown (cycles Gentle -> Deep -> Working set only).
        let heading_r = Rect::new(left_x, left_y, col_w, 28.0);
        ui.painter.draw_text(
            tr("清理内容", "What to clean"),
            Rect::new(heading_r.x, heading_r.y, 160.0, 28.0),
            crate::themes::shared::kit::BASE_SEMI,
            TextAlign::Left,
            &t.text_1,
        );
        let gentle = ui.mem_targets == MemoryCleanTargets::gentle();
        let deep = ui.mem_targets == MemoryCleanTargets::deep();
        let ws_only = ui.mem_targets
            == MemoryCleanTargets {
                working_sets: true,
                low_priority_standby: false,
                standby_list: false,
                system_file_cache: false,
                modified_page_list: false,
                combine_pages: false,
            };
        let (preset_idx, preset_lbl) = if gentle {
            (1u8, tr("温和", "Gentle"))
        } else if deep {
            (2u8, tr("深度", "Deep"))
        } else if ws_only {
            (3u8, tr("仅工作集", "Working sets"))
        } else {
            (0u8, tr("自定义", "Custom"))
        };
        let next_preset = match preset_idx {
            1 => 2u8,
            2 => 3u8,
            3 => 1u8,
            _ => 1u8,
        };
        let _ = preset_lbl;
        // Preset segmented control inline (compact, WinUI style).
        let p_opts = [
            tr("温和", "Gentle"),
            tr("深度", "Deep"),
            tr("仅工作集", "WS"),
        ];
        let seg_w = kit::segmented_width(ui, &p_opts);
        kit::segmented(
            ui,
            heading_r.x + heading_r.w - seg_w,
            heading_r.y - 2.0,
            &p_opts,
            match preset_idx {
                1 => 0,
                2 => 1,
                3 => 2,
                _ => 3,
            },
            |i| UiAction::ApplyMemPreset((i + 1) as u8),
        );
        let _ = next_preset;
        let mut ty = left_y + 32.0;
        let rows: [(usize, &str, &str, bool, bool); 6] = [
            (
                0,
                tr("进程工作集", "Working sets"),
                tr(
                    "释放后台进程暂未使用的物理内存",
                    "Trim unused memory from background processes",
                ),
                false,
                ui.mem_targets.working_sets,
            ),
            (
                1,
                tr("低优先级备用列表", "Low-priority standby"),
                tr(
                    "先回收优先级较低的缓存页",
                    "Reclaim lower-priority cached pages first",
                ),
                false,
                ui.mem_targets.low_priority_standby,
            ),
            (
                5,
                tr("物理页合并", "Combine pages"),
                tr(
                    "合并重复内存页，降低重复占用",
                    "Deduplicate identical pages to cut usage",
                ),
                false,
                ui.mem_targets.combine_pages,
            ),
            (
                2,
                tr("全量备用列表", "Standby list"),
                tr(
                    "清空全部备用内存，可能影响最近的程序响应",
                    "Clear all cached standby memory",
                ),
                true,
                ui.mem_targets.standby_list,
            ),
            (
                3,
                tr("系统文件缓存", "System file cache"),
                tr(
                    "释放系统缓存占用的物理内存",
                    "Release memory held by the system file cache",
                ),
                true,
                ui.mem_targets.system_file_cache,
            ),
            (
                4,
                tr("已修改页面", "Modified pages"),
                tr(
                    "将已修改的页面写入磁盘后回收",
                    "Write modified pages to disk and reclaim them",
                ),
                true,
                ui.mem_targets.modified_page_list,
            ),
        ];
        for (idx, name, desc, strong, on) in rows {
            let rr = Rect::new(left_x, ty.round(), col_w, row_h);
            if rr.y + rr.h > viewport.y - 2.0 && rr.y < viewport.y + viewport.h + 2.0 {
                kit::card(ui, rr);
                if kit::hovered(ui, rr) {
                    ui.painter.fill_rect(
                        Rect::new(rr.x + 1.0, rr.y + 1.0, rr.w - 2.0, rr.h - 2.0),
                        &kit::alpha(t.hover, t.hover.a),
                    );
                }
                kit::checkbox(ui, Rect::new(rr.x + 16.0, rr.y + 19.0, 18.0, 18.0), on);
                ui.painter.draw_text(
                    name,
                    Rect::new(rr.x + 46.0, rr.y + 8.0, (rr.w - 160.0).max(80.0), 20.0),
                    BASE,
                    TextAlign::Left,
                    &t.text_1,
                );
                if strong {
                    let nw = ui.painter.measure_text_width(name, BASE);
                    let tag = Rect::new(rr.x + 46.0 + nw + 8.0, rr.y + 10.0, 56.0, 16.0);
                    ui.painter.draw_text(
                        tr("影响较大", "Strong"),
                        tag,
                        SMALL,
                        TextAlign::Left,
                        &t.amber,
                    );
                }
                kit::draw_ellipsis(
                    ui,
                    desc,
                    Rect::new(rr.x + 46.0, rr.y + 30.0, (rr.w - 160.0).max(80.0), 18.0),
                    SMALL,
                    TextAlign::Left,
                    &t.text_2,
                );
                let covered = idx == 1 && ui.mem_targets.standby_list;
                let mut ef = kit::StackFmt::<24>::new();
                if covered {
                    let _ = write!(ef, "{}", tr("已包含", "Included"));
                } else {
                    let _ = write!(ef, "{}", est[idx]);
                }
                let est_s = if covered {
                    ef.as_str()
                } else {
                    format_mem_unit_into(&mut fmt_buf, est[idx], ui.byte_unit)
                };
                ui.painter.draw_text(
                    est_s,
                    Rect::new(rr.x + rr.w - 96.0, rr.y, 80.0, row_h),
                    SMALL,
                    TextAlign::Right,
                    if on && !covered { &t.text_1 } else { &t.text_2 },
                );
                ui.push_hit(rr, UiAction::ToggleMemTarget(idx));
            }
            ty += row_h + target_gap;
        }
    }

    // ── Right column: automatic cleanup + recent cleanups ───────────────────
    let right_x = if cols_two {
        content_x + col_w + 16.0
    } else {
        content_x
    };
    let mut ry = if cols_two {
        left_y
    } else {
        left_y + left_h + 16.0
    };
    if ry + right_h > viewport.y - 2.0 && ry < viewport.y + viewport.h + 2.0 {
        ui.painter.draw_text(
            tr("自动清理", "Automatic cleanup"),
            Rect::new(right_x, ry, col_w, 24.0),
            BASE_SEMI,
            TextAlign::Left,
            &t.text_1,
        );
        ry += 28.0;
        // Row: threshold.
        let r1 = Rect::new(right_x, ry, col_w, setting_h);
        kit::card(ui, r1);
        ui.painter.draw_text(
            tr("占用过高时", "When usage is high"),
            Rect::new(r1.x + 16.0, r1.y + 12.0, (r1.w - 320.0).max(100.0), 20.0),
            BASE,
            TextAlign::Left,
            &t.text_1,
        );
        ui.painter.draw_text(
            tr("两次清理至少间隔 5 分钟", "At least 5 minutes apart"),
            Rect::new(r1.x + 16.0, r1.y + 34.0, (r1.w - 320.0).max(100.0), 18.0),
            SMALL,
            TextAlign::Left,
            &t.text_2,
        );
        let th_opts = [tr("关", "Off"), "75%", "80%", "85%", "90%"];
        let th_vals = [0u8, 75, 80, 85, 90];
        let cur_th = ui.auto_clean_mem_threshold.unwrap_or(0);
        let sel_th = th_vals.iter().position(|&v| v == cur_th).unwrap_or(0);
        let th_w = kit::segmented_width(ui, &th_opts);
        kit::segmented(
            ui,
            r1.x + r1.w - 16.0 - th_w,
            r1.y + 18.0,
            &th_opts,
            sel_th,
            |i| {
                UiAction::SetAutoCleanThreshold(if th_vals[i] == 0 {
                    None
                } else {
                    Some(th_vals[i])
                })
            },
        );
        ry += setting_h + 4.0;
        // Row: interval.
        let r2 = Rect::new(right_x, ry, col_w, setting_h);
        kit::card(ui, r2);
        ui.painter.draw_text(
            tr("定时", "On a schedule"),
            Rect::new(r2.x + 16.0, r2.y + 12.0, (r2.w - 320.0).max(100.0), 20.0),
            BASE,
            TextAlign::Left,
            &t.text_1,
        );
        ui.painter.draw_text(
            tr("按勾选的内容清理", "Uses the selected items"),
            Rect::new(r2.x + 16.0, r2.y + 34.0, (r2.w - 320.0).max(100.0), 18.0),
            SMALL,
            TextAlign::Left,
            &t.text_2,
        );
        let iv_opts = [
            tr("关", "Off"),
            tr("15 分钟", "15 min"),
            tr("30 分钟", "30 min"),
            tr("60 分钟", "60 min"),
        ];
        let iv_vals = [0u16, 15, 30, 60];
        let cur_iv = ui.auto_clean_interval_mins.unwrap_or(0);
        let sel_iv = iv_vals.iter().position(|&v| v == cur_iv).unwrap_or(0);
        let iv_w = kit::segmented_width(ui, &iv_opts);
        kit::segmented(
            ui,
            r2.x + r2.w - 16.0 - iv_w,
            r2.y + 18.0,
            &iv_opts,
            sel_iv,
            |i| {
                UiAction::SetAutoCleanInterval(if iv_vals[i] == 0 {
                    None
                } else {
                    Some(iv_vals[i])
                })
            },
        );
        ry += setting_h + 4.0 + 20.0;
        ui.painter.draw_text(
            tr("最近清理", "Recent cleanups"),
            Rect::new(right_x, ry, col_w, 24.0),
            BASE_SEMI,
            TextAlign::Left,
            &t.text_1,
        );
        ry += 28.0;
        let log_r = Rect::new(right_x, ry, col_w, (logs * log_h).max(log_h));
        kit::card(ui, log_r);
        if ui.mem_clean_logs.is_empty() {
            ui.painter.draw_text(
                tr("还没有清理记录", "No cleanups yet"),
                Rect::new(log_r.x, log_r.y, log_r.w, log_h),
                SMALL,
                TextAlign::Center,
                &t.text_2,
            );
        } else {
            for (i, entry) in ui.mem_clean_logs.iter().take(5).enumerate() {
                let lr = Rect::new(log_r.x, log_r.y + i as f32 * log_h, log_r.w, log_h);
                if lr.y + lr.h > viewport.y - 2.0 && lr.y < viewport.y + viewport.h + 2.0 {
                    if i > 0 {
                        ui.painter.draw_line(
                            lr.x + 1.0,
                            lr.y,
                            lr.x + lr.w - 1.0,
                            lr.y,
                            1.0,
                            &t.border,
                        );
                    }
                    ui.painter.draw_text(
                        format_unix_local_into(&mut fmt_buf, entry.timestamp_unix),
                        Rect::new(lr.x + 16.0, lr.y, 64.0, log_h),
                        BASE,
                        TextAlign::Left,
                        &t.text_1,
                    );
                    ui.painter.draw_text(
                        entry.trigger,
                        Rect::new(lr.x + 86.0, lr.y, 100.0, log_h),
                        SMALL,
                        TextAlign::Left,
                        &t.text_2,
                    );
                    let mut f = kit::StackFmt::<24>::new();
                    let _ = write!(f, "{}% → {}%", entry.before_pct, entry.after_pct);
                    ui.painter.draw_text(
                        f.as_str(),
                        Rect::new(lr.x + lr.w - 190.0, lr.y, 100.0, log_h),
                        SMALL,
                        TextAlign::Right,
                        &t.text_2,
                    );
                    let freed = format_mem_unit_into(&mut fmt_buf, entry.freed_bytes, ui.byte_unit);
                    ui.painter.draw_text(
                        freed,
                        Rect::new(lr.x + lr.w - 82.0, lr.y, 66.0, log_h),
                        BASE,
                        TextAlign::Right,
                        &t.text_1,
                    );
                }
            }
        }
    }
    ui.clip_regions_since(hit_start, dbl_start, rclick_start, viewport);
    ui.fmt_buf = fmt_buf;
    let _ = RADIUS_XL;
}
