//! The start page: what an empty notebook shows. Ways to begin (open, recent files, the bundled examples) and a tip of
//! the day that can be paged through or switched off. Drawn under the first, empty cell, so typing still works at once.

use crate::cell_view::{EDITOR_PAD_X, GUTTER};
use crate::theme::{self, Theme};
use crate::{App, Cmd, examples, fonts, widgets};
use egui::{Key, Modifiers, RichText, Sense, vec2};
use std::path::PathBuf;

/// What the page needs to know, gathered by the app each frame.
pub struct StartInfo {
    /// Files opened before, the most recent first, including ones that are no longer there.
    pub recent: Vec<Recent>,
    /// The tip to show, with its position (1-based) and the number of tips; `None` when tips are switched off.
    pub tip: Option<(String, usize, usize)>,
}

/// One row of the recent list.
pub struct Recent {
    pub name: String,
    pub folder: String,
    pub path: PathBuf,
    pub missing: bool,
}

/// How many recent files the page lists.
const RECENT_SHOWN: usize = 5;

/// How many tips there are (a test keeps this equal to the length of [`tips`]).
pub const TIP_COUNT: usize = 10;

/// Short hints about things worth knowing, in the order they are paged through. Shortcuts follow the platform
/// (⌘ on a Mac, Ctrl elsewhere).
pub fn tips(ctx: &egui::Context) -> Vec<String> {
    let k = |m: Modifiers, key: Key| App::shortcut(ctx, m, key);
    let cmd = Modifiers::COMMAND;
    vec![
        format!("{} searches every command, file and function at once.", k(cmd, Key::P)),
        format!("{} runs a cell and moves on to the next; {} runs it and stays.", k(Modifiers::SHIFT, Key::Enter), k(cmd, Key::Enter)),
        "Declare what a symbol is, as in a = symbols('a', positive=True), and integrals and limits can use it.".to_owned(),
        "F1 lists every function with its signature; F2 inserts symbols and formulas.".to_owned(),
        format!("{} shows only the notebook: no menus, tabs or sidebar.", k(cmd | Modifiers::SHIFT, Key::M)),
        "Running a cell also runs the cells that use its results. Switch to lazy mode in the palette to only mark them stale.".to_owned(),
        format!("Open a folder to get a sidebar of its notebooks; {} shows or hides it.", k(cmd, Key::B)),
        "File > Import Mathematica file turns a .wl or .m file into a notebook, and says what it could not translate.".to_owned(),
        format!("{} shows the whole notebook as one text file, with the results beside it.", k(cmd | Modifiers::SHIFT, Key::T)),
        "Type a colour such as #2a9d8f in the palette to use it as the accent.".to_owned(),
    ]
}

/// The tip to start with: it changes from day to day.
pub fn tip_of_the_day(count: usize) -> usize {
    let days = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86_400);
    (days % count.max(1) as u64) as usize
}

/// A row you can click: a title with quiet text after it.
fn link_row(ui: &mut egui::Ui, theme: &Theme, title: &str, detail: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width().min(520.0), theme::ROW), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, theme::RADIUS, theme.surface_hover);
    }
    let mid = rect.center().y;
    let title_galley = ui.painter().layout_no_wrap(title.to_owned(), egui::FontId::new(theme::TEXT_UI, egui::FontFamily::Proportional), theme.accent);
    let after = rect.left() + 8.0 + title_galley.size().x + 12.0;
    ui.painter().galley(egui::pos2(rect.left() + 8.0, mid - title_galley.size().y / 2.0), title_galley, theme.accent);
    if !detail.is_empty() {
        let room = egui::Rect::from_min_max(egui::pos2(after, rect.top()), rect.right_bottom());
        let g = ui.painter().layout_no_wrap(detail.to_owned(), egui::FontId::new(theme::TEXT_SMALL, egui::FontFamily::Proportional), theme.text_faint);
        ui.painter().with_clip_rect(room).galley(egui::pos2(after, mid - g.size().y / 2.0), g, theme.text_faint);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// A recent file that is no longer where it was: dimmed, with a way to take it off the list. True when that is clicked.
fn missing_row(ui: &mut egui::Ui, theme: &Theme, file: &Recent) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width().min(520.0), theme::ROW), Sense::hover());
    let mid = rect.center().y;
    let button = egui::Rect::from_min_max(egui::pos2(rect.right() - 72.0, rect.top()), rect.right_bottom());
    let font = |size: f32| egui::FontId::new(size, egui::FontFamily::Proportional);
    let title = ui.painter().layout_no_wrap(file.name.clone(), font(theme::TEXT_UI), theme.text_faint);
    let after = rect.left() + 8.0 + title.size().x + 12.0;
    ui.painter().galley(egui::pos2(rect.left() + 8.0, mid - title.size().y / 2.0), title, theme.text_faint);
    let room = egui::Rect::from_min_max(egui::pos2(after, rect.top()), egui::pos2(button.left() - 6.0, rect.bottom()));
    let detail = ui.painter().layout_no_wrap(format!("not found in {}", file.folder), font(theme::TEXT_SMALL), theme.text_faint);
    ui.painter().with_clip_rect(room).galley(egui::pos2(after, mid - detail.size().y / 2.0), detail, theme.text_faint);
    ui.put(button, egui::Button::new(RichText::new("Remove").size(theme::TEXT_SMALL).color(theme.text_dim)).small()).clicked()
}

