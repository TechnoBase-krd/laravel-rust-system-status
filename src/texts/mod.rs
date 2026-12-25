//! The texts of the page and the alerts.

mod english;

use std::collections::BTreeMap;

use laravel::lang;

use english::ENGLISH;

/// The English text of a key. Alerts and events are always in English.
pub(crate) fn find(key: &str) -> Option<&'static str> {
    let index = ENGLISH.binary_search_by_key(&key, |(key, _)| key).ok()?;

    Some(ENGLISH[index].1)
}

/// Every text in the language of the visitor, for a template.
pub(crate) fn translated() -> BTreeMap<&'static str, String> {
    all().map(|(key, _)| (key, text(key))).collect()
}

pub(crate) fn all() -> impl Iterator<Item = (&'static str, &'static str)> {
    ENGLISH.iter().copied()
}

pub(crate) fn english(key: &str, values: &[(&str, String)]) -> String {
    fill(find(key).unwrap_or(key), values)
}

/// The text of a key in the language of the visitor.
pub(crate) fn text(key: &str) -> String {
    text_with(key, &[])
}

pub(crate) fn text_with(key: &str, values: &[(&str, String)]) -> String {
    fill(&translate(find(key).unwrap_or(key)), values)
}

/// A text of the application, such as the label of a component.
pub(crate) fn translate(english: &str) -> String {
    lang::get!(english)
}

/// The texts that have no translation in a language.
pub(crate) fn untranslated<'a>(texts: &'a [String], locale: &str) -> Vec<&'a str> {
    let current = lang::locale();
    lang::set_locale(locale);
    let missing = texts
        .iter()
        .filter(|text| translate(text) == **text)
        .map(String::as_str)
        .collect();
    lang::set_locale(current);

    missing
}

/// Whether the package itself has the translation of a text.
pub(crate) fn is_own(text: &str, locale: &str) -> bool {
    let texts = match locale {
        "ar" => include_str!("../../lang/ar.json"),
        "ckb" => include_str!("../../lang/ckb.json"),
        "ku" => include_str!("../../lang/ku.json"),
        _ => return false,
    };

    serde_json::from_str::<BTreeMap<String, String>>(texts).is_ok_and(|texts| texts.contains_key(text))
}

/// Fills in the placeholders in one pass, so a value with a colon is never read as a placeholder.
fn fill(text: &str, values: &[(&str, String)]) -> String {
    let mut values: Vec<_> = values.iter().collect();
    // Longer names first, so `:ip` doesn't take the start of `:ips`...
    values.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
    let mut filled = String::with_capacity(text.len());
    let mut rest = text;

    while let Some(start) = rest.find(':') {
        filled.push_str(&rest[..start]);
        rest = &rest[start + 1..];
        match values.iter().find(|(name, _)| rest.starts_with(name)) {
            Some((name, value)) => {
                filled.push_str(value);
                rest = &rest[name.len()..];
            }
            None => filled.push(':'),
        }
    }
    filled.push_str(rest);

    filled
}

#[cfg(test)]
mod tests {
    use super::{ENGLISH, english, fill};

    #[test]
    fn the_texts_are_sorted_for_the_search() {
        assert!(ENGLISH.is_sorted_by_key(|(key, _)| key));
        assert_eq!(english("status_requests", &[]), "Requests");
    }

    #[test]
    fn a_value_is_never_read_as_a_placeholder() {
        let values = [("ip", ":ips".to_owned()), ("ips", "3".to_owned())];

        assert_eq!(fill("a :ip b :ips c: d", &values), "a :ips b 3 c: d");
    }
}
