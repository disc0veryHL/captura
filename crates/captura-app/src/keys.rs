//! Customizable keyboard shortcuts. Keys are matched by physical key (so they keep working
//! on any keyboard layout, e.g. Russian), as "Ctrl+Shift+R" style combos.

use crate::key_data::ACTIONS;
use eframe::egui::{Context, Event, Key, Modifiers};
use serde_json::{Map, Value};

pub const SCOPES: [(&str, &str); 4] = [("library", "Library"), ("viewer", "Photo viewer"), ("editor", "Photo editor"), ("annotate", "Screenshot editor")];

pub fn key_name(k: Key) -> Option<String> {
    use Key::*;
    let s = match k {
        Minus => "-", Equals => "=", OpenBracket => "[", CloseBracket => "]", Backslash => "\\", Slash => "/", Comma => ",", Period => ".",
        Semicolon => ";", Quote => "'", Backtick => "`", Space => "Space", Enter => "Enter", Escape => "Esc", Tab => "Tab", Backspace => "Backspace",
        Delete => "Delete", Home => "Home", End => "End", PageUp => "PageUp", PageDown => "PageDown", ArrowLeft => "Left", ArrowRight => "Right",
        ArrowUp => "Up", ArrowDown => "Down", Plus => "Num+",
        other => {
            let n = other.name();
            return if n.len() == 1 || (n.starts_with('F') && n.len() <= 3) { Some(n.to_string()) } else if let Some(d) = n.strip_prefix("Num") { Some(d.to_string()) } else { None };
        }
    };
    Some(s.to_string())
}

pub fn combo_of(k: Key, m: Modifiers) -> Option<String> {
    let name = key_name(k)?;
    let mut s = String::new();
    if m.ctrl || m.command { s.push_str("Ctrl+"); }
    if m.alt { s.push_str("Alt+"); }
    if m.shift { s.push_str("Shift+"); }
    s.push_str(&name);
    Some(s)
}

pub fn default_keys(id: &str) -> Vec<String> {
    ACTIONS.iter().find(|a| a.0 == id).map(|a| a.3.iter().map(|s| s.to_string()).collect()).unwrap_or_default()
}

/// User overrides (`settings.keymap`: action id → list of combos) over the defaults.
#[derive(Clone, Default)]
pub struct Keymap(pub Map<String, Value>);

impl Keymap {
    pub fn keys_for(&self, id: &str) -> Vec<String> {
        match self.0.get(id).and_then(|v| v.as_array()) {
            Some(a) => a.iter().filter_map(|v| v.as_str().map(String::from)).collect(),
            None => default_keys(id),
        }
    }

    /// Was a key of this action pressed in the given viewport this frame?
    pub fn pressed(&self, ctx: &Context, id: &str) -> bool {
        let keys = self.keys_for(id);
        if keys.is_empty() { return false; }
        ctx.input(|i| i.events.iter().any(|e| match e {
            Event::Key { key, physical_key, pressed: true, modifiers, .. } =>
                [physical_key.unwrap_or(*key), *key].iter().any(|k| combo_of(*k, *modifiers).map(|c| keys.contains(&c)).unwrap_or(false)),
            _ => false,
        }))
    }

    pub fn conflicts(&self, scope: &str, id: &str, combo: &str) -> Vec<&'static str> {
        ACTIONS.iter().filter(|a| a.0 != id && a.1 == scope && self.keys_for(a.0).iter().any(|k| k == combo)).map(|a| a.2).collect()
    }
}

pub fn pretty(c: &str) -> String {
    let c = c.replace("Shift+/", "?");
    let c = match c.as_str() { "Left" => "←".to_string(), "Right" => "→".to_string(), "Up" => "↑".to_string(), "Down" => "↓".to_string(), _ => c };
    c.replace('+', " + ").replace(" +  + ", " + +")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn combos() {
        assert_eq!(combo_of(Key::R, Modifiers::CTRL | Modifiers::SHIFT).unwrap(), "Ctrl+Shift+R");
        assert_eq!(combo_of(Key::Num0, Modifiers::NONE).unwrap(), "0");
        assert_eq!(combo_of(Key::F5, Modifiers::NONE).unwrap(), "F5");
        assert_eq!(combo_of(Key::OpenBracket, Modifiers::NONE).unwrap(), "[");
        assert_eq!(pretty("Shift+/"), "?");
        assert_eq!(pretty("Ctrl+K"), "Ctrl + K");
        let km = Keymap::default();
        assert!(km.keys_for("pv.next").contains(&"Right".to_string()));
        assert!(!km.conflicts("viewer", "pv.fit", "Right").is_empty());
    }
}