fn heading(ui: &mut egui::Ui, theme: &Theme, text: &str) {
    ui.add_space(14.0);
    ui.label(
        RichText::new(text.to_uppercase())
            .size(theme::TEXT_CAPTION)
            .font(egui::FontId::new(theme::TEXT_CAPTION, fonts::strong_family()))
            .color(theme.text_faint),
    );
    ui.add_space(2.0);
}

/// Draw the page. Returns what the person chose, if anything.
pub fn start_page(ui: &mut egui::Ui, theme: &Theme, info: &StartInfo) -> Option<Cmd> {
    let mut chosen = None;
    ui.add_space(28.0);
    ui.horizontal(|ui| {
        ui.add_space(GUTTER + EDITOR_PAD_X);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.label(RichText::new("A new notebook").font(egui::FontId::new(15.0, fonts::strong_family())).color(theme.text));
            ui.label(RichText::new("Type an expression in the cell above, such as integrate(x*sin(x), x), and run it.").size(13.5).color(theme.text_dim));
            if let Some((text, at, of)) = &info.tip {
                ui.add_space(6.0);
                egui::Frame::new().fill(theme.tint(theme.accent)).corner_radius(theme::RADIUS_LARGE).inner_margin(egui::Margin::symmetric(12, 8)).show(
                    ui,
                    |ui| {
                        ui.set_max_width(520.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("Tip").font(egui::FontId::new(theme::TEXT_UI, fonts::strong_family())).color(theme.accent));
                            ui.label(RichText::new(text).size(theme::TEXT_UI).color(theme.text));
                        });
                        ui.horizontal(|ui| {
                            let quiet = |t: &str| RichText::new(t).size(theme::TEXT_SMALL).color(theme.text_dim);
                            if ui.small_button(quiet("‹ Previous")).clicked() {
                                chosen = Some(Cmd::TipStep(-1));
                            }
                            ui.label(RichText::new(format!("{at} of {of}")).size(theme::TEXT_CAPTION).color(theme.text_faint));
                            if ui.small_button(quiet("Next ›")).clicked() {
                                chosen = Some(Cmd::TipStep(1));
                            }
                            if ui.small_button(quiet("Hide tips")).on_hover_text("Bring them back from the command palette").clicked() {
                                chosen = Some(Cmd::ToggleTips);
                            }
                        });
                    },
                );
            }
            heading(ui, theme, "Start");
            ui.horizontal(|ui| {
                if ui.button("Open file…").clicked() {
                    chosen = Some(Cmd::Open);
                }
                if ui.button("Open folder…").clicked() {
                    chosen = Some(Cmd::OpenFolder);
                }
                if ui.button("Import Mathematica file…").clicked() {
                    chosen = Some(Cmd::ImportMathematica);
                }
            });
            if !info.recent.is_empty() {
                heading(ui, theme, "Recent");
                for file in info.recent.iter().take(RECENT_SHOWN) {
                    if file.missing {
                        if missing_row(ui, theme, file) {
                            chosen = Some(Cmd::ForgetRecent(file.path.clone()));
                        }
                    } else if link_row(ui, theme, &file.name, &file.folder) {
                        chosen = Some(Cmd::File(file.path.clone()));
                    }
                }
            }
            heading(ui, theme, "Examples");
            for (i, (name, about, _)) in examples::EXAMPLES.iter().enumerate() {
                if link_row(ui, theme, name, about) {
                    chosen = Some(Cmd::Example(i));
                }
            }
            heading(ui, theme, "Keys");
            egui::Grid::new("empty-keys").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                for (keys, what) in [
                    ("⇧↵", "Run the cell and move to the next one"),
                    ("⌘↵", "Run the cell and stay"),
                    ("⇧⌘↵", "Run every cell"),
                    ("F1", "Browse all functions"),
                ] {
                    widgets::keycap(ui, theme, keys);
                    ui.label(RichText::new(what).size(13.0).color(theme.text_dim));
                    ui.end_row();
                }
            });
        });
    });
    chosen
}
