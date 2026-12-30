//! Keyboard ownership for the topmost visible layer. No system action runs here.
use super::*;

#[derive(Default)]
pub(crate) struct OverlayNavigation {
    pub close: Option<usize>,
    pub(super) close_return: Option<(ActiveTab, FocusedInput)>,
    pub(super) confirm_return: Option<(ActiveTab, FocusedInput)>,
    layer: Option<Layer>,
    pub(super) stop: usize,
    pub(super) onboarding_focus_visible: bool,
    update_focused: bool,
    consume_space: bool,
    pub confirm: Option<usize>,
    pub confirm_action: Option<UiAction>,
    pub page: usize,
    pub pages: usize,
    pub menu: Option<usize>,
    pub submenu: Option<usize>,
    pub messages: VecDeque<String>,
    pub details: Option<usize>,
    copy_status: Option<bool>,
    pub(super) message_copy_focused: bool,
}

fn move_by(current: Option<usize>, length: usize, backwards: bool) -> usize {
    let start = current.unwrap_or(if backwards { 0 } else { length - 1 });
    if backwards {
        (start + length - 1) % length
    } else {
        (start + 1) % length
    }
}

fn menu_step(items: &[ContextMenuItem], focus: Option<usize>, backwards: bool) -> Option<usize> {
    let mut current = focus;
    for _ in 0..items.len() {
        let idx = move_by(current, items.len(), backwards);
        let item = &items[idx];
        if item.enabled && !item.is_header {
            return Some(idx);
        }
        current = Some(idx);
    }
    None
}

fn reveal_menu(items: &[ContextMenuItem], idx: usize, viewport: f32, offset: &mut f32) {
    let bottom = ContextMenuState::compute_items_height(&items[..=idx]);
    let top = bottom - ContextMenuState::item_height(&items[idx]);
    *offset = offset.max(bottom - viewport).min(top).max(0.);
}

impl VeltUi {
    pub fn open_restart_explorer_confirm(&mut self) {
        self.overlay.stop = 0;
        self.col_menu_open = false;
        self.restart_explorer_modal_open = true;
    }

    pub fn swallow_overlay_char(&mut self, ch: char) -> bool {
        if std::mem::take(&mut self.overlay.consume_space) && ch == ' ' {
            return true;
        }
        self.close_modal_open
            || self.onboarding_open
            || (self.update_card_available() && self.overlay.update_focused)
            || self.overlay.details.is_some()
            || self.context_menu.open
            || (!self.palette_open
                && (self.wait_chain_modal.is_some()
                    || self.delete_confirm.is_some()
                    || self.restart_explorer_modal_open
                    || self.col_picker_open
                    || self.col_menu_open
                    || (self.run_modal_open && self.focused_input != FocusedInput::RunInput)))
    }

    pub fn visible_message(&self) -> Option<&str> {
        if self.close_modal_open {
            return None;
        }
        self.overlay
            .messages
            .get(self.overlay.details?)
            .map(String::as_str)
    }

    pub fn set_message_copy_result(&mut self, copied: bool) {
        self.overlay.copy_status = Some(copied);
    }

    pub fn toggle_message_details(&mut self) {
        if self.overlay.details.take().is_none() && self.message_details_available() {
            let active = self
                .toast_details
                .as_deref()
                .or(self.status_toast.as_deref())
                .filter(|_| self.toast_target.is_none());
            let index = match active {
                Some(msg) => match self.overlay.messages.iter().position(|item| item == msg) {
                    Some(index) => index,
                    None => {
                        // A persistent error can outlive its entry in the recent history.
                        let msg = msg.to_owned();
                        self.remember_message(&msg);
                        0
                    }
                },
                None => 0,
            };
            self.overlay.details = (!self.overlay.messages.is_empty()).then_some(index);
            self.overlay.update_focused = false;
        }
        self.overlay.copy_status = None;
        self.overlay.message_copy_focused = false;
        self.overlay.page = 0;
    }

    fn message_details_available(&self) -> bool {
        !self.close_modal_open
            && !self.col_menu_open
            && (!self.any_overlay_open() || self.onboarding_open)
    }

    pub(super) fn remember_message(&mut self, message: &str) {
        if self
            .overlay
            .messages
            .front()
            .is_some_and(|prev| prev == message)
        {
            return;
        }
        // A visible diagnostic remains pinned, even while more events arrive.
        if self.overlay.messages.len() >= 12 {
            if self.overlay.details == Some(11) {
                return;
            }
            self.overlay.messages.pop_back();
        }
        self.overlay.messages.push_front(message.to_owned());
        if let Some(index) = self.overlay.details.as_mut() {
            *index += 1;
        }
    }

