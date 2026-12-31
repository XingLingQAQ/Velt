//! Scroll, resize-handle, metric-order drag and column divider interactions for `VeltUi`.

use super::*;

impl VeltUi {
    #[cfg(feature = "plus")]
    pub fn kernel_body_scroll_offset(&self) -> f32 {
        self.list_scroll.offset
    }

    #[cfg(feature = "plus")]
    pub fn close_kernel_driver_detail(&mut self) -> bool {
        if !self.plus.kernel_driver_detail_open {
            return false;
        }
        self.plus.kernel_driver_detail_open = false;
        if self.plus.kernel_driver_detail_scroll.viewport.w == 0.0 {
            self.list_scroll.offset = self.plus.kernel_driver_list_offset;
            self.list_scroll.target = self.list_scroll.offset;
        }
        self.plus.reset_kernel_driver_detail_scroll();
        true
    }

    #[cfg(feature = "plus")]
    fn in_kernel_driver_list(&self) -> bool {
        self.active_tab == ActiveTab::Kernel && self.plus.kernel_tab == PlusKernelTab::Drivers
    }

    #[inline]
    pub(crate) fn apply_scroll_input(
        offset: &mut f32,
        target: &mut f32,
        max_scroll: f32,
        delta: f32,
        immediate: bool,
    ) -> bool {
        ScrollState::apply_scroll_input(offset, target, max_scroll, delta, immediate)
    }

    pub fn set_history_zoom(&mut self, range: Option<(u64, u64)>) {
        self.history_zoom_range = range;
        self.history_pinned_idx = None;
        self.history_cache_key = None;
    }

    pub fn scroll(&mut self, wheel_steps: f32, total_rows: usize) -> bool {
        let content_h = self
            .list_scroll
            .content_h
            .max((total_rows as f32) * (self.row_height() + 1.0));
        let max_scroll = (content_h - self.list_scroll.viewport.h).max(0.0);
        Self::apply_scroll_input(
            &mut self.list_scroll.offset,
            &mut self.list_scroll.target,
            max_scroll,
            -wheel_steps * 84.0,
            false,
        )
    }

