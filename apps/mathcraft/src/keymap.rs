//! Keyboard shortcuts as data: every app-level command has a default key, and `keys.json` in the config folder can
//! replace any of them (`{"save": "Cmd+Shift+S", "focus": "Ctrl+Alt+F"}`). A key that is already taken by another
//! command, or that cannot be read, is skipped with a note, so the file can never leave a command without a key
//! by accident. Editing keys inside cells (the editor's own, and Vim's) are not part of this.

use egui::{Key, KeyboardShortcut, Modifiers};
use serde_json::Value;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bind {
    New,
    Open,
    Save,
    CloseTab,
    NextTab,
    PrevTab,
    RunAll,
    Interrupt,
    UndoCell,
    RedoCell,
    PrevCell,
    NextCell,
    Find,
    Palette,
    Functions,
    Symbols,
    Sidebar,
    TextView,
    Focus,
    NextRegion,
    PrevRegion,
    Settings,
}

pub const ALL: [Bind; 22] = [
    Bind::New,
    Bind::Open,
    Bind::Save,
    Bind::CloseTab,
    Bind::NextTab,
    Bind::PrevTab,
    Bind::RunAll,
    Bind::Interrupt,
    Bind::UndoCell,
    Bind::RedoCell,
    Bind::PrevCell,
    Bind::NextCell,
    Bind::Find,
    Bind::Palette,
    Bind::Functions,
    Bind::Symbols,
    Bind::Sidebar,
    Bind::TextView,
    Bind::Focus,
    Bind::NextRegion,
    Bind::PrevRegion,
    Bind::Settings,
];

impl Bind {
    /// The name used in `keys.json`.
    pub fn id(self) -> &'static str {
        match self {
            Bind::New => "new",
            Bind::Open => "open",
            Bind::Save => "save",
            Bind::CloseTab => "close-tab",
            Bind::NextTab => "next-tab",
            Bind::PrevTab => "previous-tab",
            Bind::RunAll => "run-all",
            Bind::Interrupt => "interrupt",
            Bind::UndoCell => "undo-cell",
            Bind::RedoCell => "redo-cell",
            Bind::PrevCell => "previous-cell",
            Bind::NextCell => "next-cell",
            Bind::Find => "find",
            Bind::Palette => "commands",
            Bind::Functions => "functions",
            Bind::Symbols => "symbols",
            Bind::Sidebar => "sidebar",
            Bind::TextView => "text-view",
            Bind::Focus => "focus",
            Bind::NextRegion => "next-region",
            Bind::PrevRegion => "previous-region",
            Bind::Settings => "settings",
        }
    }

    /// What it does, for the shortcut list.
    pub fn label(self) -> &'static str {
        match self {
            Bind::New => "New notebook",
            Bind::Open => "Open a file",
            Bind::Save => "Save",
            Bind::CloseTab => "Close the tab",
            Bind::NextTab => "Next tab",
            Bind::PrevTab => "Previous tab",
            Bind::RunAll => "Run all cells",
            Bind::Interrupt => "Interrupt the computation",
            Bind::UndoCell => "Undo a cell change",
            Bind::RedoCell => "Redo a cell change",
            Bind::PrevCell => "Go to the previous cell",
            Bind::NextCell => "Go to the next cell",
            Bind::Find => "Find and replace",
            Bind::Palette => "Search commands",
            Bind::Functions => "Browse all functions",
            Bind::Symbols => "Insert symbols and formulas",
            Bind::Sidebar => "Show or hide the sidebar",
            Bind::TextView => "Switch between notebook and text view",
            Bind::Focus => "Focus mode",
            Bind::NextRegion => "Move to the next part of the window",
            Bind::PrevRegion => "Move to the previous part of the window",
            Bind::Settings => "Open the settings",
        }
    }

    pub fn default_shortcut(self) -> KeyboardShortcut {
        let (cmd, shift) = (Modifiers::COMMAND, Modifiers::SHIFT);
        let (m, k) = match self {
            Bind::New => (cmd, Key::N),
            Bind::Open => (cmd, Key::O),
            Bind::Save => (cmd, Key::S),
            Bind::CloseTab => (cmd, Key::W),
            Bind::NextTab => (Modifiers::CTRL, Key::Tab),
            Bind::PrevTab => (Modifiers::CTRL | shift, Key::Tab),
            Bind::RunAll => (cmd | shift, Key::Enter),
            Bind::Interrupt => (cmd, Key::Period),
            Bind::UndoCell => (cmd, Key::Z),
            Bind::RedoCell => (cmd | shift, Key::Z),
            Bind::PrevCell => (cmd | Modifiers::ALT, Key::ArrowUp),
            Bind::NextCell => (cmd | Modifiers::ALT, Key::ArrowDown),
            Bind::Find => (cmd, Key::F),
            Bind::Palette => (cmd, Key::P),
            Bind::Functions => (Modifiers::NONE, Key::F1),
            Bind::Symbols => (Modifiers::NONE, Key::F2),
            Bind::Sidebar => (cmd, Key::B),
            Bind::TextView => (cmd | shift, Key::T),
            Bind::Focus => (cmd | shift, Key::M),
            Bind::NextRegion => (Modifiers::NONE, Key::F6),
            Bind::PrevRegion => (shift, Key::F6),
            Bind::Settings => (cmd, Key::Comma),
        };
        KeyboardShortcut::new(m, k)
    }
}