    /// None means the focused page owns the event. Some(None) consumes it
    /// without dispatching an action, including before the first focus move.
    pub fn overlay_key(&mut self, vk: u16, shift: bool) -> Option<UiAction> {
        self.sync_overlay_focus();
        let action = self.route_overlay_key(vk, shift);
        self.overlay.consume_space = vk == 32 && action.is_some();
        action
    }

    fn route_overlay_key(&mut self, vk: u16, shift: bool) -> Option<UiAction> {
        let backwards = matches!(vk, 0x25 | 0x26) || (vk == 9 && shift);
        let step = matches!(vk, 9 | 0x25..=0x28);
        let activate = matches!(vk, 13 | 32);
        if self.close_modal_open {
            if vk == 27 {
                return Some(UiAction::CloseModalCancel);
            }
            if step {
                self.overlay.close =
                    Some(move_by(Some(self.overlay.close.unwrap_or(0)), 4, backwards));
            }
            return Some(match (activate, self.overlay.close) {
                (true, Some(0)) => UiAction::CloseModalCancel,
                (true, Some(1)) => UiAction::CloseModalToggleRemember,
                (true, Some(2)) => UiAction::CloseModalMinimizeToTray,
                (true, Some(3)) => UiAction::CloseModalExit,
                _ => UiAction::None,
            });
        }
        if self.update_card_available() && !self.any_overlay_open() && !self.col_menu_open {
            if vk == 0x75 || (vk == 9 && !self.overlay.update_focused && !self.any_input_focused())
            {
                self.overlay.update_focused = !self.overlay.update_focused;
                self.sync_overlay_focus();
                if self.overlay.update_focused && shift {
                    self.overlay.stop = self.stop_count(Layer::Update) - 1;
                }
                return Some(UiAction::None);
            }
            if vk == 27 && !self.any_input_focused() {
                self.overlay.update_focused = false;
                return Some(UiAction::DismissUpdatePopup);
            }
        }
        if let Some(index) = self.overlay.details {
            match vk {
                27 | 0x77 => self.toggle_message_details(),
                9 => self.overlay.message_copy_focused = !self.overlay.message_copy_focused,
                13 | 32 if self.overlay.message_copy_focused => {
                    return Some(UiAction::CopyMessageDetails);
                }
                13 | 32 => self.toggle_message_details(),
                0x25 | 0x27 => {
                    self.overlay.details = Some(move_by(
                        Some(index),
                        self.overlay.messages.len(),
                        vk == 0x27,
                    ));
                    self.overlay.page = 0;
                    self.overlay.copy_status = None;
                }
                0x21 | 0x26 => self.overlay.page = self.overlay.page.saturating_sub(1),
                0x22 | 0x28 => {
                    self.overlay.page =
                        (self.overlay.page + 1).min(self.overlay.pages.saturating_sub(1))
                }
                _ => {}
            }
            return Some(UiAction::None);
        }
        if vk == 0x77 && self.message_details_available() {
            self.toggle_message_details();
            return Some(UiAction::None);
        }
        if let Some(layer) = self.extra_layer() {
            return self.extra_key(layer, vk, shift);
        }
        if self.context_menu.open {
            return Some(self.menu_key(vk, shift));
        }
        if self.palette_open {
            return None;
        }
        if self.delete_confirm.is_some() {
            if vk == 27 {
                return Some(UiAction::CancelDeleteConfirm);
            }
            if step {
                self.overlay.confirm = Some(move_by(
                    Some(self.overlay.confirm.unwrap_or(0)),
                    2,
                    backwards,
                ));
            }
            match vk {
                0x21 => self.overlay.page = self.overlay.page.saturating_sub(1),
                0x22 => {
                    self.overlay.page =
                        (self.overlay.page + 1).min(self.overlay.pages.saturating_sub(1))
                }
                _ => {}
            }
            return Some(match (activate, self.overlay.confirm) {
                (true, Some(0)) => UiAction::CancelDeleteConfirm,
                (true, Some(1)) => self
                    .overlay
                    .confirm_action
                    .clone()
                    .filter(|action| confirmation_matches(self.delete_confirm.as_ref(), action))
                    .unwrap_or(UiAction::None),
                _ => UiAction::None,
            });
        }
        None
    }