    pub fn scroll_at(&mut self, x: f32, y: f32, wheel_steps: f32, total_rows: usize) -> bool {
        if self.overlay.details.is_some() && !self.close_modal_open {
            self.overlay_key(if wheel_steps < 0. { 0x22 } else { 0x21 }, false);
            return true;
        }
        if self.context_menu.open {
            if let Some(idx) = self.context_menu.active_submenu
                && let Some(sub_r) = self.context_menu.submenu_rect
                && sub_r.contains(x, y)
            {
                let full_h = MENU_PAD * 2.0
                    + ContextMenuState::compute_items_height(&self.context_menu.items[idx].submenu);
                let prev = self.context_menu.submenu_scroll_y;
                self.context_menu.submenu_scroll_y =
                    (prev - wheel_steps * 42.0).clamp(0.0, (full_h - sub_r.h).max(0.0));
                return (self.context_menu.submenu_scroll_y - prev).abs() > 0.1;
            }
            let (main_r, _, _) = self.context_menu.compute_main_rect(
                self.width,
                self.height,
                self.menu_progress.clamp(0.0, 1.0),
            );
            if !main_r.contains(x, y) {
                return false;
            }
            let max_h = (self.height - 16.0).max(120.0);
            let header_h = if !self.context_menu.title.is_empty() {
                28.0
            } else {
                0.0
            };
            let full_h = MENU_PAD * 2.0
                + header_h
                + ContextMenuState::compute_items_height(&self.context_menu.items);
            if full_h > max_h {
                let prev = self.context_menu_scroll;
                self.context_menu_scroll =
                    (self.context_menu_scroll - wheel_steps * 42.0).clamp(0.0, full_h - max_h);
                let changed = (self.context_menu_scroll - prev).abs() > 0.1;
                if changed {
                    self.context_menu.active_submenu = None;
                    self.context_menu.submenu_rect = None;
                    self.context_menu.submenu_scroll_y = 0.0;
                    self.context_menu.submenu_anchor = None;
                }
                return changed;
            }
            return false;
        }
        if self.any_overlay_open() || self.col_menu_open {
            return false;
        }
        #[cfg(feature = "plus")]
        if self.in_kernel_driver_list()
            && self
                .plus
                .kernel_driver_detail_scroll
                .viewport
                .contains(x, y)
        {
            let detail = &mut self.plus.kernel_driver_detail_scroll;
            return detail.apply_input(detail.max_scroll(), -wheel_steps * 72.0, true);
        }
        if self.active_tab == ActiveTab::Processes
            && self.metric_stage_rect.contains(x, y)
            && wheel_steps.abs() > 0.01
        {
            let next = if wheel_steps < 0.0 {
                (self.hero_metric_idx + 1) % 5
            } else {
                (self.hero_metric_idx + 4) % 5
            };
            self.select_hero_metric(next);
            return true;
        }
        if self.active_tab == ActiveTab::Processes
            && self.process_hscroll.viewport.contains(x, y)
            && (y < self.list_scroll.viewport.y
                || y >= self.list_scroll.viewport.y + self.list_scroll.viewport.h)
        {
            return self.process_hscroll.scroll(wheel_steps);
        }
        if self.active_tab == ActiveTab::Performance
            && self.active_metric == PerfMetric::History
            && self.history_view_mode == HistoryViewMode::ProcessWatch
            && self.watch_hscroll.viewport.contains(x, y)
        {
            return self.watch_hscroll.scroll(wheel_steps);
        }
        if self.drawer_panel_rect.w > 0.0 && self.drawer_panel_rect.contains(x, y) {
            if self.drawer_scroll.viewport.w > 0.0 {
                let max_scroll =
                    (self.drawer_scroll.content_h - self.drawer_scroll.viewport.h).max(0.0);
                return Self::apply_scroll_input(
                    &mut self.drawer_scroll.offset,
                    &mut self.drawer_scroll.target,
                    max_scroll,
                    -wheel_steps * 72.0,
                    false,
                );
            }
            return false;
        }
        if self.active_tab == ActiveTab::Performance
            && self.active_metric == PerfMetric::History
            && self.history_view_mode == HistoryViewMode::System
            && self.history_plot.w > 0.0
            && self.history_plot.contains(x, y)
            && self.list_scroll.viewport.contains(x, y)
        {
            return self.zoom_history_at(x, wheel_steps);
        }
        if self.active_tab == ActiveTab::Performance && self.perf_nav_scroll.viewport.contains(x, y)
        {
            let nav = &mut self.perf_nav_scroll;
            return Self::apply_scroll_input(
                &mut nav.offset,
                &mut nav.target,
                (nav.content_h - nav.viewport.h).max(0.0),
                -wheel_steps * 60.0,
                true,
            );
        }
        if self.list_scroll.viewport.w > 0.0 && self.list_scroll.viewport.contains(x, y) {
            return self.scroll(wheel_steps, total_rows);
        }
        false
    }

    pub fn scroll_by_page(&mut self, pages: f32, total_rows: usize) -> bool {
        let content_h = self
            .list_scroll
            .content_h
            .max((total_rows as f32) * (self.row_height() + 1.0));
        let max_scroll = (content_h - self.list_scroll.viewport.h).max(0.0);
        let step = (self.list_scroll.viewport.h * 0.85).max(self.row_height() * 4.0);
        let prev = self.list_scroll.offset;
        self.list_scroll.offset = (self.list_scroll.offset + pages * step).clamp(0.0, max_scroll);
        self.list_scroll.target = self.list_scroll.offset;
        (self.list_scroll.offset - prev).abs() > 0.01
    }

    pub fn scroll_to_edge(&mut self, bottom: bool, total_rows: usize) -> bool {
        let content_h = self
            .list_scroll
            .content_h
            .max((total_rows as f32) * (self.row_height() + 1.0));
        let max_scroll = (content_h - self.list_scroll.viewport.h).max(0.0);
        let prev = self.list_scroll.offset;
        self.list_scroll.offset = if bottom { max_scroll } else { 0.0 };
        self.list_scroll.target = self.list_scroll.offset;
        (self.list_scroll.offset - prev).abs() > 0.01
    }

