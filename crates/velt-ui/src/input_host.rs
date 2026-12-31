//! Host adapter between `VeltUi`'s raw input buffers and the pure
//! `components::text_input` component state.
//!
//! Keeping caret/selection/drag routing here lets lib.rs stay focused on
//! application state while the input widget remains independently testable.

use super::*;

impl VeltUi {
    pub fn is_text_input_at(&self, x: f32, y: f32) -> bool {
        if self.palette_open {
            return self.text_input_layouts[InputSlot::Palette.index()]
                .hit_rect
                .contains(x, y);
        }
        self.text_input_rects.iter().any(|r| r.contains(x, y))
    }

    pub fn has_focused_text_input(&self) -> bool {
        self.palette_open
            || match self.focused_input {
                FocusedInput::None => false,
                FocusedInput::RunInput => self.run_modal_open,
                _ => true,
            }
    }

    pub(crate) fn active_input_slot(&self) -> Option<InputSlot> {
        if self.palette_open {
            Some(InputSlot::Palette)
        } else if matches!(self.focused_input, FocusedInput::RunInput) && !self.run_modal_open {
            None
        } else {
            self.focused_input.slot()
        }
    }

    pub(crate) fn input_text_len(&self, slot: InputSlot, search_query: &str) -> usize {
        match slot {
            InputSlot::Search => search_query.len(),
            InputSlot::RuleInput => self.rule_input.len(),
            InputSlot::RuleMemory => self.rule_memory_input.len(),
            InputSlot::CustomAccent => self.custom_accent_input.len(),
            InputSlot::SettingsSearch => self.settings_search.len(),
            InputSlot::HunterFile => self.hunter_file_input.len(),
            InputSlot::HunterPort => self.hunter_port_input.len(),
            InputSlot::RunInput => self.run_input.len(),
            InputSlot::PlusWebhookUrl => {
                #[cfg(feature = "plus")]
                {
                    self.plus.webhook_url.len()
                }
                #[cfg(not(feature = "plus"))]
                {
                    0
                }
            }
            InputSlot::PlusRuleTarget => {
                #[cfg(feature = "plus")]
                {
                    self.plus.rule_draft_target.len()
                }
                #[cfg(not(feature = "plus"))]
                {
                    0
                }
            }
            InputSlot::PlusDriverSearch => {
                #[cfg(feature = "plus")]
                {
                    self.plus.driver_search.len()
                }
                #[cfg(not(feature = "plus"))]
                {
                    0
                }
            }
            InputSlot::Palette => self.palette_input.len(),
        }
    }

    pub(crate) fn input_text<'a>(&'a self, slot: InputSlot, search_query: &'a str) -> &'a str {
        match slot {
            InputSlot::Search => search_query,
            InputSlot::RuleInput => &self.rule_input,
            InputSlot::RuleMemory => &self.rule_memory_input,
            InputSlot::CustomAccent => &self.custom_accent_input,
            InputSlot::SettingsSearch => &self.settings_search,
            InputSlot::HunterFile => &self.hunter_file_input,
            InputSlot::HunterPort => &self.hunter_port_input,
            InputSlot::RunInput => &self.run_input,
            InputSlot::PlusWebhookUrl => {
                #[cfg(feature = "plus")]
                {
                    &self.plus.webhook_url
                }
                #[cfg(not(feature = "plus"))]
                {
                    ""
                }
            }
            InputSlot::PlusRuleTarget => {
                #[cfg(feature = "plus")]
                {
                    &self.plus.rule_draft_target
                }
                #[cfg(not(feature = "plus"))]
                {
                    ""
                }
            }
            InputSlot::PlusDriverSearch => {
                #[cfg(feature = "plus")]
                {
                    &self.plus.driver_search
                }
                #[cfg(not(feature = "plus"))]
                {
                    ""
                }
            }
            InputSlot::Palette => &self.palette_input,
        }
    }

