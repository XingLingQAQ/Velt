//! Modal and context-menu drawing methods for `VeltUi` (palette, run, restart,
//! column picker, delete confirmation, wait-chain, close and context menu).

use super::*;

impl VeltUi {
    #[inline(never)]
    pub(crate) fn draw_command_palette(&mut self, state: &AppState) {
        use velt_core::i18n::choose;
        let t = self.theme;
        let open = self.palette_open;
        let alpha = if self.motion_enabled {
            self.palette_progress.clamp(0., 1.)
        } else if open {
            1.
        } else {
            0.
        };
        if !open && alpha == 0. {
            return;
        }

        let suggestions = self.palette_suggestions(state);
        let snav = &velt_core::i18n::strings().ui_nav;
        let header_h = 54.;
        let section_h = 30.;
        let footer_h = 38.;
        let chrome = header_h + section_h + 8. + footer_h;
        let row_h = ((self.height - chrome - 44.) / 8.).floor().clamp(30., 42.);
        let w = (self.width - 40.).clamp(1., 600.);
        // Anchor to the unfiltered list, not its current number of matches.
        let top = (self.height * 0.135)
            .min((self.height - chrome - 8. * row_h) * 0.5)
            .max(8.);
        let card = Rect::new(
            ((self.width - w) * 0.5).round(),
            (top - (1. - alpha) * 6.).round(),
            w,
            chrome + row_h * suggestions.len().max(1) as f32,
        );
        let screen = Rect::new(0., 0., self.width, self.height);
        let veil = if t.mode == ThemeMode::Dark {
            0.42
        } else {
            0.16
        };
        self.painter.fill_rect(
            screen,
            &D2D1_COLOR_F {
                r: 0.035,
                g: 0.05,
                b: 0.09,
                a: veil * alpha,
            },
        );
        // Fade the composed card once. Fading each primitive independently leaves
        // opaque text and exposes the shadow through the surface on transition.
        let _layer = self.painter.push_opacity(
            Rect::new(card.x - 8., card.y - 8., w + 16., card.h + 18.),
            alpha,
        );
        self.painter.draw_shadow_rounded_rect(card, 15., 1.);
        self.painter.fill_rounded_rect(card, 15., &t.surface);
        self.painter
            .stroke_rounded_rect(card, 15., 1., &t.border_strong);
        if open {
            self.push_hit(screen, UiAction::ClosePalette);
            self.push_hit(card, UiAction::None);
            self.palette_selected = self
                .palette_selected
                .min(suggestions.len().saturating_sub(1));
        }
        let cy = card.y + header_h * 0.5;
        let cx = card.x + 26.;
        self.painter.stroke_circle(cx, cy - 1., 6., 1.6, &t.text_2);
        self.painter
            .draw_line(cx + 4.5, cy + 3.5, cx + 9., cy + 8., 1.7, &t.text_2);
        let empty = self.palette_input.is_empty();
        let right = card.x + w;
        let input = Rect::new(
            card.x + 10.,
            card.y + 5.,
            w - if empty { 78. } else { 108. },
            header_h - 10.,
        );
        let text = Rect::new(input.x + 36., input.y, (input.w - 38.).max(1.), input.h);
        if open {
            self.register_text_input_layout(InputSlot::Palette, input, text, FontStyle::Body);
            self.text_input_rects.push(input);
        }
        if empty {
            self.painter.draw_text(
                snav.palette_placeholder,
                Rect::new(text.x + 5., text.y, text.w - 5., text.h),
                FontStyle::Body,
                TextAlign::Left,
                &t.text_2,
            );
        } else {
            let clear = Rect::new(right - 94., cy - 12., 24., 24.);
            if open {
                widgets::draw_close_icon_btn(
                    &self.painter,
                    &t,
                    self.hover_pos,
                    self.mouse_down,
                    true,
                    &mut self.hit_regions,
                    clear,
                    widgets::CloseBtnStyle::Ghost,
                    UiAction::ClearPaletteInput,
                );
            } else {
                self.painter.draw_text(
                    "×",
                    clear,
                    FontStyle::BodyMedium,
                    TextAlign::Center,
                    &t.text_3,
                );
            }
        }
        self.draw_input_text(
            InputSlot::Palette,
            &self.palette_input,
            "",
            text,
            FontStyle::Body,
            open,
            1.,
        );
        self.draw_palette_key("Esc", right - 56., cy);
        if open {
            self.push_hit(
                Rect::new(right - 60., cy - 14., 46., 28.),
                UiAction::ClosePalette,
            );
        }
        let footer = card.y + card.h - footer_h;
        for y in [card.y + header_h, footer] {
            self.painter
                .draw_line(card.x + 1., y + 0.5, right - 1., y + 0.5, 1., &t.border);
        }
        let section = if self.palette_input.trim().is_empty() {
            choose("常用命令", "Quick commands")
        } else if suggestions.is_empty() {
            choose("当前输入", "Current input")
        } else if suggestions
            .iter()
            .all(|(_, _, cmd)| cmd.starts_with("pid "))
        {
            choose("进程", "Processes")
        } else {
            choose("匹配结果", "Matches")
        };
        self.painter.draw_text(
            section,
            Rect::new(card.x + 20., card.y + header_h + 2., w - 40., section_h),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_2,
        );
        let y = card.y + header_h + section_h;
        let selected = (!suggestions.is_empty()).then_some(self.palette_selected);
        let glide = self.motion_enabled && alpha > 0.;
        if let Some(index) = self.palette_glider.select(selected, glide) {
            self.painter.fill_rounded_rect(
                Rect::new(card.x + 8., (y + row_h * index).round(), w - 16., row_h),
                8.,
                &t.selected,
            );
        }
        for (idx, (label, desc, cmd)) in suggestions.iter().enumerate() {
            let r = Rect::new(card.x + 8., y + row_h * idx as f32, w - 16., row_h);
            let active = idx == self.palette_selected;
            let mid = (r.y + r.h * 0.5).round();
            if active {
                self.draw_palette_key("Tab", right - 58., mid);
            }
            self.draw_palette_icon(
                cmd,
                Rect::new(r.x + 12., mid - 9., 18., 18.),
                if active { t.text_1 } else { t.text_2 },
            );
            let (title, note) = if cmd.starts_with("pid ") {
                (label, desc)
            } else {
                (desc, label)
            };
            let note_font = if cmd.starts_with("pid ") {
                FontStyle::Small
            } else {
                FontStyle::SmallMono
            };
            let note_w = self
                .painter
                .measure_text_width(note, note_font)
                .ceil()
                .min(r.w * 0.4)
                + 4.;
            let note_x = right - 68. - note_w;
            self.painter.draw_text(
                title,
                Rect::new(r.x + 42., r.y, (note_x - r.x - 52.).max(1.), r.h),
                FontStyle::BodyMedium,
                TextAlign::Left,
                &t.text_1,
            );
            self.painter.draw_text(
                note,
                Rect::new(note_x, r.y, note_w, r.h),
                note_font,
                TextAlign::Right,
                &t.text_2,
            );
            if open {
                self.push_hit(r, UiAction::ExecutePaletteIdx(idx));
            }
        }
        let enter = self.palette_cache.borrow().enter;
        let hint = if suggestions.is_empty() {
            let message = match enter {
                PaletteEnter::Submit(hint) | PaletteEnter::Incomplete(hint) => hint,
                _ => snav.palette_placeholder,
            };
            self.painter.draw_text(
                message,
                Rect::new(card.x + 20., y, w - 40., row_h),
                FontStyle::BodyMedium,
                TextAlign::Left,
                &t.text_1,
            );
            choose("Esc  关闭", "Esc  Close")
        } else {
            match enter {
                PaletteEnter::Incomplete(hint) => hint,
                PaletteEnter::Fill => choose(
                    "↑↓  选择     Tab、Enter 或点击填入     Esc  关闭",
                    "↑↓  Select     Tab, Enter or click to fill in     Esc  Close",
                ),
                PaletteEnter::Idle => choose(
                    "↑↓  选择     Tab 或点击填入     Esc  关闭",
                    "↑↓  Select     Tab or click to fill in     Esc  Close",
                ),
                PaletteEnter::Submit(_) => snav.palette_footer_hint,
            }
        };
        self.painter.draw_text(
            hint,
            Rect::new(card.x + 20., footer, w - 40., footer_h),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_2,
        );
    }