    pub fn is_resize_hover(&self, x: f32, y: f32) -> bool {
        if self.resize_drag.is_some() {
            return true;
        }
        if self.any_overlay_open() || self.col_menu_open {
            return false;
        }
        if let Some((ex, y0, y1)) = self.drawer_edge_x
            && (x - ex).abs() <= 4.5
            && y >= y0
            && y <= y1
        {
            return true;
        }
        self.col_dividers
            .iter()
            .any(|d| (x - d.x).abs() <= 6.0 && y >= d.y0 && y <= d.y1)
    }

    pub fn start_resize_drag(&mut self, x: f32, y: f32) -> bool {
        if self.any_overlay_open() || self.col_menu_open {
            return false;
        }
        if let Some((ex, y0, y1)) = self.drawer_edge_x
            && (x - ex).abs() <= 4.5
            && y >= y0
            && y <= y1
        {
            self.resize_drag = Some(ResizeDrag::Drawer {
                start_x: x,
                start_w: self.drawer_width,
            });
            return true;
        }
        if let Some(d) = self
            .col_dividers
            .iter()
            .find(|d| (x - d.x).abs() <= 6.0 && y >= d.y0 && y <= d.y1)
            .copied()
        {
            let left = d.left.map(|s| ColSideDrag {
                col_idx: s.col_idx,
                start_w: self.col_widths[d.table_id as usize][s.col_idx].unwrap_or(s.default_w),
                min_w: s.min_w,
                max_w: s.max_w,
            });
            let right = d.right.map(|s| ColSideDrag {
                col_idx: s.col_idx,
                start_w: self.col_widths[d.table_id as usize][s.col_idx].unwrap_or(s.default_w),
                min_w: s.min_w,
                max_w: s.max_w,
            });
            self.resize_drag = Some(ResizeDrag::Column {
                table_id: d.table_id,
                start_x: x,
                left,
                right,
            });
            return true;
        }
        false
    }

    pub fn update_resize_drag(&mut self, x: f32) -> bool {
        let Some(drag) = self.resize_drag else {
            return false;
        };
        match drag {
            ResizeDrag::Drawer { start_x, start_w } => {
                let next = (start_w + (start_x - x)).clamp(300.0, 560.0).round();
                if (next - self.drawer_width).abs() >= 1.0 {
                    self.drawer_width = next;
                    return true;
                }
            }
            ResizeDrag::Column {
                table_id,
                start_x,
                left,
                right,
            } => {
                let dx = x - start_x;
                match (left, right) {
                    (Some(l), Some(r)) => {
                        let min_dx = (l.min_w - l.start_w).max(r.start_w - r.max_w);
                        let max_dx = (l.max_w - l.start_w).min(r.start_w - r.min_w);
                        let applied =
                            safe_clamp(safe_clamp(dx, min_dx, max_dx).round(), min_dx, max_dx);
                        let next_l = l.start_w + applied;
                        let next_r = r.start_w - applied;
                        let row = &mut self.col_widths[table_id as usize];
                        if row[l.col_idx].unwrap_or(l.start_w) != next_l
                            || row[r.col_idx].unwrap_or(r.start_w) != next_r
                        {
                            row[l.col_idx] = Some(next_l);
                            row[r.col_idx] = Some(next_r);
                            return true;
                        }
                    }
                    (Some(l), None) => {
                        let next_l = safe_clamp(l.start_w + dx, l.min_w, l.max_w).round();
                        let slot = &mut self.col_widths[table_id as usize][l.col_idx];
                        if slot.unwrap_or(l.start_w) != next_l {
                            *slot = Some(next_l);
                            return true;
                        }
                    }
                    (None, Some(r)) => {
                        let next_r = safe_clamp(r.start_w - dx, r.min_w, r.max_w).round();
                        let slot = &mut self.col_widths[table_id as usize][r.col_idx];
                        if slot.unwrap_or(r.start_w) != next_r {
                            *slot = Some(next_r);
                            return true;
                        }
                    }
                    (None, None) => {}
                }
            }
        }
        false
    }

    pub fn stop_resize_drag(&mut self) {
        self.resize_drag = None;
    }