    fn menu_key(&mut self, vk: u16, shift: bool) -> UiAction {
        let backwards = vk == 0x26 || (vk == 9 && shift);
        let step = matches!(vk, 9 | 0x26 | 0x28);
        if let Some(parent) = self.context_menu.active_submenu {
            if matches!(vk, 27 | 0x25) {
                self.overlay.menu = Some(parent);
                self.overlay.submenu = None;
                self.context_menu.active_submenu = None;
                self.context_menu.submenu_rect = None;
                return UiAction::None;
            }
            let Some(entry) = self.context_menu.items.get(parent) else {
                self.close_context_menu();
                return UiAction::None;
            };
            let items = &entry.submenu;
            if step {
                self.overlay.submenu = menu_step(items, self.overlay.submenu, backwards);
                if let Some(idx) = self.overlay.submenu {
                    reveal_menu(
                        items,
                        idx,
                        self.height - 2. * (MENU_MARGIN + MENU_PAD),
                        &mut self.context_menu.submenu_scroll_y,
                    );
                }
            } else if matches!(vk, 13 | 32)
                && let Some(item) = self.overlay.submenu.and_then(|i| items.get(i))
                && item.enabled
                && !item.is_header
            {
                return item.action.clone();
            }
            return UiAction::None;
        }
        if vk == 27 {
            return UiAction::CloseContextMenu;
        }
        let items = &self.context_menu.items;
        if step {
            self.overlay.menu = menu_step(items, self.overlay.menu, backwards);
            if let Some(idx) = self.overlay.menu {
                let header = if self.context_menu.title.is_empty() {
                    0.
                } else {
                    28.
                };
                reveal_menu(
                    items,
                    idx,
                    self.height - 2. * (MENU_MARGIN + MENU_PAD) - header,
                    &mut self.context_menu_scroll,
                );
            }
        } else if matches!(vk, 13 | 32 | 0x27)
            && let Some(idx) = self.overlay.menu
            && let Some(item) = items.get(idx)
            && item.enabled
            && !item.is_header
        {
            if !item.submenu.is_empty() {
                self.overlay.submenu = menu_step(&item.submenu, None, false);
                self.open_context_submenu(idx);
            } else if vk != 0x27 {
                return item.action.clone();
            }
        }
        UiAction::None
    }

    pub(super) fn focus_ring(&self, r: Rect) {
        let outset = |n| Rect::new(r.x - n, r.y - n, r.w + n * 2.0, r.h + n * 2.0);
        let focus = &self.theme.focus;
        match self.theme.style() {
            ThemeStyle::Fluent => {
                // The contrasting inner keyline keeps the focus visible over a filled button.
                self.painter
                    .stroke_rounded_rect(outset(2.0), 6.0, 2.0, focus);
                self.painter
                    .stroke_rounded_rect(outset(0.5), 4.5, 1.0, &self.theme.raised);
            }
            ThemeStyle::Neutral => self
                .painter
                .stroke_rounded_rect(outset(3.0), 9.0, 2.0, focus),
            ThemeStyle::Paper => self
                .painter
                .stroke_rounded_rect(outset(2.0), 7.0, 1.5, focus),
        }
    }

    pub(super) fn draw_message_details(&mut self) {
        let Some(index) = self.overlay.details else {
            return;
        };
        let Some(message) = self.overlay.messages.get(index) else {
            return;
        };
        let t = self.theme;
        let card_w = MESSAGE_MODAL_W.min(self.width - 24.0).max(180.0);
        let text_w = card_w - MESSAGE_MODAL_PAD_X * 2.0;
        let wrapped_lines = count_wrapped_lines(&self.painter, message, text_w);
        let layout = MessageModalLayout::for_view(
            wrapped_lines,
            card_w,
            self.height,
            self.painter.font_scale(),
        );
        self.overlay.pages = layout.total_pages;
        self.overlay.page = self.overlay.page.min(layout.total_pages.saturating_sub(1));

        let card = widgets::draw_modal_card(
            &self.painter,
            &t,
            &mut self.hit_regions,
            Rect::new(0., 0., self.width, self.height),
            (layout.card_w, layout.card_h),
            0.28,
            UiAction::ToggleMessageDetails,
        );
        let x = card.x + MESSAGE_MODAL_PAD_X;
        let w = card.w - MESSAGE_MODAL_PAD_X * 2.0;
        let ms = &velt_core::i18n::strings().ui_modals;
        self.painter.draw_text(
            ms.recent_msg_title,
            Rect::new(x, card.y + 16., w, 24.),
            FontStyle::Brand,
            TextAlign::Left,
            &t.text_1,
        );
        self.overlay.pages = draw_message_pages(
            &self.painter,
            message,
            Rect::new(x, card.y + layout.body_y_off, w, layout.body_h),
            self.overlay.page,
            layout.rows_per_page,
            layout.line_h,
            &t.text_1,
        );
        let meta = format_message_meta(
            &mut self.fmt_buf,
            index + 1,
            self.overlay.messages.len(),
            self.overlay.page + 1,
            self.overlay.pages,
        );
        self.painter.draw_text(
            meta,
            Rect::new(x, card.y + layout.meta_y_off, w, layout.line_h),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_2,
        );
        let (status, status_color) = match self.overlay.copy_status {
            Some(true) => (ms.recent_msg_copied, &t.success),
            Some(false) => (ms.recent_msg_copy_failed, &t.danger),
            None => (ms.recent_msg_copy_hint, &t.text_2),
        };
        let footer_y = card.y + layout.footer_y_off;
        let close_w = (self
            .painter
            .measure_text_width(ms.recent_msg_close_hint, FontStyle::Small)
            + 20.0)
            .max(80.0)
            .min(w * 0.45);
        let copy_w = (self
            .painter
            .measure_text_width(ms.recent_msg_copy_btn, FontStyle::Small)
            + 24.0)
            .max(104.0)
            .min(w * 0.5);
        let close = Rect::new(x + w - close_w, footer_y, close_w, layout.button_h);
        let copy = Rect::new(close.x - 8.0 - copy_w, footer_y, copy_w, layout.button_h);
        let inline_w = copy.x - x - 10.0;
        let status_w = self.painter.measure_text_width(status, FontStyle::Small) + 2.0;
        if inline_w >= status_w {
            self.painter.draw_text(
                status,
                Rect::new(x, footer_y, inline_w, layout.button_h),
                FontStyle::Small,
                TextAlign::Left,
                status_color,
            );
        } else if self.overlay.copy_status.is_some() {
            self.painter.draw_text(
                status,
                Rect::new(x, footer_y - layout.line_h - 12.0, w, layout.line_h),
                FontStyle::Small,
                TextAlign::Right,
                status_color,
            );
        }
        self.draw_outline_btn_inner(
            copy,
            ms.recent_msg_copy_btn,
            false,
            false,
            UiAction::CopyMessageDetails,
            true,
            1.,
            FontStyle::Small,
        );
        self.draw_outline_btn_inner(
            close,
            ms.recent_msg_close_hint,
            false,
            false,
            UiAction::ToggleMessageDetails,
            true,
            1.,
            FontStyle::Small,
        );
        self.focus_ring(if self.overlay.message_copy_focused {
            copy
        } else {
            close
        });
    }
}

