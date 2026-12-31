//! The file of `--log`: the warnings of a conversion as JSON, in the form of
//! Pandoc 3.14.

use folio_core::model::{Block, Diagnostic, DiagnosticCode, Document};
use folio_formats::native::{quoted, unquoted};
use folio_formats::notices::{Notice, shown, shown_inline, shown_table};
use serde::ser::{Serialize, SerializeMap, Serializer};
use serde_json::{Value, json};
use std::path::Path;

/// A warning or a notice, with the fields that the log gives it.
pub(crate) struct Warning {
    /// The text on standard error.
    pub text: String,
    /// Whether this is of the level INFO: always logged, never a failure.
    pub is_notice: bool,
    entry: Entry,
}

/// The fields of a log entry in Pandoc's order.
struct Entry(Vec<(&'static str, Field)>);

enum Field {
    Value(Value),
    Place(Entry),
}

impl<T: Into<Value>> From<T> for Field {
    fn from(value: T) -> Self {
        Self::Value(value.into())
    }
}

impl Serialize for Field {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Value(value) => value.serialize(serializer),
            Self::Place(place) => place.serialize(serializer),
        }
    }
}

impl Serialize for Entry {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (name, value) in &self.0 {
            map.serialize_entry(name, value)?;
        }
        map.end()
    }
}

/// The part of `text` after `start`, whose first letter can be small.
fn after<'a>(text: &'a str, start: &str) -> Option<&'a str> {
    let head = text.get(..start.len())?;
    head.eq_ignore_ascii_case(start)
        .then(|| &text[start.len()..])
}

/// The fields of a place such as `a.md line 3 column 1`. The text of standard
/// input has no name.
fn place(text: &str) -> Option<Vec<(&'static str, Field)>> {
    let (rest, column) = text.rsplit_once(" column ")?;
    let (source, line) = rest
        .rsplit_once(" line ")
        .or_else(|| Some(("", rest.strip_prefix("line ")?)))?;
    Some(vec![
        ("source", source.into()),
        ("line", line.parse::<usize>().ok()?.into()),
        ("column", column.parse::<usize>().ok()?.into()),
    ])
}

/// The type and the fields of a warning that names a place in the source.
fn placed_fields(text: &str) -> Option<(&'static str, Vec<(&'static str, Field)>)> {
    if let Some(rest) = text.strip_prefix("Div at ") {
        let rest = rest.strip_suffix(", closing implicitly.")?;
        let (open, close) = rest.split_once(" unclosed at ")?;
        let fields = vec![
            ("closepos", Field::Place(Entry(place(close)?))),
            ("openpos", Field::Place(Entry(place(open)?))),
        ];
        return Some(("UnclosedDiv", fields));
    }
    if let Some(rest) = text.strip_prefix("Note with key '") {
        let rest = rest.strip_suffix(" but not used.")?;
        let (key, at) = rest.split_once("' defined at ")?;
        let mut fields = place(at)?;
        fields.push(("key", key.into()));
        return Some(("NoteDefinedButNotUsed", fields));
    }
    if let Some(rest) = text.strip_prefix("Could not load include file ") {
        let (path, at) = rest.rsplit_once(" at ")?;
        let mut fields = vec![("path", path.into())];
        fields.extend(place(at)?);
        return Some(("CouldNotLoadIncludeFile", fields));
    }
    if let Some(rest) = text.strip_prefix("Macro '") {
        let (name, at) = rest.split_once("' already defined, ignoring at ")?;
        let mut fields = place(at)?;
        fields.push(("name", name.into()));
        return Some(("MacroAlreadyDefined", fields));
    }
    if let Some(rest) = text.strip_prefix("Reference not found for '") {
        let (contents, at) = rest.rsplit_once("' at ")?;
        let mut fields = vec![("contents", contents.into())];
        fields.extend(place(at)?);
        return Some(("ReferenceNotFound", fields));
    }
    for (start, kind) in [
        ("Skipped '", "SkippedContent"),
        ("Parsing unescaped '", "ParsingUnescaped"),
        ("Circular reference '", "CircularReference"),
        ("Duplicate identifier '", "DuplicateIdentifier"),
        ("Duplicate link reference '", "DuplicateLinkReference"),
        ("Duplicate note reference '", "DuplicateNoteReference"),
    ] {
        if let Some(rest) = text.strip_prefix(start) {
            let (contents, at) = rest.rsplit_once("' at ")?;
            let mut fields = vec![("contents", contents.into())];
            fields.extend(place(at)?);
            return Some((kind, fields));
        }
    }
    None
}

