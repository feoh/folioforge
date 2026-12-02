//! BibTeX and BibLaTeX bibliography readers.
//!
//! Entries become CSL items under the document's `references` metadata, in
//! input order, plus the `nocite` wildcard citation; the body stays empty.
//! `crossref` and `xdata` fields first copy missing fields from the named
//! entries (BibLaTeX renames inherited title fields by entry type), and
//! `@xdata` entries themselves are not output. Mappings and limits are
//! documented in `docs/bibtex-reader.md`.

use super::Profile;
use super::parse::{self, Item};
use super::reference::reference;
use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::{Citation, CitationMode, Document, Inline, MetaValue};
use folio_core::resource::ConversionContext;
use std::collections::BTreeMap;

/// The reference accepts this extension, but soft breaks in fields are
/// already spaces, so it never changes the output.
const EAST_ASIAN_LINE_BREAKS: &str = "east_asian_line_breaks";
/// Tab stop the reference uses when it expands tabs in text input.
const TAB_STOP: usize = 4;
/// Cross-reference chains deeper than this are not followed (the reference
/// does not terminate on cyclic chains).
const MAX_CROSSREF_DEPTH: usize = 16;

pub struct BibtexReader;
pub struct BiblatexReader;

impl Reader for BibtexReader {
    fn supports_extension(&self, name: &str) -> bool {
        name == EAST_ASIAN_LINE_BREAKS
    }

    fn read(
        &self,
        source: &[u8],
        _options: &FormatOptions,
        _context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        read_bytes(source, Profile::Bibtex)
    }
}

impl Reader for BiblatexReader {
    fn supports_extension(&self, name: &str) -> bool {
        name == EAST_ASIAN_LINE_BREAKS
    }

    fn read(
        &self,
        source: &[u8],
        _options: &FormatOptions,
        _context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        read_bytes(source, Profile::Biblatex)
    }
}

fn format_name(profile: Profile) -> &'static str {
    match profile {
        Profile::Bibtex => "bibtex",
        Profile::Biblatex => "biblatex",
    }
}

fn read_bytes(source: &[u8], profile: Profile) -> Result<Document, FormatError> {
    let source = std::str::from_utf8(source).map_err(|error| {
        FormatError::new(format_name(profile), format!("input is not UTF-8: {error}"))
    })?;
    read(source, profile)
}

/// Parse a bibliography into a document whose metadata holds `references`.
fn read(source: &str, profile: Profile) -> Result<Document, FormatError> {
    let mut source = normalize_source(source);
    // The reference ends its input with a newline and then appends another.
    if !source.ends_with('\n') {
        source.push('\n');
    }
    source.push('\n');
    let items = parse::parse(&source)
        .map_err(|error| FormatError::new(format_name(profile), error.to_string()))?;
    let resolved: Vec<Item> = items
        .iter()
        .map(|item| resolve_cross_references(item, &items, profile))
        .collect();
    let references = resolved
        .iter()
        .filter_map(|item| reference(item, profile))
        .collect();
    let mut document = Document::empty();
    document.api_version = vec![1, 23, 1, 2];
    document.metadata.insert(
        "nocite".into(),
        MetaValue::Inlines(vec![Inline::Cite(
            vec![Citation {
                id: "*".into(),
                mode: CitationMode::NormalCitation,
                prefix: Vec::new(),
                suffix: Vec::new(),
                note_number: 0,
                hash: 0,
            }],
            vec![Inline::Str("[@*]".into())],
        )]),
    );
    document
        .metadata
        .insert("references".into(), MetaValue::List(references));
    Ok(document)
}

/// Drop a byte-order mark and carriage returns and expand tabs to
/// four-column stops, as the reference does for all text input.
fn normalize_source(source: &str) -> String {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let mut normalized = String::with_capacity(source.len());
    let mut column = 0;
    for c in source.chars() {
        match c {
            '\r' => {}
            '\t' => {
                let width = TAB_STOP - column % TAB_STOP;
                normalized.extend(std::iter::repeat_n(' ', width));
                column += width;
            }
            '\n' => {
                normalized.push('\n');
                column = 0;
            }
            other => {
                normalized.push(other);
                column += 1;
            }
        }
    }
    normalized
}

fn split_keys(keys: &str) -> Vec<&str> {
    keys.split(|c: char| c == ',' || c.is_whitespace())
        .filter(|key| !key.is_empty())
        .collect()
}

/// Add the fields `xdata` and then `crossref` inherit; fields the entry
/// already has, and earlier inherited fields, take precedence.
fn resolve_cross_references(item: &Item, items: &[Item], profile: Profile) -> Item {
    let mut resolved = item.clone();
    for key in ["xdata", "crossref"] {
        let Some(keys) = item.fields.get(key) else {
            continue;
        };
        let inherited: BTreeMap<String, String> = inherited_fields(item, items, keys, profile, 0)
            .into_iter()
            .collect();
        for (name, value) in inherited {
            resolved.fields.entry(name).or_insert(value);
        }
    }
    resolved
}