    /// Applies a text edit to the active input and routes the independent
    /// component state back into its slot; side effects are limited to inputs
    /// that drive list filtering (scroll reset, palette selection).
    pub(crate) fn edit_active_text(
        &mut self,
        search_query: &mut String,
        edit: impl FnOnce(&mut components::text_input::TextField, &mut String) -> bool,
    ) -> bool {
        let Some(slot) = self.active_input_slot() else {
            return false;
        };
        let mut field = self.text_inputs.field(slot);
        let changed = match slot {
            InputSlot::Search => edit(&mut field, search_query),
            InputSlot::RuleInput => edit(&mut field, &mut self.rule_input),
            InputSlot::RuleMemory => edit(&mut field, &mut self.rule_memory_input),
            InputSlot::CustomAccent => edit(&mut field, &mut self.custom_accent_input),
            InputSlot::SettingsSearch => edit(&mut field, &mut self.settings_search),
            InputSlot::HunterFile => edit(&mut field, &mut self.hunter_file_input),
            InputSlot::HunterPort => edit(&mut field, &mut self.hunter_port_input),
            InputSlot::RunInput => edit(&mut field, &mut self.run_input),
            InputSlot::PlusWebhookUrl => {
                #[cfg(feature = "plus")]
                {
                    let changed = edit(&mut field, &mut self.plus.webhook_url);
                    if changed {
                        self.plus.webhook_url_saved = false;
                    }
                    changed
                }
                #[cfg(not(feature = "plus"))]
                {
                    false
                }
            }
            InputSlot::PlusRuleTarget => {
                #[cfg(feature = "plus")]
                {
                    edit(&mut field, &mut self.plus.rule_draft_target)
                }
                #[cfg(not(feature = "plus"))]
                {
                    false
                }
            }
            InputSlot::PlusDriverSearch => {
                #[cfg(feature = "plus")]
                {
                    let changed = edit(&mut field, &mut self.plus.driver_search);
                    if changed {
                        self.plus.kernel_driver_reveal_selection = true;
                        self.reset_scroll();
                    }
                    changed
                }
                #[cfg(not(feature = "plus"))]
                {
                    false
                }
            }
            InputSlot::Palette => edit(&mut field, &mut self.palette_input),
        };
        if changed {
            self.text_inputs.set_field(slot, field);
            if slot == InputSlot::Palette {
                self.palette_glider = Default::default();
                self.palette_selected = 0;
            }
            if matches!(
                slot,
                InputSlot::Search | InputSlot::SettingsSearch | InputSlot::HunterPort
            ) {
                self.reset_scroll();
            }
        }
        changed
    }

    pub fn focused_text_is_empty(&self, search_query: &str) -> bool {
        self.active_input_slot()
            .is_none_or(|slot| self.input_text_len(slot, search_query) == 0)
    }

    pub fn clear_focused_text(&mut self, search_query: &mut String) -> bool {
        self.edit_active_text(search_query, |field, text| {
            text.clear();
            field.reset();
            true
        })
    }

    pub fn select_all_focused_text(&mut self, search_query: &str) {
        let Some(slot) = self.active_input_slot() else {
            return;
        };
        let len = self.input_text_len(slot, search_query);
        self.text_inputs.field_mut(slot).select_all(len);
    }

    pub fn clear_focused_selection(&mut self) {
        if let Some(slot) = self.active_input_slot() {
            self.text_inputs.field_mut(slot).clear_selection();
        }
    }

    /// Resets caret/selection after host code replaces an input buffer directly.
    pub fn reset_input_state(&mut self, input: FocusedInput) {
        if let Some(slot) = input.slot() {
            self.text_inputs.field_mut(slot).reset();
        }
    }

    pub fn reset_palette_input_state(&mut self) {
        if self.palette_open {
            self.palette_glider = Default::default();
        }
        self.text_inputs.field_mut(InputSlot::Palette).reset();
    }

    pub fn set_input_selection(
        &mut self,
        input: FocusedInput,
        text: &str,
        anchor: usize,
        caret: usize,
    ) {
        if let Some(slot) = input.slot() {
            self.text_inputs
                .field_mut(slot)
                .set_selection(text, anchor, caret);
        }
    }

