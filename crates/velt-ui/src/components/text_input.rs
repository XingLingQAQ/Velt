//! Unified text-input state machine, caret/selection math, and editing operations.
//!
//! This module is pure UI state: it does not know about `VeltUi`, `AppState`,
//! Direct2D, or application actions. Every text field owns an independent
//! [`TextField`] (caret, selection anchor, select-all flag, and drag state), so
//! editing one input can never leak selection state into another input.

/// Identifies which text input control currently holds keyboard focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FocusedInput {
    #[default]
    None,
    Search,
    RuleInput,
    RuleMemory,
    CustomAccent,
    SettingsSearch,
    HunterFile,
    HunterPort,
    RunInput,
    #[cfg(feature = "plus")]
    PlusWebhookUrl,
    #[cfg(feature = "plus")]
    PlusRuleTarget,
    #[cfg(feature = "plus")]
    PlusDriverSearch,
}

impl FocusedInput {
    /// Stable slot used by [`TextInputManager`]; independent from feature flags.
    pub const fn slot(self) -> Option<InputSlot> {
        match self {
            Self::None => None,
            Self::Search => Some(InputSlot::Search),
            Self::RuleInput => Some(InputSlot::RuleInput),
            Self::RuleMemory => Some(InputSlot::RuleMemory),
            Self::CustomAccent => Some(InputSlot::CustomAccent),
            Self::SettingsSearch => Some(InputSlot::SettingsSearch),
            Self::HunterFile => Some(InputSlot::HunterFile),
            Self::HunterPort => Some(InputSlot::HunterPort),
            Self::RunInput => Some(InputSlot::RunInput),
            #[cfg(feature = "plus")]
            Self::PlusWebhookUrl => Some(InputSlot::PlusWebhookUrl),
            #[cfg(feature = "plus")]
            Self::PlusRuleTarget => Some(InputSlot::PlusRuleTarget),
            #[cfg(feature = "plus")]
            Self::PlusDriverSearch => Some(InputSlot::PlusDriverSearch),
        }
    }
}

/// Fixed storage slot for a text input, including the command palette whose
/// visibility is tracked separately from [`FocusedInput`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InputSlot {
    Search,
    RuleInput,
    RuleMemory,
    CustomAccent,
    SettingsSearch,
    HunterFile,
    HunterPort,
    RunInput,
    PlusWebhookUrl,
    PlusRuleTarget,
    PlusDriverSearch,
    Palette,
}

impl InputSlot {
    pub const COUNT: usize = 12;
    pub const ALL: [Self; Self::COUNT] = [
        Self::Search,
        Self::RuleInput,
        Self::RuleMemory,
        Self::CustomAccent,
        Self::SettingsSearch,
        Self::HunterFile,
        Self::HunterPort,
        Self::RunInput,
        Self::PlusWebhookUrl,
        Self::PlusRuleTarget,
        Self::PlusDriverSearch,
        Self::Palette,
    ];

    pub const fn index(self) -> usize {
        match self {
            Self::Search => 0,
            Self::RuleInput => 1,
            Self::RuleMemory => 2,
            Self::CustomAccent => 3,
            Self::SettingsSearch => 4,
            Self::HunterFile => 5,
            Self::HunterPort => 6,
            Self::RunInput => 7,
            Self::PlusWebhookUrl => 8,
            Self::PlusRuleTarget => 9,
            Self::PlusDriverSearch => 10,
            Self::Palette => 11,
        }
    }

    pub const fn focused_input(self) -> Option<FocusedInput> {
        match self {
            Self::Search => Some(FocusedInput::Search),
            Self::RuleInput => Some(FocusedInput::RuleInput),
            Self::RuleMemory => Some(FocusedInput::RuleMemory),
            Self::CustomAccent => Some(FocusedInput::CustomAccent),
            Self::SettingsSearch => Some(FocusedInput::SettingsSearch),
            Self::HunterFile => Some(FocusedInput::HunterFile),
            Self::HunterPort => Some(FocusedInput::HunterPort),
            Self::RunInput => Some(FocusedInput::RunInput),
            #[cfg(feature = "plus")]
            Self::PlusWebhookUrl => Some(FocusedInput::PlusWebhookUrl),
            #[cfg(feature = "plus")]
            Self::PlusRuleTarget => Some(FocusedInput::PlusRuleTarget),
            #[cfg(feature = "plus")]
            Self::PlusDriverSearch => Some(FocusedInput::PlusDriverSearch),
            #[cfg(not(feature = "plus"))]
            Self::PlusWebhookUrl | Self::PlusRuleTarget | Self::PlusDriverSearch => None,
            Self::Palette => None,
        }
    }
}

