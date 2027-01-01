//! The syntax definitions that come with the library. They are embedded in a
//! compressed archive, and one is read when code needs it.

use super::definition::{Language, read_language};
use std::io::{Cursor, Read};
use std::sync::{Arc, OnceLock};
use zip::ZipArchive;

static ARCHIVE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/syntax_definitions.zip"));

/// The name of each language with the name of its file.
static LANGUAGES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/syntax_definitions.rs"));

/// How the names of files in a language end, with the name of the language.
static EXTENSIONS: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/syntax_extensions.rs"));

/// The same for languages whose definitions are not here, as Pandoc 3.14 names
/// them for files with these extensions.
const NOT_BUNDLED_EXTENSIONS: &[(&str, &str)] = &[
    (".C", "C"),
    (".R", "R Script"),
    (".a", "Ada"),
    (".ada", "Ada"),
    (".adb", "Ada"),
    (".ads", "Ada"),
    (".ai", "PostScript"),
    (".c", "C"),
    (".cfc", "ColdFusion"),
    (".cfm", "ColdFusion"),
    (".cfml", "ColdFusion"),
    (".cs", "C#"),
    (".dbm", "ColdFusion"),
    (".desktop", ".desktop"),
    (".diff", "Diff"),
    (".eps", "PostScript"),
    (".h", "C"),
    (".idl", "IDL"),
    (".jira", "Jira"),
    (".kdelnk", ".desktop"),
    (".lua", "Lua"),
    (".mediawiki", "MediaWiki"),
    (".ps", "PostScript"),
    (".q", "R Script"),
    (".r", "R Script"),
    (".rej", "Diff"),
    (".rockspec", "Lua"),
    (".rst", "reStructuredText"),
    (".sce", "scilab"),
    (".sci", "scilab"),
    (".sgml", "SGML"),
    ("patch", "Diff"),
];

/// Languages of Pandoc 3.14 whose definitions are not here, because of their
/// license or for want of one, with the names of their lexers.
const NOT_BUNDLED: [(&str, &str); 19] = [
    (".desktop", ".desktop"),
    ("Ada", "ada"),
    ("C", "c"),
    ("C#", "c#"),
    ("ColdFusion", "coldfusion"),
    ("Debian Control", "debiancontrol"),
    ("Diff", "diff"),
    ("IDL", "idl"),
    ("Jira", "jira"),
    ("Lua", "lua"),
    ("MediaWiki", "mediawiki"),
    ("Objective-C", "objective-c"),
    ("OpenCL", "opencl"),
    ("PHP/PHP", "php"),
    ("PostScript", "postscript"),
    ("R Script", "r script"),
    ("SGML", "sgml"),
    ("reStructuredText", "restructuredtext"),
    ("scilab", "scilab"),
];

/// Whether Pandoc has a language of this name whose definition is not here.
pub(super) fn is_left_out(name: &str) -> bool {
    lexer(name).is_some()
}

/// The lexer that stands for the rules of one context of such a language, or of
/// the first if it has no name.
pub(super) fn lexer_of_context(name: &str, context: &str) -> Option<&'static str> {
    match (name, context) {
        ("PHP/PHP", "" | "start") => Some("php page"),
        ("PHP/PHP", _) => Some("php source"),
        _ => lexer(name),
    }
}

/// The lexer that stands for the definition of such a language.
pub(super) fn lexer(name: &str) -> Option<&'static str> {
    let known = NOT_BUNDLED.iter().find(|(known, _)| *known == name);
    known.map(|(_, lexer)| *lexer)
}

/// The class that code from a file of this name gets: the first language in the
/// order of their names whose files end so.
pub(crate) fn class_of_file(path: &str) -> Option<String> {
    let name = path.rsplit('/').next()?;
    let extension = &name[name.rfind('.')?..];
    let known = EXTENSIONS.iter().chain(NOT_BUNDLED_EXTENSIONS);
    let languages = known.filter(|(end, _)| extension.ends_with(end));
    languages
        .map(|(_, name)| *name)
        .min()
        .map(str::to_lowercase)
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
    use super::{
        LANGUAGES, NOT_BUNDLED, class_of_file, is_left_out, language_for_reference, read_language,
        source,
    };

    use sha2::{Digest, Sha256};

    #[test]
    fn the_last_extension_of_a_file_tells_its_class() {
        for (path, class) in [
            ("src.d/main.c", Some("c")),
            ("a.hpp", Some("c++")),
            ("a.tar.rst", Some("restructuredtext")),
            ("page.md.html", Some("django html template")),
            ("a.q", Some("r script")),
            ("a.dispatch", Some("diff")),
            (".c", Some("c")),
            ("Makefile", None),
            ("a.PY", None),
            ("a.c/b", None),
            ("a.", None),
        ] {
            assert_eq!(class_of_file(path).as_deref(), class, "{path}");
        }
    }

    #[test]
    fn every_definition_can_be_read() {
        assert_eq!(LANGUAGES.len() + NOT_BUNDLED.len(), 195);
        for (name, file) in LANGUAGES {
            let language = read_language(&source(file).unwrap(), file)
                .unwrap_or_else(|error| panic!("{file}: {error}"));
            assert_eq!(language.name, *name);
            assert!(!is_left_out(name), "{name}");
        }
        for (name, lexer) in NOT_BUNDLED {
            assert!(super::super::lexers::is_known(lexer), "{name}");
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
        // Other sections have tables of their own.
        let (_, section) = licenses
            .split_once("\n## Embedded syntax definitions\n")
            .unwrap();
        let section = section.split("\n## ").next().unwrap();
        let recorded = section.lines().filter(|line| line.starts_with("| `"));
        assert_eq!(recorded.count(), LANGUAGES.len());
    }
}
