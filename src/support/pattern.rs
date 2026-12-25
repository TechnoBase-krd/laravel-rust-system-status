/// Whether the whole text matches a pattern, in which `*` stands for any characters.
pub fn is(pattern: &str, text: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = text.strip_prefix(first) else {
        return false;
    };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else {
        return rest.is_empty();
    };

    for part in middle {
        match rest.find(part) {
            Some(index) => rest = &rest[index + part.len()..],
            None => return false,
        }
    }

    rest.ends_with(last)
}

pub fn any(patterns: &[String], text: &str) -> bool {
    patterns.iter().any(|pattern| is(pattern, text))
}

#[cfg(test)]
mod tests {
    use super::is;

    #[test]
    fn a_star_stands_for_any_characters() {
        for (pattern, text) in [
            ("api/*", "api/v1/orders"),
            ("*", ""),
            ("*.sql", "backup/dump.sql"),
            ("a*b*c", "a--b--c"),
            ("*/.env", "app/.env"),
            ("up", "up"),
        ] {
            assert!(is(pattern, text), "{pattern} {text}");
        }
        for (pattern, text) in [("api/*", "api"), ("up", "upload"), ("a*b*c", "acb"), ("ab*ba", "aba")] {
            assert!(!is(pattern, text), "{pattern} {text}");
        }
    }
}