/// Caret position that snaps to the end of the text on the next edit/draw.
pub const CARET_END: usize = usize::MAX;

/// Owned caret/selection/drag state for one text input (text is stored by host).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextField {
    caret: usize,
    sel_anchor: Option<usize>,
    selected_all: bool,
    dragging: bool,
}

impl Default for TextField {
    fn default() -> Self {
        Self {
            caret: CARET_END,
            sel_anchor: None,
            selected_all: false,
            dragging: false,
        }
    }
}

impl TextField {
    pub const fn new() -> Self {
        Self {
            caret: CARET_END,
            sel_anchor: None,
            selected_all: false,
            dragging: false,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    pub fn caret_in(&self, text_len: usize) -> usize {
        self.caret.min(text_len)
    }

    pub fn selection_range(&self, text_len: usize) -> Option<(usize, usize)> {
        selection_range(
            text_len,
            self.caret_in(text_len),
            self.sel_anchor.map(|a| a.min(text_len)),
            self.selected_all,
        )
    }

    pub fn is_selected_all(&self) -> bool {
        self.selected_all
    }

    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    pub fn sync_bounds(&mut self, text: &str) {
        sync_caret_bounds(text, &mut self.caret, &mut self.sel_anchor);
    }

    pub fn clear_selection(&mut self) {
        self.sel_anchor = None;
        self.selected_all = false;
    }

    pub fn select_all(&mut self, text_len: usize) {
        self.caret = text_len;
        if text_len == 0 {
            self.sel_anchor = None;
            self.selected_all = false;
        } else {
            self.sel_anchor = Some(0);
            self.selected_all = true;
        }
    }

    pub fn set_caret(&mut self, text: &str, caret: usize) {
        self.sync_bounds(text);
        self.caret = clamp_char_boundary(text, caret);
        self.clear_selection();
    }

    pub fn set_selection(&mut self, text: &str, anchor: usize, caret: usize) {
        self.sync_bounds(text);
        self.caret = clamp_char_boundary(text, caret);
        let anchor = clamp_char_boundary(text, anchor);
        self.selected_all = false;
        self.sel_anchor = (anchor != self.caret).then_some(anchor);
    }

    pub fn insert_str(&mut self, text: &mut String, insert: &str) -> bool {
        insert_str_with_caret(
            text,
            &mut self.caret,
            &mut self.sel_anchor,
            &mut self.selected_all,
            insert,
        );
        self.dragging = false;
        true
    }

    pub fn insert_char(&mut self, text: &mut String, ch: char) -> bool {
        insert_char_with_caret(
            text,
            &mut self.caret,
            &mut self.sel_anchor,
            &mut self.selected_all,
            ch,
        );
        self.dragging = false;
        true
    }

    pub fn pop_char(&mut self, text: &mut String) -> bool {
        pop_char_with_caret(
            text,
            &mut self.caret,
            &mut self.sel_anchor,
            &mut self.selected_all,
        );
        self.dragging = false;
        true
    }

    pub fn pop_word(&mut self, text: &mut String) -> bool {
        pop_word_with_caret(
            text,
            &mut self.caret,
            &mut self.sel_anchor,
            &mut self.selected_all,
        );
        self.dragging = false;
        true
    }

    pub fn delete_forward(&mut self, text: &mut String) -> bool {
        self.dragging = false;
        delete_forward_with_caret(
            text,
            &mut self.caret,
            &mut self.sel_anchor,
            &mut self.selected_all,
        )
    }

    pub fn delete_selection(&mut self, text: &mut String) -> bool {
        self.dragging = false;
        delete_selection(
            text,
            &mut self.caret,
            &mut self.sel_anchor,
            &mut self.selected_all,
        )
    }

    pub fn move_caret(&mut self, text: &str, vk: u16, ctrl: bool, shift: bool) -> bool {
        self.dragging = false;
        move_caret_in_text(
            text,
            &mut self.caret,
            &mut self.sel_anchor,
            &mut self.selected_all,
            vk,
            ctrl,
            shift,
        )
    }

    /// Starts a selection drag at `pos`; a click without movement collapses to
    /// a caret on [`Self::end_drag`].
    pub fn begin_drag(&mut self, text_len: usize, pos: usize) {
        self.caret = pos.min(text_len);
        self.sel_anchor = Some(self.caret);
        self.selected_all = false;
        self.dragging = true;
    }

    /// Extends the active drag selection to `pos`; returns whether the caret moved.
    pub fn drag_to(&mut self, text: &str, pos: usize) -> bool {
        if !self.dragging {
            return false;
        }
        self.sync_bounds(text);
        let next = clamp_char_boundary(text, pos);
        let changed = next != self.caret;
        self.caret = next;
        self.selected_all = false;
        changed
    }

    /// Ends a drag; a zero-width drag becomes a plain caret and keeps no anchor.
    pub fn end_drag(&mut self) {
        if self.dragging {
            self.dragging = false;
            if self.sel_anchor == Some(self.caret) {
                self.sel_anchor = None;
            }
        }
    }

    /// Hex accent input: respects caret/selection and caps the buffer at seven bytes.
    pub fn insert_hex_str(&mut self, text: &mut String, input: &str) -> bool {
        self.delete_selection(text);
        self.sync_bounds(text);
        let mut changed = false;
        let mut caret = self.caret.min(text.len());
        for ch in input.chars() {
            if ch != '#' && !ch.is_ascii_hexdigit() {
                continue;
            }
            if text.len() >= 7 {
                break;
            }
            let ch = ch.to_ascii_uppercase();
            text.insert(caret, ch);
            caret += ch.len_utf8();
            changed = true;
        }
        self.caret = caret;
        self.clear_selection();
        self.dragging = false;
        changed
    }

    /// Hex accent input: filters one character and respects caret/selection.
    pub fn insert_hex_char(&mut self, text: &mut String, ch: char) -> bool {
        if ch != '#' && !ch.is_ascii_hexdigit() {
            return false;
        }
        self.delete_selection(text);
        self.sync_bounds(text);
        if text.len() >= 7 {
            return false;
        }
        let ch = ch.to_ascii_uppercase();
        let mut caret = self.caret.min(text.len());
        text.insert(caret, ch);
        caret += ch.len_utf8();
        self.caret = caret;
        self.clear_selection();
        self.dragging = false;
        true
    }
}

/// Independent state for every registered text input.
#[derive(Debug, Clone)]
pub struct TextInputManager {
    fields: [TextField; InputSlot::COUNT],
}

impl Default for TextInputManager {
    fn default() -> Self {
        Self {
            fields: [TextField::new(); InputSlot::COUNT],
        }
    }
}

impl TextInputManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn field(&self, slot: InputSlot) -> TextField {
        self.fields[slot.index()]
    }

    pub fn set_field(&mut self, slot: InputSlot, field: TextField) {
        self.fields[slot.index()] = field;
    }

    pub fn field_mut(&mut self, slot: InputSlot) -> &mut TextField {
        &mut self.fields[slot.index()]
    }

    /// Clears selection/drag in every slot and resets `slot` to "caret at end".
    pub fn focus(&mut self, slot: InputSlot) {
        for field in &mut self.fields {
            field.dragging = false;
            field.clear_selection();
        }
        self.fields[slot.index()] = TextField::new();
    }

    pub fn clear_selection(&mut self) {
        for field in &mut self.fields {
            field.dragging = false;
            field.clear_selection();
        }
    }

    pub fn stop_drags(&mut self) {
        for field in &mut self.fields {
            field.end_drag();
        }
    }

    pub fn dragging_slot(&self) -> Option<InputSlot> {
        InputSlot::ALL
            .into_iter()
            .find(|slot| self.fields[slot.index()].is_dragging())
    }
}

pub fn clamp_char_boundary(text: &str, idx: usize) -> usize {
    let mut i = idx.min(text.len());
    while i > 0 && !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}

pub fn prev_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    if i == 0 {
        return 0;
    }
    i -= 1;
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

pub fn next_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    if i >= s.len() {
        return s.len();
    }
    i += 1;
    while i < s.len() && !s.is_char_boundary(i) {
        i += 1;
    }
    i
}