    fn draw_palette_key(&self, label: &str, x: f32, cy: f32) {
        let r = Rect::new(x, cy - 10., 38., 20.);
        self.painter.fill_rounded_rect(r, 5., &self.theme.subtle);
        self.painter
            .stroke_rounded_rect(r, 5., 1., &self.theme.border_strong);
        self.painter.draw_text(
            label,
            r,
            FontStyle::SmallMono,
            TextAlign::Center,
            &self.theme.text_2,
        );
    }

    fn draw_palette_icon(&self, cmd: &str, r: Rect, ink: D2D1_COLOR_F) {
        use crate::painter::{SidebarIcon as Icon, UiGlyph as Glyph};
        let glyph = match cmd {
            "kill :" | "tab hunter" => return self.painter.draw_sidebar_icon(Icon::Hunter, r, ink),
            "lock " => Glyph::Folder,
            "svc restart " | "tab services" => {
                return self.painter.draw_sidebar_icon(Icon::Services, r, ink);
            }
            "eco " => Glyph::Leaf,
            "trim " => Glyph::Scissors,
            "clean mem" => return self.painter.draw_sidebar_icon(Icon::MemoryCleaner, r, ink),
            "clean mem deep" => Glyph::Activity,
            "flush dns" | "restart explorer" => Glyph::Restart,
            "run" => Glyph::Play,
            "elevate" => Glyph::ShieldCheck,
            "tab processes" => return self.painter.draw_sidebar_icon(Icon::Processes, r, ink),
            "tab performance" => return self.painter.draw_sidebar_icon(Icon::Performance, r, ink),
            "tab startup" => return self.painter.draw_sidebar_icon(Icon::Startup, r, ink),
            "tab users" => return self.painter.draw_sidebar_icon(Icon::Users, r, ink),
            "tab settings" | "theme dark" | "theme light" => {
                return self.painter.draw_sidebar_icon(Icon::Settings, r, ink);
            }
            _ => Glyph::Eye,
        };
        self.painter.draw_ui_glyph(glyph, r, ink);
    }

