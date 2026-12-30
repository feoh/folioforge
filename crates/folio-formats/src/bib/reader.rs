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
use folio_core::model::Document;
use folio_core::resource::ConversionContext;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

/// The reference accepts this extension, but soft breaks in fields are
/// already spaces, so it never changes the output.
/// Tab stop the reference uses when it expands tabs in text input.
const TAB_STOP: usize = 4;
/// Longest chain of entries that name several parents at once.
const MAX_CROSSREF_DEPTH: usize = 256;
/// Bytes that entries may inherit from others, with [`FIELD_COST`] for each
/// field and entry that is looked at.
const MAX_INHERITED_BYTES: usize = 256 * 1024 * 1024;
const FIELD_COST: usize = 16;

pub struct BibtexReader;
pub struct BiblatexReader;

impl Reader for BibtexReader {
    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        _context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        read_bytes(source, Profile::Bibtex, options)
    }
}

impl Reader for BiblatexReader {
    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        _context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        read_bytes(source, Profile::Biblatex, options)
    }
}

fn format_name(profile: Profile) -> &'static str {
    match profile {
        Profile::Bibtex => "bibtex",
        Profile::Biblatex => "biblatex",
    }
}

fn read_bytes(
    source: &[u8],
    profile: Profile,
    options: &FormatOptions,
) -> Result<Document, FormatError> {
    let source = std::str::from_utf8(source).map_err(|error| {
        FormatError::new(format_name(profile), format!("input is not UTF-8: {error}"))
    })?;
    let language = options.bibliography_language.as_deref();
    let mut document = read(source, profile, language.unwrap_or("en-US"))?;
    if language.is_none() {
        crate::csl::flatten_literals(&mut document);
    }
    Ok(document)
}