const MESSAGE_MODAL_W: f32 = 520.0;
const MESSAGE_MODAL_PAD_X: f32 = 18.0;
const MESSAGE_LINE_H: f32 = 20.0;
const MESSAGE_MAX_ROWS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct MessageModalLayout {
    pub card_w: f32,
    pub card_h: f32,
    pub body_y_off: f32,
    pub body_h: f32,
    pub meta_y_off: f32,
    pub footer_y_off: f32,
    pub visible_rows: usize,
    pub total_pages: usize,
    rows_per_page: usize,
    line_h: f32,
    button_h: f32,
}

impl MessageModalLayout {
    #[cfg(test)]
    pub(crate) fn for_line_count(wrapped_lines: usize) -> Self {
        Self::for_view(wrapped_lines, MESSAGE_MODAL_W, 720.0, 1.0)
    }

    fn for_view(wrapped_lines: usize, card_w: f32, view_h: f32, scale: f32) -> Self {
        let lines = wrapped_lines.max(1);
        let line_h = (MESSAGE_LINE_H * scale).ceil().max(MESSAGE_LINE_H);
        let body_y_off = (30.0 + line_h).max(50.0);
        let button_h = (line_h + 10.0).max(30.0);
        let chrome = body_y_off + line_h + button_h + 44.0;
        let rows_per_page =
            (((view_h - chrome - 24.0) / line_h).floor() as usize).clamp(1, MESSAGE_MAX_ROWS);
        let visible_rows = lines.min(rows_per_page);
        let total_pages = lines.div_ceil(rows_per_page);
        let body_h = visible_rows as f32 * line_h;
        let meta_y_off = body_y_off + body_h + 14.0;
        let footer_y_off = meta_y_off + line_h + 14.0;
        let card_h = footer_y_off + button_h + 16.0;
        Self {
            card_w,
            card_h,
            body_y_off,
            body_h,
            meta_y_off,
            footer_y_off,
            visible_rows,
            total_pages,
            rows_per_page,
            line_h,
            button_h,
        }
    }
}

pub(crate) fn format_message_meta(
    buf: &mut String,
    msg_num: usize,
    msg_total: usize,
    page_num: usize,
    total_pages: usize,
) -> &str {
    let ms = &velt_core::i18n::strings().ui_modals;
    if total_pages > 1 {
        format_text(
            buf,
            format_args!(
                "{}{msg_num}/{msg_total}{}{page_num}/{total_pages}",
                ms.recent_msg_pager_msg, ms.recent_msg_pager_page
            ),
        )
    } else {
        format_text(
            buf,
            format_args!("{}{msg_num}/{msg_total}", ms.recent_msg_pager_msg),
        )
    }
}