/// The word that has no translation, if the warning says so.
fn missing_term(text: &str) -> Option<&str> {
    text.strip_prefix("The term ")?
        .strip_suffix(" has no translation defined.")
}

/// The name and the value of an attribute that an element has already, if the
/// warning is about one.
fn duplicate_attribute(text: &str) -> Option<(&str, String)> {
    let attribute = text
        .strip_prefix("Ignoring duplicate attribute ")?
        .strip_suffix('.')?;
    let (name, value) = attribute.split_at(attribute.find("=\"")?);
    Some((name, unquoted(&value[1..])?))
}

/// The type of a warning and its fields, by its text without the source.
fn fields(text: &str) -> Option<(&'static str, Vec<(&'static str, Field)>)> {
    if let Some(rest) = after(text, "could not fetch resource ") {
        let (path, message) = rest.split_once(": ").unwrap_or((rest, ""));
        let fields = vec![("message", message.into()), ("path", path.into())];
        return Some(("CouldNotFetchResource", fields));
    }
    if let Some(rest) = text.strip_prefix("Could not convert TeX math ") {
        let (formula, message) = rest
            .split_once(", rendering as TeX:\n")
            .or_else(|| Some((rest.strip_suffix(", rendering as TeX")?, "")))?;
        let fields = vec![("contents", formula.into()), ("message", message.into())];
        return Some(("CouldNotConvertTeXMath", fields));
    }
    if let Some(message) = text.strip_prefix("Could not highlight code block:\n") {
        return Some(("CouldNotHighlight", vec![("message", message.into())]));
    }
    if let Some(source) = text.strip_suffix(" is not UTF-8 encoded: falling back to latin1.") {
        return Some(("NotUTF8Encoded", vec![("source", source.into())]));
    }
    if let Some(rest) = text.strip_prefix("Could not deduce format from file extension ") {
        let (extension, format) = rest.split_once("\nDefaulting to ")?;
        let fields = vec![
            ("extensions", vec![extension].into()),
            ("format", format.into()),
        ];
        return Some(("CouldNotDeduceFormat", fields));
    }
    if let Some(rest) = text.strip_prefix("Invalid 'lang' value '") {
        let (tag, _) = rest.rsplit_once("'.\n")?;
        return Some(("InvalidLang", vec![("lang", tag.into())]));
    }
    if let Some(rest) = text.strip_prefix("Could not load translations for ") {
        let (tag, message) = rest.split_once('\n')?;
        let fields = vec![("message", message.into()), ("lang", tag.into())];
        return Some(("CouldNotLoadTranslations", fields));
    }
    if missing_term(text).is_some() {
        return Some(("NoTranslation", Vec::new()));
    }
    if let Some(rest) = after(text, "could not determine image size for ") {
        let (path, message) = rest.rsplit_once(": ")?;
        let fields = vec![("message", message.into()), ("path", path.into())];
        return Some(("CouldNotDetermineImageSize", fields));
    }
    if let Some(rest) = text.strip_prefix("Unsupported code page ") {
        let page = rest.split_once('.')?.0.parse::<i64>().ok()?;
        return Some(("UnsupportedCodePage", vec![("codepage", page.into())]));
    }
    if let Some(rest) = text.strip_prefix("Unexpected XML element ") {
        let (element, parent) = rest.split_once(" in ")?;
        let fields = vec![("element", element.into()), ("parent", parent.into())];
        return Some(("UnexpectedXmlElement", fields));
    }
    if let Some(option) = text.strip_prefix("Ignoring unknown Org export option: ") {
        return Some(("UnknownOrgExportOption", vec![("option", option.into())]));
    }
    if let Some((name, _)) = duplicate_attribute(text) {
        return Some(("DuplicateAttribute", vec![("attribute", name.into())]));
    }
    if let Some(message) = text.strip_prefix("Citeproc: ") {
        return Some(("CiteprocWarning", vec![("message", message.into())]));
    }
    if let Some(rest) = text.strip_prefix("Deprecated: ") {
        let (_, message) = rest.split_once(". ")?;
        return Some(("Deprecated", vec![("message", message.into())]));
    }
    placed_fields(text)
}