    pub(crate) fn metric_order_insert_idx(
        y: f32,
        card_y: f32,
        row_h: f32,
        row_count: usize,
    ) -> usize {
        if row_count == 0 || row_h <= 0.0 {
            return 0;
        }
        let rel = (y - card_y) / row_h;
        if rel <= 0.5 {
            0
        } else {
            ((rel + 0.5).floor() as usize).min(row_count)
        }
    }

    pub(crate) fn metric_order_drop_target(
        origin_vis_idx: usize,
        target_insert_idx: usize,
        row_count: usize,
    ) -> Option<usize> {
        if row_count <= 1 || origin_vis_idx >= row_count {
            return None;
        }
        let insert = target_insert_idx.min(row_count);
        if insert == origin_vis_idx || insert == origin_vis_idx + 1 {
            return None;
        }
        let dest = if insert > origin_vis_idx {
            insert - 1
        } else {
            insert
        };
        Some(dest.min(row_count - 1))
    }

    /// Arms or starts a drag-to-reorder gesture inside the Settings metric-order card.
    /// Pressing on the checkbox returns `false` so normal checkbox toggle hit-testing handles it.
    pub fn start_metric_order_drag(&mut self, x: f32, y: f32) -> bool {
        if self.active_tab != ActiveTab::Settings
            || self.any_overlay_open()
            || self.is_context_menu_open()
        {
            return false;
        }
        let Some(layout) = self.metric_order_card else {
            return false;
        };
        if layout.row_count <= 1 || !layout.card.contains(x, y) {
            return false;
        }
        // Checkbox presses toggle visibility directly rather than starting a drag.
        if x >= layout.checkbox_x - 4.0 && x <= layout.checkbox_x + layout.checkbox_w + 4.0 {
            return false;
        }
        let vis_idx = ((y - layout.card.y) / layout.row_h).floor() as isize;
        if vis_idx < 0 || (vis_idx as usize) >= layout.row_count {
            return false;
        }
        let vis_idx = vis_idx as usize;
        let started_on_grip = x <= layout.grip_end_x;
        let row_top = layout.card.y + vis_idx as f32 * layout.row_h;
        let target_insert_idx =
            Self::metric_order_insert_idx(y, layout.card.y, layout.row_h, layout.row_count);
        self.metric_order_drag = Some(MetricOrderDragState {
            metric: layout.metrics[vis_idx],
            is_taskbar: layout.is_taskbar,
            start_y: y,
            current_y: y,
            pointer_offset_y: (y - row_top).clamp(0.0, layout.row_h),
            origin_vis_idx: vis_idx,
            target_insert_idx,
            card_y: layout.card.y,
            row_h: layout.row_h,
            row_count: layout.row_count,
            active: started_on_grip,
            started_on_grip,
        });
        true
    }

    /// Updates an armed or active metric-order drag as the pointer moves.
    pub fn update_metric_order_drag(&mut self, y: f32) -> bool {
        let Some(drag) = &mut self.metric_order_drag else {
            return false;
        };
        drag.current_y = y;
        if !drag.active && (y - drag.start_y).abs() >= METRIC_DRAG_DEADZONE_PX {
            drag.active = true;
        }
        drag.target_insert_idx =
            Self::metric_order_insert_idx(y, drag.card_y, drag.row_h, drag.row_count);
        true
    }

    /// Completes a metric-order drag on pointer up. Returns `UiAction::ReorderWidgetMetric`
    /// if an active drag moved the row to a different visible slot, or `UiAction::None`.
    pub fn finish_metric_order_drag(&mut self, y: f32) -> UiAction {
        let Some(mut drag) = self.metric_order_drag.take() else {
            return UiAction::None;
        };
        drag.current_y = y;
        drag.target_insert_idx =
            Self::metric_order_insert_idx(y, drag.card_y, drag.row_h, drag.row_count);
        if !drag.active {
            return UiAction::None;
        }
        let Some(target_visible_idx) = Self::metric_order_drop_target(
            drag.origin_vis_idx,
            drag.target_insert_idx,
            drag.row_count,
        ) else {
            return UiAction::None;
        };
        UiAction::ReorderWidgetMetric {
            metric: drag.metric,
            target_visible_idx,
            is_taskbar: drag.is_taskbar,
        }
    }