/// Parse a bibliography into a document whose metadata holds `references`.
/// `language` is that of the citations.
fn read(source: &str, profile: Profile, language: &str) -> Result<Document, FormatError> {
    let mut source = normalize_source(source);
    // The reference ends its input with a newline and then appends another.
    if !source.ends_with('\n') {
        source.push('\n');
    }
    source.push('\n');
    let items = parse::parse(&source)
        .map_err(|error| FormatError::new(format_name(profile), error.to_string()))?;
    let mut inheritance = Inheritance::new(&items, profile);
    let resolved = items
        .iter()
        .map(|item| inheritance.resolve(item))
        .collect::<Result<Vec<Item>, String>>()
        .map_err(|message| FormatError::new(format_name(profile), message))?;
    let references = resolved
        .iter()
        .filter_map(|item| reference(item, profile, language))
        .collect();
    Ok(crate::csl::references_document(references))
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

/// The keys in a field. A repeated key adds nothing.
fn split_keys(keys: &str) -> Vec<&str> {
    let mut seen = HashSet::new();
    keys.split(|c: char| c == ',' || c.is_whitespace())
        .filter(|key| !key.is_empty() && seen.insert(*key))
        .collect()
}

fn is_parent_field(name: &str) -> bool {
    name == "crossref" || name == "xdata"
}

/// What an entry hands down to children of one type, with the names that the
/// fields take there.
#[derive(Default)]
struct Legacy {
    fields: BTreeMap<String, String>,
    /// Whether an entry on the way names several parents in one field. Then
    /// what is handed down also depends on the fields that the child has.
    depends_on_child: bool,
}

enum Progress {
    Started,
    Done(Rc<Legacy>),
}

/// Fields that entries take from those named in `xdata` and `crossref`.
struct Inheritance<'a> {
    items: &'a [Item],
    profile: Profile,
    by_id: HashMap<&'a str, Vec<usize>>,
    legacies: HashMap<(&'static str, usize), Progress>,
    remaining_bytes: usize,
}

impl<'a> Inheritance<'a> {
    fn new(items: &'a [Item], profile: Profile) -> Self {
        let mut by_id: HashMap<&str, Vec<usize>> = HashMap::new();
        for (index, item) in items.iter().enumerate() {
            by_id.entry(&item.id).or_default().push(index);
        }
        Self {
            items,
            profile,
            by_id,
            legacies: HashMap::new(),
            remaining_bytes: MAX_INHERITED_BYTES,
        }
    }

    fn charge(&mut self, bytes: usize) -> Result<(), String> {
        self.remaining_bytes = self
            .remaining_bytes
            .checked_sub(bytes.saturating_add(FIELD_COST))
            .ok_or("cross-references repeat more text than the limit allows")?;
        Ok(())
    }

    /// Add the fields `xdata` and then `crossref` inherit; fields the entry
    /// already has, and earlier inherited fields, take precedence.
    fn resolve(&mut self, item: &Item) -> Result<Item, String> {
        let mut resolved = item.clone();
        for key in ["xdata", "crossref"] {
            let Some(keys) = item.fields.get(key) else {
                continue;
            };
            let mut inherited: BTreeMap<String, String> = BTreeMap::new();
            for parent in self.parents(keys)? {
                let legacy = self.legacy(parent, child_type(self.profile, &item.entry_type))?;
                if legacy.depends_on_child {
                    let mut path = Vec::new();
                    inherited.extend(self.lacking_fields(item, parent, &mut path)?);
                    continue;
                }
                for (name, value) in &legacy.fields {
                    self.charge(0)?;
                    if !item.fields.contains_key(name) {
                        self.charge(name.len() + value.len())?;
                        inherited.insert(name.clone(), value.clone());
                    }
                }
            }
            for (name, value) in inherited {
                resolved.fields.entry(name).or_insert(value);
            }
        }
        Ok(resolved)
    }

    /// The entries that a field names, in the order of the bibliography.
    fn parents(&mut self, keys: &str) -> Result<Vec<usize>, String> {
        let mut parents = Vec::new();
        for key in split_keys(keys) {
            let named = self.by_id.get(key).map_or(&[][..], Vec::as_slice);
            parents.extend_from_slice(named);
            let cost = named.len().saturating_mul(FIELD_COST);
            self.charge(cost)?;
        }
        parents.sort_unstable();
        parents.dedup();
        Ok(parents)
    }

    /// What the entry at `index` hands down. Ancestors come first, without
    /// recursion, because chains can be long. An entry that is its own
    /// ancestor adds nothing to itself; the reference does not end on those.
    fn legacy(&mut self, index: usize, child_type: &'static str) -> Result<Rc<Legacy>, String> {
        let mut open = vec![index];
        while let Some(&current) = open.last() {
            if let Some(Progress::Done(legacy)) = self.legacies.get(&(child_type, current)) {
                let legacy = Rc::clone(legacy);
                open.pop();
                if open.is_empty() {
                    return Ok(legacy);
                }
                continue;
            }
            self.legacies
                .insert((child_type, current), Progress::Started);
            let before = open.len();
            for (name, value) in &self.items[current].fields {
                if is_parent_field(name) {
                    for parent in self.parents(value)? {
                        if !self.legacies.contains_key(&(child_type, parent)) {
                            open.push(parent);
                        }
                    }
                }
            }
            if open.len() == before {
                let legacy = self.combine(current, child_type)?;
                self.legacies
                    .insert((child_type, current), Progress::Done(Rc::new(legacy)));
            }
        }
        Ok(Rc::default())
    }

    fn combine(&mut self, index: usize, child_type: &'static str) -> Result<Legacy, String> {
        let item = &self.items[index];
        let mut legacy = Legacy::default();
        for (name, value) in &item.fields {
            self.charge(0)?;
            if !is_parent_field(name) {
                for name in self.names_for(item, child_type, name) {
                    self.charge(name.len() + value.len())?;
                    legacy.fields.insert(name, value.clone());
                }
                continue;
            }
            legacy.depends_on_child |= split_keys(value).len() > 1;
            for parent in self.parents(value)? {
                let Some(Progress::Done(older)) = self.legacies.get(&(child_type, parent)) else {
                    continue;
                };
                let older = Rc::clone(older);
                legacy.depends_on_child |= older.depends_on_child;
                if legacy.depends_on_child {
                    continue;
                }
                for (name, value) in &older.fields {
                    self.charge(0)?;
                    if !item.fields.contains_key(name) {
                        self.charge(name.len() + value.len())?;
                        legacy.fields.insert(name.clone(), value.clone());
                    }
                }
            }
        }
        if legacy.depends_on_child {
            legacy.fields.clear();
        }
        Ok(legacy)
    }

    fn names_for(&self, parent: &Item, child_type: &str, name: &str) -> Vec<String> {
        match self.profile {
            Profile::Bibtex => vec![name.to_owned()],
            Profile::Biblatex => inherited_names(&parent.entry_type, child_type, name),
        }
    }

    /// Fields of the entry at `index` that `base` lacks. If one field names
    /// several parents, all of them must have something to add, or none
    /// counts, as in the reference.
    fn lacking_fields(
        &mut self,
        base: &Item,
        index: usize,
        path: &mut Vec<usize>,
    ) -> Result<BTreeMap<String, String>, String> {
        let mut fields = BTreeMap::new();
        if path.contains(&index) {
            return Ok(fields);
        }
        if path.len() == MAX_CROSSREF_DEPTH {
            return Err(format!(
                "cross-references form a chain of more than {MAX_CROSSREF_DEPTH} entries"
            ));
        }
        path.push(index);
        let parent = &self.items[index];
        for (name, value) in &parent.fields {
            self.charge(0)?;
            if is_parent_field(name) {
                let mut older = Vec::new();
                for key in split_keys(value) {
                    let mut named = BTreeMap::new();
                    for ancestor in self.parents(key)? {
                        named.extend(self.lacking_fields(base, ancestor, path)?);
                    }
                    if named.is_empty() {
                        older.clear();
                        break;
                    }
                    older.push(named);
                }
                fields.extend(
                    older
                        .into_iter()
                        .flatten()
                        .filter(|(name, _)| !parent.fields.contains_key(name)),
                );
                continue;
            }
            for name in self.names_for(parent, &base.entry_type, name) {
                if !base.fields.contains_key(&name) {
                    self.charge(name.len() + value.len())?;
                    fields.insert(name, value.clone());
                }
            }
        }
        path.pop();
        Ok(fields)
    }
}

/// The type of a child as far as it matters for what the child inherits.
fn child_type(profile: Profile, entry_type: &str) -> &'static str {
    const TYPES: [&str; 13] = [
        "article",
        "book",
        "bookinbook",
        "collection",
        "inbook",
        "incollection",
        "inproceedings",
        "inreference",
        "proceedings",
        "reference",
        "suppbook",
        "suppcollection",
        "suppperiodical",
    ];
    match profile {
        Profile::Bibtex => "",
        Profile::Biblatex => TYPES
            .into_iter()
            .find(|known| *known == entry_type)
            .unwrap_or(""),
    }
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
    use folio_core::model::MetaValue;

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

    fn field_values(source: &str, name: &str) -> Result<Vec<Option<String>>, String> {
        let items = parse::parse(source).map_err(|error| error.to_string())?;
        let mut inheritance = Inheritance::new(&items, Profile::Bibtex);
        items
            .iter()
            .map(|item| Ok(inheritance.resolve(item)?.fields.get(name).cloned()))
            .collect()
    }

    #[test]
    fn long_chains_hand_down_fields_from_the_first_entry() {
        let mut source = "@book{k0, note={root}}\n".to_owned();
        for index in 1..20_000 {
            source.push_str(&format!("@book{{k{index}, crossref={{k{}}}}}\n", index - 1));
        }
        for source in [
            source.clone(),
            source.lines().rev().collect::<Vec<_>>().join("\n"),
        ] {
            let notes = field_values(&source, "note").unwrap();
            assert_eq!(notes.len(), 20_000);
            assert!(notes.iter().all(|note| note.as_deref() == Some("root")));
        }
    }

    #[test]
    fn repeated_inheritance_is_limited() {
        let mut large = format!("@book{{p, note={{{}}}}}\n", "x".repeat(1_000_000));
        for index in 0..300 {
            large.push_str(&format!("@book{{c{index}, crossref={{p}}}}\n"));
        }
        assert!(field_values(&large, "note").unwrap_err().contains("limit"));

        let mut branching = "@book{a0, note={n}}\n@book{b0, title={t}}\n".to_owned();
        for index in 1..60 {
            let parents = format!("crossref={{a{0},b{0}}}", index - 1);
            branching.push_str(&format!(
                "@book{{a{index}, {parents}}}\n@book{{b{index}, {parents}}}\n"
            ));
        }
        assert!(
            field_values(&branching, "note")
                .unwrap_err()
                .contains("limit")
        );
    }

    #[test]
    fn cyclic_cross_references_terminate() {
        let source = "@book{a, crossref={b}, title={A}}\n@book{b, crossref={a}, note={B}}\n";
        let document = read(source, Profile::Bibtex, "en-US").unwrap();
        let Some(MetaValue::List(references)) = document.metadata.get("references") else {
            panic!("references are a list");
        };
        assert_eq!(references.len(), 2);
        let several = "@book{a, crossref={a,b,a}}\n@book{b, crossref={b,a}, note={B}}\n";
        assert_eq!(field_values(several, "note").unwrap().len(), 2);
    }
}
