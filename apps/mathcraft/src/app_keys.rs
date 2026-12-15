//! Cell edits, shortcuts and menu items (methods of `App`).

use super::*;

impl App {
    pub(crate) fn undo_cells(&mut self) {
        self.status = if self.cur.undo_structure() { "Undid the last cell change".into() } else { "Nothing to undo".into() };
    }

    pub(crate) fn redo_cells(&mut self) {
        self.status = if self.cur.redo_structure() { "Redid the cell change".into() } else { "Nothing to redo".into() };
    }

    pub(crate) fn apply(&mut self, actions: Vec<Action>) {
        for a in actions {
            match a {
                Action::SetSource(id, text) => {
                    self.cur.nb.set_source(id, &text);
                    self.cur.dirty = true;
                }
                Action::Run(id) => self.run(RunRequest::Cell(id)),
                Action::RunAndAdvance(id) => {
                    self.run(RunRequest::Cell(id));
                    let next = self.cur.nb.index_of(id).and_then(|i| self.cur.nb.cells().get(i + 1)).map(|c| c.id);
                    let target = match next {
                        Some(n) => n,
                        None => {
                            self.cur.checkpoint();
                            self.cur.dirty = true;
                            self.cur.nb.add_cell(Some(id), CellKind::Code, "")
                        }
                    };
                    self.cur.focus = Some(target);
                }
                Action::AddAfter(after, kind) => {
                    self.cur.checkpoint();
                    let id = self.cur.nb.add_cell(after, kind, "");
                    if kind == CellKind::Markdown {
                        self.cur.editing_md.insert(id);
                    }
                    self.cur.focus = Some(id);
                    self.cur.dirty = true;
                }
                Action::Delete(id) => {
                    self.cur.checkpoint();
                    self.status = "Deleted a cell. Cmd+Z undoes it".into();
                    self.cur.nb.delete_cell(id);
                    self.cur.kernel.forget_cell(id);
                    self.cur.dirty = true;
                    if self.cur.nb.cells().is_empty() {
                        self.cur.nb.add_cell(None, CellKind::Code, "");
                    }
                }
                Action::Move(id, delta) => {
                    self.cur.checkpoint();
                    self.cur.nb.move_cell(id, delta);
                    self.cur.dirty = true;
                }
                Action::Shift(id, delta, first) => {
                    if first {
                        self.cur.checkpoint();
                    }
                    self.cur.nb.move_cell(id, delta);
                    self.cur.dirty = true;
                }
                Action::Status(text) => self.status = text,
                Action::Command(line) => self.ex_command(line.trim()),
            }
        }
    }

    /// Move the keyboard to the editor of the previous (-1) or next (1) code cell.
    pub(crate) fn focus_neighbor(&mut self, ctx: &egui::Context, step: isize) {
        let cells = self.cur.nb.cells();
        let here = cells.iter().position(|c| ctx.memory(|m| m.has_focus(editor_id(c.id)))).or_else(|| self.last_cell.and_then(|id| self.cur.nb.index_of(id)));
        let order: Vec<usize> = match (here, step > 0) {
            (Some(i), true) => (i + 1..cells.len()).collect(),
            (Some(i), false) => (0..i).rev().collect(),
            (None, true) => (0..cells.len()).collect(),
            (None, false) => (0..cells.len()).rev().collect(),
        };
        if let Some(c) = order.into_iter().filter_map(|i| cells.get(i)).find(|c| c.kind == CellKind::Code) {
            self.cur.focus = Some(c.id);
            self.last_cell = Some(c.id);
        }
    }

    pub(crate) fn shortcuts(&mut self, ctx: &egui::Context) {
        // Cell-level undo only when no text editor has the keyboard (the editor's own undo handles typing).
        // while a key is being chosen on the settings page, keys are not commands
        if self.key_capture.is_some() {
            return;
        }
        let editing = ctx.egui_wants_keyboard_input();
        let pressed = self.keys.pressed_all(ctx, |b| !(editing && matches!(b, Bind::UndoCell | Bind::RedoCell)));
        // Cmd+Shift+P is kept as a second way to the palette, as in other editors
        let alias = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::P));
        if alias && !pressed.contains(&Bind::Palette) {
            self.toggle_palette();
        }
        for bind in pressed {
            match bind {
                Bind::New => self.new_file(),
                Bind::Open => self.open_file(),
                Bind::Save => self.save(false),
                Bind::CloseTab => self.close_tab(self.cur.id),
                Bind::NextTab => self.step_tab(1),
                Bind::PrevTab => self.step_tab(-1),
                Bind::RunAll => self.run(RunRequest::All),
                Bind::Interrupt => self.cur.kernel.interrupt(),
                Bind::UndoCell => self.undo_cells(),
                Bind::RedoCell => self.redo_cells(),
                Bind::PrevCell => self.focus_neighbor(ctx, -1),
                Bind::NextCell => self.focus_neighbor(ctx, 1),
                Bind::Find => self.open_find(),
                Bind::Palette => self.toggle_palette(),
                Bind::Functions => self.show_help = !self.show_help,
                Bind::Symbols => self.show_symbols = !self.show_symbols,
                Bind::Sidebar => self.toggle_sidebar(),
                Bind::TextView => {
                    let to = if self.cur.view == View::Text { View::Notebook } else { View::Text };
                    self.cur.set_view(to);
                }
                Bind::Focus => self.toggle_focus(),
                Bind::Settings => self.open_settings(),
                Bind::NextRegion => self.cycle_region(ctx, 1),
                Bind::PrevRegion => self.cycle_region(ctx, -1),
            }
        }
    }

    /// Take the keyboard away from whatever has it.
    fn release_focus(&self, ctx: &egui::Context) {
        ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
    }

    fn toggle_palette(&mut self) {
        if self.palette.open {
            self.palette.open = false;
        } else {
            self.palette.show();
        }
    }

    /// Move the keyboard to the next (1) or previous (-1) part of the window: the sidebar, when it is showing, and the
    /// notebook. With only one part showing, it goes there.
    pub(crate) fn cycle_region(&mut self, ctx: &egui::Context, step: isize) {
        let sidebar_shown = self.show_sidebar && self.folder.is_some() && !self.focus_mode;
        let in_notebook = self.cur.nb.cells().iter().any(|c| ctx.memory(|m| m.has_focus(editor_id(c.id)))) || ctx.memory(|m| m.focused().is_none());
        let regions: &[bool] = if sidebar_shown { &[true, false] } else { &[false] };
        // `true` is the sidebar; the current part is the notebook when a cell (or nothing) has the keyboard
        let here = regions.iter().position(|r| *r != in_notebook).unwrap_or(0);
        let next = regions.get((here as isize + step).rem_euclid(regions.len() as isize) as usize).copied().unwrap_or(false);
        if next {
            self.sidebar_focus = true;
            self.release_focus(ctx);
        } else {
            self.release_focus(ctx);
            let target = self.last_cell.or_else(|| self.cur.nb.cells().iter().find(|c| c.kind == CellKind::Code).map(|c| c.id));
            self.cur.focus = target;
        }
    }

    pub(crate) fn shortcut(ctx: &egui::Context, mods: Modifiers, key: Key) -> String {
        ctx.format_shortcut(&egui::KeyboardShortcut::new(mods, key))
    }

    pub(crate) fn menu_item(ui: &mut egui::Ui, theme: &Theme, label: &str, shortcut: Option<String>) -> bool {
        let clicked = menu_row(ui, theme, label, shortcut.as_deref()).clicked();
        if clicked {
            ui.close();
        }
        clicked
    }
}