/// Fields of the entries named by `keys` that `base` lacks, in the
/// reference's order (a later duplicate wins when collected).
fn inherited_fields(
    base: &Item,
    items: &[Item],
    keys: &str,
    profile: Profile,
    depth: usize,
) -> Vec<(String, String)> {
    if depth > MAX_CROSSREF_DEPTH {
        return Vec::new();
    }
    let keys = split_keys(keys);
    let mut fields = Vec::new();
    for parent in items.iter().filter(|item| keys.contains(&item.id.as_str())) {
        for (name, value) in &parent.fields {
            if name == "crossref" || name == "xdata" {
                let nested: Vec<_> = split_keys(value)
                    .into_iter()
                    .map(|key| inherited_fields(base, items, key, profile, depth + 1))
                    .collect();
                if nested.iter().any(Vec::is_empty) {
                    continue;
                }
                for (nested_name, nested_value) in nested.into_iter().flatten() {
                    if !parent.fields.contains_key(&nested_name) {
                        fields.push((nested_name, nested_value));
                    }
                }
                continue;
            }
            let names = match profile {
                Profile::Bibtex => vec![name.clone()],
                Profile::Biblatex => inherited_names(&parent.entry_type, &base.entry_type, name),
            };
            for name in names {
                if !base.fields.contains_key(&name) {
                    fields.push((name, value.clone()));
                }
            }
        }
    }
    fields
}

/// BibLaTeX's default inheritance: the names a parent field takes in a
/// child of the given type (empty when it is not inherited).
fn inherited_names(parent_type: &str, child_type: &str, field: &str) -> Vec<String> {
    const NEVER: [&str; 16] = [
        "ids",
        "crossref",
        "xref",
        "entryset",
        "entrysubtype",
        "execute",
        "label",
        "options",
        "presort",
        "related",
        "relatedoptions",
        "relatedstring",
        "relatedtype",
        "shorthand",
        "shorthandintro",
        "sortkey",
    ];
    if NEVER.contains(&field) {
        return Vec::new();
    }
    let one = |name: &str| vec![name.to_owned()];
    let in_book = ["inbook", "bookinbook", "suppbook"].contains(&child_type);
    if field == "author"
        && ((["mvbook", "book"].contains(&parent_type) && in_book)
            || (parent_type == "mvbook" && child_type == "book"))
    {
        return vec!["bookauthor".into(), "author".into()];
    }
    let renamed = |prefix: &str| -> Vec<String> {
        match field {
            "title" => one(&format!("{prefix}title")),
            "subtitle" => one(&format!("{prefix}subtitle")),
            "titleaddon" => one(&format!("{prefix}titleaddon")),
            "shorttitle" | "sorttitle" | "indextitle" | "indexsorttitle" => Vec::new(),
            other => one(other),
        }
    };
    let collection_child = [
        "collection",
        "reference",
        "incollection",
        "inreference",
        "suppcollection",
    ]
    .contains(&child_type);
    let main = (parent_type == "mvbook"
        && ["book", "inbook", "bookinbook", "suppbook"].contains(&child_type))
        || (["mvcollection", "mvreference"].contains(&parent_type) && collection_child)
        || (parent_type == "mvproceedings"
            && ["proceedings", "inproceedings"].contains(&child_type));
    if main {
        return renamed("main");
    }
    let book = (parent_type == "book" && in_book)
        || (["collection", "reference"].contains(&parent_type)
            && ["incollection", "inreference", "suppcollection"].contains(&child_type))
        || (parent_type == "proceedings" && child_type == "inproceedings");
    if book {
        return renamed("book");
    }
    if parent_type == "periodical" && ["article", "suppperiodical"].contains(&child_type) {
        return match field {
            "title" => one("journaltitle"),
            "subtitle" => one("journalsubtitle"),
            "shorttitle" | "sorttitle" | "indextitle" | "indexsorttitle" => Vec::new(),
            other => one(other),
        };
    }
    one(field)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn biblatex_renames_inherited_titles_by_entry_type() {
        assert_eq!(
            inherited_names("proceedings", "inproceedings", "title"),
            ["booktitle"]
        );
        assert_eq!(
            inherited_names("mvbook", "inbook", "author"),
            ["bookauthor", "author"]
        );
        assert_eq!(
            inherited_names("periodical", "article", "title"),
            ["journaltitle"]
        );
        assert!(inherited_names("book", "inbook", "shorttitle").is_empty());
        assert!(inherited_names("misc", "misc", "ids").is_empty());
    }

    #[test]
    fn cyclic_cross_references_terminate() {
        let source = "@book{a, crossref={b}, title={A}}\n@book{b, crossref={a}, note={B}}\n";
        let document = read(source, Profile::Bibtex).unwrap();
        let Some(MetaValue::List(references)) = document.metadata.get("references") else {
            panic!("references are a list");
        };
        assert_eq!(references.len(), 2);
    }
}
