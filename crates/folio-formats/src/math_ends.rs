//! Where a formula between delimiters ends, in the readers of Markdown and
//! HTML. Backslashes, comments and groups can hide the closing delimiter.

use std::collections::HashMap;

/// No end, because of an open group or comment or a blank line.
const NONE: usize = usize::MAX;

/// The characters of a text that decide where formulas end. A formula may start
/// anywhere, so all steps are found at once, which takes linear time.
pub(crate) struct MathEnds {
    places: Vec<usize>,
    /// The index of the place that is read after each one outside of groups.
    next: Vec<usize>,
    /// The end for a formula that is open at each place, by its delimiter.
    ends: HashMap<&'static str, Vec<usize>>,
}

impl MathEnds {
    pub(crate) fn new(text: &str) -> Self {
        let bytes = text.as_bytes();
        let is_place = |at: &usize| match bytes[*at] {
            b'\\' | b'%' | b'{' | b'}' | b'$' | b'\n' => true,
            b' ' | b'\t' => bytes.get(at + 1) == Some(&b'$'),
            _ => false,
        };
        let places: Vec<usize> = (0..bytes.len()).filter(is_place).collect();
        let count = places.len();
        let mut next = vec![NONE; count];
        // What is read after the group that is open at each place.
        let mut after_group = vec![NONE; count + 1];
        let mut after_line = NONE;
        for (index, &at) in places.iter().enumerate().rev() {
            next[index] = match bytes[at] {
                b'\\' => {
                    let escaped = text[at + 1..].chars().next().map_or(0, char::len_utf8);
                    let after = at + 1 + escaped;
                    let skipped = places[index + 1..].iter().take_while(|at| **at < after);
                    index + 1 + skipped.count()
                }
                b'\n' => {
                    let rest = text[at + 1..].trim_start_matches([' ', '\t']);
                    let is_blank = rest.starts_with('\n');
                    after_line = if is_blank { NONE } else { index + 1 };
                    after_line
                }
                b'%' => after_line,
                b'{' => after_group[index + 1],
                _ => index + 1,
            };
            after_group[index] = match next[index] {
                _ if bytes[at] == b'}' => index + 1,
                NONE => NONE,
                next => after_group[next],
            };
        }
        Self {
            places,
            next,
            ends: HashMap::new(),
        }
    }

    /// Where the delimiter `close` ends the formula whose content starts at
    /// `start`. A single dollar sign does not end one after a space.
    pub(crate) fn end(&mut self, text: &str, start: usize, close: &'static str) -> Option<usize> {
        let Self { places, next, ends } = self;
        let ends = ends.entry(close).or_insert_with(|| {
            let mut ends = vec![NONE; places.len() + 1];
            for (index, &at) in places.iter().enumerate().rev() {
                let rest = &text[at..];
                ends[index] = if rest.starts_with(close) {
                    at
                } else if next[index] == NONE
                    || close == "$" && [" $", "\t$", "\n$"].iter().any(|end| rest.starts_with(end))
                {
                    NONE
                } else {
                    ends[next[index]]
                };
            }
            ends
        });
        let index = places.partition_point(|at| *at < start);
        Some(ends[index]).filter(|end| *end != NONE)
    }
}

/// The content without the space around it. A space after a backslash stays.
pub(crate) fn trimmed(content: &str) -> &str {
    const BLANK: [char; 4] = [' ', '\t', '\n', '\r'];
    let content = content.trim_start_matches(BLANK);
    let end = content.trim_end_matches(BLANK);
    if end.ends_with('\\') && end.len() < content.len() {
        &content[..=end.len()]
    } else {
        end
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linear_time::assert_linear;
    use std::time::Duration;

    #[test]
    fn groups_escapes_and_comments_hide_the_end() {
        for (source, close, content) in [
            ("a$b$", "$", Some("a")),
            (r"a\$b$", "$", Some(r"a\$b")),
            ("a{$b$}c$", "$", Some("a{$b$}c")),
            ("a}$", "$", Some("a}")),
            ("a{b$", "$", None),
            ("a $b$", "$", None),
            (r"a\ $", "$", Some(r"a\ ")),
            (r"a\\ $", "$", None),
            ("a % $\nb$", "$", Some("a % $\nb")),
            ("a % b\n$", "$", Some("a % b\n")),
            ("a % b$", "$", None),
            ("a{%}$\n}$", "$", Some("a{%}$\n}")),
            ("a\n \nb$", "$", None),
            ("a % b\n\nc$", "$", None),
            ("a\\\n\nb$", "$", Some("a\\\n\nb")),
            ("a $ b $$", "$$", Some("a $ b ")),
            (r"a{b\)}\)", r"\)", Some(r"a{b\)}")),
            (r"a\\)\)", r"\)", Some(r"a\\)")),
            (r"a\\\\)", r"\\)", Some(r"a\\")),
            (r"é\é$", "$", Some(r"é\é")),
            (r"a\", "$", None),
        ] {
            let end = MathEnds::new(source).end(source, 0, close);
            assert_eq!(end.map(|end| &source[..end]), content, "{source:?}");
        }
    }

    #[test]
    fn every_start_is_found_in_linear_time() {
        for part in ["$a{", "$a%", "$a}", "$a", "$\\", "%\n ", "\\(", "$ ", "{}$"] {
            assert_linear(part, 1 << 18, Duration::from_secs(3), |size| {
                let text = part.repeat(size / part.len());
                let mut ends = MathEnds::new(&text);
                for (at, _) in text.match_indices(['$', '(']) {
                    for close in ["$", "$$", "\\)"] {
                        let _ = ends.end(&text, at + 1, close);
                    }
                }
            });
        }
    }
}
