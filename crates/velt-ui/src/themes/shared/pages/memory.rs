//! Fluent "Memory cleanup" page (prototype `fluent/Memory.tsx`).

use std::fmt::Write as _;

use crate::components::scroll::SCROLL_GUTTER;
use crate::painter::{FontStyle, Rect, TextAlign};
use crate::tabs::memory_cleaner::{estimate_selected_reclaim, estimate_target_bytes};
use crate::themes::shared::kit::{self, BASE, BASE_SEMI, Icon, SECTION, SMALL, tr};
use crate::{UiAction, VeltUi, format_mem_unit_into};
use velt_core::{MemoryCleanTargets, format_unix_local_into};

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
    let reclaim = estimate_selected_reclaim(&ui.mem_targets, &est).min(used);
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
    let scroll_w = (area.w - 48.0).max(80.0);
    let content_w = scroll_w - SCROLL_GUTTER;

    // Layout measurements for scrolling content.
    let stacked_clean = content_w < 760.0;
    let top_h = if stacked_clean { 224.0_f32 } else { 168.0_f32 };
    let cols_two = content_w >= 1140.0;
    let col_w = if cols_two {
        ((content_w - 16.0) * 0.5).floor()
    } else {
        content_w
    };
    let row_h = 56.0;
    let target_gap = 4.0;
    let left_h: f32 = 32.0 + 6.0 * row_h + 5.0 * target_gap;
    let threshold_options = [tr("关", "Off"), "75%", "80%", "85%", "90%"];
    let interval_options = [
        tr("关", "Off"),
        tr("15 分钟", "15 min"),
        tr("30 分钟", "30 min"),
        tr("60 分钟", "60 min"),
    ];
    let threshold_width = kit::segmented_width(ui, &threshold_options);
    let interval_width = kit::segmented_width(ui, &interval_options);
    let stack_auto = col_w < threshold_width.max(interval_width) + 232.0;
    let setting_h = if stack_auto { 106.0 } else { 68.0 };
    let log_h = 44.0;
    let logs = ui.mem_clean_logs.len().min(5) as f32;
    let right_h = 28.0 + setting_h * 2.0 + 4.0 + 28.0 + logs.max(1.0) * log_h + 4.0;
    #[cfg(feature = "plus")]
    let advanced_h = 12.0 + crate::plus::pages::memory_list_strip_height(ui);
    #[cfg(not(feature = "plus"))]
    let advanced_h = 0.0;
    let left_block_h = left_h + advanced_h;
    let below_h = if cols_two {
        left_block_h.max(right_h)
    } else {
        left_block_h + 16.0 + right_h
    };
    let content_h = top_h + 20.0 + below_h + 16.0;

    let scroll_viewport = Rect::new(
        content_x,
        content_y,
        scroll_w,
        (area.y + area.h - 8.0 - content_y).max(60.0),
    );
    let scroll = kit::begin_scroll(ui, scroll_viewport, content_h);
    let viewport = Rect::new(content_x, content_y, content_w, scroll_viewport.h);
    let fmt_buf = std::mem::take(&mut ui.fmt_buf);
    let mut fmt_buf = fmt_buf;
    let _clip = ui.painter.push_clip(viewport);

    let mut y = viewport.y - scroll;

    // ── Top hero card ───────────────────────────────────────────────────────
    let top_r = Rect::new(content_x, y.round(), content_w, top_h);
    if top_r.y + top_r.h > viewport.y - 2.0 && top_r.y < viewport.y + viewport.h + 2.0 {
        kit::card(ui, top_r);
        let ring_size = 80.0;
        let ring_r = Rect::new(top_r.x + 24.0, top_r.y + 26.0, ring_size, ring_size);
        let measured = ov.phys_total_bytes != 0;
        kit::ring_gauge(ui, ring_r, used_pct * 0.01, 6.0, t.track, t.accent);
        let mut pf = kit::StackFmt::<16>::new();
        if measured {
            let _ = write!(pf, "{used_pct:.0}%");
        } else {
            let _ = write!(pf, "—");
        }
        ui.painter
            .draw_text(pf.as_str(), ring_r, SECTION, TextAlign::Center, &t.text_1);

        let mid_x = ring_r.x + ring_r.w + 24.0;
        let mid_w =
            (top_r.x + top_r.w - 24.0 - mid_x - if stacked_clean { 0.0 } else { 208.0 }).max(1.0);
        let mut usage = kit::StackFmt::<80>::new();
        if measured {
            let mut used_text = kit::StackFmt::<24>::new();
            let _ = write!(
                used_text,
                "{}",
                format_mem_unit_into(&mut fmt_buf, used, ui.byte_unit)
            );
            let total_s = format_mem_unit_into(&mut fmt_buf, total, ui.byte_unit);
            let _ = if kit::is_en() {
                write!(usage, "{} of {total_s}", used_text.as_str())
            } else {
                write!(usage, "{} / {total_s}", used_text.as_str())
            };
        } else {
            let _ = write!(usage, "{}", tr("等待内存数据…", "Waiting for memory data…"));
        }
        ui.painter.draw_text(
            tr("物理内存使用中", "Physical memory in use"),
            Rect::new(mid_x, top_r.y + 16.0, mid_w, 20.0),
            SMALL,
            TextAlign::Left,
            &t.text_2,
        );
        kit::draw_ellipsis(
            ui,
            usage.as_str(),
            Rect::new(mid_x, top_r.y + 36.0, mid_w, 28.0),
            SECTION,
            TextAlign::Left,
            &t.text_1,
        );
        let bar = Rect::new(mid_x, top_r.y + 76.0, mid_w, 6.0);
        ui.painter.fill_rounded_rect(bar, 3.0, &t.track);
        let filled = bar.w * used_pct * 0.01;
        if measured && filled >= 1.0 {
            ui.painter
                .fill_rounded_rect(Rect::new(bar.x, bar.y, filled, bar.h), 3.0, &t.accent);
        }
        if measured {
            let mut available = kit::StackFmt::<64>::new();
            let avail = format_mem_unit_into(&mut fmt_buf, total - used, ui.byte_unit);
            let _ = if kit::is_en() {
                write!(available, "{avail} available")
            } else {
                write!(available, "可用 {avail}")
            };
            ui.painter.draw_text(
                available.as_str(),
                Rect::new(mid_x, top_r.y + 86.0, mid_w, 20.0),
                SMALL,
                TextAlign::Left,
                &t.text_2,
            );
        }
        if ov.system_cache_bytes > 0 {
            let mut cache = kit::StackFmt::<80>::new();
            let cache_size =
                format_mem_unit_into(&mut fmt_buf, ov.system_cache_bytes, ui.byte_unit);
            let _ = if kit::is_en() {
                write!(cache, "System cache · {cache_size}")
            } else {
                write!(cache, "系统缓存 · {cache_size}")
            };
            ui.painter.draw_text(
                cache.as_str(),
                Rect::new(top_r.x + 24.0, top_r.y + 120.0, top_r.w - 48.0, 20.0),
                SMALL,
                TextAlign::Left,
                &t.text_3,
            );
        }

        let btn_r = if stacked_clean {
            Rect::new(
                top_r.x + 24.0,
                top_r.y + 153.0,
                (content_w - 48.0).min(280.0),
                36.0,
            )
        } else {
            Rect::new(top_r.x + top_r.w - 200.0, top_r.y + 42.0, 176.0, 36.0)
        };

        {
            let mut bf = kit::StackFmt::<64>::new();
            if busy {
                let _ = write!(bf, "{}", tr("正在清理…", "Cleaning…"));
            } else if !measured {
                let _ = write!(bf, "{}", tr("清理内存", "Clean memory"));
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
        let preset_idx = [gentle, deep, ws_only].iter().position(|&v| v).unwrap_or(3);
        let p_opts = [
            tr("温和", "Gentle"),
            tr("深度", "Deep"),
            tr("仅工作集", "Working sets"),
        ];
        let seg_w = kit::segmented_width(ui, &p_opts);
        kit::segmented(
            ui,
            heading_r.x + heading_r.w - seg_w,
            heading_r.y - 2.0,
            &p_opts,
            preset_idx,
            |i| UiAction::ApplyMemPreset((i + 1) as u8),
        );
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
                let est_s = if covered {
                    tr("已包含", "Included")
                } else {
                    format_mem_unit_into(&mut fmt_buf, est[idx], ui.byte_unit)
                };
                ui.painter.draw_text(
                    est_s,
                    Rect::new(rr.x + rr.w - 96.0, rr.y, 80.0, row_h),
                    if covered { SMALL } else { FontStyle::SmallMono },
                    TextAlign::Right,
                    if on && !covered { &t.text_1 } else { &t.text_2 },
                );
                ui.push_hit(rr, UiAction::ToggleMemTarget(idx));
            }
            ty += row_h + target_gap;
        }
    }

    // ── Right column: automatic cleanup + recent cleanups ───────────────────
    #[cfg(feature = "plus")]
    crate::plus::pages::draw_memory_list_strip(
        ui,
        content_x,
        left_y + left_h + 12.0,
        col_w,
        viewport,
    );
    let right_x = if cols_two {
        content_x + col_w + 16.0
    } else {
        content_x
    };
    let mut ry = if cols_two {
        left_y
    } else {
        left_y + left_block_h + 16.0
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
        let auto_label_width = |option_width: f32| {
            col_w
                - if stack_auto {
                    32.0
                } else {
                    option_width + 48.0
                }
        };
        let options_origin = |r: Rect, width| {
            if stack_auto {
                (r.x + 16.0, r.y + 58.0)
            } else {
                (r.x + r.w - 16.0 - width, r.y + 18.0)
            }
        };
        ui.painter.draw_text(
            tr("占用过高时", "When usage is high"),
            Rect::new(
                r1.x + 16.0,
                r1.y + 12.0,
                auto_label_width(threshold_width),
                20.0,
            ),
            BASE,
            TextAlign::Left,
            &t.text_1,
        );
        ui.painter.draw_text(
            tr("两次清理至少间隔 5 分钟", "At least 5 minutes apart"),
            Rect::new(
                r1.x + 16.0,
                r1.y + 34.0,
                auto_label_width(threshold_width),
                18.0,
            ),
            SMALL,
            TextAlign::Left,
            &t.text_2,
        );
        let th_vals = [0u8, 75, 80, 85, 90];
        let cur_th = ui.auto_clean_mem_threshold.unwrap_or(0);
        let sel_th = th_vals.iter().position(|&v| v == cur_th).unwrap_or(0);
        let (x, y) = options_origin(r1, threshold_width);
        kit::segmented(ui, x, y, &threshold_options, sel_th, |i| {
            UiAction::SetAutoCleanThreshold(if th_vals[i] == 0 {
                None
            } else {
                Some(th_vals[i])
            })
        });
        ry += setting_h + 4.0;
        // Row: interval.
        let r2 = Rect::new(right_x, ry, col_w, setting_h);
        kit::card(ui, r2);
        ui.painter.draw_text(
            tr("定时", "On a schedule"),
            Rect::new(
                r2.x + 16.0,
                r2.y + 12.0,
                auto_label_width(interval_width),
                20.0,
            ),
            BASE,
            TextAlign::Left,
            &t.text_1,
        );
        ui.painter.draw_text(
            tr("按勾选的内容清理", "Uses the selected items"),
            Rect::new(
                r2.x + 16.0,
                r2.y + 34.0,
                auto_label_width(interval_width),
                18.0,
            ),
            SMALL,
            TextAlign::Left,
            &t.text_2,
        );
        let iv_vals = [0u16, 15, 30, 60];
        let cur_iv = ui.auto_clean_interval_mins.unwrap_or(0);
        let sel_iv = iv_vals.iter().position(|&v| v == cur_iv).unwrap_or(0);
        let (x, y) = options_origin(r2, interval_width);
        kit::segmented(ui, x, y, &interval_options, sel_iv, |i| {
            UiAction::SetAutoCleanInterval(if iv_vals[i] == 0 {
                None
            } else {
                Some(iv_vals[i])
            })
        });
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
}