    #[inline(never)]
    pub(crate) fn draw_run_modal(&mut self) {
        let t = self.theme;
        let alpha = self.modal_progress.clamp(0.0, 1.0);
        let overlay = D2D1_COLOR_F {
            r: 0.06,
            g: 0.09,
            b: 0.16,
            a: 0.28 * alpha,
        };
        self.painter
            .fill_rect(Rect::new(0.0, 0.0, self.width, self.height), &overlay);
        if self.run_modal_open {
            self.push_hit(
                Rect::new(0.0, 0.0, self.width, self.height),
                UiAction::CloseRunModal,
            );
        }

        let mw = 400.0;
        let mh = if cfg!(feature = "plus") { 240.0 } else { 196.0 };
        let y_off = (1.0 - alpha) * 10.0;
        let card = Rect::new(
            (self.width - mw) * 0.5,
            (self.height - mh) * 0.5 + y_off,
            mw,
            mh,
        );
        self.painter.draw_shadow_rounded_rect(card, 12.0, alpha);
        self.painter
            .fill_rounded_rect(card, 12.0, &fade_color(t.surface, alpha));
        self.painter
            .stroke_rounded_rect(card, 12.0, 1.0, &fade_color(t.border_strong, alpha));
        if self.run_modal_open {
            self.push_hit(card, UiAction::None);
        }

        let sm = &velt_core::i18n::strings().ui_modals;
        let px = card.x + 18.0;
        let pw = card.w - 36.0;
        self.painter.draw_text(
            sm.run_title,
            Rect::new(px, card.y + 16.0, pw, 22.0),
            FontStyle::Brand,
            TextAlign::Left,
            &fade_color(t.text_1, alpha),
        );
        self.painter.draw_text(
            sm.run_desc,
            Rect::new(px, card.y + 40.0, pw, 16.0),
            FontStyle::Small,
            TextAlign::Left,
            &fade_color(t.text_3, alpha),
        );

        let inp = Rect::new(px, card.y + 68.0, pw, 34.0);
        let run_input_focused = self.is_input_focused(FocusedInput::RunInput);
        let run_txt = std::mem::take(&mut self.run_input);
        self.draw_text_input(TextInputSpec {
            rect: inp,
            input: InputSlot::RunInput,
            text: &run_txt,
            placeholder: sm.run_placeholder,
            font: FontStyle::Mono,
            radius: 8.0,
            bg: t.subtle,
            border: if run_input_focused {
                t.focus
            } else {
                t.border_strong
            },
            pad_left: 10.0,
            pad_right: 10.0,
            focused: run_input_focused,
            alpha,
            focus_action: Some(UiAction::FocusRunInput),
            clear_action: None,
        });
        self.run_input = run_txt;

        #[cfg(feature = "plus")]
        {
            use RunIdentityMode as R;
            let label = if velt_core::i18n::is_en() {
                "Run as identity"
            } else {
                "启动身份"
            };
            self.painter.draw_text(
                label,
                Rect::new(px, card.y + 110.0, 100.0, 18.0),
                FontStyle::Small,
                TextAlign::Left,
                &fade_color(t.text_3, alpha),
            );
            let mut ix = px + 96.0;
            let opts = [
                (
                    R::Standard,
                    if velt_core::i18n::is_en() {
                        "Current"
                    } else {
                        "当前用户"
                    },
                ),
                (
                    R::Admin,
                    if velt_core::i18n::is_en() {
                        "Admin"
                    } else {
                        "管理员"
                    },
                ),
                (R::System, "SYSTEM"),
                (R::TrustedInstaller, "TrustedInstaller"),
            ];
            for (mode, text) in opts {
                let w = (self.painter.measure_text_width(text, FontStyle::Small) + 18.0).max(52.0);
                if ix + w > card.x + card.w - 16.0 {
                    break;
                }
                let r = Rect::new(ix, card.y + 106.0, w, 26.0);
                let active = self.run_identity == mode;
                let hov =
                    !self.any_overlay_open() && r.contains(self.hover_pos.0, self.hover_pos.1);
                let bg = if active {
                    t.accent_soft
                } else if hov {
                    t.hover
                } else {
                    t.subtle
                };
                self.painter
                    .fill_rounded_rect(r, 6.0, &fade_color(bg, alpha));
                self.painter.stroke_rounded_rect(
                    r,
                    6.0,
                    1.0,
                    &fade_color(if active { t.accent } else { t.border }, alpha),
                );
                self.painter.draw_text(
                    text,
                    r,
                    FontStyle::Small,
                    TextAlign::Center,
                    &fade_color(if active { t.accent } else { t.text_2 }, alpha),
                );
                if self.run_modal_open {
                    self.push_hit(r, UiAction::SetRunIdentity(mode));
                }
                ix += w + 5.0;
            }
        }
        let chk_y = if cfg!(feature = "plus") { 144.0 } else { 114.0 };
        let chk_row = Rect::new(px, card.y + chk_y, 280.0, 22.0);
        widgets::draw_checkbox_row(
            &self.painter,
            &t,
            self.hover_pos,
            self.mouse_down,
            &mut self.hit_regions,
            chk_row,
            sm.run_as_admin,
            self.run_as_admin,
            true,
            alpha,
            UiAction::ToggleRunAsAdmin,
        );

        let btn_y = if cfg!(feature = "plus") { 190.0 } else { 148.0 };
        let cancel_r = Rect::new(card.x + card.w - 18.0 - 132.0, card.y + btn_y, 62.0, 30.0);
        let ok_r = Rect::new(card.x + card.w - 18.0 - 62.0, card.y + btn_y, 62.0, 30.0);
        self.draw_outline_btn_inner(
            cancel_r,
            sm.btn_cancel,
            false,
            false,
            if self.run_modal_open {
                UiAction::CloseRunModal
            } else {
                UiAction::None
            },
            self.run_modal_open,
            alpha,
            FontStyle::Small,
        );
        self.draw_primary_btn_inner(
            ok_r,
            sm.btn_ok,
            if self.run_modal_open {
                UiAction::SubmitRunModal
            } else {
                UiAction::None
            },
            self.run_modal_open,
            alpha,
        );
    }

    #[inline(never)]
    pub(crate) fn draw_restart_explorer_modal(&mut self) {
        let sm = &velt_core::i18n::strings().ui_modals;
        self.draw_confirm_modal(
            (390.0, 152.0),
            sm.restart_explorer_title,
            sm.restart_explorer_desc,
            36.0,
            sm.restart_explorer_confirm,
            UiAction::CancelRestartExplorer,
            UiAction::ConfirmRestartExplorer,
        );
    }