/// What Pandoc says of a file that it opens and that is not there.
const NO_FILE: &str = "withBinaryFile: does not exist (No such file or directory)";

/// The text of a warning as the log has it: Pandoc starts with a capital
/// letter, and names a missing resource instead of the system's error.
fn as_logged(text: &str) -> String {
    let Some(rest) = after(text, "could not ") else {
        return text.to_owned();
    };
    let missing = after(text, "could not fetch resource ")
        .and_then(|rest| rest.split_once(": "))
        .filter(|(_, reason)| reason.contains("resource was not found in input base"));
    match missing {
        // Pandoc opens an absolute path itself.
        Some((path, _)) if Path::new(path).is_absolute() => {
            format!(
                "Could not fetch resource {path}: PandocIOError {} {path}: {NO_FILE}",
                quoted(path)
            )
        }
        Some((path, _)) => {
            format!(
                "Could not fetch resource {path}: PandocResourceNotFound {}",
                quoted(path)
            )
        }
        None => {
            let absent = rest
                .strip_prefix("fetch resource ")
                .and_then(|rest| rest.strip_suffix(": replacing image with description"))
                .filter(|path| Path::new(path).is_absolute() && !Path::new(path).exists());
            match absent {
                Some(path) => format!(
                    "Could not fetch resource {path}: {path}: {NO_FILE}\nReplacing image with description."
                ),
                None => format!("Could not {rest}"),
            }
        }
    }
}

impl Warning {
    fn new(text: String, plain: &str) -> Self {
        let plain = as_logged(plain);
        let plain = plain.as_str();
        let mut entry = vec![("verbosity", Field::from("WARNING"))];
        if let Some((kind, fields)) = fields(plain) {
            entry.insert(0, ("type", kind.into()));
            entry.extend(fields);
        }
        entry.push(("pretty", plain.into()));
        // The only names after `pretty` in the alphabet.
        if let Some(term) = missing_term(plain) {
            entry.push(("term", term.into()));
        }
        let thing = plain
            .strip_prefix("Deprecated: ")
            .and_then(|rest| rest.split_once(". "));
        if let Some((thing, _)) = thing {
            entry.push(("thing", thing.into()));
        }
        if let Some((_, value)) = duplicate_attribute(plain) {
            entry.push(("value", value.into()));
        }
        Self {
            text,
            is_notice: false,
            entry: Entry(entry),
        }
    }

