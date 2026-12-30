//! The file of `--log`: the warnings of a conversion as JSON, in the form of
//! Pandoc 3.14.

use folio_core::model::{Diagnostic, DiagnosticCode};
use serde::ser::{Serialize, SerializeMap, Serializer};
use serde_json::Value;

/// A warning, with the fields that the log gives it.
pub(crate) struct Warning {
    /// The text on standard error.
    pub text: String,
    entry: Entry,
}

/// The fields of a log entry in Pandoc's order.
struct Entry(Vec<(&'static str, Value)>);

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

/// The type of a warning and its fields, by its text without the source.
fn fields(text: &str) -> Option<(&'static str, Vec<(&'static str, Value)>)> {
    if let Some(rest) = after(text, "could not fetch resource ") {
        let (path, message) = rest.split_once(": ").unwrap_or((rest, ""));
        let fields = vec![("message", message.into()), ("path", path.into())];
        return Some(("CouldNotFetchResource", fields));
    }
    if let Some(rest) = after(text, "could not load include file ") {
        let path = rest.split_once(": ").map_or(rest, |(path, _)| path);
        return Some(("CouldNotLoadIncludeFile", vec![("path", path.into())]));
    }
    if let Some(rest) = text.strip_prefix("Could not convert TeX math ") {
        let (formula, message) = rest.split_once(", rendering as TeX:\n")?;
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
    if let Some(message) = text.strip_prefix("Citeproc: ") {
        return Some(("CiteprocWarning", vec![("message", message.into())]));
    }
    if let Some(rest) = text.strip_prefix("Deprecated: ") {
        let (_, message) = rest.split_once(". ")?;
        return Some(("Deprecated", vec![("message", message.into())]));
    }
    None
}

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
        Some((path, _)) => {
            format!("Could not fetch resource {path}: PandocResourceNotFound {path:?}")
        }
        None => format!("Could not {rest}"),
    }
}

impl Warning {
    fn new(text: String, plain: &str) -> Self {
        let plain = as_logged(plain);
        let plain = plain.as_str();
        let mut entry = vec![("verbosity", Value::from("WARNING"))];
        if let Some((kind, fields)) = fields(plain) {
            entry.insert(0, ("type", kind.into()));
            entry.extend(fields);
        }
        entry.push(("pretty", plain.into()));
        // The only name after `pretty` in the alphabet.
        let thing = plain
            .strip_prefix("Deprecated: ")
            .and_then(|rest| rest.split_once(". "));
        if let Some((thing, _)) = thing {
            entry.push(("thing", thing.into()));
        }
        Self {
            text,
            entry: Entry(entry),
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
        let text = warning.to_string();
        let mut plain = warning.message;
        if let Some(cause) = &warning.cause {
            let separator = match warning.code {
                DiagnosticCode::MathConversionFallback => ":\n",
                _ => ": ",
            };
            plain = format!("{plain}{separator}{cause}");
        } else if warning.code == DiagnosticCode::HighlightingFallback {
            plain = plain.replacen(": ", ":\n", 1);
        }
        Self::new(text, &plain)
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
        "verbosity": "WARNING",
        "pretty": "something else"
    }
]"#;
        assert_eq!(String::from_utf8(log).unwrap(), expected);
        assert_eq!(render(&[]).unwrap(), b"[]");
    }
}
