//! JSON objects that give a key more than once.

/// The text of a JSON value without the members whose key came before in the
/// same object: as in Pandoc, the first one counts. `json` must be valid.
pub(crate) fn without_repeated_keys(json: &str) -> String {
    let mut scanner = Scanner {
        json,
        at: 0,
        output: String::with_capacity(json.len()),
    };
    scanner.value();
    scanner.output.push_str(&json[scanner.at..]);
    scanner.output
}

struct Scanner<'a> {
    json: &'a str,
    at: usize,
    output: String,
}

impl Scanner<'_> {
    fn peek(&self) -> Option<u8> {
        self.json.as_bytes().get(self.at).copied()
    }

    fn copy_to(&mut self, end: usize) {
        self.output.push_str(&self.json[self.at..end]);
        self.at = end;
    }

    fn skip_space(&mut self) {
        while self.peek().is_some_and(|byte| byte.is_ascii_whitespace()) {
            self.at += 1;
        }
    }

    /// Copy a string with its quotation marks and return it.
    fn string(&mut self) -> &str {
        let start = self.at;
        let bytes = self.json.as_bytes();
        let mut end = start + 1;
        while end < bytes.len() && bytes[end] != b'"' {
            end += if bytes[end] == b'\\' { 2 } else { 1 };
        }
        self.copy_to((end + 1).min(self.json.len()));
        &self.json[start..self.at]
    }

    fn value(&mut self) {
        self.skip_space();
        match self.peek() {
            Some(b'"') => {
                self.string();
            }
            Some(b'{') => self.object(),
            Some(b'[') => {
                self.copy_to(self.at + 1);
                loop {
                    self.skip_space();
                    match self.peek() {
                        Some(b',') => self.copy_to(self.at + 1),
                        Some(b']') => return self.copy_to(self.at + 1),
                        None => return,
                        _ => self.value(),
                    }
                }
            }
            _ => {
                let rest = &self.json[self.at..];
                let ends = |ch: char| ch.is_ascii_whitespace() || matches!(ch, ',' | ']' | '}');
                self.copy_to(self.at + rest.find(ends).unwrap_or(rest.len()));
            }
        }
    }

    fn object(&mut self) {
        let mut keys = std::collections::HashSet::new();
        self.copy_to(self.at + 1);
        loop {
            self.skip_space();
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b'"') => {
                    let start = self.output.len();
                    if !keys.is_empty() {
                        self.output.push(',');
                    }
                    let key = serde_json::from_str::<String>(self.string()).unwrap_or_default();
                    self.skip_space();
                    // The colon.
                    self.copy_to((self.at + 1).min(self.json.len()));
                    self.output.push(' ');
                    self.value();
                    if !keys.insert(key) {
                        self.output.truncate(start);
                    }
                }
                Some(_) => return self.copy_to(self.at + 1),
                None => return,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::without_repeated_keys;

    #[test]
    fn the_first_of_repeated_keys_counts() {
        let cases = [
            (r#"{"a":1,"a":2}"#, r#"{"a": 1}"#),
            (r#"{ "a" : 1e3 , "b" : 2 }"#, r#"{"a": 1e3,"b": 2}"#),
            (
                r#"{"a":[{"b":"}","b":0},"],"],"\u0061":{"c":1},"d":{}}"#,
                r#"{"a": [{"b": "}"},"],"],"d": {}}"#,
            ),
            (r#"{"a\"":true,"a\\":null}"#, r#"{"a\"": true,"a\\": null}"#),
        ];
        for (json, expected) in cases {
            assert_eq!(without_repeated_keys(json), expected);
            serde_json::from_str::<serde_json::Value>(expected).unwrap();
        }
    }
}
