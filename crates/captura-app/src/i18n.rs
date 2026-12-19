//! UI translations. Keys are the English strings (same dictionaries as public/locales,
//! converted to JSON); `{name}` placeholders are filled from `vars`.

use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

pub const LANGS: [(&str, &str); 6] = [("auto", "System language"), ("en", "English"), ("es", "Español"), ("fr", "Français"), ("ru", "Русский"), ("zh", "中文（简体）")];

struct State { lang: &'static str, dict: &'static HashMap<String, String> }

fn dicts() -> &'static HashMap<&'static str, HashMap<String, String>> {
    static D: OnceLock<HashMap<&'static str, HashMap<String, String>>> = OnceLock::new();
    D.get_or_init(|| {
        let load = |s: &str| serde_json::from_str::<HashMap<String, String>>(s).unwrap_or_default();
        HashMap::from([
            ("en", HashMap::new()),
            ("es", load(include_str!("../locales/es.json"))), ("fr", load(include_str!("../locales/fr.json"))),
            ("ru", load(include_str!("../locales/ru.json"))), ("zh", load(include_str!("../locales/zh.json"))),
        ])
    })
}

fn state() -> &'static RwLock<State> {
    static S: OnceLock<RwLock<State>> = OnceLock::new();
    S.get_or_init(|| RwLock::new(State { lang: "en", dict: &dicts()["en"] }))
}

/// `setting`: "auto"/None (system language) or a code from `LANGS`. Returns the language in use.
pub fn set_language(setting: Option<&str>) -> &'static str {
    let code = match setting { Some(c) if c != "auto" && dicts().contains_key(c) => c.to_string(),
        _ => sys_locale::get_locale().unwrap_or_default().to_lowercase().chars().take(2).collect() };
    let (lang, dict) = dicts().get_key_value(code.as_str()).unwrap_or_else(|| dicts().get_key_value("en").unwrap());
    *state().write().unwrap() = State { lang, dict };
    captura_core::i18n::set_language(Some(lang));
    lang
}
pub fn lang() -> &'static str { state().read().unwrap().lang }

/// Locale-ish helpers: month names and number separators follow the UI language.
pub fn month_names() -> [&'static str; 12] {
    match lang() {
        "es" => ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"],
        "fr" => ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"],
        "ru" => ["январь", "февраль", "март", "апрель", "май", "июнь", "июль", "август", "сентябрь", "октябрь", "ноябрь", "декабрь"],
        "zh" => ["1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月"],
        _ => ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"],
    }
}

const EN_ONE: [(&str, &str); 18] = [
    ("{n} photos", "{n} photo"), ("{n} selected", "{n} selected"), ("Export {n} photos", "Export {n} photo"), ("Exported {n} photos", "Exported {n} photo"),
    ("{n} favorites", "{n} favorite"), ("{n} annotations", "{n} annotation"), ("{n} copies", "{n} copy"),
    ("{n} groups of look-alike photos", "{n} group of look-alike photos"), ("Hid {n} photos", "Hid {n} photo"), ("Unhid {n} photos", "Unhid {n} photo"),
    ("Pasted edits to {n} photos", "Pasted edits to {n} photo"), ("Tagged {n} photos “{tag}”", "Tagged {n} photo “{tag}”"),
    ("Hid {n} extra copies", "Hid {n} extra copy"), ("Apply edits ({n} edited photos)", "Apply edits ({n} edited photo)"),
    ("{n} photos with location", "{n} photo with location"), ("Created “{name}” with {n} photos", "Created “{name}” with {n} photo"),
    ("This week in {y} · {n} photos", "This week in {y} · {n} photo"), ("{n} photos are still being analyzed.", "{n} photo is still being analyzed."),
];

pub fn tr(key: &str) -> String { trv(key, &[]) }

pub fn trv(key: &str, vars: &[(&str, String)]) -> String {
    let st = state().read().unwrap();
    let mut r = st.dict.get(key).cloned().unwrap_or_else(|| key.to_string());
    if st.lang == "en" {
        let n = vars.iter().find(|v| v.0 == "n").map(|v| v.1.as_str());
        if n == Some("1") { if let Some((_, one)) = EN_ONE.iter().find(|(k, _)| *k == key) { r = one.to_string(); } }
        if key == "{n} photos · {f} folders" {
            let f = vars.iter().find(|v| v.0 == "f").map(|v| v.1.as_str());
            r = format!("{{n}} {}{{f}} {}", if n == Some("1") { "photo · " } else { "photos · " }, if f == Some("1") { "folder" } else { "folders" });
            r = r.replace("{n} photo", "{n} photo").replace("{f} folder", "{f} folder");
        }
    }
    for (k, v) in vars { r = r.replace(&format!("{{{k}}}"), v); }
    r
}

/// Strip the `<b>…</b>` markup some dictionary entries carry (the old UI rendered HTML).
pub fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for ch in s.chars() { match ch { '<' => tag = true, '>' => tag = false, c if !tag => out.push(c), _ => {} } }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn translates_and_fills_vars() {
        set_language(Some("ru"));
        assert_eq!(tr("Photos"), "Фото");
        assert_eq!(trv("{n} selected", &[("n", "3".into())]).contains('3'), true);
        set_language(Some("en"));
        assert_eq!(trv("{n} photos", &[("n", "1".into())]), "1 photo");
        assert_eq!(trv("{n} photos", &[("n", "5".into())]), "5 photos");
        assert_eq!(trv("{n} photos · {f} folders", &[("n", "1".into()), ("f", "2".into())]), "1 photo · 2 folders");
        assert_eq!(plain("<b>Drag</b> to"), "Drag to");
        assert_eq!(tr("Unknown key"), "Unknown key");
    }
}
