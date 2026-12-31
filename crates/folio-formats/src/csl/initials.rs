//! Initials of given names.

use super::render_names::is_spaced_script;

/// Given names as they are put together again.
struct Initials<'a> {
    output: String,
    mark: &'a str,
    /// Whether a whole word came last, which takes a space after it.
    after_word: bool,
}

impl Initials<'_> {
    fn word(&mut self, word: &str) {
        if !self.output.is_empty() && !self.output.ends_with(char::is_whitespace) {
            self.output.push(' ');
        }
        self.output.push_str(word);
        self.after_word = true;
    }

    /// Text that the initials mark follows.
    fn marked(&mut self, text: &str) {
        self.unmarked(text);
        self.output.push_str(self.mark);
    }

    fn unmarked(&mut self, text: &str) {
        if self.after_word {
            self.output.push(' ');
            self.after_word = false;
        }
        self.output.push_str(text);
    }

    fn hyphen(&mut self) {
        self.output.truncate(self.output.trim_end().len());
        self.output.push('-');
        self.after_word = false;
    }

    /// A word without periods, with only the first letters of its parts.
    fn abbreviated(&mut self, word: &str, hyphen: bool, joined: bool) {
        let compound = word.contains('-');
        for (index, part) in word.split('-').enumerate() {
            let mut characters = part.chars();
            let Some(first) = characters.next() else {
                continue;
            };
            let second = characters.next();
            let single = second.is_none();
            if index > 0 {
                // Only capitals are kept after a hyphen.
                if !first.is_uppercase() {
                    continue;
                }
                if hyphen {
                    self.hyphen();
                }
            } else if joined && first.is_lowercase() && !single {
                self.word(part);
                continue;
            }
            let caseless = |c: char| c.is_alphabetic() && !c.is_lowercase() && !c.is_uppercase();
            if first.is_uppercase() {
                let mut initial = first.to_string();
                let rest = characters.as_str();
                if let Some(second) = second
                    && second.is_uppercase()
                    && !rest.is_empty()
                    && rest.chars().all(char::is_lowercase)
                {
                    initial.extend(second.to_lowercase());
                }
                self.marked(&initial);
            } else if is_whole_word(part) || (compound && single && first.is_alphabetic()) {
                self.word(part);
            } else if part.chars().all(caseless) {
                self.marked(first.encode_utf8(&mut [0; 4]));
            } else {
                // Digits and signs do not stand for a word.
                self.marked(part);
            }
        }
    }

    /// A word without periods when names are not abbreviated.
    fn whole(&mut self, word: &str) {
        let mut characters = word.chars();
        match (characters.next(), characters.next()) {
            // Whatever the one character is, it looks like an initial.
            (Some(_), None) => self.marked(word),
            (Some(first), _) if first.is_lowercase() => self.word(word),
            _ => {
                self.unmarked(word);
                self.after_word = true;
            }
        }
    }
}

/// Words such as particles, and names in scripts without case or spaces, have
/// no initials.
fn is_whole_word(part: &str) -> bool {
    part.chars().nth(1).is_some()
        && (part.chars().all(char::is_lowercase) || !part.contains(is_spaced_script))
}

/// Initials of given names, or with `abbreviate` unset only the mark after
/// those that are initials already. Lowercase words such as particles stay.
pub(super) fn initials(given: &str, mark: &str, hyphen: bool, abbreviate: bool) -> String {
    let mut initials = Initials {
        output: String::new(),
        mark,
        after_word: false,
    };
    for word in given.split_whitespace() {
        let mut rest = word;
        while let Some((piece, after)) = rest.split_once('.') {
            if piece.starts_with('-') && !initials.output.is_empty() {
                initials.hyphen();
                initials.marked(&piece[1..]);
            } else if !piece.is_empty() {
                initials.marked(piece);
            }
            rest = after;
        }
        let joined = rest.len() < word.len();
        if rest.is_empty() {
            continue;
        }
        if abbreviate {
            initials.abbreviated(rest, hyphen, joined);
        } else if joined && rest.starts_with('-') {
            initials.hyphen();
            initials.unmarked(&rest[1..]);
        } else {
            initials.whole(rest);
        }
    }
    initials.output.trim_end().to_owned()
}

