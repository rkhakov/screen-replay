//! User-visible texts in English (the source of truth) and Russian.
//!
//! The maps live in `locales/<lang>.json` at the repo root: a flat
//! `key → text` object with `{name}` placeholders. Lookup falls back from the
//! current language to English, then to the key itself; it never panics.
use std::collections::BTreeMap;
use std::sync::{OnceLock, RwLock};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    En,
    Ru,
}

impl Lang {
    /// Every supported language; the parity tests check each one.
    pub const ALL: [Lang; 2] = [Lang::En, Lang::Ru];
}

type Map = BTreeMap<String, String>;

/// Suffix of the per-platform text overrides (`<key>@macos`), if the build
/// platform has any.
pub const PLATFORM_SUFFIX: Option<&str> = if cfg!(target_os = "macos") {
    Some("@macos")
} else {
    None
};

/// Every override suffix; keys ending in one are never exposed by [`strings`].
const OVERRIDE_SUFFIXES: [&str; 1] = ["@macos"];

static CURRENT: RwLock<Lang> = RwLock::new(Lang::En);

/// Sets the process-wide language used by [`tr`] and [`tr_args`].
pub fn set_lang(lang: Lang) {
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = lang;
}

/// The current language; English until [`set_lang`] is called.
pub fn lang() -> Lang {
    *CURRENT.read().unwrap_or_else(|e| e.into_inner())
}

pub fn lang_code(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "en",
        Lang::Ru => "ru",
    }
}

/// The text of `key` in the current language.
pub fn tr(key: &str) -> String {
    resolve_for(map(lang()), map(Lang::En), key, PLATFORM_SUFFIX)
}

/// [`tr`] with each `{name}` replaced by its value from `args`.
pub fn tr_args(key: &str, args: &[(&str, &str)]) -> String {
    substitute(&tr(key), args)
}

/// Every base key with its text in `lang`, English where `lang` has none.
/// Platform overrides are folded in: on a platform with a suffix each base
/// value is its override (resolved like [`tr`]); suffixed keys are not listed.
pub fn strings(lang: Lang) -> Map {
    let (cur, en) = (map(lang), map(Lang::En));
    en.keys()
        .chain(cur.keys())
        .filter(|k| !OVERRIDE_SUFFIXES.iter().any(|s| k.ends_with(s)))
        .map(|k| (k.clone(), resolve_for(cur, en, k, PLATFORM_SUFFIX)))
        .collect()
}

/// The parsed map of `lang`; empty (so lookups fall back) if the embedded
/// file is invalid, which the tests rule out.
fn map(lang: Lang) -> &'static Map {
    static EN: OnceLock<Map> = OnceLock::new();
    static RU: OnceLock<Map> = OnceLock::new();
    let (cell, json) = match lang {
        Lang::En => (&EN, include_str!("../../../locales/en.json")),
        Lang::Ru => (&RU, include_str!("../../../locales/ru.json")),
    };
    cell.get_or_init(|| {
        serde_json::from_str(json).unwrap_or_else(|e| {
            log::error!("locale {}: {e}", lang_code(lang));
            Map::new()
        })
    })
}

/// `key` in `cur`, else in `en`, else the key itself. With a `suffix` the
/// override `key+suffix` is tried first, in `cur` and then in `en`.
fn resolve_for(cur: &Map, en: &Map, key: &str, suffix: Option<&str>) -> String {
    if let Some(suffix) = suffix {
        let over = format!("{key}{suffix}");
        if let Some(text) = cur.get(&over).or_else(|| en.get(&over)) {
            return text.clone();
        }
    }
    cur.get(key)
        .or_else(|| en.get(key))
        .cloned()
        .unwrap_or_else(|| key.to_string())
}