#[derive(Clone, Debug)]
pub struct Keymap {
    keys: Vec<(Bind, KeyboardShortcut)>,
    /// Entries of `keys.json` that were skipped, each with the reason.
    pub notes: Vec<String>,
}

impl Default for Keymap {
    fn default() -> Self {
        Keymap { keys: ALL.iter().map(|b| (*b, b.default_shortcut())).collect(), notes: Vec::new() }
    }
}

fn modifier_count(m: Modifiers) -> usize {
    [m.alt, m.ctrl, m.shift, m.mac_cmd, m.command].iter().filter(|b| **b).count()
}

impl Keymap {
    /// The defaults with the replacements from the text of a `keys.json`.
    pub fn parse(text: &str) -> Keymap {
        let mut map = Keymap::default();
        let Ok(Value::Object(entries)) = serde_json::from_str::<Value>(text) else {
            if !text.trim().is_empty() {
                map.notes.push("keys.json is not a JSON object, so the default keys are used".into());
            }
            return map;
        };
        for (name, value) in entries {
            let Some(bind) = ALL.iter().copied().find(|b| b.id() == name) else {
                map.notes.push(format!("keys.json: `{name}` is not a command"));
                continue;
            };
            let Some(shortcut) = value.as_str().and_then(parse_shortcut) else {
                map.notes.push(format!("keys.json: cannot read the key for `{name}`; try something like \"Cmd+Shift+K\""));
                continue;
            };
            if let Some((other, _)) = map.keys.iter().find(|(b, s)| *b != bind && *s == shortcut) {
                map.notes.push(format!("keys.json: that key for `{name}` is already used by `{}`", other.id()));
                continue;
            }
            if let Some(slot) = map.keys.iter_mut().find(|(b, _)| *b == bind) {
                slot.1 = shortcut;
            }
        }
        map
    }

    pub fn load(dir: Option<&Path>) -> Keymap {
        dir.and_then(|d| std::fs::read_to_string(d.join("keys.json")).ok()).map(|t| Keymap::parse(&t)).unwrap_or_default()
    }

    pub fn get(&self, bind: Bind) -> KeyboardShortcut {
        self.keys.iter().find(|(b, _)| *b == bind).map_or_else(|| bind.default_shortcut(), |(_, s)| *s)
    }

    /// The key as it is written on this platform (`⌘S` on a Mac, `Ctrl+S` elsewhere).
    pub fn text(&self, ctx: &egui::Context, bind: Bind) -> String {
        ctx.format_shortcut(&self.get(bind))
    }