/// Initials that tell given names apart, whatever mark and hyphens the style
/// shows. A hyphen counts only between initials that have periods already.
pub(super) fn compared_initials(given: &str) -> String {
    initials(given, "", false, true)
}

#[cfg(test)]
mod tests {
    use super::{compared_initials, initials};

    #[test]
    fn hyphens_do_not_tell_whole_names_apart() {
        for (given, expected) in [
            ("Jean-Paul", "JP"),
            ("Jean Paul", "JP"),
            ("Jim P.", "JP"),
            ("J.P.", "JP"),
            ("J.-P.", "J-P"),
        ] {
            assert_eq!(compared_initials(given), expected, "{given}");
        }
    }

    #[test]
    fn initials_follow_the_reference() {
        for (given, mark, expected) in [
            ("Jean-Paul Q.", ". ", "J.-P. Q."),
            ("Jean-Paul Q.", ".", "J.-P.Q."),
            ("jean-paul", ". ", "jean"),
            ("U.K. Mary", ". ", "U. K. M."),
            ("ibn Ty", ".", "ibn T."),
            ("Émile Ph.", ". ", "É. Ph."),
            ("GLee", ". ", "Gl."),
            ("GNg", "-", "Gn-"),
            ("GMcKay", ". ", "G."),
            ("ABc", ". ", "Ab."),
            ("ÉMile", ". ", "Ém."),
            ("GL", ". ", "G."),
            ("ABCD", ". ", "A."),
            ("Chloe", ". ", "C."),
            ("John D’Arcy", ". ", "J. D."),
            ("J.-L. M.L. Ph. Ab.Cd. iv X", "", "J-LMLPhAbCd iv X"),
            ("JM", ".", "J."),
            ("JM-P AB", ".", "J.-P.A."),
            ("AB. C.", ".", "AB.C."),
            ("Q.jean", "", "Q jean"),
            ("A.b C", ".", "A.b.C."),
            ("王A", ".", "王A."),
            ("x-Y", ". ", "x-Y."),
            ("X-3", ".", "X."),
            ("van d’X", ". ", "van d’X."),
            ("3 x", ". ", "3. x."),
            ("王明 A", ". ", "王明 A."),
            ("小 明", ". ", "小. 明."),
            ("עמר בן", ". ", "ע. ב."),
        ] {
            assert_eq!(initials(given, mark, true, true), expected, "{given}");
        }
    }

    #[test]
    fn hyphens_between_initials_are_optional() {
        for (given, mark, expected) in [
            ("Jean-Paul Q", ".", "J.P.Q."),
            ("Jean-Paul Q", ". ", "J. P. Q."),
            ("J.-P. Q", ". ", "J.-P. Q."),
            ("x-Y", ".", "x Y."),
        ] {
            assert_eq!(initials(given, mark, false, true), expected, "{given}");
        }
    }

    #[test]
    fn names_stay_whole_where_the_style_wants_it() {
        for (given, mark, expected) in [
            ("U.K. Mary", ". ", "U. K. Mary"),
            ("Mary-Ann AB C", ". ", "Mary-Ann AB C."),
            ("Q. Jean", ".", "Q.Jean"),
            ("J.-P", ".", "J.-P"),
            ("jean-paul Q", "", "jean-paul Q"),
            ("李", ".", "李."),
            ("李 明", ".", "李.明."),
            ("李明 a", ". ", "李明 a."),
            ("Q 3", ".", "Q.3."),
            ("33", ".", "33"),
        ] {
            assert_eq!(initials(given, mark, true, false), expected, "{given}");
        }
    }
}