    /// Returns the active input's selected text, if a non-empty selection exists.
    pub fn focused_text_selection(&self, search_query: &str) -> Option<String> {
        let slot = self.active_input_slot()?;
        let text = self.input_text(slot, search_query);
        let (s0, s1) = self.text_inputs.field(slot).selection_range(text.len())?;
        Some(text[s0..s1].to_owned())
    }

    /// Deletes the active input's selection (if any) and returns removed text.
    pub fn cut_focused_selection(&mut self, search_query: &mut String) -> Option<String> {
        let selected = self.focused_text_selection(search_query)?;
        if self.edit_active_text(search_query, |field, text| field.delete_selection(text)) {
            Some(selected)
        } else {
            None
        }
    }

    pub fn delete_selected_focused_text(&mut self, search_query: &mut String) -> bool {
        self.edit_active_text(search_query, |field, text| field.delete_selection(text))
    }

    pub fn delete_forward_focused_text(&mut self, search_query: &mut String) -> bool {
        self.edit_active_text(search_query, |field, text| field.delete_forward(text))
    }

    pub fn pop_char_focused_text(&mut self, search_query: &mut String) -> bool {
        self.edit_active_text(search_query, |field, text| field.pop_char(text))
    }

    pub fn pop_word_focused_text(&mut self, search_query: &mut String) -> bool {
        self.edit_active_text(search_query, |field, text| field.pop_word(text))
    }

    pub fn insert_str_focused_text(&mut self, search_query: &mut String, insert: &str) -> bool {
        let Some(slot) = self.active_input_slot() else {
            return false;
        };
        if slot == InputSlot::CustomAccent {
            let mut field = self.text_inputs.field(slot);
            let changed = field.insert_hex_str(&mut self.custom_accent_input, insert);
            if changed {
                self.text_inputs.set_field(slot, field);
            }
            return changed;
        }
        self.edit_active_text(search_query, |field, text| field.insert_str(text, insert))
    }

    pub fn insert_char_focused_text(&mut self, search_query: &mut String, ch: char) -> bool {
        let Some(slot) = self.active_input_slot() else {
            return false;
        };
        if slot == InputSlot::CustomAccent {
            let mut field = self.text_inputs.field(slot);
            let changed = field.insert_hex_char(&mut self.custom_accent_input, ch);
            if changed {
                self.text_inputs.set_field(slot, field);
            }
            return changed;
        }
        self.edit_active_text(search_query, |field, text| field.insert_char(text, ch))
    }

    pub fn move_focused_caret(
        &mut self,
        search_query: &str,
        vk: u16,
        ctrl: bool,
        shift: bool,
    ) -> bool {
        let Some(slot) = self.active_input_slot() else {
            return false;
        };
        let mut field = self.text_inputs.field(slot);
        let changed = match slot {
            InputSlot::Search => field.move_caret(search_query, vk, ctrl, shift),
            InputSlot::RuleInput => field.move_caret(&self.rule_input, vk, ctrl, shift),
            InputSlot::RuleMemory => field.move_caret(&self.rule_memory_input, vk, ctrl, shift),
            InputSlot::CustomAccent => field.move_caret(&self.custom_accent_input, vk, ctrl, shift),
            InputSlot::SettingsSearch => field.move_caret(&self.settings_search, vk, ctrl, shift),
            InputSlot::HunterFile => field.move_caret(&self.hunter_file_input, vk, ctrl, shift),
            InputSlot::HunterPort => field.move_caret(&self.hunter_port_input, vk, ctrl, shift),
            InputSlot::RunInput => field.move_caret(&self.run_input, vk, ctrl, shift),
            InputSlot::PlusWebhookUrl => {
                #[cfg(feature = "plus")]
                {
                    field.move_caret(&self.plus.webhook_url, vk, ctrl, shift)
                }
                #[cfg(not(feature = "plus"))]
                {
                    false
                }
            }
            InputSlot::PlusRuleTarget => {
                #[cfg(feature = "plus")]
                {
                    field.move_caret(&self.plus.rule_draft_target, vk, ctrl, shift)
                }
                #[cfg(not(feature = "plus"))]
                {
                    false
                }
            }
            InputSlot::PlusDriverSearch => {
                #[cfg(feature = "plus")]
                {
                    field.move_caret(&self.plus.driver_search, vk, ctrl, shift)
                }
                #[cfg(not(feature = "plus"))]
                {
                    false
                }
            }
            InputSlot::Palette => field.move_caret(&self.palette_input, vk, ctrl, shift),
        };
        if changed {
            self.text_inputs.set_field(slot, field);
        }
        changed
    }