    /// Cancels any armed or active metric-order drag cleanly.
    pub fn cancel_metric_order_drag(&mut self) -> bool {
        self.metric_order_drag.take().is_some()
    }

    pub fn is_metric_order_drag_active(&self) -> bool {
        self.metric_order_drag.is_some_and(|d| d.active)
    }

    pub fn is_metric_order_row_hover(&self, x: f32, y: f32) -> bool {
        if self.active_tab != ActiveTab::Settings
            || self.any_overlay_open()
            || self.is_context_menu_open()
        {
            return false;
        }
        self.metric_order_card
            .is_some_and(|layout| layout.row_count > 1 && layout.card.contains(x, y))
    }

    #[cfg(test)]
    pub fn metric_order_drag_state(&self) -> Option<MetricOrderDragState> {
        self.metric_order_drag
    }

    pub fn reset_divider_at(&mut self, x: f32, y: f32) -> bool {
        if self.any_overlay_open() {
            return false;
        }
        if let Some(d) = self
            .col_dividers
            .iter()
            .find(|d| (x - d.x).abs() <= 6.0 && y >= d.y0 && y <= d.y1)
            .copied()
        {
            if let Some(l) = d.left {
                self.col_widths[d.table_id as usize][l.col_idx] = None;
            }
            if let Some(r) = d.right {
                self.col_widths[d.table_id as usize][r.col_idx] = None;
            }
            return true;
        }
        false
    }

    pub(crate) fn col_w(&self, table_id: u8, col_idx: usize, default_w: f32) -> f32 {
        self.col_widths[table_id as usize][col_idx].unwrap_or(default_w)
    }