/// One pass over `template`: each `{name}` with a value in `args` is
/// replaced; inserted values are never scanned again. Unknown placeholders
/// and unmatched braces are kept as they are.
fn substitute(template: &str, args: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let value = after.find('}').and_then(|close| {
            let name = &after[..close];
            let (_, v) = args.iter().find(|(n, _)| *n == name)?;
            Some((*v, close))
        });
        match value {
            Some((v, close)) => {
                out.push_str(v);
                rest = &after[close + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Serializes tests that change the process-wide language.
#[cfg(test)]
pub(crate) static TEST_LANG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// The `{name}` placeholders of `s`.
    fn placeholders(s: &str) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let mut rest = s;
        while let Some(open) = rest.find('{') {
            let after = &rest[open + 1..];
            match after.find('}') {
                Some(close) => {
                    out.insert(after[..close].to_string());
                    rest = &after[close + 1..];
                }
                None => break,
            }
        }
        out
    }

    fn pair(entries: &[(&str, &str)]) -> Map {
        entries
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    /// Every language other than English, with its map.
    fn translations() -> impl Iterator<Item = (Lang, &'static Map)> {
        Lang::ALL
            .into_iter()
            .filter(|&l| l != Lang::En)
            .map(|l| (l, map(l)))
    }

    #[test]
    fn every_language_has_the_english_keys() {
        let en = map(Lang::En);
        assert!(!en.is_empty(), "locales/en.json is empty or invalid");
        let en_keys: Vec<_> = en.keys().collect();
        for (lang, other) in translations() {
            let keys: Vec<_> = other.keys().collect();
            assert_eq!(en_keys, keys, "keys of locales/{}.json", lang_code(lang));
        }
    }

    #[test]
    fn every_language_has_the_english_placeholders() {
        let en = map(Lang::En);
        assert!(!en.is_empty());
        for (lang, other) in translations() {
            for (key, text) in en {
                let other_text = other.get(key).map(String::as_str).unwrap_or("");
                assert_eq!(
                    placeholders(text),
                    placeholders(other_text),
                    "placeholders of {key} in {}",
                    lang_code(lang)
                );
            }
        }
    }

    #[test]
    fn tr_falls_back_to_english_then_key() {
        let en = pair(&[("a", "A en"), ("b", "B en")]);
        let ru = pair(&[("a", "A ru")]);
        assert_eq!(resolve_for(&ru, &en, "a", None), "A ru");
        assert_eq!(resolve_for(&ru, &en, "b", None), "B en");
        assert_eq!(resolve_for(&ru, &en, "missing.key", None), "missing.key");
    }

    #[test]
    fn tr_args_substitutes_once() {
        assert_eq!(
            substitute("Preset {name}: {n}", &[("name", "{n}"), ("n", "5")]),
            "Preset {n}: 5"
        );
        // An unknown placeholder and a lone brace stay as they are.
        assert_eq!(substitute("{x} and {", &[("name", "v")]), "{x} and {");
    }

    #[test]
    fn strings_ru_is_complete() {
        let (en, ru) = (map(Lang::En), map(Lang::Ru));
        let all = strings(Lang::Ru);
        assert!(!all.is_empty());
        let base: BTreeSet<_> = en.keys().filter(|k| !k.ends_with("@macos")).collect();
        assert_eq!(all.keys().collect::<BTreeSet<_>>(), base);
        for key in all.keys() {
            assert!(ru.contains_key(key), "{key} is missing in ru.json");
        }
        if PLATFORM_SUFFIX.is_none() {
            for (key, text) in &all {
                assert_eq!(Some(text), ru.get(key));
            }
            assert_eq!(strings(Lang::En).len(), all.len());
        }
    }

    #[test]
    fn override_wins_when_suffix_given() {
        let m = pair(&[("a", "A"), ("a@macos", "M")]);
        assert_eq!(resolve_for(&m, &m, "a", Some("@macos")), "M");
        assert_eq!(resolve_for(&m, &m, "a", None), "A");
    }

    #[test]
    fn override_falls_back_to_en_override_before_cur_base() {
        let en = pair(&[("a", "A"), ("a@macos", "M")]);
        let ru = pair(&[("a", "Ра")]);
        assert_eq!(resolve_for(&ru, &en, "a", Some("@macos")), "M");
    }

    #[test]
    fn every_override_has_a_base_key_and_same_placeholders() {
        let en = map(Lang::En);
        for lang in Lang::ALL {
            for (key, text) in map(lang) {
                let Some(base) = key.strip_suffix("@macos") else {
                    continue;
                };
                let base_text = en
                    .get(base)
                    .unwrap_or_else(|| panic!("{key} has no base key {base}"));
                assert_eq!(
                    placeholders(base_text),
                    placeholders(text),
                    "placeholders of {key} in {}",
                    lang_code(lang)
                );
            }
        }
    }

    #[test]
    fn strings_never_expose_suffixed_keys() {
        for lang in Lang::ALL {
            let all = strings(lang);
            assert!(all.keys().all(|k| !k.contains('@')), "{all:?}");
        }
    }

    #[test]
    fn lang_codes() {
        assert_eq!(lang_code(Lang::En), "en");
        assert_eq!(lang_code(Lang::Ru), "ru");
    }

    #[test]
    fn all_lists_each_language_once() {
        let codes: BTreeSet<_> = Lang::ALL.iter().map(|&l| lang_code(l)).collect();
        assert_eq!(codes.len(), Lang::ALL.len());
        assert_eq!(Lang::ALL[0], Lang::En);
    }
}