// Conservative character budget plus measured wrapping handles paths with no spaces.
// Page through all Unicode scalar boundaries; never truncate the original clipboard data.
fn for_each_wrapped_line(
    painter: &Painter,
    text: &str,
    max_w: f32,
    mut visit: impl FnMut(usize, &str),
) -> usize {
    let mut line = 0;
    for paragraph in text.split('\n') {
        let mut tail = paragraph;
        loop {
            let mut end = tail.char_indices().nth(52).map_or(tail.len(), |(n, _)| n);
            while end > 0 && painter.measure_text_width(&tail[..end], FontStyle::Small) > max_w - 4.
            {
                let prev = tail[..end].char_indices().next_back().map_or(0, |(i, _)| i);
                if prev == 0 {
                    break;
                }
                end = prev;
            }
            // Prefer a nearby word boundary over splitting an English word. Leave
            // unbroken paths and CJK text free to wrap at the measured boundary.
            if end < tail.len()
                && !tail[end..].starts_with(char::is_whitespace)
                && let Some((space, _)) = tail[..end]
                    .char_indices()
                    .rfind(|(_, ch)| ch.is_whitespace())
                && space > 0
                && end - space < 12
            {
                end = space;
            }
            visit(line, &tail[..end]);
            line += 1;
            if end == tail.len() {
                break;
            }
            tail = tail[end..].trim_start();
        }
    }
    line
}

pub(super) fn count_wrapped_lines(painter: &Painter, text: &str, max_w: f32) -> usize {
    for_each_wrapped_line(painter, text, max_w, |_, _| {})
}

pub(super) fn draw_pages(
    painter: &Painter,
    text: &str,
    area: Rect,
    page: usize,
    rows: usize,
    color: &D2D1_COLOR_F,
) -> usize {
    draw_message_pages(painter, text, area, page, rows, MESSAGE_LINE_H, color)
}

fn draw_message_pages(
    painter: &Painter,
    text: &str,
    area: Rect,
    page: usize,
    rows: usize,
    line_h: f32,
    color: &D2D1_COLOR_F,
) -> usize {
    let line = for_each_wrapped_line(painter, text, area.w, |idx, slice| {
        if idx / rows == page {
            painter.draw_text(
                slice,
                Rect::new(
                    area.x,
                    area.y + (idx % rows) as f32 * line_h,
                    area.w,
                    line_h,
                ),
                FontStyle::Small,
                TextAlign::Left,
                color,
            );
        }
    });
    line.div_ceil(rows)
}

/// Only the frontmost layer gets a tab stop. The update card is non-modal:
/// F6 (or Tab on an idle page) visits it, not the first key the user types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Layer {
    Onboarding,
    Update,
    Wait,
    Picker,
    Restart,
    Run,
    Columns,
}

impl VeltUi {
    fn update_card_available(&self) -> bool {
        self.update_popup_visible
            && matches!(
                self.update_status,
                UpdateStatus::Available { .. }
                    | UpdateStatus::ReadyToRestart { .. }
                    | UpdateStatus::Downloading { .. }
            )
    }

    pub(super) fn extra_layer(&self) -> Option<Layer> {
        if self.close_modal_open || self.overlay.details.is_some() {
            return None;
        }
        if self.onboarding_open {
            return Some(Layer::Onboarding);
        }
        if self.update_card_available() && self.overlay.update_focused {
            return Some(Layer::Update);
        }
        if self.context_menu.open || self.palette_open {
            return None;
        }
        if self.wait_chain_modal.is_some() {
            return Some(Layer::Wait);
        }
        if self.delete_confirm.is_some() {
            return None;
        }
        if self.col_picker_open {
            return Some(Layer::Picker);
        }
        if self.restart_explorer_modal_open {
            return Some(Layer::Restart);
        }
        if self.run_modal_open {
            return Some(Layer::Run);
        }
        self.col_menu_open.then_some(Layer::Columns)
    }

    pub(super) fn stop_count(&self, layer: Layer) -> usize {
        match layer {
            Layer::Onboarding => self.onboarding_stop_count(),
            Layer::Update => match self.update_status {
                UpdateStatus::Available { skipped: false, .. } => 4,
                UpdateStatus::Available { .. } => 3,
                _ => 2,
            },
            Layer::Wait => 1,
            Layer::Picker => 7 + tabs::processes::EXTRA_PROC_COLS.len(),
            Layer::Restart => 2,
            Layer::Run => 4,
            Layer::Columns => 10,
        }
    }