    pub fn delete_search_selection(&mut self, search_query: &mut String) -> bool {
        if self.focused_input != FocusedInput::Search {
            return false;
        }
        self.delete_selected_focused_text(search_query)
    }

    pub fn delete_forward_search(&mut self, search_query: &mut String) -> bool {
        if self.focused_input != FocusedInput::Search {
            return false;
        }
        self.delete_forward_focused_text(search_query)
    }

    pub fn move_search_caret(
        &mut self,
        search_query: &str,
        vk: u16,
        ctrl: bool,
        shift: bool,
    ) -> bool {
        if self.focused_input != FocusedInput::Search {
            return false;
        }
        self.move_focused_caret(search_query, vk, ctrl, shift)
    }
    pub fn has_text_focus(&self) -> bool {
        self.window_focused && self.has_focused_text_input()
    }

    pub fn reset_caret(&mut self) {
        self.caret_visible = true;
    }

    pub fn toggle_caret(&mut self) -> bool {
        if self.has_text_focus() {
            self.caret_visible = !self.caret_visible;
            true
        } else {
            self.caret_visible = false;
            false
        }
    }

    pub(crate) fn clear_text_input_layouts(&mut self) {
        self.text_input_layouts = [TextInputLayout::EMPTY; InputSlot::COUNT];
    }

    pub(crate) fn register_text_input_layout(
        &mut self,
        slot: InputSlot,
        hit_rect: Rect,
        text_rect: Rect,
        style: FontStyle,
    ) {
        self.text_input_layouts[slot.index()] = TextInputLayout {
            hit_rect,
            text_x: text_rect.x,
            text_w: text_rect.w,
            style,
        };
    }

