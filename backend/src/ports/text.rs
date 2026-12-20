//! Bounding text by its JSON-encoded size, so a Port value stays under the Host's bound.

/// The bytes `c` takes inside a JSON string as `serde_json` writes it.
const fn escaped(c: char) -> usize {
    match c {
        '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
        c if (c as u32) < 0x20 => 6,
        c => c.len_utf8(),
    }
}

/// The bytes `text` takes inside a JSON string.
#[must_use]
pub fn json_len(text: &str) -> usize {
    text.chars().map(escaped).sum()
}

/// The byte length of the longest prefix of `text` that takes at most `budget` bytes inside a
/// JSON string. It ends on a character boundary.
#[must_use]
pub fn json_prefix(text: &str, budget: usize) -> usize {
    let mut used = 0;
    for (index, c) in text.char_indices() {
        used += escaped(c);
        if used > budget {
            return index;
        }
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_len_matches_serde_json() {
        for text in [
            "plain",
            "quote \" and \\",
            "line\nfeed\ttab",
            "\u{1}\u{1f}",
            "é😀",
            "",
        ] {
            let encoded = serde_json::to_string(text).unwrap();
            assert_eq!(json_len(text), encoded.len() - 2, "{text:?}");
        }
    }

    #[test]
    fn json_prefix_stops_on_a_character_boundary_within_the_budget() {
        let text = "ab😀cd";
        assert_eq!(json_prefix(text, 2), 2);
        assert_eq!(json_prefix(text, 5), 2, "the emoji does not fit in 3 bytes");
        assert_eq!(json_prefix(text, 6), 6);
        assert_eq!(json_prefix(text, 100), text.len());
        let controls = "\u{1}\u{1}\u{1}";
        assert_eq!(json_prefix(controls, 12), 2);
        assert!(text.is_char_boundary(json_prefix(text, 3)));
    }
}
