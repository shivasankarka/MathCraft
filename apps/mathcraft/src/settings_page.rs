//! The settings page (Cmd+,): every setting in one place, in sections, with a search field. Changes apply at once and
//! are saved by the same code as before (`persist_settings`, `keys.json`), so there is nothing to confirm.
//!
//! Layout idea from TeXCraft's settings dialog (its guide and screenshots were studied, no code taken): a list of
//! sections on the left, search at the top, and each setting a title with a quiet line under it and the control on
//! the right.

use crate::keymap::{self, Bind};
use crate::theme::{self, Theme};
use crate::{App, fonts, icons, settings, widgets};
use egui::{Align, Color32, Key, Layout, Margin, RichText, Sense, Stroke, vec2};
use mathcraft_notebook::RunMode;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Section {
    #[default]
    Appearance,
    Editor,
    Notebook,
    Keyboard,
}

impl Section {
    const ALL: [Section; 4] = [Section::Appearance, Section::Editor, Section::Notebook, Section::Keyboard];

    fn title(self) -> &'static str {
        match self {
            Section::Appearance => "Appearance",
            Section::Editor => "Editor",
            Section::Notebook => "Notebook",
            Section::Keyboard => "Keyboard",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Item {
    Theme,
    Accent,
    Zoom,
    Motion,
    Tips,
    Vim,
    Powers,
    RunMode,
    Strict,
    Keys,
}

/// Every setting: where it lives, its name, and the line under it. Search looks through the name and the line.
const ITEMS: [(Section, Item, &str, &str); 10] = [
    (Section::Appearance, Item::Theme, "Theme", "Light or dark, or as the system is set."),
    (
        Section::Appearance,
        Item::Accent,
        "Accent colour",
        "The colour of selections, links, focus and the main button. Pick one, or type a colour such as #2a9d8f.",
    ),
    (Section::Appearance, Item::Zoom, "Interface size", "Scales the whole window, text included. ⌘+ and ⌘- change it too."),
    (Section::Appearance, Item::Motion, "Reduce motion", "Panels and hover changes switch at once instead of sliding."),
    (Section::Appearance, Item::Tips, "Tip of the day", "Show a tip about a feature that is easy to miss on the start page."),
    (Section::Editor, Item::Vim, "Vim keys", "Modes and commands in cells and the text view. Editing keys only; the shortcuts of the app stay as they are."),
    (Section::Editor, Item::Powers, "Powers as superscripts", "Show x**2 as x² while you type in a cell. The file keeps x**2."),
    (Section::Notebook, Item::RunMode, "When a cell runs", "For this notebook: also run the cells that depend on it, or only mark them stale."),
    (Section::Notebook, Item::Strict, "Strict names", "For this notebook: every symbol must be declared with symbols() before it is used."),
    (Section::Keyboard, Item::Keys, "Keyboard shortcuts", "Press Change, then the new keys. Keys taken by another command are refused."),
];

/// A key being chosen for a command: what has been typed or pressed so far.
pub struct Capture {
    pub bind: Bind,
    pub text: String,
}

/// Words of `query` must all appear in the text (any case).
fn matches(query: &str, text: &str) -> bool {
    let text = text.to_lowercase();
    query.split_whitespace().all(|w| text.contains(&w.to_lowercase()))
}

/// The names of the settings that match `query`.
#[cfg(test)]
pub fn found(query: &str) -> Vec<&'static str> {
    ITEMS.iter().filter(|(_, item, title, about)| matches(query, &searchable(*item, title, about))).map(|(_, _, t, _)| *t).collect()
}

/// Setting names and the labels of the shortcuts, so that "save" or "sidebar" finds the keyboard section.
fn searchable(item: Item, title: &str, about: &str) -> String {
    let mut s = format!("{title} {about}");
    if item == Item::Keys {
        for b in keymap::ALL {
            s.push(' ');
            s.push_str(b.label());
        }
    }
    s
}

/// A few options in one rounded strip; the chosen one is raised. Returns the index clicked.
fn segmented(ui: &mut egui::Ui, theme: &Theme, options: &[&str], selected: usize) -> Option<usize> {
    let mut picked = None;
    egui::Frame::new().fill(theme.surface_hover).corner_radius(theme::RADIUS).inner_margin(Margin::same(2)).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.horizontal(|ui| {
            // the controls sit in a right-to-left row, which lays this strip out backwards: add the options last first
            for (i, label) in options.iter().enumerate().rev() {
                let font = egui::FontId::new(theme::TEXT_UI, if i == selected { fonts::strong_family() } else { egui::FontFamily::Proportional });
                let galley = ui.painter().layout_no_wrap((*label).to_owned(), font, if i == selected { theme.text } else { theme.text_dim });
                let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 22.0, 24.0), Sense::click());
                if i == selected {
                    ui.painter().rect_filled(rect, theme::RADIUS - 1, theme.surface);
                    ui.painter().rect_stroke(rect, theme::RADIUS - 1, Stroke::new(1.0, theme.border_strong), egui::StrokeKind::Inside);
                } else if resp.hovered() {
                    ui.painter().rect_filled(rect, theme::RADIUS - 1, theme.surface_pressed.gamma_multiply(0.5));
                }
                let color = if i == selected { theme.text } else { theme.text_dim };
                ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    picked = Some(i);
                }
            }
        });
    });
    picked
}