    pub(super) fn stop_action(&self, layer: Layer, i: usize) -> UiAction {
        use UiAction as A;
        if i >= self.stop_count(layer) {
            return A::None;
        }
        match layer {
            Layer::Onboarding => self.onboarding_stop_action(i),
            Layer::Update => match i {
                0 => A::DismissUpdatePopup,
                1 => A::OpenReleasePage,
                2 if self.stop_count(layer) == 4 => A::SkipUpdateVersion,
                _ => match &self.update_status {
                    UpdateStatus::Available {
                        download_url: Some(_),
                        sha256sums_url: Some(_),
                        ..
                    } => A::InstallUpdate,
                    _ => A::OpenReleasePage,
                },
            },
            Layer::Wait => A::CloseWaitChainModal,
            Layer::Picker => match i {
                0..=4 => A::ToggleProcCol(i),
                _ if i + 1 == self.stop_count(layer) => A::CloseColPicker,
                _ if i + 2 == self.stop_count(layer) => A::ResetProcCols,
                _ => A::ToggleExtraProcCol(tabs::processes::EXTRA_PROC_COLS[i - 5].bit),
            },
            Layer::Restart => {
                if i == 0 {
                    A::CancelRestartExplorer
                } else {
                    A::ConfirmRestartExplorer
                }
            }
            Layer::Run => [
                A::FocusRunInput,
                A::ToggleRunAsAdmin,
                A::CloseRunModal,
                A::SubmitRunModal,
            ][i]
                .clone(),
            Layer::Columns => match i {
                0 => A::ToggleTreeView,
                1..=5 => A::ToggleProcCol(i - 1),
                6 => A::OpenRunModal,
                7 => A::RequestRestartExplorer,
                8 => A::ExportCsv(ActiveTab::Processes),
                _ => A::ToggleLeakFilter,
            },
        }
    }

    pub(super) fn sync_overlay_focus(&mut self) {
        if !self.update_card_available() || self.any_overlay_open() || self.col_menu_open {
            self.overlay.update_focused = false;
        }
        let layer = self.extra_layer();
        if self.overlay.layer != layer {
            self.overlay.layer = layer;
            self.overlay.stop = 0;
        }
        if let Some(layer) = layer {
            if self.overlay.stop >= self.stop_count(layer) {
                self.overlay.stop = 0;
            }
            if layer == Layer::Run && self.focused_input == FocusedInput::RunInput {
                self.overlay.stop = 0;
            }
        }
    }

    pub(super) fn focused_stop(&self, layer: Layer) -> usize {
        if self.overlay.layer == Some(layer) {
            self.overlay.stop
        } else {
            0
        }
    }