    /// Every bind that was pressed this frame, most specific key first so that Cmd+Shift+Z is not read as Cmd+Z.
    /// `allowed` can hold back some (cell undo while a text editor has the keyboard).
    pub fn pressed_all(&self, ctx: &egui::Context, allowed: impl Fn(Bind) -> bool) -> Vec<Bind> {
        let mut order: Vec<(Bind, KeyboardShortcut)> = self.keys.iter().copied().filter(|(b, _)| allowed(*b)).collect();
        order.sort_by_key(|(_, s)| std::cmp::Reverse(modifier_count(s.modifiers)));
        order.into_iter().filter(|(_, s)| ctx.input_mut(|i| i.consume_shortcut(s))).map(|(b, _)| b).collect()
    }

    /// The key as `keys.json` writes it (`Cmd+Shift+Enter`), which [`parse_shortcut`] reads back.
    pub fn written(&self, bind: Bind) -> String {
        describe(&self.get(bind))
    }

    /// Give `bind` a new key. `Err` names the command that already has it, and nothing changes.
    pub fn set(&mut self, bind: Bind, shortcut: KeyboardShortcut) -> Result<(), Bind> {
        if let Some((other, _)) = self.keys.iter().find(|(b, s)| *b != bind && *s == shortcut) {
            return Err(*other);
        }
        if let Some(slot) = self.keys.iter_mut().find(|(b, _)| *b == bind) {
            slot.1 = shortcut;
        }
        Ok(())
    }

    /// Whether `bind` still has its default key.
    pub fn is_default(&self, bind: Bind) -> bool {
        self.get(bind) == bind.default_shortcut()
    }

    /// Put `bind` back on its default key. `Err` names the command that holds that key now (the key stays as it is).
    pub fn reset(&mut self, bind: Bind) -> Result<(), Bind> {
        self.set(bind, bind.default_shortcut())
    }

    /// Every command back on its default key.
    pub fn reset_all(&mut self) {
        self.keys = ALL.iter().map(|b| (*b, b.default_shortcut())).collect();
    }

    /// Only the keys that differ from the defaults, as the text of a `keys.json`.
    pub fn changes_json(&self) -> String {
        let map: serde_json::Map<String, Value> =
            ALL.iter().filter(|b| !self.is_default(**b)).map(|b| (b.id().to_owned(), Value::String(self.written(*b)))).collect();
        serde_json::to_string_pretty(&Value::Object(map)).unwrap_or_default() + "\n"
    }

    /// Write the changed keys to `keys.json` in `dir`; with none changed, remove the file.
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        let path = dir.join("keys.json");
        if ALL.iter().all(|b| self.is_default(*b)) {
            return match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        }
        std::fs::create_dir_all(dir)?;
        std::fs::write(path, self.changes_json())
    }

    /// The key as a system-menu accelerator (`cmd+shift+enter`), when it can be written that way.
    pub fn accelerator(&self, bind: Bind) -> Option<String> {
        let s = self.get(bind);
        let mut parts = Vec::new();
        if s.modifiers.command || s.modifiers.mac_cmd {
            parts.push("cmd");
        }
        if s.modifiers.ctrl {
            parts.push("ctrl");
        }
        if s.modifiers.alt {
            parts.push("alt");
        }
        if s.modifiers.shift {
            parts.push("shift");
        }
        let key = match s.logical_key {
            Key::Enter => "enter".to_owned(),
            Key::Tab => "tab".to_owned(),
            Key::Space => "space".to_owned(),
            Key::Period => ".".to_owned(),
            Key::Comma => ",".to_owned(),
            Key::ArrowUp => "up".to_owned(),
            Key::ArrowDown => "down".to_owned(),
            Key::ArrowLeft => "left".to_owned(),
            Key::ArrowRight => "right".to_owned(),
            k => {
                let n = k.name();
                let single = n.len() == 1 && n.chars().all(|c| c.is_ascii_alphanumeric());
                let function = n.len() >= 2 && n.starts_with('F') && n[1..].chars().all(|c| c.is_ascii_digit());
                if !(single || function) {
                    return None;
                }
                n.to_lowercase()
            }
        };
        parts.push(&key);
        Some(parts.join("+"))
    }
}