pub fn prev_word_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 {
        let p = prev_char_boundary(s, i);
        if s[p..i].chars().next().is_some_and(char::is_whitespace) {
            i = p;
        } else {
            break;
        }
    }
    if i == 0 {
        return 0;
    }
    let is_word =
        |c: char| c.is_ascii_alphanumeric() || c == '_' || (!c.is_ascii() && !c.is_whitespace());
    let p0 = prev_char_boundary(s, i);
    let last_word = s[p0..i].chars().next().is_some_and(is_word);
    while i > 0 {
        let p = prev_char_boundary(s, i);
        let ch = s[p..i].chars().next();
        if ch.is_some_and(|c| !c.is_whitespace() && is_word(c) == last_word) {
            i = p;
        } else {
            break;
        }
    }
    i
}

pub fn next_word_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    let is_word =
        |c: char| c.is_ascii_alphanumeric() || c == '_' || (!c.is_ascii() && !c.is_whitespace());
    if i < s.len() {
        let n0 = next_char_boundary(s, i);
        if let Some(first) = s[i..n0].chars().next()
            && !first.is_whitespace()
        {
            let first_word = is_word(first);
            while i < s.len() {
                let n = next_char_boundary(s, i);
                if s[i..n]
                    .chars()
                    .next()
                    .is_some_and(|c| !c.is_whitespace() && is_word(c) == first_word)
                {
                    i = n;
                } else {
                    break;
                }
            }
        }
    }
    while i < s.len() {
        let n = next_char_boundary(s, i);
        if s[i..n].chars().next().is_some_and(char::is_whitespace) {
            i = n;
        } else {
            break;
        }
    }
    i
}