    pub(crate) fn draw_static_col_divider(&self, x: f32, hdr: Rect) {
        self.draw_col_divider_line(x, hdr, false);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_sortable_col_header(
        &mut self,
        state: &AppState,
        col: SortColumn,
        label: &str,
        rect: Rect,
        style: FontStyle,
        align: TextAlign,
        inset_left: bool,
        inset_right: bool,
    ) {
        let t = self.theme;
        let active = state.sort == col;
        let hit_x = rect.x + if inset_left { 6.0 } else { 0.0 };
        let hit_r_edge = rect.x + rect.w - if inset_right { 6.0 } else { 0.0 };
        let hit_rect = Rect::new(hit_x, rect.y, (hit_r_edge - hit_x).max(4.0), rect.h);
        let hovered = !self.any_overlay_open()
            && !self.col_menu_open
            && !self.is_resize_hover(self.hover_pos.0, self.hover_pos.1)
            && hit_rect.contains(self.hover_pos.0, self.hover_pos.1);

        if hovered && !active {
            self.painter.fill_rounded_rect(
                Rect::new(
                    hit_rect.x + 2.0,
                    rect.y + 2.0,
                    (hit_rect.w - 4.0).max(4.0),
                    (rect.h - 4.0).max(4.0),
                ),
                5.0,
                &t.hover,
            );
        }

        let text_color = if active {
            t.text_1
        } else if hovered {
            t.text_2
        } else {
            t.text_3
        };
        let text_rect = if align == TextAlign::Left {
            Rect::new(rect.x + 12.0, rect.y, (rect.w - 12.0).max(20.0), rect.h)
        } else if align == TextAlign::Right {
            let inset = crate::tabs::metric_inset(rect.w);
            Rect::new(rect.x, rect.y, rect.w - inset, rect.h)
        } else {
            rect
        };

        if active {
            let arrow = if state.sort_asc { "▴" } else { "▾" };
            let mut fmt_buf = std::mem::take(&mut self.fmt_buf);
            let text = format_text(&mut fmt_buf, format_args!("{label} {arrow}"));
            if align == TextAlign::Right
                && self.painter.measure_text_width(text, style).ceil() > text_rect.w
            {
                self.painter.draw_fitted_text(text, rect, text_color);
            } else {
                self.painter
                    .draw_text(text, text_rect, style, align, &text_color);
            }
            self.fmt_buf = fmt_buf;
        } else if align == TextAlign::Right
            && self.painter.measure_text_width(label, style).ceil() > text_rect.w
        {
            self.painter.draw_fitted_text(label, rect, text_color);
        } else {
            self.painter
                .draw_text(label, text_rect, style, align, &text_color);
        }

        self.push_hit(hit_rect, UiAction::SortBy(col));
    }

    pub(crate) fn draw_col_divider_line(&self, x: f32, hdr: Rect, highlight: bool) {
        let t = self.theme;
        let line_x = x.round() + 0.5;
        let y0 = (hdr.y + 6.0).round();
        let y1 = (hdr.y + hdr.h - 6.0).round();
        self.painter.draw_line(
            line_x,
            y0,
            line_x,
            y1,
            1.0,
            &if highlight { t.ink } else { t.border },
        );
    }

    pub(crate) fn push_col_divider(
        &mut self,
        x: f32,
        hdr: Rect,
        table_id: u8,
        left: Option<ColSide>,
        right: Option<ColSide>,
    ) {
        let is_dragging = matches!(
            self.resize_drag,
            Some(ResizeDrag::Column {
                table_id: tid,
                left: dl,
                right: dr,
                ..
            }) if tid == table_id
                && dl.map(|s| s.col_idx) == left.map(|s| s.col_idx)
                && dr.map(|s| s.col_idx) == right.map(|s| s.col_idx)
        );
        let is_hovered = !self.any_overlay_open()
            && !self.col_menu_open
            && self.resize_drag.is_none()
            && (self.hover_pos.0 - x).abs() <= 6.0
            && self.hover_pos.1 >= hdr.y
            && self.hover_pos.1 <= hdr.y + hdr.h;
        self.draw_col_divider_line(x, hdr, is_dragging || is_hovered);
        self.col_dividers.push(ColDivider {
            x,
            y0: hdr.y,
            y1: hdr.y + hdr.h,
            table_id,
            left,
            right,
        });
    }

    pub fn ensure_row_visible(&mut self, row_index: usize) {
        if self.list_scroll.viewport.h <= 0.0 {
            return;
        }
        let stride = self.row_height() + 1.0;
        let top = row_index as f32 * stride;
        let bottom = top + self.row_height() + 4.0;
        if top < self.list_scroll.target {
            self.list_scroll.target = top;
        } else if bottom > self.list_scroll.target + self.list_scroll.viewport.h {
            self.list_scroll.target = (bottom - self.list_scroll.viewport.h).max(0.0);
        }
    }

    pub fn start_scrollbar_drag(&mut self, x: f32, y: f32) -> bool {
        if self.any_overlay_open() || self.col_menu_open {
            return false;
        }
        #[cfg(feature = "plus")]
        if self.in_kernel_driver_list() && self.plus.kernel_driver_detail_scroll.start_drag(x, y) {
            return true;
        }
        if self.active_tab == ActiveTab::Performance && self.perf_nav_scroll.start_drag(x, y) {
            return true;
        }
        (self.active_tab == ActiveTab::Processes && self.process_hscroll.start_drag(x, y))
            || (self.active_tab == ActiveTab::Performance
                && self.active_metric == PerfMetric::History
                && self.history_view_mode == HistoryViewMode::ProcessWatch
                && self.watch_hscroll.start_drag(x, y))
            || self.list_scroll.start_drag(x, y)
    }

    pub fn drag_scrollbar(&mut self, y: f32) -> bool {
        #[cfg(feature = "plus")]
        if self.in_kernel_driver_list() && self.plus.kernel_driver_detail_scroll.drag(y) {
            return true;
        }
        self.perf_nav_scroll.drag(y) || self.list_scroll.drag(y)
    }

    pub fn stop_scrollbar_drag(&mut self) {
        #[cfg(feature = "plus")]
        self.plus.kernel_driver_detail_scroll.stop_drag();
        self.process_hscroll.stop_drag();
        self.watch_hscroll.stop_drag();
        self.list_scroll.stop_drag();
        self.perf_nav_scroll.stop_drag();
    }
}
