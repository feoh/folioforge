//! The syntax definitions that come with the library. They are embedded in a
//! compressed archive, and one is read when code needs it.

use super::definition::{Language, read_language};
use std::io::{Cursor, Read};
use std::sync::{Arc, OnceLock};
use zip::ZipArchive;

static ARCHIVE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/syntax_definitions.zip"));

/// The name of each language with the name of its file.
static LANGUAGES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/syntax_definitions.rs"));

/// Languages of Pandoc 3.14 whose definitions are not here, because of their
/// license or for want of one. Rules of these count as absent.
const NOT_BUNDLED: [&str; 19] = [
    ".desktop",
    "Ada",
    "C",
    "C#",
    "ColdFusion",
    "Debian Control",
    "Diff",
    "IDL",
    "Jira",
    "Lua",
    "MediaWiki",
    "Objective-C",
    "OpenCL",
    "PHP/PHP",
    "PostScript",
    "R Script",
    "SGML",
    "reStructuredText",
    "scilab",
];

/// Whether Pandoc has a language of this name whose definition is not here.
pub(super) fn is_left_out(name: &str) -> bool {
    NOT_BUNDLED.contains(&name)
}

/// The definition of the language with exactly this name.
pub(super) fn language(name: &str) -> Option<Arc<Language>> {
    let index = LANGUAGES.iter().position(|(known, _)| *known == name)?;
    read(index)
}

/// The definition for a language as `highlighter_language` calls it: by its
/// name in lower case or that of its file.
pub(super) fn language_for_reference(reference: &str) -> Option<Arc<Language>> {
    let index = LANGUAGES.iter().position(|(name, file)| {
        name.to_lowercase() == reference
            || file
                .chars()
                .filter(|character| *character != '-')
                .eq(reference.chars())
    })?;
    read(index)
}

fn read(index: usize) -> Option<Arc<Language>> {
    static READ: OnceLock<Vec<OnceLock<Option<Arc<Language>>>>> = OnceLock::new();
    let read = READ.get_or_init(|| LANGUAGES.iter().map(|_| OnceLock::new()).collect());
    read[index]
        .get_or_init(|| {
            let file = LANGUAGES[index].1;
            read_language(&source(file)?, file).ok().map(Arc::new)
        })
        .clone()
}

fn source(file: &str) -> Option<String> {
    let mut archive = ZipArchive::new(Cursor::new(ARCHIVE)).ok()?;
    let mut source = String::new();
    archive
        .by_name(&format!("{file}.xml"))
        .ok()?
        .read_to_string(&mut source)
        .ok()?;
    Some(source)
}

#[cfg(test)]
mod tests {
    use super::{LANGUAGES, NOT_BUNDLED, language_for_reference, read_language, source};

    use sha2::{Digest, Sha256};

    #[test]
    fn every_definition_can_be_read() {
        assert_eq!(LANGUAGES.len() + NOT_BUNDLED.len(), 195);
        for (name, file) in LANGUAGES {
            let language = read_language(&source(file).unwrap(), file)
                .unwrap_or_else(|error| panic!("{file}: {error}"));
            assert_eq!(language.name, *name);
            assert!(!NOT_BUNDLED.contains(name), "{name}");
        }
    }

    #[test]
    fn languages_are_found_by_their_reference_names() {
        for (reference, name) in [
            ("actionscript 2.0", "ActionScript 2.0"),
            ("spdxcomments", "SPDX-Comments"),
            ("sqlmysql", "SQL (MySQL)"),
            ("apache", "Apache Configuration"),
            ("modula-2", "Modula-2"),
            ("gdscript", "Godot"),
            ("mips", "MIPS Assembler"),
        ] {
            let language = language_for_reference(reference);
            assert_eq!(
                language.map(|language| language.name.clone()).as_deref(),
                Some(name)
            );
        }
        assert!(language_for_reference("ada").is_none());
        assert!(language_for_reference("nosuch").is_none());
    }

    /// `LICENSES.md` records each file with its hash and license, and each
    /// that is left out.
    #[test]
    fn every_definition_has_a_recorded_license() {
        let licenses = include_str!("../../../../LICENSES.md");
        for (_, file) in LANGUAGES {
            let hash = Sha256::digest(source(file).unwrap().as_bytes());
            let hash: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
            let start = format!("| `{file}.xml` | ");
            let end = format!(" | `{hash}` |");
            let mut rows = licenses.lines().filter(|line| line.starts_with(&start));
            let row = rows
                .next()
                .unwrap_or_else(|| panic!("{file} is not recorded"));
            assert!(row.ends_with(&end), "{row}");
            assert!(row.len() > start.len() + end.len(), "{row}");
        }
        let recorded = licenses.lines().filter(|line| line.starts_with("| `"));
        assert_eq!(recorded.count(), LANGUAGES.len());
    }
}
