//! The files that a name in `--epub-embed-font` stands for.

use std::ffi::OsStr;
use std::fs;
use std::path::{Component, Path, PathBuf};

/// What one character of a file name has to be.
enum Part {
    Any,
    One,
    Set {
        ranges: Vec<(char, char)>,
        negated: bool,
    },
    Letter(char),
}

impl Part {
    fn accepts(&self, letter: char) -> bool {
        match self {
            Self::Any | Self::One => true,
            Self::Set { ranges, negated } => {
                let found = ranges
                    .iter()
                    .any(|(first, last)| (*first..=*last).contains(&letter));
                found != *negated
            }
            Self::Letter(expected) => *expected == letter,
        }
    }
}

/// The files that `name` stands for: the file with this name, or else those that
/// it matches as a pattern with `*`, `?`, `[a-z]` and `**/`, in the order of
/// their names.
pub(crate) fn matching(name: &Path) -> Vec<PathBuf> {
    if name.exists() || name.as_os_str().is_empty() {
        return vec![name.to_owned()];
    }
    let mut found = vec![PathBuf::new()];
    for component in name.components() {
        let text = component.as_os_str().to_str().unwrap_or_default();
        let is_pattern =
            matches!(component, Component::Normal(_)) && text.contains(['*', '?', '[']);
        found = if is_pattern && text == "**" {
            found
                .into_iter()
                .flat_map(with_directories_inside)
                .collect()
        } else if is_pattern {
            let pattern = parts(text);
            let inside = |directory: PathBuf| {
                let names = names_in(&directory).into_iter();
                let names = names.filter(|(name, _)| matches(&pattern, name));
                names
                    .map(|(name, _)| directory.join(name))
                    .collect::<Vec<_>>()
            };
            found.into_iter().flat_map(inside).collect()
        } else {
            found.into_iter().map(|path| path.join(component)).collect()
        };
    }
    found.retain(|path| path.exists());
    found
}

/// The names in a directory in their order, and whether each is a directory
/// itself. A link is none, so that no search goes round in circles.
fn names_in(directory: &Path) -> Vec<(String, bool)> {
    let here = Path::new(".");
    let is_here = directory.as_os_str() == OsStr::new("");
    let entries = fs::read_dir(if is_here { here } else { directory });
    let mut names: Vec<_> = entries
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let is_directory = entry.file_type().is_ok_and(|kind| kind.is_dir());
            Some((entry.file_name().into_string().ok()?, is_directory))
        })
        .collect();
    names.sort();
    names
}

/// A directory and all that are in it, but for hidden ones.
fn with_directories_inside(directory: PathBuf) -> Vec<PathBuf> {
    let mut found = vec![directory];
    let mut next = 0;
    while let Some(directory) = found.get(next).cloned() {
        let names = names_in(&directory).into_iter();
        let names = names.filter(|(name, is_directory)| *is_directory && !name.starts_with('.'));
        found.extend(names.map(|(name, _)| directory.join(name)));
        next += 1;
    }
    found
}

fn parts(pattern: &str) -> Vec<Part> {
    let letters: Vec<char> = pattern.chars().collect();
    let mut parts = Vec::new();
    let mut at = 0;
    while let Some(letter) = letters.get(at) {
        at += 1;
        parts.push(match letter {
            '*' => Part::Any,
            '?' => Part::One,
            '\\' if at < letters.len() => {
                at += 1;
                Part::Letter(letters[at - 1])
            }
            '[' => match set(&letters[at..]) {
                Some((set, length)) => {
                    at += length;
                    set
                }
                None => Part::Letter('['),
            },
            letter => Part::Letter(*letter),
        });
    }
    parts
}

/// The set after a `[` and the number of letters up to and with its `]`.
fn set(letters: &[char]) -> Option<(Part, usize)> {
    let negated = matches!(letters.first(), Some('!' | '^'));
    let start = usize::from(negated);
    // A `]` in the first place belongs to the set.
    let length = letters
        .iter()
        .skip(start + 1)
        .position(|letter| *letter == ']')?;
    let mut inner = &letters[start..=start + length];
    let mut ranges = Vec::new();
    while let Some((first, rest)) = inner.split_first() {
        inner = rest;
        let mut last = first;
        if let ['-', end, rest @ ..] = rest {
            last = end;
            inner = rest;
        }
        ranges.push((*first, *last));
    }
    Some((Part::Set { ranges, negated }, start + length + 2))
}

/// Whether the pattern is all of `name`. Only a dot matches the dot that a
/// hidden file starts with.
fn matches(pattern: &[Part], name: &str) -> bool {
    if name.starts_with('.') && !matches!(pattern.first(), Some(Part::Letter('.'))) {
        return false;
    }
    let name: Vec<char> = name.chars().collect();
    let (mut part, mut letter) = (0, 0);
    // Where the last `*` is, and how far it reaches.
    let mut star = None;
    while letter < name.len() {
        match pattern.get(part) {
            Some(Part::Any) => {
                star = Some((part, letter));
                part += 1;
            }
            Some(expected) if expected.accepts(name[letter]) => {
                part += 1;
                letter += 1;
            }
            _ => {
                let Some((at, reach)) = star else {
                    return false;
                };
                star = Some((at, reach + 1));
                part = at + 1;
                letter = reach + 1;
            }
        }
    }
    pattern[part..].iter().all(|part| matches!(part, Part::Any))
}

#[cfg(test)]
mod tests {
    use super::{matches, parts};

    #[test]
    fn patterns_match_as_in_the_reference() {
        for (pattern, name, expected) in [
            ("*.ttf", "a.ttf", true),
            ("*.ttf", ".h.ttf", false),
            (".*.ttf", ".h.ttf", true),
            ("**.ttf", "a.ttf", true),
            ("a*b*c", "a-b-b-c", true),
            ("a*b*c", "a-b-b", false),
            ("?.ttf", "ab.ttf", false),
            ("[ab].ttf", "b.ttf", true),
            ("[A-Z].ttf", "b.ttf", false),
            ("[!ab].ttf", "b.ttf", false),
            ("[^ab].ttf", "B.ttf", true),
            ("x[1].ttf", "x1.ttf", true),
            ("x[1].ttf", "x[1].ttf", false),
            ("[]a].ttf", "].ttf", true),
            ("[ab.ttf", "[ab.ttf", true),
            ("\\*.ttf", "a.ttf", false),
            ("\\*.ttf", "*.ttf", true),
        ] {
            assert_eq!(matches(&parts(pattern), name), expected, "{pattern} {name}");
        }
    }
}
