//! Standalone metadata blocks.
use super::Renderer;
use crate::registry::FormatError;
use folio_core::model::{Document, Inline, MetaValue};

/// The metadata block that precedes a standalone document.
pub(super) fn standalone(
    renderer: &Renderer<'_>,
    document: &Document,
    overrides: &[(String, MetaValue)],
) -> Result<String, FormatError> {
    let profile = renderer.format;
    let yaml = renderer.on("yaml_metadata_block");
    if !yaml && profile != "markdown_mmd" {
        return Ok(String::new());
    }
    let mut metadata = document.metadata.clone();
    for (key, value) in overrides {
        metadata.insert(key.clone(), value.clone());
    }
    if metadata.is_empty() {
        return Ok(String::new());
    }
    let mut lines = Vec::new();
    for (key, value) in metadata {
        if key.is_empty()
            || !key
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
        {
            return Err(FormatError::new(
                profile,
                format!("unsafe Markdown metadata key {key:?}"),
            ));
        }
        match value {
            MetaValue::String(value) => {
                lines.push(format!("{key}: {}", yaml_scalar(&value, profile)?))
            }
            MetaValue::Inlines(value) => {
                let text = metadata_inline_text(&value, profile)?;
                lines.push(format!("{key}: {}", yaml_scalar(&text, profile)?));
            }
            MetaValue::Bool(value) => lines.push(format!("{key}: {value}")),
            MetaValue::List(values) => {
                lines.push(format!("{key}:"));
                for value in values {
                    let value = match value {
                        MetaValue::String(value) => value,
                        MetaValue::Inlines(value) => metadata_inline_text(&value, profile)?,
                        MetaValue::Bool(value) => value.to_string(),
                        _ => {
                            return Err(FormatError::new(
                                profile,
                                "complex metadata lists are unsupported",
                            ));
                        }
                    };
                    lines.push(format!("- {}", yaml_scalar(&value, profile)?));
                }
            }
            _ => {
                return Err(FormatError::new(
                    profile,
                    format!("unsupported metadata value for {key:?}"),
                ));
            }
        }
    }
    let body = lines.join("\n");
    Ok(if yaml {
        format!("---\n{body}\n---\n\n")
    } else {
        format!("{body}\n\n")
    })
}

fn metadata_inline_text(inlines: &[Inline], profile: &'static str) -> Result<String, FormatError> {
    let mut text = String::new();
    for inline in inlines {
        match inline {
            Inline::Str(value) => text.push_str(value),
            Inline::Space | Inline::SoftBreak => text.push(' '),
            _ => {
                return Err(FormatError::new(
                    profile,
                    "metadata inlines must be plain text",
                ));
            }
        }
    }
    Ok(text)
}

fn yaml_scalar(value: &str, profile: &'static str) -> Result<String, FormatError> {
    if value.chars().any(char::is_control) {
        return Err(FormatError::new(
            profile,
            "control characters in metadata strings are unsupported",
        ));
    }
    let plain = !value.is_empty()
        && value.trim() == value
        && value.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b' ' | b'-' | b'_' | b'.' | b'/' | b':')
        })
        && !matches!(
            value.to_ascii_lowercase().as_str(),
            "null" | "true" | "false" | "yes" | "no"
        )
        && !value.chars().all(|ch| ch.is_ascii_digit());
    if plain {
        Ok(value.to_owned())
    } else {
        Ok(format!("'{}'", value.replace('\'', "''")))
    }
}