    #[inline(never)]
    pub(crate) fn draw_col_picker_modal(&mut self) {
        let t = self.theme;
        let i18n = velt_core::i18n::strings();
        let sm = &i18n.ui_modals;
        let sp = &i18n.ui_processes;
        let card = widgets::draw_modal_card(
            &self.painter,
            &t,
            &mut self.hit_regions,
            Rect::new(0.0, 0.0, self.width, self.height),
            (440.0, 420.0),
            0.28,
            UiAction::CloseColPicker,
        );

        let px = card.x + 20.0;
        let pw = card.w - 40.0;
        self.painter.draw_text(
            sm.col_picker_title,
            Rect::new(px, card.y + 18.0, pw, 22.0),
            FontStyle::Brand,
            TextAlign::Left,
            &t.text_1,
        );
        self.painter.draw_text(
            sm.col_picker_desc,
            Rect::new(px, card.y + 42.0, pw, 18.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );

        let regular = [
            (
                sp.menu_col_status,
                self.show_col_status,
                UiAction::ToggleProcCol(0),
            ),
            ("GPU %", self.show_col_gpu, UiAction::ToggleProcCol(1)),
            (
                sp.menu_col_disk,
                self.show_col_disk,
                UiAction::ToggleProcCol(2),
            ),
            (
                sp.menu_col_net,
                self.show_col_net,
                UiAction::ToggleProcCol(3),
            ),
            (
                sp.menu_col_threads,
                self.show_col_threads,
                UiAction::ToggleProcCol(4),
            ),
        ];

        let col_gap = 12.0;
        let col_w = (pw - col_gap) * 0.5;
        let row_h = 30.0;
        let start_y = card.y + 72.0;
        let total = regular.len() + tabs::processes::EXTRA_PROC_COLS.len();
        let rows_per_col = total.div_ceil(2);

        for idx in 0..total {
            let (label, checked, action) = if idx < regular.len() {
                let (lbl, on, act) = &regular[idx];
                (*lbl, *on, act.clone())
            } else {
                let spec = &tabs::processes::EXTRA_PROC_COLS[idx - regular.len()];
                (
                    spec.label(),
                    (self.proc_extra_cols & spec.bit) != 0,
                    UiAction::ToggleExtraProcCol(spec.bit),
                )
            };
            let c = idx / rows_per_col;
            let r = idx % rows_per_col;
            let ix = px + c as f32 * (col_w + col_gap);
            let iy = start_y + r as f32 * row_h;
            let ir = Rect::new(ix, iy, col_w, row_h - 2.0);
            let hov = ir.contains(self.hover_pos.0, self.hover_pos.1);
            if hov {
                self.painter.fill_rounded_rect(ir, 6.0, &t.hover);
            }
            let box_r = Rect::new(ir.x + 8.0, ir.y + (ir.h - 14.0) * 0.5, 14.0, 14.0);
            widgets::draw_checkbox(
                &self.painter,
                &t,
                box_r,
                checked,
                false,
                false,
                t.panel,
                1.0,
            );
            self.painter.draw_text(
                label,
                Rect::new(ir.x + 28.0, ir.y, ir.w - 32.0, ir.h),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_1,
            );
            self.push_hit(ir, action);
        }

        let reset_r = Rect::new(px, card.y + card.h - 46.0, 108.0, 30.0);
        self.draw_outline_btn(
            reset_r,
            sm.btn_reset_default,
            false,
            false,
            UiAction::ResetProcCols,
        );
        let ok_r = Rect::new(card.x + card.w - 94.0, card.y + card.h - 46.0, 74.0, 30.0);
        self.draw_primary_btn_inner(ok_r, sm.btn_done, UiAction::CloseColPicker, true, 1.0);
    }

    #[inline(never)]
    pub(crate) fn draw_delete_confirm_modal(&mut self) {
        let Some(target) = self.delete_confirm.as_ref() else {
            return;
        };
        let sm = &velt_core::i18n::strings().ui_modals;
        let mut body_buf = std::mem::take(&mut self.fmt_buf);
        let (title, confirm_lbl, confirm_action) = match target {
            #[cfg(feature = "theme-neutral")]
            DeleteConfirmTarget::BatchProcess(targets) => {
                let en = velt_core::i18n::is_en();
                body_buf.clear();
                let _ = if en {
                    writeln!(
                        body_buf,
                        "End {} processes? Unsaved work may be lost.",
                        targets.len()
                    )
                } else {
                    writeln!(
                        body_buf,
                        "结束 {} 个进程？未保存的工作可能会丢失。",
                        targets.len()
                    )
                };
                for (index, target) in targets.iter().enumerate() {
                    if index > 0 {
                        body_buf.push('\n');
                    }
                    let _ = write!(body_buf, "PID {} · {}", target.identity.0, target.name);
                }
                (
                    if en {
                        "End selected processes"
                    } else {
                        "结束选中的进程"
                    },
                    sm.end_proc_confirm,
                    UiAction::ConfirmNeutralBatchEnd(targets.clone()),
                )
            }
            DeleteConfirmTarget::Process(preview) => {
                let warning = if preview.tree {
                    sm.end_tree_warn
                } else {
                    sm.end_proc_warn
                };
                format_text(
                    &mut body_buf,
                    format_args!("{warning}\n{}", preview.description()),
                );
                (
                    if preview.tree {
                        sm.end_tree_title
                    } else {
                        sm.end_proc_title
                    },
                    sm.end_proc_confirm,
                    UiAction::ConfirmEndProcess(preview.clone()),
                )
            }
            DeleteConfirmTarget::Logoff { session } => {
                format_text(
                    &mut body_buf,
                    format_args!(
                        "{}\n{}{}{} · {} {}",
                        sm.logoff_warn_prefix,
                        session.domain,
                        if session.domain.is_empty() { "" } else { "\\" },
                        session.username,
                        sm.logoff_session_label,
                        session.session_id
                    ),
                );
                (
                    sm.logoff_title,
                    sm.logoff_confirm,
                    UiAction::ConfirmLogoffSession(session.session_id),
                )
            }
            DeleteConfirmTarget::Service { name } => {
                format_text(
                    &mut body_buf,
                    format_args!("{}\n{name}", sm.delete_service_warn),
                );
                (
                    sm.delete_service_title,
                    sm.delete_confirm,
                    UiAction::ConfirmDeleteService(name.clone()),
                )
            }
            DeleteConfirmTarget::Startup {
                id,
                name,
                is_folder,
            } => {
                if *is_folder {
                    format_text(
                        &mut body_buf,
                        format_args!("{}\n{name}", sm.delete_startup_folder_warn),
                    );
                } else {
                    format_text(
                        &mut body_buf,
                        format_args!("{}\n{name}", sm.delete_startup_reg_warn),
                    );
                }
                (
                    sm.delete_startup_title,
                    sm.delete_confirm,
                    UiAction::ConfirmDeleteStartup(id.clone()),
                )
            }
        };
        self.draw_confirm_modal(
            (440.0, 246.0),
            title,
            &body_buf,
            44.0,
            confirm_lbl,
            UiAction::CancelDeleteConfirm,
            confirm_action,
        );
        self.fmt_buf = body_buf;
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    pub(crate) fn draw_confirm_modal(
        &mut self,
        size: (f32, f32),
        title: &str,
        body: &str,
        body_h: f32,
        confirm_label: &str,
        cancel_action: UiAction,
        confirm_action: UiAction,
    ) {
        let t = self.theme;
        let destructive = cancel_action == UiAction::CancelDeleteConfirm;
        let (warning, object) = body.split_once('\n').unwrap_or((body, ""));
        let content_w = size.0 - 36.0;
        let wrap_warning = destructive
            && self
                .painter
                .measure_text_width(warning, FontStyle::BodyMedium)
                > content_w;
        let object_lines = if destructive {
            overlay_navigation::count_wrapped_lines(&self.painter, object, content_w)
        } else {
            0
        };
        let object_top = if wrap_warning { 90.0 } else { 74.0 };
        let object_h = 20.0 * object_lines.clamp(1, 4) as f32;
        let size = if destructive {
            let pager_h = if object_lines > 4 { 24.0 } else { 0.0 };
            (size.0, object_top + object_h + pager_h + 68.0)
        } else {
            size
        };
        let card = widgets::draw_modal_card(
            &self.painter,
            &t,
            &mut self.hit_regions,
            Rect::new(0.0, 0.0, self.width, self.height),
            size,
            0.28,
            cancel_action.clone(),
        );
        let px = card.x + 18.0;
        let pw = card.w - 36.0;
        self.painter.draw_text(
            title,
            Rect::new(px, card.y + 18.0, pw, 22.0),
            FontStyle::Brand,
            TextAlign::Left,
            &t.text_1,
        );
        if destructive {
            if !wrap_warning {
                self.painter.draw_text(
                    warning,
                    Rect::new(px, card.y + 46., pw, 22.),
                    FontStyle::BodyMedium,
                    TextAlign::Left,
                    &t.text_1,
                );
            } else {
                overlay_navigation::draw_pages(
                    &self.painter,
                    warning,
                    Rect::new(px, card.y + 46., pw, 40.),
                    0,
                    2,
                    &t.text_1,
                );
            }
            self.overlay.pages = overlay_navigation::draw_pages(
                &self.painter,
                object,
                Rect::new(px, card.y + object_top, pw, object_h),
                self.overlay.page,
                4,
                &t.text_2,
            );
            let sm = &velt_core::i18n::strings().ui_modals;
            if self.overlay.pages > 1 {
                self.painter.draw_text(
                    format_text(
                        &mut self.fmt_buf,
                        format_args!(
                            "{}{}/{}{}",
                            sm.confirm_target_pager_prefix,
                            self.overlay.page + 1,
                            self.overlay.pages,
                            sm.confirm_target_pager_suffix
                        ),
                    ),
                    Rect::new(px, card.y + object_top + object_h + 4., pw, 22.),
                    FontStyle::Small,
                    TextAlign::Left,
                    &t.text_2,
                );
            }
            self.overlay.confirm_action = Some(confirm_action.clone());
        } else {
            self.painter.draw_text(
                body,
                Rect::new(px, card.y + 44., pw, body_h),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_2,
            );
        }
        let sm = &velt_core::i18n::strings().ui_modals;
        let button_w = |label| {
            (self.painter.measure_text_width(label, FontStyle::Small) + 24.0)
                .ceil()
                .max(80.0)
        };
        let ok_w = button_w(confirm_label);
        let ok_r = Rect::new(
            card.x + card.w - 18.0 - ok_w,
            card.y + card.h - 46.0,
            ok_w,
            30.0,
        );
        let cancel_w = button_w(sm.btn_cancel);
        let cancel_r = Rect::new(ok_r.x - 8.0 - cancel_w, ok_r.y, cancel_w, ok_r.h);
        if destructive {
            self.painter.draw_line(
                card.x + 1.0,
                ok_r.y - 10.5,
                card.x + card.w - 1.0,
                ok_r.y - 10.5,
                1.0,
                &t.border,
            );
        }
        self.draw_outline_btn(cancel_r, sm.btn_cancel, false, false, cancel_action);
        if destructive {
            let (fill, text) = t.destructive_button_colors();
            let hovered = ok_r.contains(self.hover_pos.0, self.hover_pos.1);
            self.painter.fill_rounded_rect(ok_r, 6.0, &fill);
            if hovered || t.high_contrast {
                let weight = if hovered && self.mouse_down { 2.0 } else { 1.0 };
                self.painter
                    .stroke_rounded_rect(ok_r, 6.0, weight, &t.focus);
            }
            self.painter.draw_text(
                confirm_label,
                ok_r,
                FontStyle::Small,
                TextAlign::Center,
                &text,
            );
            self.push_hit(ok_r, confirm_action);
            self.focus_ring(if self.overlay.confirm == Some(1) {
                ok_r
            } else {
                cancel_r
            });
        } else {
            self.draw_primary_btn_inner(ok_r, confirm_label, confirm_action, true, 1.0);
        }
    }

    #[inline(never)]
    pub(crate) fn draw_wait_chain_modal(&mut self) {
        let Some(report) = self.wait_chain_modal.as_ref() else {
            return;
        };
        let t = self.theme;
        let card = widgets::draw_modal_card(
            &self.painter,
            &t,
            &mut self.hit_regions,
            Rect::new(0.0, 0.0, self.width, self.height),
            (460.0, 340.0),
            0.28,
            UiAction::CloseWaitChainModal,
        );

        let sm = &velt_core::i18n::strings().ui_modals;
        let px = card.x + 18.0;
        let pw = card.w - 36.0;
        self.painter.draw_text(
            format_text(
                &mut self.fmt_buf,
                format_args!("{}{}", sm.wait_chain_title_prefix, report.key.pid),
            ),
            Rect::new(px, card.y + 16.0, pw, 22.0),
            FontStyle::Brand,
            TextAlign::Left,
            &t.text_1,
        );
        self.painter.draw_text(
            &report.summary,
            Rect::new(px, card.y + 42.0, pw, 18.0),
            FontStyle::Small,
            TextAlign::Left,
            &if report.is_deadlock {
                t.danger
            } else {
                t.text_2
            },
        );

        self.painter.draw_text(
            format_text(
                &mut self.fmt_buf,
                format_args!(
                    "{}{}{}{}{}{}",
                    sm.wait_chain_checked,
                    report.queried_threads,
                    sm.wait_chain_failed,
                    report.failed_threads,
                    sm.wait_chain_unchecked,
                    report.skipped_threads
                ),
            ),
            Rect::new(px, card.y + 64.0, pw, 18.0),
            FontStyle::Small,
            TextAlign::Left,
            &if report.failed_threads + report.skipped_threads > 0 {
                t.amber
            } else {
                t.text_3
            },
        );
        let mut ny = card.y + 92.0;
        let max_y = card.y + card.h - 54.0;
        if report.nodes.is_empty() {
            self.painter.draw_text(
                sm.wait_chain_empty,
                Rect::new(px, ny + 40.0, pw, 24.0),
                FontStyle::Small,
                TextAlign::Center,
                &t.text_3,
            );
        } else {
            for node in &report.nodes {
                if ny + 28.0 > max_y {
                    break;
                }
                let nr = Rect::new(px, ny, pw, 26.0);
                self.painter.fill_rounded_rect(nr, 6.0, &t.subtle);
                self.painter.draw_text(
                    format_text(
                        &mut self.fmt_buf,
                        format_args!("TID {} · {}", node.tid, node.object_type),
                    ),
                    Rect::new(nr.x + 10.0, nr.y, pw * 0.55, nr.h),
                    FontStyle::SmallMono,
                    TextAlign::Left,
                    &t.text_1,
                );
                self.painter.draw_text(
                    if node.is_deadlock {
                        sm.wait_chain_deadlock
                    } else {
                        node.object_status
                    },
                    Rect::new(nr.x + pw * 0.55, nr.y, pw * 0.45 - 10.0, nr.h),
                    FontStyle::SmallMono,
                    TextAlign::Right,
                    &if node.is_deadlock { t.danger } else { t.text_3 },
                );
                ny += 30.0;
            }
        }

        let close_r = Rect::new(
            card.x + card.w - 18.0 - 72.0,
            card.y + card.h - 44.0,
            72.0,
            28.0,
        );
        self.draw_outline_btn_inner(
            close_r,
            sm.btn_close,
            false,
            false,
            UiAction::CloseWaitChainModal,
            true,
            1.0,
            FontStyle::Small,
        );
    }

    #[inline(never)]
    pub(crate) fn draw_close_modal(&mut self) {
        let t = self.theme;
        let sm = &velt_core::i18n::strings().ui_modals;
        let card = widgets::draw_modal_card(
            &self.painter,
            &t,
            &mut self.hit_regions,
            Rect::new(0.0, 0.0, self.width, self.height),
            (420.0, 186.0),
            0.34,
            UiAction::CloseModalCancel,
        );

        let px = card.x + 20.0;
        let pw = card.w - 40.0;
        self.painter.draw_text(
            sm.close_title,
            Rect::new(px, card.y + 18.0, pw, 22.0),
            FontStyle::Brand,
            TextAlign::Left,
            &t.text_1,
        );
        self.painter.draw_text(
            sm.close_desc,
            Rect::new(px, card.y + 44.0, pw, 18.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_2,
        );

        let chk_row = Rect::new(px, card.y + 80.0, 280.0, 24.0);
        widgets::draw_checkbox_row(
            &self.painter,
            &t,
            self.hover_pos,
            self.mouse_down,
            &mut self.hit_regions,
            chk_row,
            sm.close_remember,
            self.close_modal_remember,
            false,
            1.0,
            UiAction::CloseModalToggleRemember,
        );

        let btn_y = card.y + card.h - 18.0 - 32.0;
        let cancel_r = Rect::new(card.x + card.w - 20.0 - 68.0, btn_y, 68.0, 32.0);
        let exit_r = Rect::new(cancel_r.x - 8.0 - 88.0, btn_y, 88.0, 32.0);
        let min_r = Rect::new(exit_r.x - 8.0 - 124.0, btn_y, 124.0, 32.0);

        self.draw_primary_btn_inner(
            min_r,
            sm.close_minimize_tray,
            UiAction::CloseModalMinimizeToTray,
            true,
            1.0,
        );
        self.draw_outline_btn_inner(
            exit_r,
            sm.close_exit_now,
            false,
            true,
            UiAction::CloseModalExit,
            true,
            1.0,
            FontStyle::Small,
        );
        self.draw_outline_btn_inner(
            cancel_r,
            sm.btn_cancel,
            false,
            false,
            UiAction::CloseModalCancel,
            true,
            1.0,
            FontStyle::Small,
        );
        self.focus_ring([cancel_r, chk_row, min_r, exit_r][self.overlay.close.unwrap_or(0)]);
    }

    #[inline(never)]
    pub(crate) fn draw_context_menu(&mut self) {
        let t = self.theme;
        let alpha = self.menu_progress.clamp(0.0, 1.0);
        let has_title = !self.context_menu.title.is_empty();
        let (menu_r, mut iy, full_h) =
            self.context_menu
                .compute_main_rect(self.width, self.height, alpha);
        let max_h = (self.height - MENU_MARGIN * 2.0).max(120.0);
        if full_h <= max_h {
            self.context_menu_scroll = 0.0;
        } else {
            self.context_menu_scroll = self.context_menu_scroll.clamp(0.0, full_h - max_h);
        }
        let mx = menu_r.x;
        let my = menu_r.y;

        // Catch clicks outside menu to close it cleanly.
        self.push_hit(
            Rect::new(0.0, 0.0, self.width, self.height),
            UiAction::CloseContextMenu,
        );

        self.painter.draw_shadow_rounded_rect(menu_r, 9.0, alpha);
        self.painter
            .fill_rounded_rect(menu_r, 9.0, &fade_color(t.surface, alpha));
        self.painter
            .stroke_rounded_rect(menu_r, 9.0, 1.0, &fade_color(t.border_strong, alpha));
        self.push_hit(menu_r, UiAction::None);

        if has_title {
            self.painter.draw_text(
                &self.context_menu.title,
                Rect::new(mx + 14.0, my + 4.0, menu_r.w - 28.0, 22.0),
                FontStyle::SmallMono,
                TextAlign::Left,
                &fade_color(t.text_3, alpha),
            );
            let div_y = (my + 28.0).round() + 0.5;
            self.painter.draw_line(
                mx + 8.0,
                div_y,
                mx + menu_r.w - 8.0,
                div_y,
                1.0,
                &fade_color(t.border, alpha),
            );
        }
        let items_clip = Rect::new(
            mx,
            iy,
            menu_r.w,
            (menu_r.y + menu_r.h - MENU_PAD - iy).max(1.0),
        );
        let hit_start = self.hit_regions.len();
        let _clip = self.painter.push_clip(items_clip);
        iy -= self.context_menu_scroll;
        let mut active_parent_rect = None;
        for (idx, item) in self.context_menu.items.iter().enumerate() {
            if item.separator_before {
                let sy = (iy + 3.0).round() + 0.5;
                self.painter.draw_line(
                    mx + 8.0,
                    sy,
                    mx + menu_r.w - 8.0,
                    sy,
                    1.0,
                    &fade_color(t.border, alpha),
                );
                iy += MENU_SEP_H;
            }
            let ih = ContextMenuState::item_height(item);
            let ir = Rect::new(mx + 5.0, iy, menu_r.w - 10.0, ih);
            let is_submenu_parent = !item.submenu.is_empty();
            let is_submenu_open = self.context_menu.active_submenu == Some(idx);
            if is_submenu_open {
                active_parent_rect = Some(ir);
            }
            let hovered = item.enabled
                && items_clip.contains(self.hover_pos.0, self.hover_pos.1)
                && ir.contains(self.hover_pos.0, self.hover_pos.1);
            let pressed = hovered && self.mouse_down;
            if pressed {
                let bg = if item.danger {
                    D2D1_COLOR_F {
                        r: 0.86,
                        g: 0.15,
                        b: 0.15,
                        a: 0.22 * alpha,
                    }
                } else {
                    fade_color(t.selected, alpha)
                };
                self.painter.fill_rounded_rect(ir, 6.0, &bg);
            } else if hovered || is_submenu_open {
                let bg = if item.danger {
                    D2D1_COLOR_F {
                        r: 0.86,
                        g: 0.15,
                        b: 0.15,
                        a: 0.12 * alpha,
                    }
                } else {
                    fade_color(t.hover, alpha)
                };
                self.painter.fill_rounded_rect(ir, 6.0, &bg);
            }
            if self.overlay.menu == Some(idx) {
                self.painter.stroke_rounded_rect(ir, 5., 1.5, &t.focus);
            }
            let fg = if !item.enabled {
                t.text_3
            } else if item.danger {
                t.danger
            } else {
                t.text_1
            };
            self.painter.draw_text(
                item.label,
                Rect::new(ir.x + 10.0, ir.y, ir.w - 48.0, ir.h),
                FontStyle::Small,
                TextAlign::Left,
                &fade_color(fg, alpha),
            );
            if is_submenu_parent {
                let chevron_color = if item.enabled { t.text_2 } else { t.text_3 };
                self.painter.draw_chevron(
                    Rect::new(ir.x + ir.w - 20.0, ir.y, 14.0, ir.h),
                    false,
                    &fade_color(chevron_color, alpha),
                );
                if item.enabled {
                    widgets::push_hit(&mut self.hit_regions, ir, UiAction::OpenContextSubmenu(idx));
                }
            } else {
                if !item.hint.is_empty() {
                    self.painter.draw_text(
                        item.hint,
                        Rect::new(ir.x + ir.w - 46.0, ir.y, 36.0, ir.h),
                        FontStyle::SmallMono,
                        TextAlign::Right,
                        &fade_color(t.text_3, alpha),
                    );
                }
                if item.enabled && !item.is_header {
                    widgets::push_hit(&mut self.hit_regions, ir, item.action.clone());
                }
            }
            iy += ih;
        }
        drop(_clip);
        let dbl_len = self.dbl_regions.len();
        let rc_len = self.rclick_regions.len();
        self.clip_regions_since(hit_start, dbl_len, rc_len, items_clip);

        // Render active cascading submenu if open.
        if let Some(sub_idx) = self.context_menu.active_submenu
            && let Some(parent_r) = active_parent_rect
            && let Some(parent_item) = self.context_menu.items.get(sub_idx)
            && !parent_item.submenu.is_empty()
        {
            let (sub_r, full_h) = ContextMenuState::compute_submenu_rect(
                menu_r,
                parent_r,
                &parent_item.submenu,
                self.width,
                self.height,
            );
            self.context_menu.submenu_rect = Some(sub_r);
            self.painter.draw_shadow_rounded_rect(sub_r, 9.0, alpha);
            self.painter
                .fill_rounded_rect(sub_r, 9.0, &fade_color(t.surface, alpha));
            self.painter
                .stroke_rounded_rect(sub_r, 9.0, 1.0, &fade_color(t.border_strong, alpha));
            widgets::push_hit(&mut self.hit_regions, sub_r, UiAction::None);
            let sub_clip = Rect::new(
                sub_r.x,
                sub_r.y + MENU_PAD,
                sub_r.w,
                (sub_r.h - MENU_PAD * 2.0).max(1.0),
            );
            let sub_hit_start = self.hit_regions.len();
            let _sub_clip_guard = self.painter.push_clip(sub_clip);
            self.context_menu.submenu_scroll_y = self
                .context_menu
                .submenu_scroll_y
                .clamp(0.0, (full_h - sub_r.h).max(0.0));
            let mut sy = sub_r.y + MENU_PAD - self.context_menu.submenu_scroll_y;
            for (subindex, sub_item) in parent_item.submenu.iter().enumerate() {
                if sub_item.separator_before {
                    let sep_y = (sy + 3.0).round() + 0.5;
                    self.painter.draw_line(
                        sub_r.x + 8.0,
                        sep_y,
                        sub_r.x + sub_r.w - 8.0,
                        sep_y,
                        1.0,
                        &fade_color(t.border, alpha),
                    );
                    sy += MENU_SEP_H;
                }
                let sh = ContextMenuState::item_height(sub_item);
                let sr = Rect::new(sub_r.x + 5.0, sy, sub_r.w - 10.0, sh);
                if sub_item.is_header {
                    self.painter.draw_text(
                        sub_item.label,
                        Rect::new(sr.x + 10.0, sr.y, sr.w - 20.0, sr.h),
                        FontStyle::SmallMono,
                        TextAlign::Left,
                        &fade_color(t.text_3, alpha),
                    );
                } else {
                    let hovered = sub_item.enabled
                        && sub_clip.contains(self.hover_pos.0, self.hover_pos.1)
                        && sr.contains(self.hover_pos.0, self.hover_pos.1);
                    let pressed = hovered && self.mouse_down;
                    if pressed {
                        let bg = if sub_item.danger {
                            D2D1_COLOR_F {
                                r: 0.86,
                                g: 0.15,
                                b: 0.15,
                                a: 0.22 * alpha,
                            }
                        } else {
                            fade_color(t.selected, alpha)
                        };
                        self.painter.fill_rounded_rect(sr, 6.0, &bg);
                    } else if hovered {
                        let bg = if sub_item.danger {
                            D2D1_COLOR_F {
                                r: 0.86,
                                g: 0.15,
                                b: 0.15,
                                a: 0.12 * alpha,
                            }
                        } else {
                            fade_color(t.hover, alpha)
                        };
                        self.painter.fill_rounded_rect(sr, 6.0, &bg);
                    }
                    if self.overlay.submenu == Some(subindex) {
                        self.painter.stroke_rounded_rect(sr, 5., 1.5, &t.focus);
                    }
                    let fg = if !sub_item.enabled {
                        t.text_3
                    } else if sub_item.danger {
                        t.danger
                    } else {
                        t.text_1
                    };
                    self.painter.draw_text(
                        sub_item.label,
                        Rect::new(sr.x + 10.0, sr.y, sr.w - 48.0, sr.h),
                        FontStyle::Small,
                        TextAlign::Left,
                        &fade_color(fg, alpha),
                    );
                    if !sub_item.hint.is_empty() {
                        self.painter.draw_text(
                            sub_item.hint,
                            Rect::new(sr.x + sr.w - 46.0, sr.y, 36.0, sr.h),
                            FontStyle::SmallMono,
                            TextAlign::Right,
                            &fade_color(t.text_3, alpha),
                        );
                    }
                    if sub_item.enabled {
                        widgets::push_hit(&mut self.hit_regions, sr, sub_item.action.clone());
                    }
                }
                sy += sh;
            }
            drop(_sub_clip_guard);
            let dbl_len = self.dbl_regions.len();
            let rc_len = self.rclick_regions.len();
            self.clip_regions_since(sub_hit_start, dbl_len, rc_len, sub_clip);
        } else {
            self.context_menu.submenu_rect = None;
        }
    }
}