    /// Draws text, selection, caret, and IME anchor from one component slot.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_input_text(
        &self,
        slot: InputSlot,
        text: &str,
        placeholder: &str,
        rect: Rect,
        style: FontStyle,
        focused: bool,
        alpha: f32,
    ) {
        let field = self.text_inputs.field(slot);
        widgets::draw_text_with_caret_sel(
            &self.painter,
            &self.theme,
            self.window_focused,
            self.caret_visible,
            &self.text_input_overflow[slot.index()],
            &self.active_ime_pos,
            text,
            placeholder,
            rect,
            style,
            focused,
            alpha,
            field.caret_in(text.len()),
            if focused {
                field.selection_range(text.len())
            } else {
                None
            },
        );
    }

    pub fn search_caret(&self, text: &str) -> usize {
        self.text_inputs
            .field(InputSlot::Search)
            .caret_in(text.len())
    }

    pub fn focused_selected_all(&self) -> bool {
        self.active_input_slot()
            .is_some_and(|slot| self.text_inputs.field(slot).is_selected_all())
    }

    pub fn input_selected_all(&self, input: FocusedInput) -> bool {
        input
            .slot()
            .is_some_and(|slot| self.text_inputs.field(slot).is_selected_all())
    }

    pub fn search_selection_range(&self, text_len: usize) -> Option<(usize, usize)> {
        self.text_inputs
            .field(InputSlot::Search)
            .selection_range(text_len)
    }

    pub fn set_search_selection(&mut self, text: &str, anchor: usize, caret: usize) {
        self.text_inputs
            .field_mut(InputSlot::Search)
            .set_selection(text, anchor, caret);
    }

    pub fn sync_search_caret_bounds(&mut self, text: &str) {
        self.text_inputs
            .field_mut(InputSlot::Search)
            .sync_bounds(text);
    }

    pub fn select_all_search(&mut self, text: &str) {
        self.focused_input = FocusedInput::Search;
        self.text_inputs.focus(InputSlot::Search);
        self.text_inputs
            .field_mut(InputSlot::Search)
            .select_all(text.len());
    }

    fn allowed_text_input_slot(&self, slot: InputSlot) -> bool {
        if self.palette_open {
            return slot == InputSlot::Palette;
        }
        if self.run_modal_open {
            return slot == InputSlot::RunInput;
        }
        if self.any_overlay_open() || self.col_menu_open {
            return false;
        }
        !matches!(slot, InputSlot::Palette | InputSlot::RunInput)
    }

    fn text_input_slot_at(
        &self,
        search_query: &str,
        x: f32,
        y: f32,
    ) -> Option<(InputSlot, usize, usize)> {
        for slot in InputSlot::ALL {
            if !self.allowed_text_input_slot(slot) {
                continue;
            }
            let layout = self.text_input_layouts[slot.index()];
            if layout.hit_rect.w <= 0.0 || !layout.hit_rect.contains(x, y) {
                continue;
            }
            let text = self.input_text(slot, search_query);
            let pos = if text.is_empty() || layout.text_w <= 0.0 {
                0
            } else {
                let overflow = self.text_input_overflow[slot.index()].get();
                let rel_x = (x - (layout.text_x - overflow)).clamp(0.0, layout.text_w);
                self.painter.hit_test_text_offset(text, layout.style, rel_x)
            };
            return Some((slot, text.len(), pos));
        }
        None
    }

    fn focus_input_slot(&mut self, slot: InputSlot) {
        if let Some(input) = slot.focused_input() {
            self.set_focused_input(input);
        } else {
            self.permission_focus = None;
            self.focused_input = FocusedInput::None;
            self.text_inputs.focus(slot);
        }
    }

    /// Mouse-down entry for every text input: starts caret placement/selection drag.
    pub fn start_text_input_drag(&mut self, search_query: &str, x: f32, y: f32) -> bool {
        let Some((slot, text_len, pos)) = self.text_input_slot_at(search_query, x, y) else {
            return false;
        };
        self.focus_input_slot(slot);
        self.text_inputs.field_mut(slot).begin_drag(text_len, pos);
        true
    }

    /// Mouse-move entry while dragging selection in any text input.
    pub fn update_text_input_drag(&mut self, search_query: &str, x: f32) -> bool {
        let Some(slot) = self.text_inputs.dragging_slot() else {
            return false;
        };
        let layout = self.text_input_layouts[slot.index()];
        if layout.hit_rect.w <= 0.0 {
            return false;
        }
        let pos = {
            let text = self.input_text(slot, search_query);
            if text.is_empty() || layout.text_w <= 0.0 {
                0
            } else {
                let overflow = self.text_input_overflow[slot.index()].get();
                let rel_x = (x - (layout.text_x - overflow)).clamp(0.0, layout.text_w);
                self.painter.hit_test_text_offset(text, layout.style, rel_x)
            }
        };
        let mut field = self.text_inputs.field(slot);
        let changed = {
            let text = self.input_text(slot, search_query);
            field.drag_to(text, pos)
        };
        if changed {
            self.text_inputs.set_field(slot, field);
        }
        changed
    }

    pub fn stop_text_input_drag(&mut self) {
        self.text_inputs.stop_drags();
    }

    /// Double-click selection for any text input.
    pub fn double_click_text_input(&mut self, search_query: &str, x: f32, y: f32) -> bool {
        let Some((slot, text_len, _)) = self.text_input_slot_at(search_query, x, y) else {
            return false;
        };
        self.focus_input_slot(slot);
        self.text_inputs.field_mut(slot).select_all(text_len);
        true
    }

    pub fn search_hit_test_x(&self, text: &str, x: f32) -> usize {
        let layout = self.text_input_layouts[InputSlot::Search.index()];
        let (text_x, text_w, style) = if layout.text_w > 0.0 {
            (layout.text_x, layout.text_w, layout.style)
        } else if self.search_text_rect.w > 0.0 {
            (
                self.search_text_rect.x,
                self.search_text_rect.w,
                FontStyle::Small,
            )
        } else {
            return 0;
        };
        if text.is_empty() || text_w <= 0.0 {
            return 0;
        }
        let overflow = self.text_input_overflow[InputSlot::Search.index()].get();
        let rel_x = (x - (text_x - overflow)).clamp(0.0, text_w);
        self.painter.hit_test_text_offset(text, style, rel_x)
    }

    pub fn start_search_drag(&mut self, text: &str, x: f32, y: f32) -> bool {
        if self.any_overlay_open() || self.col_menu_open {
            return false;
        }
        let layout = self.text_input_layouts[InputSlot::Search.index()];
        if layout.hit_rect.w <= 0.0 || !layout.hit_rect.contains(x, y) {
            return false;
        }
        let pos = self.search_hit_test_x(text, x);
        self.focus_input_slot(InputSlot::Search);
        self.text_inputs
            .field_mut(InputSlot::Search)
            .begin_drag(text.len(), pos);
        true
    }

    pub fn update_search_drag(&mut self, text: &str, x: f32) -> bool {
        if self.text_inputs.dragging_slot() != Some(InputSlot::Search) {
            return false;
        }
        self.update_text_input_drag(text, x)
    }

    pub fn stop_search_drag(&mut self) {
        self.stop_text_input_drag();
    }
    #[inline(never)]
    pub(crate) fn draw_text_input(&mut self, spec: TextInputSpec<'_>) {
        let r = spec.rect;
        self.painter
            .fill_rounded_rect(r, spec.radius, &fade_color(spec.bg, spec.alpha));
        self.painter
            .stroke_rounded_rect(r, spec.radius, 1.0, &fade_color(spec.border, spec.alpha));
        let right_pad = if spec.clear_action.is_some() {
            spec.pad_right.max(32.0)
        } else {
            spec.pad_right
        };
        let text_rect = Rect::new(
            r.x + spec.pad_left,
            r.y,
            (r.w - spec.pad_left - right_pad).max(0.0),
            r.h,
        );
        let focus_w = if spec.clear_action.is_some() {
            (r.w - 28.0).max(20.0)
        } else {
            r.w
        };
        let slot = spec.input;
        self.register_text_input_layout(
            slot,
            Rect::new(r.x, r.y, focus_w, r.h),
            text_rect,
            spec.font,
        );
        self.draw_input_text(
            slot,
            spec.text,
            spec.placeholder,
            text_rect,
            spec.font,
            spec.focused,
            spec.alpha,
        );
        if let Some(focus_action) = spec.focus_action {
            self.push_hit(Rect::new(r.x, r.y, focus_w, r.h), focus_action);
        }
        self.text_input_rects.push(r);
        if let Some((clear_action, btn_style, allow_hover)) = spec.clear_action {
            let clear_r = match btn_style {
                widgets::CloseBtnStyle::Pill => {
                    Rect::new(r.x + r.w - 24.0, r.y + (r.h - 18.0) * 0.5, 18.0, 18.0)
                }
                widgets::CloseBtnStyle::Ghost => {
                    Rect::new(r.x + r.w - 30.0, r.y + (r.h - 22.0) * 0.5, 22.0, 22.0)
                }
            };
            widgets::draw_close_icon_btn(
                &self.painter,
                &self.theme,
                self.hover_pos,
                self.mouse_down,
                allow_hover,
                &mut self.hit_regions,
                clear_r,
                btn_style,
                clear_action,
            );
        }
    }
}