    fn notice(kind: &str, fields: Vec<(&'static str, Field)>, plain: &str) -> Self {
        let mut entry = vec![("type", kind.into()), ("verbosity", "INFO".into())];
        entry.extend(fields);
        entry.push(("pretty", plain.into()));
        Self {
            text: plain.replace('\n', "\n  "),
            is_notice: true,
            entry: Entry(entry),
        }
    }

    /// What was read for an address or an option.
    pub fn loaded(address: &str, path: &str) -> Self {
        let fields = vec![("for", address.into()), ("from", path.into())];
        let plain = format!("Loaded {address} from {path}");
        Self::notice("LoadedResource", fields, &plain)
    }
}

/// A block in Pandoc's JSON.
fn json_of(block: Block) -> Value {
    let document = Document {
        api_version: vec![1, 23, 1],
        blocks: vec![block],
        ..Document::empty()
    };
    folio_formats::json::encode(&document)
        .ok()
        .and_then(|text| serde_json::from_slice::<Value>(&text).ok())
        .and_then(|mut value| value.pointer_mut("/blocks/0").map(Value::take))
        .unwrap_or_default()
}

impl From<Notice> for Warning {
    fn from(notice: Notice) -> Self {
        let left_out = |kind, tag: &str, format: &str, text: &str| {
            let contents = json!({"c": [format, text], "t": tag});
            let plain = format!(
                "Not rendering {tag} (Format {}) {}",
                shown(format),
                shown(text)
            );
            Self::notice(kind, vec![("contents", contents.into())], &plain)
        };
        match notice {
            Notice::RawBlock(format, text) => {
                left_out("BlockNotRendered", "RawBlock", &format, &text)
            }
            Notice::RawInline(format, text) => {
                left_out("InlineNotRendered", "RawInline", &format, &text)
            }
            Notice::Table(table) => {
                let plain = format!("Not rendering {}", shown_table(&table));
                let contents = json_of(Block::Table(table));
                Self::notice(
                    "BlockNotRendered",
                    vec![("contents", contents.into())],
                    &plain,
                )
            }
            Notice::LeftOutImage(image) => {
                let plain = format!("Not rendering {}", shown_inline(&image));
                let paragraph = json_of(Block::Plain(vec![*image]));
                let contents = paragraph.pointer("/c/0").cloned().unwrap_or_default();
                Self::notice(
                    "InlineNotRendered",
                    vec![("contents", contents.into())],
                    &plain,
                )
            }
            Notice::Image(name) => Self::loaded(&name, &name),
            Notice::File(name, path) => Self::loaded(&name, &path),
            Notice::Extracted(path) => {
                let plain = format!("Extracting {path}...");
                Self::notice("Extracting", vec![("path", path.into())], &plain)
            }
            Notice::NoLanguage => Self::notice(
                "NoLangSpecified",
                Vec::new(),
                "No value for 'lang' was specified in the metadata.\n\
                 It is recommended that lang be specified for this format.",
            ),
            Notice::NoTitle(name) => {
                let plain = format!(
                    "This document format requires a nonempty <title> element.\n\
                     Defaulting to '{name}' as the title.\n\
                     To specify a title, use --variable pagetitle=\"...\"."
                );
                Self::notice("NoTitleElement", vec![("fallback", name.into())], &plain)
            }
        }
    }
}

impl From<String> for Warning {
    fn from(text: String) -> Self {
        // On standard error, later lines are indented.
        let plain = text.replace("\n  ", "\n");
        Self::new(text, &plain)
    }
}

impl From<Diagnostic> for Warning {
    fn from(warning: Diagnostic) -> Self {
        if warning.code == DiagnosticCode::Information {
            let (kind, fields) = placed_fields(&warning.message).unwrap_or_default();
            return Self::notice(kind, fields, &warning.message);
        }
        let mut text = warning.to_string();
        if let Some(cause) = &warning.cause
            && warning.code == DiagnosticCode::MathConversionFallback
            && cause.contains('\n')
            && let Some(start) = text.strip_suffix(&format!(" {cause}"))
        {
            // The lines that show a mistake stand below the warning.
            text = format!("{start}\n  {}", cause.replace('\n', "\n  "));
        }
        let mut plain = warning.message;
        if warning.code == DiagnosticCode::SourceMistake {
            plain = plain.replace("\n  ", "\n");
        }
        if let Some(cause) = &warning.cause {
            let separator = match warning.code {
                DiagnosticCode::MathConversionFallback => ":\n",
                _ => ": ",
            };
            plain = format!("{plain}{separator}{cause}");
        } else if warning.code == DiagnosticCode::HighlightingFallback {
            // On standard error, later lines are indented.
            plain = plain.replacen(":\n  ", ": ", 1).replacen(": ", ":\n", 1);
        }
        let DiagnosticCode::HeadingFallback(level) = warning.code else {
            return Self::new(text, &plain);
        };
        let plain = plain.replace("\n  ", "\n");
        let mut entry = vec![("type", "ATXHeadingInLHS".into())];
        entry.push(("verbosity", "WARNING".into()));
        let contents = plain
            .strip_prefix("Rendering heading '")
            .and_then(|rest| rest.rsplit_once("' as a paragraph.\n"));
        entry.extend(contents.map(|(contents, _)| ("contents", contents.into())));
        entry.push(("level", level.into()));
        entry.push(("pretty", plain.into()));
        Self {
            text,
            entry: Entry(entry),
            is_notice: false,
        }
    }
}

/// The text of the log file.
pub(crate) fn render(warnings: &[Warning]) -> serde_json::Result<Vec<u8>> {
    let mut output = Vec::new();
    let format = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    let mut serializer = serde_json::Serializer::with_formatter(&mut output, format);
    let entries: Vec<&Entry> = warnings.iter().map(|warning| &warning.entry).collect();
    entries.serialize(&mut serializer)?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::{Warning, render};

    #[test]
    fn warnings_have_the_fields_of_the_reference() {
        let warnings = [
            "Deprecated: markdown_github. Use gfm instead.",
            "could not fetch resource a.png: replacing image with description",
            "Could not deduce format from file extension .q\n  Defaulting to markdown",
            "Invalid 'lang' value 'e'.\n  Use an IETF language tag like 'en-US'.",
            "Could not load translations for xx-YY\n  translations/xx.yaml",
            "The term Abstract has no translation defined.",
            "something else",
        ];
        let log = render(&warnings.map(|text| Warning::from(text.to_owned()))).unwrap();
        let expected = r#"[
    {
        "type": "Deprecated",
        "verbosity": "WARNING",
        "message": "Use gfm instead.",
        "pretty": "Deprecated: markdown_github. Use gfm instead.",
        "thing": "markdown_github"
    },
    {
        "type": "CouldNotFetchResource",
        "verbosity": "WARNING",
        "message": "replacing image with description",
        "path": "a.png",
        "pretty": "Could not fetch resource a.png: replacing image with description"
    },
    {
        "type": "CouldNotDeduceFormat",
        "verbosity": "WARNING",
        "extensions": [
            ".q"
        ],
        "format": "markdown",
        "pretty": "Could not deduce format from file extension .q\nDefaulting to markdown"
    },
    {
        "type": "InvalidLang",
        "verbosity": "WARNING",
        "lang": "e",
        "pretty": "Invalid 'lang' value 'e'.\nUse an IETF language tag like 'en-US'."
    },
    {
        "type": "CouldNotLoadTranslations",
        "verbosity": "WARNING",
        "message": "translations/xx.yaml",
        "lang": "xx-YY",
        "pretty": "Could not load translations for xx-YY\ntranslations/xx.yaml"
    },
    {
        "type": "NoTranslation",
        "verbosity": "WARNING",
        "pretty": "The term Abstract has no translation defined.",
        "term": "Abstract"
    },
    {
        "verbosity": "WARNING",
        "pretty": "something else"
    }
]"#;
        assert_eq!(String::from_utf8(log).unwrap(), expected);
        assert_eq!(render(&[]).unwrap(), b"[]");
    }