pub fn pop_word_segment(s: &mut String) {
    while s.chars().next_back().is_some_and(char::is_whitespace) {
        s.pop();
    }
    let Some(last) = s.chars().next_back() else {
        return;
    };
    let is_word =
        |c: char| c.is_ascii_alphanumeric() || c == '_' || (!c.is_ascii() && !c.is_whitespace());
    if is_word(last) {
        while s.chars().next_back().is_some_and(is_word) {
            s.pop();
        }
    } else {
        while s
            .chars()
            .next_back()
            .is_some_and(|c| !c.is_whitespace() && !is_word(c))
        {
            s.pop();
        }
    }
}

pub fn sync_caret_bounds(text: &str, caret: &mut usize, sel_anchor: &mut Option<usize>) {
    let clamp_boundary = |idx: usize| -> usize { clamp_char_boundary(text, idx) };
    *caret = clamp_boundary(*caret);
    if let Some(a) = *sel_anchor {
        *sel_anchor = Some(clamp_boundary(a));
    }
}

pub fn selection_range(
    text_len: usize,
    caret: usize,
    sel_anchor: Option<usize>,
    selected_all: bool,
) -> Option<(usize, usize)> {
    if selected_all && text_len > 0 {
        return Some((0, text_len));
    }
    let anchor = sel_anchor?.min(text_len);
    let caret = caret.min(text_len);
    if anchor != caret {
        Some((anchor.min(caret), anchor.max(caret)))
    } else {
        None
    }
}

pub fn select_all_text(
    text: &str,
    caret: &mut usize,
    sel_anchor: &mut Option<usize>,
    selected_all: &mut bool,
) {
    *caret = text.len();
    if text.is_empty() {
        *sel_anchor = None;
        *selected_all = false;
    } else {
        *sel_anchor = Some(0);
        *selected_all = true;
    }
}