/// A switch drawn as a small rounded box with a check mark.
fn check_box(ui: &mut egui::Ui, theme: &Theme, on: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::click());
    let r = rect.shrink(1.0);
    if on {
        ui.painter().rect_filled(r, theme::RADIUS_SMALL + 1, theme.accent);
        let (a, b, c) = (r.center() + vec2(-4.0, 0.5), r.center() + vec2(-1.2, 3.4), r.center() + vec2(4.2, -3.0));
        let tick = if crate::colour::contrast(Color32::WHITE, theme.accent) >= crate::colour::contrast(Color32::BLACK, theme.accent) {
            Color32::WHITE
        } else {
            Color32::BLACK
        };
        ui.painter().line_segment([a, b], Stroke::new(1.8, tick));
        ui.painter().line_segment([b, c], Stroke::new(1.8, tick));
    } else {
        ui.painter().rect_stroke(
            r,
            theme::RADIUS_SMALL + 1,
            Stroke::new(1.3, if resp.hovered() { theme.text_dim } else { theme.border_strong }),
            egui::StrokeKind::Inside,
        );
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

impl App {
    /// The settings page, when it is open.
    pub(crate) fn settings_window(&mut self, ctx: &egui::Context, theme: &Theme) {
        if !self.show_settings {
            return;
        }
        let screen = ctx.content_rect();
        // a veil over the notebook; clicking it closes the page
        let mut close = false;
        egui::Area::new(egui::Id::unique("settings-veil")).order(egui::Order::Middle).fixed_pos(screen.min).show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(rect, 0.0, Color32::from_black_alpha(if theme.dark { 130 } else { 70 }));
            close |= resp.clicked();
        });
        let size = vec2((screen.width() - 48.0).clamp(420.0, 820.0), (screen.height() - 64.0).clamp(300.0, 600.0));
        egui::Window::new("Settings")
            .title_bar(false)
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .fixed_size(size)
            .collapsible(false)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(theme.surface)
                    .stroke(Stroke::new(1.0, if theme.dark { theme.border_strong } else { theme.border }))
                    .corner_radius(theme::RADIUS_LARGE + 4)
                    .shadow(theme.window_shadow())
                    .inner_margin(Margin::symmetric(22, 18)),
            )
            .show(ctx, |ui| {
                ui.set_min_size(size - vec2(44.0, 36.0));
                close |= self.settings_header(ui, theme);
                ui.add_space(12.0);
                let height = ui.available_height();
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(vec2(176.0, height), Layout::top_down(Align::Min), |ui| self.settings_nav(ui, theme));
                    ui.add_space(14.0);
                    ui.allocate_ui_with_layout(vec2(ui.available_width(), height), Layout::top_down(Align::Min), |ui| {
                        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.settings_content(ui, ctx, theme));
                    });
                });
            });
        // Esc clears the search first, then closes; while a key is being chosen it only cancels that
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            if self.key_capture.is_some() {
                self.key_capture = None;
            } else if !self.settings_query.is_empty() {
                self.settings_query.clear();
            } else {
                close = true;
            }
        }
        if close {
            self.show_settings = false;
            self.key_capture = None;
            self.settings_query.clear();
        }
    }

    fn settings_header(&mut self, ui: &mut egui::Ui, theme: &Theme) -> bool {
        let mut close = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Settings").font(egui::FontId::new(17.0, fonts::strong_family())).color(theme.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icons::button(ui, theme, icons::Icon::Close, "Close (Esc)").clicked() {
                    close = true;
                }
                ui.add_space(6.0);
                let search = ui.add(
                    egui::TextEdit::singleline(&mut self.settings_query)
                        .hint_text(RichText::new("Search settings").color(theme.text_faint))
                        .margin(Margin { left: 28, right: 8, top: 5, bottom: 5 })
                        .desired_width(260.0),
                );
                let glass = egui::Rect::from_center_size(egui::pos2(search.rect.left() + 15.0, search.rect.center().y), vec2(13.0, 13.0));
                icons::paint(ui.painter(), icons::Icon::Search, glass, theme.text_faint);
                if self.settings_focus_search {
                    search.request_focus();
                    self.settings_focus_search = false;
                }
            });
        });
        close
    }

    fn settings_nav(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        ui.spacing_mut().item_spacing.y = 2.0;
        for section in Section::ALL {
            let selected = self.settings_query.is_empty() && self.settings_section == section;
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
            if selected {
                ui.painter().rect_filled(rect, theme::RADIUS, theme.selected_row());
            } else if resp.hovered() {
                ui.painter().rect_filled(rect, theme::RADIUS, theme.surface_hover);
            }
            let font = egui::FontId::new(theme::TEXT_UI + 0.5, if selected { fonts::strong_family() } else { egui::FontFamily::Proportional });
            ui.painter().text(
                egui::pos2(rect.left() + 12.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                section.title(),
                font,
                if selected { theme.text } else { theme.text_dim },
            );
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.settings_section = section;
                self.settings_query.clear();
            }
        }
    }

    fn settings_content(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, theme: &Theme) {
        let query = self.settings_query.trim().to_owned();
        if query.is_empty() {
            for (section, item, title, about) in ITEMS {
                if section == self.settings_section {
                    self.setting_row(ui, ctx, theme, item, title, about);
                }
            }
            return;
        }
        let found: Vec<_> = ITEMS.iter().filter(|(_, item, title, about)| matches(&query, &searchable(*item, title, about))).collect();
        ui.label(
            RichText::new(match found.len() {
                0 => "No settings found".to_owned(),
                1 => "1 setting found".to_owned(),
                n => format!("{n} settings found"),
            })
            .size(theme::TEXT_SMALL)
            .color(theme.text_faint),
        );
        ui.add_space(6.0);
        for section in Section::ALL {
            let mine: Vec<_> = found.iter().filter(|(s, ..)| *s == section).collect();
            if mine.is_empty() {
                continue;
            }
            ui.label(RichText::new(section.title()).font(egui::FontId::new(15.0, fonts::strong_family())).color(theme.text));
            ui.add_space(6.0);
            for (_, item, title, about) in mine {
                self.setting_row(ui, ctx, theme, *item, title, about);
            }
        }
    }

    /// One setting: its name and the line under it on the left, its control on the right.
    fn setting_row(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, theme: &Theme, item: Item, title: &str, about: &str) {
        let wide = matches!(item, Item::Keys | Item::Accent);
        ui.horizontal_top(|ui| {
            let text_w = if wide { ui.available_width() } else { (ui.available_width() * 0.55).max(180.0) };
            ui.vertical(|ui| {
                ui.set_width(text_w);
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(RichText::new(title).size(theme::TEXT_UI + 1.0).color(theme.text));
                ui.add(egui::Label::new(RichText::new(about).size(theme::TEXT_SMALL + 0.5).color(theme.text_dim)).wrap());
            });
            if !wide {
                ui.with_layout(Layout::right_to_left(Align::TOP), |ui| self.setting_control(ui, ctx, theme, item));
            }
        });
        if wide {
            ui.add_space(8.0);
            self.setting_control(ui, ctx, theme, item);
        }
        ui.add_space(18.0);
    }

    fn setting_control(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, theme: &Theme, item: Item) {
        match item {
            Item::Theme => {
                const CHOICES: [egui::ThemePreference; 3] = [egui::ThemePreference::System, egui::ThemePreference::Light, egui::ThemePreference::Dark];
                let pref = ctx.options(|o| o.theme_preference);
                let now = CHOICES.iter().position(|p| *p == pref).unwrap_or(0);
                // right-to-left layout: the strip first, then what the system has chosen to its left
                if let Some(choice) = segmented(ui, theme, &["System", "Light", "Dark"], now).and_then(|i| CHOICES.get(i)) {
                    ctx.set_theme(*choice);
                }
                if pref == egui::ThemePreference::System {
                    ui.label(RichText::new(format!("now {}", theme.name.to_lowercase())).size(theme::TEXT_SMALL).color(theme.text_faint));
                }
            }
            Item::Accent => self.accent_control(ui, theme),
            Item::Zoom => {
                let mut zoom = ctx.zoom_factor();
                ui.horizontal(|ui| {
                    if ui.small_button("Reset").clicked() {
                        zoom = 1.0;
                    }
                    ui.add(
                        egui::Slider::new(&mut zoom, settings::ZOOM_RANGE.0..=settings::ZOOM_RANGE.1)
                            .custom_formatter(|v, _| format!("{:.0}%", v * 100.0))
                            .step_by(0.05),
                    );
                });
                if (zoom - ctx.zoom_factor()).abs() > 1e-4 {
                    ctx.set_zoom_factor(zoom);
                }
            }
            Item::Motion => {
                if check_box(ui, theme, self.reduce_motion) {
                    self.reduce_motion = !self.reduce_motion;
                    widgets::set_motion(ctx, self.reduce_motion);
                }
            }
            Item::Tips => {
                if check_box(ui, theme, !self.hide_tips) {
                    self.hide_tips = !self.hide_tips;
                }
            }
            Item::Vim => {
                if check_box(ui, theme, self.vim) {
                    self.vim = !self.vim;
                }
            }
            Item::Powers => {
                if check_box(ui, theme, self.pretty) {
                    self.pretty = !self.pretty;
                }
            }
            Item::RunMode => {
                let now = usize::from(self.cur.nb.mode == RunMode::Lazy);
                if let Some(i) = segmented(ui, theme, &["Run dependents", "Mark stale"], now) {
                    self.cur.nb.mode = if i == 0 { RunMode::Auto } else { RunMode::Lazy };
                }
            }
            Item::Strict => {
                if check_box(ui, theme, self.cur.nb.strict) {
                    self.cur.nb.strict = !self.cur.nb.strict;
                }
            }
            Item::Keys => self.keys_control(ui, ctx, theme),
        }
    }

    /// Round swatches for the presets, and a field for any `#rrggbb`.
    fn accent_control(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let current = self.accent.as_deref().unwrap_or("blue").to_owned();
            let mut swatches: Vec<(&str, Color32)> = Vec::new();
            for (name, dark, light) in settings::ACCENTS {
                let [r, g, b] = if theme.dark { dark } else { light };
                swatches.push((name, Color32::from_rgb(r, g, b)));
            }
            if cfg!(target_os = "macos") {
                let (dark, light) = settings::accent_colors(settings::SYSTEM_ACCENT).unwrap_or_default();
                swatches.insert(0, (settings::SYSTEM_ACCENT, if theme.dark { dark } else { light }));
            }
            for (name, color) in swatches {
                let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
                ui.painter().circle_filled(rect.center(), 10.5, color);
                let selected = current == name;
                if selected {
                    ui.painter().circle_stroke(rect.center(), 13.0, Stroke::new(2.0, theme.text));
                    let tick = if crate::colour::contrast(Color32::WHITE, color) >= crate::colour::contrast(Color32::BLACK, color) {
                        Color32::WHITE
                    } else {
                        Color32::BLACK
                    };
                    let c = rect.center();
                    ui.painter().line_segment([c + vec2(-4.0, 0.5), c + vec2(-1.2, 3.4)], Stroke::new(1.8, tick));
                    ui.painter().line_segment([c + vec2(-1.2, 3.4), c + vec2(4.2, -3.0)], Stroke::new(1.8, tick));
                } else if resp.hovered() {
                    ui.painter().circle_stroke(rect.center(), 13.0, Stroke::new(1.5, theme.border_strong));
                }
                // the system's colour is usually one of the presets too, so it carries a letter
                if name == settings::SYSTEM_ACCENT && !selected {
                    let ink = if crate::colour::contrast(Color32::WHITE, color) >= crate::colour::contrast(Color32::BLACK, color) {
                        Color32::WHITE
                    } else {
                        Color32::BLACK
                    };
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "A", egui::FontId::new(11.0, crate::fonts::strong_family()), ink);
                }
                if resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(if name == settings::SYSTEM_ACCENT { "Follow the system accent" } else { name })
                    .clicked()
                {
                    self.accent = (name != "blue").then(|| name.to_owned());
                    self.accent_input.clear();
                    self.rebuild_themes();
                }
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Other colour").size(theme::TEXT_SMALL + 0.5).color(theme.text_dim));
            let valid = settings::parse_hex(self.accent_input.trim()).is_some();
            let ink = if valid || self.accent_input.is_empty() { theme.text } else { theme.danger };
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.accent_input)
                    .hint_text(RichText::new("#2a9d8f").color(theme.text_faint))
                    .desired_width(96.0)
                    .text_color(ink),
            );
            if valid && (edit.lost_focus() || edit.changed()) {
                self.accent = Some(self.accent_input.trim().to_lowercase());
                self.rebuild_themes();
            }
            if self.accent.as_deref().is_some_and(|a| settings::parse_hex(a).is_some()) {
                ui.label(RichText::new("It is adjusted to stay readable on the page.").size(theme::TEXT_CAPTION).color(theme.text_faint));
            }
        });
    }

    /// The shortcut list: each command with its key, a way to change it, and a reset.
    fn keys_control(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, theme: &Theme) {
        // a key pressed while choosing one (the system menu takes some before the window sees them: see poll_native_menu)
        if let Some(cap) = &mut self.key_capture {
            let events = ctx.input(|i| i.events.clone());
            for e in events {
                if let egui::Event::Key { key, pressed: true, modifiers, repeat: false, .. } = e {
                    let bare = !(modifiers.command || modifiers.ctrl || modifiers.alt || modifiers.mac_cmd);
                    let function =
                        matches!(key, Key::F1 | Key::F2 | Key::F3 | Key::F4 | Key::F5 | Key::F6 | Key::F7 | Key::F8 | Key::F9 | Key::F10 | Key::F11 | Key::F12);
                    if key == Key::Escape {
                        continue;
                    }
                    // plain letters are typing into the field; a modifier or a function key is a shortcut
                    if !bare || function {
                        cap.text = keymap::describe(&egui::KeyboardShortcut::new(modifiers, key));
                    }
                }
            }
        }
        let mut change: Option<(Bind, egui::KeyboardShortcut)> = None;
        let mut reset: Option<Bind> = None;
        let mut start: Option<Bind> = None;
        let mut cancel = false;
        let note = self.key_note.clone();
        for bind in keymap::ALL {
            let capturing = self.key_capture.as_ref().is_some_and(|c| c.bind == bind);
            ui.horizontal(|ui| {
                ui.set_min_height(28.0);
                ui.label(RichText::new(bind.label()).size(theme::TEXT_UI).color(theme.text_dim));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if capturing {
                        if ui.small_button("Cancel").clicked() {
                            cancel = true;
                        }
                        if let Some(cap) = &mut self.key_capture {
                            let edit = ui.add(
                                egui::TextEdit::singleline(&mut cap.text)
                                    .hint_text(RichText::new("Press the keys").color(theme.text_faint))
                                    .desired_width(150.0),
                            );
                            edit.request_focus();
                            if edit.has_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                                match keymap::parse_shortcut(&cap.text) {
                                    Some(s) => change = Some((bind, s)),
                                    None => self.key_note = Some(format!("`{}` is not a key; write it like Cmd+Shift+K", cap.text)),
                                }
                            }
                        }
                    } else {
                        if !self.keys.is_default(bind) && icons::button(ui, theme, icons::Icon::Close, "Back to the default key").clicked() {
                            reset = Some(bind);
                        }
                        if ui.small_button("Change").clicked() {
                            start = Some(bind);
                        }
                        widgets::keycap(ui, theme, &self.keys.text(ctx, bind));
                    }
                });
            });
        }
        if let Some(n) = note {
            ui.label(RichText::new(n).size(theme::TEXT_SMALL).color(theme.warn));
        }
        ui.add_space(8.0);
        if ui.button("Reset all to defaults").clicked() {
            self.keys.reset_all();
            self.keys_changed();
            self.key_note = None;
        }
        if cancel {
            self.key_capture = None;
            self.key_note = None;
        }
        if let Some(b) = start {
            self.key_capture = Some(Capture { bind: b, text: String::new() });
            self.key_note = None;
        }
        if let Some(b) = reset {
            match self.keys.reset(b) {
                Ok(()) => {
                    self.keys_changed();
                    self.key_note = None;
                }
                Err(other) => self.key_note = Some(format!("The default key of {} is used by {} now", b.label(), other.label())),
            }
        }
        if let Some((b, s)) = change {
            match self.keys.set(b, s) {
                Ok(()) => {
                    self.keys_changed();
                    self.key_capture = None;
                    self.key_note = None;
                }
                Err(other) => self.key_note = Some(format!("{} is already used by {}", keymap::describe(&s), other.label())),
            }
        }
    }

    /// The keys changed: save them and show them in the menu bar.
    pub(crate) fn keys_changed(&mut self) {
        if let Some(dir) = &self.config
            && let Err(e) = self.keys.save(dir)
        {
            self.status = format!("Could not save keys.json: {e}");
        }
        if let Some(menu) = &self.native_menu {
            menu.set_keys(&self.keys);
        }
    }

    /// Open the page, with the search field ready.
    pub(crate) fn open_settings(&mut self) {
        self.show_settings = true;
        self.settings_focus_search = true;
    }
}