    #[test]
    fn warnings_of_the_readers_have_their_places() {
        let place =
            |source: &str, line| serde_json::json!({ "source": source, "line": line, "column": 1 });
        for (text, kind, field, value) in [
            (
                "Could not load include file a at b.tex at x y.md line 3 column 1",
                "CouldNotLoadIncludeFile",
                "path",
                "a at b.tex",
            ),
            (
                r"Macro '\a' already defined, ignoring at x y.md line 3 column 1",
                "MacroAlreadyDefined",
                "name",
                r"\a",
            ),
            (
                "Note with key 'k' defined at x y.md line 3 column 1 but not used.",
                "NoteDefinedButNotUsed",
                "key",
                "k",
            ),
            (
                "Duplicate link reference '[a]' at x y.md line 3 column 1",
                "DuplicateLinkReference",
                "contents",
                "[a]",
            ),
            (
                "Parsing unescaped '&' at x y.md line 3 column 1",
                "ParsingUnescaped",
                "contents",
                "&",
            ),
        ] {
            let log = render(&[Warning::from(text.to_owned())]).unwrap();
            let log: serde_json::Value = serde_json::from_slice(&log).unwrap();
            let mut expected = place("x y.md", 3);
            expected["type"] = kind.into();
            expected["verbosity"] = "WARNING".into();
            expected["pretty"] = text.into();
            expected[field] = value.into();
            assert_eq!(log[0], expected);
        }
        let text = "Div at line 1 column 1 unclosed at b.md line 5 column 1, closing implicitly.";
        let log = render(&[Warning::from(text.to_owned())]).unwrap();
        let log: serde_json::Value = serde_json::from_slice(&log).unwrap();
        assert_eq!(log[0]["type"], "UnclosedDiv");
        assert_eq!(log[0]["openpos"], place("", 1));
        assert_eq!(log[0]["closepos"], place("b.md", 5));
    }
}