pub fn delete_selection(
    text: &mut String,
    caret: &mut usize,
    sel_anchor: &mut Option<usize>,
    selected_all: &mut bool,
) -> bool {
    sync_caret_bounds(text, caret, sel_anchor);
    let Some((s0, s1)) = selection_range(text.len(), *caret, *sel_anchor, *selected_all) else {
        return false;
    };
    text.replace_range(s0..s1, "");
    *caret = s0;
    *sel_anchor = None;
    *selected_all = false;
    true
}

pub fn pop_char_with_caret(
    text: &mut String,
    caret: &mut usize,
    sel_anchor: &mut Option<usize>,
    selected_all: &mut bool,
) -> bool {
    if delete_selection(text, caret, sel_anchor, selected_all) {
        return true;
    }
    sync_caret_bounds(text, caret, sel_anchor);
    if *caret > 0 {
        let prev = prev_char_boundary(text, *caret);
        text.replace_range(prev..*caret, "");
        *caret = prev;
        *sel_anchor = None;
    }
    true
}

pub fn pop_word_with_caret(
    text: &mut String,
    caret: &mut usize,
    sel_anchor: &mut Option<usize>,
    selected_all: &mut bool,
) -> bool {
    if delete_selection(text, caret, sel_anchor, selected_all) {
        return true;
    }
    sync_caret_bounds(text, caret, sel_anchor);
    let prev = prev_word_boundary(text, *caret);
    if prev < *caret {
        text.replace_range(prev..*caret, "");
        *caret = prev;
        *sel_anchor = None;
    }
    true
}

pub fn delete_forward_with_caret(
    text: &mut String,
    caret: &mut usize,
    sel_anchor: &mut Option<usize>,
    selected_all: &mut bool,
) -> bool {
    if delete_selection(text, caret, sel_anchor, selected_all) {
        return true;
    }
    sync_caret_bounds(text, caret, sel_anchor);
    if *caret < text.len() {
        let next = next_char_boundary(text, *caret);
        text.replace_range(*caret..next, "");
        *sel_anchor = None;
        return true;
    }
    false
}

pub fn insert_str_with_caret(
    text: &mut String,
    caret: &mut usize,
    sel_anchor: &mut Option<usize>,
    selected_all: &mut bool,
    insert: &str,
) {
    sync_caret_bounds(text, caret, sel_anchor);
    let (s0, s1) = if *selected_all {
        (0, text.len())
    } else {
        selection_range(text.len(), *caret, *sel_anchor, false).unwrap_or((*caret, *caret))
    };
    text.replace_range(s0..s1, insert);
    *caret = s0 + insert.len();
    *sel_anchor = None;
    *selected_all = false;
}

pub fn insert_char_with_caret(
    text: &mut String,
    caret: &mut usize,
    sel_anchor: &mut Option<usize>,
    selected_all: &mut bool,
    ch: char,
) {
    let mut enc = [0u8; 4];
    let s = ch.encode_utf8(&mut enc);
    insert_str_with_caret(text, caret, sel_anchor, selected_all, s);
}

pub fn move_caret_in_text(
    text: &str,
    caret: &mut usize,
    sel_anchor: &mut Option<usize>,
    selected_all: &mut bool,
    vk: u16,
    ctrl: bool,
    shift: bool,
) -> bool {
    if !matches!(vk, 0x23 | 0x24 | 0x25 | 0x27) {
        return false;
    }
    sync_caret_bounds(text, caret, sel_anchor);
    let len = text.len();
    let had_sel = selection_range(len, *caret, *sel_anchor, *selected_all);
    if shift && sel_anchor.is_none() {
        *sel_anchor = Some(if *selected_all { 0 } else { *caret });
    }
    *selected_all = false;
    let next_pos = match vk {
        0x24 => 0,
        0x23 => len,
        0x25 => {
            if !shift && let Some((s0, _)) = had_sel {
                s0
            } else if ctrl {
                prev_word_boundary(text, *caret)
            } else {
                prev_char_boundary(text, *caret)
            }
        }
        0x27 => {
            if !shift && let Some((_, s1)) = had_sel {
                s1
            } else if ctrl {
                next_word_boundary(text, *caret)
            } else {
                next_char_boundary(text, *caret)
            }
        }
        _ => *caret,
    };
    *caret = next_pos;
    if !shift || *sel_anchor == Some(*caret) {
        *sel_anchor = None;
    }
    true
}