/// A key as `keys.json` writes it (`Cmd+Shift+Enter`).
pub fn describe(s: &KeyboardShortcut) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if s.modifiers.command || s.modifiers.mac_cmd {
        parts.push("Cmd");
    } else if s.modifiers.ctrl {
        parts.push("Ctrl");
    }
    if s.modifiers.alt {
        parts.push("Alt");
    }
    if s.modifiers.shift {
        parts.push("Shift");
    }
    parts.push(s.logical_key.name());
    parts.join("+")
}

/// `Cmd+Shift+K`, `ctrl+.`, `F6`, `Alt+Up`: modifiers and a key joined by `+`, in any case. `Cmd` (also `Command` and
/// `Mod`) is ⌘ on a Mac and Ctrl elsewhere, as it is for the defaults.
pub fn parse_shortcut(text: &str) -> Option<KeyboardShortcut> {
    let mut modifiers = Modifiers::NONE;
    // a trailing "+" is the key itself ("Cmd++")
    let trimmed = text.trim();
    let (head, last) = match trimmed.strip_suffix('+') {
        Some(rest) if rest.is_empty() || rest.ends_with('+') => (rest.trim_end_matches('+'), "+"),
        _ => match trimmed.rsplit_once('+') {
            Some((h, l)) => (h, l),
            None => ("", trimmed),
        },
    };
    for part in head.split('+').map(str::trim).filter(|p| !p.is_empty()) {
        match part.to_lowercase().as_str() {
            "cmd" | "command" | "mod" => modifiers |= Modifiers::COMMAND,
            "ctrl" | "control" => modifiers |= Modifiers::CTRL,
            "alt" | "option" | "opt" => modifiers |= Modifiers::ALT,
            "shift" => modifiers |= Modifiers::SHIFT,
            _ => return None,
        }
    }
    // names are case-insensitive: "enter", "F6", "k"
    let name = last.trim();
    let key = Key::from_name(name).or_else(|| {
        let mut c = name.chars();
        let first = c.next()?;
        let cap: String = first.to_uppercase().chain(c.flat_map(char::to_lowercase)).collect();
        Key::from_name(&cap)
    });
    key.map(|k| KeyboardShortcut::new(modifiers, k))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_are_read_in_any_case() {
        assert_eq!(parse_shortcut("Cmd+Shift+K"), Some(KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::K)));
        assert_eq!(parse_shortcut("ctrl+."), Some(KeyboardShortcut::new(Modifiers::CTRL, Key::Period)));
        assert_eq!(parse_shortcut("f6"), Some(KeyboardShortcut::new(Modifiers::NONE, Key::F6)));
        assert_eq!(parse_shortcut("Alt+Up"), Some(KeyboardShortcut::new(Modifiers::ALT, Key::ArrowUp)));
        assert_eq!(parse_shortcut("cmd+enter"), Some(KeyboardShortcut::new(Modifiers::COMMAND, Key::Enter)));
        assert_eq!(parse_shortcut("Cmd++"), Some(KeyboardShortcut::new(Modifiers::COMMAND, Key::Plus)));
        assert_eq!(parse_shortcut("Hyper+K"), None);
        assert_eq!(parse_shortcut("Cmd+"), None);
        assert_eq!(parse_shortcut(""), None);
    }

    #[test]
    fn the_defaults_do_not_collide() {
        let map = Keymap::default();
        for (i, (a, sa)) in map.keys.iter().enumerate() {
            for (b, sb) in &map.keys[i + 1..] {
                assert_ne!(sa, sb, "{a:?} and {b:?} share a key");
            }
        }
        assert_eq!(map.keys.len(), ALL.len());
        let mut ids: Vec<_> = ALL.iter().map(|b| b.id()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), ALL.len(), "ids are unique");
    }

    #[test]
    fn a_file_replaces_keys_and_skips_what_it_cannot_use() {
        let map = Keymap::parse(r#"{"save": "Cmd+Shift+S", "focus": "Hyper+F", "bogus": "Cmd+J", "open": "Cmd+S"}"#);
        assert_eq!(map.get(Bind::Save), KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::S));
        assert_eq!(map.get(Bind::Focus), Bind::Focus.default_shortcut(), "an unreadable key keeps the default");
        // entries are read in name order: `open` asks for Cmd+S before `save` has moved away from it, so it is refused
        assert_eq!(map.notes.len(), 3, "{:?}", map.notes);
        assert_eq!(map.get(Bind::Open), Bind::Open.default_shortcut());
        assert!(Keymap::parse("{ not json").notes.len() == 1 && Keymap::parse("").notes.is_empty());
        let taken = Keymap::parse(r#"{"open": "Cmd+W"}"#);
        assert_eq!(taken.get(Bind::Open), Bind::Open.default_shortcut());
        assert!(taken.notes[0].contains("close-tab"));
    }

    #[test]
    fn system_menu_accelerators_follow_the_keys() {
        let map = Keymap::default();
        assert_eq!(map.accelerator(Bind::RunAll).as_deref(), Some("cmd+shift+enter"));
        assert_eq!(map.accelerator(Bind::Interrupt).as_deref(), Some("cmd+."));
        assert_eq!(map.accelerator(Bind::Functions).as_deref(), Some("f1"));
        assert_eq!(map.accelerator(Bind::Save).as_deref(), Some("cmd+s"));
        let moved = Keymap::parse(r#"{"save": "Cmd+Alt+K"}"#);
        assert_eq!(moved.accelerator(Bind::Save).as_deref(), Some("cmd+alt+k"));
    }

    #[test]
    fn every_key_reads_back_from_the_way_it_is_written() {
        let map = Keymap::default();
        let all: serde_json::Map<String, Value> = ALL.iter().map(|b| (b.id().to_owned(), Value::String(map.written(*b)))).collect();
        let again = Keymap::parse(&Value::Object(all).to_string());
        assert!(again.notes.is_empty(), "{:?}", again.notes);
        for b in ALL {
            assert_eq!(again.get(b), map.get(b), "{b:?} written as {}", map.written(b));
        }
    }

    #[test]
    fn keys_can_be_changed_reset_and_saved_as_changes_only() {
        let mut map = Keymap::default();
        let k = parse_shortcut("Cmd+Shift+K").unwrap();
        assert_eq!(map.set(Bind::Save, k), Ok(()));
        assert!(!map.is_default(Bind::Save) && map.get(Bind::Save) == k);
        // taken keys are refused and nothing moves
        assert_eq!(map.set(Bind::Open, k), Err(Bind::Save));
        assert!(map.is_default(Bind::Open));
        assert_eq!(map.set(Bind::Open, Bind::Find.default_shortcut()), Err(Bind::Find));
        let json = map.changes_json();
        assert_eq!(Keymap::parse(&json).get(Bind::Save), k);
        assert!(json.contains("save") && !json.contains("open"), "{json}");
        // Save's old key is free now, and a reset onto a key someone else took is refused
        assert_eq!(map.set(Bind::Open, Bind::Save.default_shortcut()), Ok(()));
        assert_eq!(map.reset(Bind::Save), Err(Bind::Open));
        map.reset_all();
        assert!(ALL.iter().all(|b| map.is_default(*b)));
        let dir = std::env::temp_dir().join(format!("mathcraft-keys-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(map.save(&dir).is_ok() && !dir.join("keys.json").exists(), "nothing changed: no file");
        assert_eq!(map.set(Bind::Save, k), Ok(()));
        assert!(map.save(&dir).is_ok());
        assert_eq!(Keymap::load(Some(&dir)).get(Bind::Save), k);
        map.reset_all();
        assert!(map.save(&dir).is_ok() && !dir.join("keys.json").exists(), "back to the defaults: the file goes");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn more_specific_keys_are_checked_first() {
        let map = Keymap::default();
        let mut order: Vec<_> = map.keys.clone();
        order.sort_by_key(|(_, s)| std::cmp::Reverse(modifier_count(s.modifiers)));
        let at = |b: Bind| order.iter().position(|(x, _)| *x == b);
        assert!(at(Bind::RedoCell) < at(Bind::UndoCell));
    }
}
