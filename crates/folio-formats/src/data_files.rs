//! The files that Folioforge uses by default, by the names that Pandoc gives its
//! data files. Only files that Folioforge contains anyway are here, and
//! the few parts that make the reference documents complete packages.
//! `compat/3.14/option-gaps.md` says which of Pandoc's are left out.

use crate::{csl, docx, epub, opendocument, package, pptx, template};
use std::collections::BTreeMap;

/// A directory with the parts of a reference document and the document itself.
struct ReferenceDocument {
    directory: &'static str,
    name: &'static str,
    parts: Vec<(&'static str, &'static str)>,
}

impl ReferenceDocument {
    fn all() -> [Self; 3] {
        [
            Self {
                directory: "docx",
                name: "reference.docx",
                parts: docx::writer::package::reference_parts().collect(),
            },
            Self {
                directory: "odt",
                name: "reference.odt",
                parts: opendocument::parts::REFERENCE_PARTS.to_vec(),
            },
            Self {
                directory: "pptx",
                name: "reference.pptx",
                parts: pptx::writer::reference::reference_parts().collect(),
            },
        ]
    }

    fn pack(&self) -> Vec<u8> {
        let mut members: BTreeMap<_, _> = self
            .parts
            .iter()
            .map(|(name, text)| ((*name).to_owned(), text.as_bytes().to_vec()))
            .collect();
        // OpenDocument wants the type first, and as it is.
        match members.remove("mimetype") {
            Some(kind) => {
                package::write_deterministic_with_first_stored("mimetype", &kind, &members)
            }
            None => package::write_deterministic(&members),
        }
        .expect("the parts have different and plain names")
    }
}

const SINGLE_FILES: [(&str, &str); 2] = [
    ("default.csl", csl::citeproc::DEFAULT_STYLE),
    ("epub.css", epub::writer::DEFAULT_STYLESHEET),
];

/// The names of all files, in order.
pub fn names() -> Vec<String> {
    let mut names: Vec<_> = SINGLE_FILES
        .iter()
        .map(|(name, _)| (*name).to_owned())
        .collect();
    let templates = template::BUNDLED.iter();
    names.extend(templates.map(|(name, _)| format!("templates/{name}")));
    for document in ReferenceDocument::all() {
        names.push(document.name.to_owned());
        let parts = document.parts.iter();
        names.extend(parts.map(|(part, _)| format!("{}/{part}", document.directory)));
    }
    names.sort();
    names
}

/// The file of this name, or `None` if there is none. As in Pandoc, `.` and
/// `..` in a relative name count, but it cannot leave the data directory.
pub fn read(name: &str) -> Option<Vec<u8>> {
    if name.starts_with('/') {
        return None;
    }
    let mut parts = Vec::new();
    for part in name.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    let name = parts.join("/");
    let find = |files: &[(&str, &'static str)], name: &str| {
        let file = files.iter().find(|(file, _)| *file == name)?;
        Some(file.1.as_bytes().to_vec())
    };
    if let Some(template) = name.strip_prefix("templates/") {
        return find(template::BUNDLED, template);
    }
    find(&SINGLE_FILES, &name).or_else(|| {
        ReferenceDocument::all().iter().find_map(|document| {
            if name == document.name {
                return Some(document.pack());
            }
            let part = name.strip_prefix(document.directory)?.strip_prefix('/')?;
            find(&document.parts, part)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_leads_to_a_file() {
        let names = names();
        assert!(names.len() > 100);
        assert!(names.windows(2).all(|pair| pair[0] < pair[1]));
        for name in names {
            assert!(read(&name).is_some_and(|file| !file.is_empty()), "{name}");
        }
    }

    #[test]
    fn names_are_paths_inside_the_data_directory() {
        let css = read("epub.css").unwrap();
        for name in [
            "./epub.css",
            "epub.css/",
            "templates/../epub.css",
            "x//../epub.css",
        ] {
            assert_eq!(read(name).as_ref(), Some(&css), "{name}");
        }
        for name in [
            "",
            ".",
            "..",
            "../epub.css",
            "a/../../epub.css",
            "/epub.css",
            "EPUB.CSS",
            "templates",
            "docx",
            "docx/word",
            "docxword/styles.xml",
            "default.html5",
            "templates/default.html",
            "templates\\default.html5",
        ] {
            assert!(read(name).is_none(), "{name}");
        }
    }

    #[test]
    fn reference_documents_hold_the_parts_that_have_names_of_their_own() {
        for document in ReferenceDocument::all() {
            let file = read(document.name).unwrap();
            assert_eq!(read(document.name).unwrap(), file, "always the same bytes");
            let mut package =
                package::Package::open(std::io::Cursor::new(file), Default::default()).unwrap();
            assert_eq!(package.names().count(), document.parts.len());
            for (part, _) in &document.parts {
                let name = format!("{}/{part}", document.directory);
                assert_eq!(package.read(part).unwrap(), read(&name).unwrap(), "{name}");
            }
        }
    }
}
