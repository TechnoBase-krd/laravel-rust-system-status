//! The page exists in Arabic and Kurdish (`ckb`, also under the code `ku`).

use std::collections::BTreeMap;

fn read(locale: &str) -> BTreeMap<String, String> {
    let path = format!("{}/lang/{locale}.json", env!("CARGO_MANIFEST_DIR"));

    serde_json::from_str(&std::fs::read_to_string(path).expect("the file")).expect("JSON")
}

/// The words after a colon, without the ones of a clock or a code.
fn placeholders(text: &str) -> Vec<String> {
    let mut found: Vec<_> = text
        .split(':')
        .skip(1)
        .map(|rest| {
            rest.chars()
                .take_while(|c| c.is_ascii_lowercase() || *c == '_')
                .collect::<String>()
        })
        .filter(|name| !name.is_empty())
        .collect();
    found.sort();

    found
}

#[test]
fn the_languages_have_the_same_texts_and_placeholders() {
    let (arabic, kurdish) = (read("ar"), read("ckb"));

    assert_eq!(kurdish, read("ku"));
    assert!(arabic.keys().eq(kurdish.keys()));
    for (english, translation) in arabic.iter().chain(&kurdish) {
        assert_eq!(placeholders(english), placeholders(translation), "{english}");
    }
}