pub fn insert_hex_str(text: &mut String, selected_all: &mut bool, s: &str) {
    if *selected_all {
        text.clear();
        *selected_all = false;
    }
    for c in s.chars() {
        if text.len() < 7 && (c == '#' || c.is_ascii_hexdigit()) {
            text.push(c.to_ascii_uppercase());
        }
    }
}

pub fn insert_hex_char(text: &mut String, selected_all: &mut bool, ch: char) -> bool {
    if *selected_all {
        text.clear();
        *selected_all = false;
    }
    if text.len() < 7 && (ch == '#' || ch.is_ascii_hexdigit()) {
        text.push(ch.to_ascii_uppercase());
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_field_edits_selects_and_moves_caret() {
        let mut input = TextField::new();
        let mut text = String::new();
        input.insert_str(&mut text, "hello world");
        assert_eq!(text, "hello world");
        assert_eq!(input.caret_in(text.len()), 11);

        assert!(input.move_caret(&text, 0x25, true, true));
        assert_eq!(input.selection_range(text.len()), Some((6, 11)));
        assert!(input.insert_str(&mut text, "velt"));
        assert_eq!(text, "hello velt");
        assert_eq!(input.caret_in(text.len()), 10);

        input.select_all(text.len());
        assert!(input.is_selected_all());
        assert_eq!(input.selection_range(text.len()), Some((0, 10)));
        assert!(input.pop_char(&mut text));
        assert!(text.is_empty());
        assert!(!input.is_selected_all());
    }

    #[test]
    fn drag_selection_extends_and_collapses_to_caret() {
        let mut input = TextField::new();
        let text = "hello world";
        input.begin_drag(text.len(), 2);
        assert!(input.drag_to(text, 7));
        assert_eq!(input.selection_range(text.len()), Some((2, 7)));
        input.end_drag();
        assert_eq!(input.selection_range(text.len()), Some((2, 7)));

        input.begin_drag(text.len(), 4);
        input.end_drag();
        assert_eq!(input.selection_range(text.len()), None);
        assert_eq!(input.caret_in(text.len()), 4);
    }

    #[test]
    fn fields_keep_independent_selection_state() {
        let mut inputs = TextInputManager::new();
        inputs.focus(InputSlot::RuleInput);
        let mut rule = "worker".to_owned();
        inputs
            .field_mut(InputSlot::RuleInput)
            .select_all(rule.len());
        inputs.focus(InputSlot::Search);
        assert!(!inputs.field(InputSlot::RuleInput).is_selected_all());
        assert_eq!(inputs.field(InputSlot::Search).selection_range(5), None);
        inputs
            .field_mut(InputSlot::RuleInput)
            .insert_str(&mut rule, "x");
        assert_eq!(rule, "workerx");
    }

    #[test]
    fn word_and_forward_delete_respect_utf8_boundaries() {
        let mut input = TextField::new();
        let mut text = String::new();
        input.insert_str(&mut text, "进程/foo");
        assert!(input.move_caret(&text, 0x24, false, false));
        assert_eq!(input.caret_in(text.len()), 0);
        assert!(input.delete_forward(&mut text));
        assert_eq!(text, "程/foo");
        assert!(input.move_caret(&text, 0x23, false, false));
        assert!(input.pop_word(&mut text));
        assert_eq!(text, "程/");
    }

    #[test]
    fn hex_input_respects_caret_selection_and_caps_at_seven_chars() {
        let mut field = TextField::new();
        let mut text = String::new();
        assert!(field.insert_hex_str(&mut text, "#1a2b3c4d"));
        assert_eq!(text, "#1A2B3C");
        field.set_selection(&text, 0, 1);
        assert!(field.insert_hex_char(&mut text, 'f'));
        assert_eq!(text, "F1A2B3C");
        assert!(!field.insert_hex_char(&mut text, 'z'));
        field.select_all(text.len());
        assert!(field.insert_hex_char(&mut text, 'a'));
        assert_eq!(text, "A");
    }
}