    pub(super) fn focused_hit(&self, layer: Layer) -> Option<usize> {
        let i = self.focused_stop(layer);
        let a = self.stop_action(layer, i);
        // The two release links share a command. Resolve by position in the
        // top card, never by matching a duplicate link in Settings below it.
        let from_end = usize::from(layer == Layer::Update && i == 1 && self.stop_count(layer) > 2);
        self.hit_regions
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, h)| h.action == a && (h.rect.w < self.width || h.rect.h < self.height))
            .nth(from_end)
            .map(|(index, _)| index)
    }

    pub(super) fn draw_extra_focus(&mut self) {
        self.sync_overlay_focus();
        if let Some(layer) = self.extra_layer()
            && !(layer == Layer::Onboarding && !self.overlay.onboarding_focus_visible)
            && let Some(index) = self.focused_hit(layer)
            && self.hit_regions[index].action != UiAction::FocusRunInput
        {
            self.focus_ring(self.hit_regions[index].rect);
        }
    }

    fn extra_key(&mut self, layer: Layer, vk: u16, shift: bool) -> Option<UiAction> {
        use UiAction as A;
        if vk == 27 {
            self.overlay.stop = 0;
            if layer == Layer::Onboarding {
                self.overlay.onboarding_focus_visible = false;
            }
            return Some(match layer {
                Layer::Onboarding => A::SkipOnboarding,
                Layer::Update => {
                    self.overlay.update_focused = false;
                    A::DismissUpdatePopup
                }
                Layer::Wait => A::CloseWaitChainModal,
                Layer::Picker => A::CloseColPicker,
                Layer::Restart => A::CancelRestartExplorer,
                Layer::Run => A::CloseRunModal,
                Layer::Columns => A::ToggleColMenu,
            });
        }
        let edit = layer == Layer::Run
            && self.overlay.stop == 0
            && self.focused_input == FocusedInput::RunInput;
        if edit && !matches!(vk, 9 | 13) {
            return None;
        }
        if vk == 9 || matches!(vk, 0x25..=0x28) {
            let current = if layer == Layer::Onboarding && !self.overlay.onboarding_focus_visible {
                None
            } else {
                Some(self.overlay.stop)
            };
            self.overlay.stop = move_by(
                current,
                self.stop_count(layer),
                vk == 9 && shift || matches!(vk, 0x25 | 0x26),
            );
            if layer == Layer::Onboarding {
                self.overlay.onboarding_focus_visible = true;
            }
            if layer == Layer::Run {
                if self.overlay.stop == 0 {
                    self.set_focused_input(FocusedInput::RunInput);
                } else {
                    self.clear_text_focus();
                }
            }
        } else if matches!(vk, 13 | 32) {
            if layer == Layer::Onboarding && !self.overlay.onboarding_focus_visible {
                return Some(A::None);
            }
            let action = if edit {
                A::SubmitRunModal
            } else {
                self.stop_action(layer, self.overlay.stop)
            };
            if action == A::FocusRunInput {
                self.set_focused_input(FocusedInput::RunInput);
            }
            // Re-arming a restart or reopening a card requires a fresh,
            // deliberate focus move, even when two keys precede a repaint.
            if matches!(
                action,
                A::ConfirmRestartExplorer
                    | A::CancelRestartExplorer
                    | A::CloseRunModal
                    | A::CloseColPicker
                    | A::DismissUpdatePopup
                    | A::SkipUpdateVersion
                    | A::SkipOnboarding
                    | A::CompleteOnboarding
                    | A::OnboardingNextStep
                    | A::OnboardingPrevStep
            ) {
                self.overlay.stop = 0;
            }
            if layer == Layer::Update {
                self.overlay.update_focused = false;
            }
            return Some(action);
        }
        Some(A::None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn isolated_overlay_layers_keep_keyboard_and_character_ownership() -> windows_core::Result<()> {
        let mut ui = VeltUi::new(96)?;
        ui.set_focused_input(FocusedInput::Search);
        ui.open_close_modal();
        ui.dismiss_close_modal();
        assert_eq!(ui.focused_input, FocusedInput::Search);
        ui.open_delete_service_confirm("demo".into());
        ui.cancel_delete_confirm();
        assert_eq!(ui.focused_input, FocusedInput::Search);
        ui.open_restart_explorer_confirm();
        assert_eq!(
            ui.overlay_key(13, false),
            Some(UiAction::CancelRestartExplorer)
        );
        ui.overlay_key(9, true);
        assert_eq!(
            ui.overlay_key(32, false),
            Some(UiAction::ConfirmRestartExplorer)
        );
        assert!(ui.swallow_overlay_char(' '));
        assert_eq!(
            ui.overlay_key(13, false),
            Some(UiAction::CancelRestartExplorer)
        );
        ui.restart_explorer_modal_open = false;
        ui.run_modal_open = true;
        ui.set_focused_input(FocusedInput::RunInput);
        assert_eq!(ui.overlay_key(32, false), None);
        assert!(!ui.swallow_overlay_char(' '));
        assert_eq!(ui.overlay_key(9, false), Some(UiAction::None));
        assert_eq!(ui.overlay_key(32, false), Some(UiAction::ToggleRunAsAdmin));
        assert!(ui.swallow_overlay_char(' '));
        assert!(ui.swallow_overlay_char('x'));
        ui.overlay_key(9, true);
        assert_eq!(ui.focused_input, FocusedInput::RunInput);
        ui.overlay_key(9, true);
        assert_eq!(ui.overlay_key(13, false), Some(UiAction::SubmitRunModal));
        ui.run_modal_open = false;
        ui.col_picker_open = true;
        assert_eq!(ui.overlay_key(32, false), Some(UiAction::ToggleProcCol(0)));
        ui.overlay_key(9, true);
        assert_eq!(ui.overlay_key(13, false), Some(UiAction::CloseColPicker));
        ui.col_picker_open = false;
        ui.col_menu_open = true;
        assert_eq!(ui.overlay_key(32, false), Some(UiAction::ToggleTreeView));
        ui.overlay_key(0x26, false);
        assert_eq!(ui.overlay_key(13, false), Some(UiAction::ToggleLeakFilter));
        ui.col_menu_open = false;
        ui.wait_chain_modal = Some(WaitChainReport {
            key: Default::default(),
            queried_threads: 0,
            failed_threads: 0,
            skipped_threads: 0,
            is_deadlock: false,
            nodes: Vec::new(),
            summary: "模拟等待链".into(),
        });
        assert_eq!(ui.overlay_key(9, true), Some(UiAction::None));
        assert_eq!(
            ui.overlay_key(32, false),
            Some(UiAction::CloseWaitChainModal)
        );
        ui.wait_chain_modal = None;
        ui.update_status = UpdateStatus::Downloading {
            latest_tag: "demo".into(),
        };
        ui.update_popup_visible = true;
        assert_eq!(ui.overlay_key(13, false), None);
        ui.overlay_key(0x75, false);
        assert_eq!(ui.overlay_key(9, false), Some(UiAction::None));
        assert_eq!(ui.overlay_key(13, false), Some(UiAction::OpenReleasePage));
        assert_eq!(
            ui.overlay_key(27, false),
            Some(UiAction::DismissUpdatePopup)
        );
        Ok(())
    }

    #[test]
    fn overlay_navigation_consumes_keys_and_requires_an_explicit_target() -> windows_core::Result<()>
    {
        let mut ui = VeltUi::new(96)?;
        ui.open_close_modal();
        assert_eq!(ui.overlay_key(13, false), Some(UiAction::None));
        assert_eq!(ui.overlay_key(9, true), Some(UiAction::None));
        assert_eq!(ui.overlay_key(32, false), Some(UiAction::CloseModalExit));
        assert_eq!(ui.overlay_key(27, false), Some(UiAction::CloseModalCancel));
        ui.dismiss_close_modal();
        ui.open_delete_service_confirm("sample service".into());
        assert_eq!(ui.overlay_key(13, false), Some(UiAction::None));
        ui.overlay_key(9, false);
        assert_eq!(ui.overlay_key(13, false), Some(UiAction::None));
        ui.overlay.confirm_action = Some(UiAction::ConfirmDeleteService("stale".into()));
        assert_eq!(ui.overlay_key(13, false), Some(UiAction::None));
        ui.overlay.confirm_action = Some(UiAction::ConfirmDeleteService("sample service".into()));
        assert_eq!(ui.overlay_key(13, false), ui.overlay.confirm_action);
        ui.cancel_delete_confirm();
        ui.context_menu.open = true;
        ui.context_menu.items = vec![
            ContextMenuItem::header("section", false),
            ContextMenuItem::action("disabled", "", false, false, false, UiAction::OpenRunModal),
            ContextMenuItem::action("enabled", "", true, false, false, UiAction::OpenPalette),
        ];
        ui.overlay_key(0x28, false);
        assert_eq!(ui.overlay_key(13, false), Some(UiAction::OpenPalette));
        ui.close_context_menu();
        ui.show_toast("诊断详情：".repeat(120));
        ui.clear_toast();
        ui.overlay_key(0x77, false);
        let visible = ui.visible_message().unwrap().to_owned();
        ui.show_toast("更新的消息");
        assert_eq!(ui.visible_message(), Some(visible.as_str()));
        ui.overlay_key(27, false);
        assert!(ui.visible_message().is_none());
        Ok(())
    }

    #[test]
    fn message_modal_layout_adapts_height_and_hides_single_page_hint() -> windows_core::Result<()> {
        let ui = VeltUi::new(96)?;
        let text_w = MESSAGE_MODAL_W - MESSAGE_MODAL_PAD_X * 2.0;

        let short_lines = count_wrapped_lines(&ui.painter, "已设为系统默认任务管理器", text_w);
        assert_eq!(short_lines, 1);
        let short_layout = MessageModalLayout::for_line_count(short_lines);
        assert_eq!(short_layout.visible_rows, 1);
        assert_eq!(short_layout.total_pages, 1);
        assert_eq!(short_layout.body_h, MESSAGE_LINE_H);
        assert!(short_layout.card_h < 200.0);

        let mid_lines = count_wrapped_lines(&ui.painter, "第一行\n第二行\n第三行", text_w);
        assert_eq!(mid_lines, 3);
        let mid_layout = MessageModalLayout::for_line_count(mid_lines);
        assert_eq!(mid_layout.visible_rows, 3);
        assert_eq!(mid_layout.total_pages, 1);
        assert!(mid_layout.card_h > short_layout.card_h);

        let long_msg = "详细诊断信息：服务与进程监控日志记录。".repeat(25);
        let long_lines = count_wrapped_lines(&ui.painter, &long_msg, text_w);
        assert!(long_lines > MESSAGE_MAX_ROWS);
        let long_layout = MessageModalLayout::for_line_count(long_lines);
        assert_eq!(long_layout.visible_rows, MESSAGE_MAX_ROWS);
        assert!(long_layout.total_pages >= 2);
        assert_eq!(long_layout.body_h, MESSAGE_MAX_ROWS as f32 * MESSAGE_LINE_H);
        assert!(long_layout.card_h > mid_layout.card_h);
        assert_eq!(
            long_layout.card_h,
            MessageModalLayout::for_line_count(100).card_h
        );

        let mut buf = String::new();
        let single_meta = format_message_meta(&mut buf, 2, 12, 1, short_layout.total_pages);
        assert_eq!(single_meta, "← → 消息 2/12");
        assert!(!single_meta.contains("PgUp/PgDn"));

        let multi_meta = format_message_meta(&mut buf, 2, 12, 1, long_layout.total_pages);
        assert!(multi_meta.contains("← → 消息 2/12"));
        assert!(multi_meta.contains("PgUp/PgDn 页 1/"));
        Ok(())
    }
}
