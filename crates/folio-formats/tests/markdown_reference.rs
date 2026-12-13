use folio_formats::json;
use folio_formats::markdown::{MarkdownOptions, parse};
use serde_json::Value;

fn first_diff(actual: &Value, expected: &Value, path: &str) -> Option<String> {
    if actual == expected {
        return None;
    }
    match (actual, expected) {
        (Value::Object(actual), Value::Object(expected)) => {
            for key in actual.keys().chain(expected.keys()) {
                let child = format!("{path}/{key}");
                match (actual.get(key), expected.get(key)) {
                    (Some(actual), Some(expected)) => {
                        if let Some(diff) = first_diff(actual, expected, &child) {
                            return Some(diff);
                        }
                    }
                    _ => return Some(format!("{child}: key presence differs")),
                }
            }
            None
        }
        (Value::Array(actual), Value::Array(expected)) => {
            if actual.len() != expected.len() {
                return Some(format!(
                    "{path}: lengths {} != {}",
                    actual.len(),
                    expected.len()
                ));
            }
            for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
                if let Some(diff) = first_diff(actual, expected, &format!("{path}/{index}")) {
                    return Some(diff);
                }
            }
            None
        }
        _ => Some(format!("{path}: {actual} != {expected}")),
    }
}

#[test]
fn block_extension_on_off_matrix_matches_pandoc_3_14() {
    let matrix: Value = serde_json::from_str(include_str!(
        "fixtures/pandoc-3.14-markdown-extension-matrix.json"
    ))
    .unwrap();
    for (name, case) in matrix.as_object().unwrap() {
        let extension = case["extension"].as_str().unwrap();
        let source = case["source"].as_str().unwrap();
        for (state, enabled) in [("enabled", true), ("disabled", false)] {
            let options = MarkdownOptions::default()
                .apply_overrides(&[folio_formats::registry::ExtensionOverride {
                    name: extension.to_owned(),
                    enabled,
                }])
                .unwrap();
            let parsed = parse(source, &options).unwrap();
            let actual: Value =
                serde_json::from_slice(&json::encode(&parsed.document).unwrap()).unwrap();
            let expected = &case[state];
            assert_eq!(
                actual,
                *expected,
                "{name} ({state}): {}",
                first_diff(&actual, expected, "").unwrap_or_default()
            );
        }
    }
}

#[test]
fn block_extension_full_trees_match_pandoc_3_14() {
    let matrix: Value = serde_json::from_str(include_str!(
        "fixtures/pandoc-3.14-markdown-block-shapes.json"
    ))
    .unwrap();
    for (name, case) in matrix.as_object().unwrap() {
        let extension = case["extension"].as_str().unwrap();
        let source = case["source"].as_str().unwrap();
        for (state, enabled) in [("enabled", true), ("disabled", false)] {
            let options = MarkdownOptions::default()
                .apply_overrides(&[folio_formats::registry::ExtensionOverride {
                    name: extension.to_owned(),
                    enabled,
                }])
                .unwrap();
            let parsed = parse(source, &options).unwrap();
            let actual: Value =
                serde_json::from_slice(&json::encode(&parsed.document).unwrap()).unwrap();
            let expected = &case[state];
            assert_eq!(
                actual,
                *expected,
                "{name} ({state}): {}",
                first_diff(&actual, expected, "").unwrap_or_default()
            );
        }
    }
}

#[test]
fn multiline_table_matches_the_pandoc_3_14_reference_fixture() {
    let source = concat!(
        "--------------------\n",
        "  One   Two\n",
        "  Head  More\n",
        "------- -------\n",
        "  a     b\n",
        "\n",
        "  c     d\n",
        "--------------------\n",
        "\n",
        "Table: Caption\n",
    );
    let parsed = parse(source, &MarkdownOptions::default()).unwrap();
    let actual: Value = serde_json::from_slice(&json::encode(&parsed.document).unwrap()).unwrap();
    let expected: Value = serde_json::from_str(include_str!(
        "fixtures/pandoc-3.14-markdown-multiline-table.json"
    ))
    .unwrap();
    assert_eq!(
        actual,
        expected,
        "{}",
        first_diff(&actual, &expected, "").unwrap_or_default()
    );
}

#[test]
fn grid_table_matches_the_pandoc_3_14_reference_fixture() {
    let source = concat!(
        "+---------------+-------+\n",
        "| Fruit         | Price |\n",
        "+===============+=======+\n",
        "| Apple         | 2     |\n",
        "+---------------+-------+\n",
    );
    let parsed = parse(source, &MarkdownOptions::default()).unwrap();
    let actual: Value = serde_json::from_slice(&json::encode(&parsed.document).unwrap()).unwrap();
    let expected: Value = serde_json::from_str(include_str!(
        "fixtures/pandoc-3.14-markdown-grid-table.json"
    ))
    .unwrap();
    assert_eq!(
        actual,
        expected,
        "{}",
        first_diff(&actual, &expected, "").unwrap_or_default()
    );
}

#[test]
fn simple_table_matches_the_pandoc_3_14_reference_fixture() {
    let source = concat!(
        "  Right   Left   Centered   Default\n",
        "-------  ------ ---------- -------\n",
        "    12      12         12        12\n",
        "   123     123        123       123\n",
    );
    let parsed = parse(source, &MarkdownOptions::default()).unwrap();
    let actual: Value = serde_json::from_slice(&json::encode(&parsed.document).unwrap()).unwrap();
    let expected: Value = serde_json::from_str(include_str!(
        "fixtures/pandoc-3.14-markdown-simple-table.json"
    ))
    .unwrap();
    assert_eq!(
        actual,
        expected,
        "{}",
        first_diff(&actual, &expected, "").unwrap_or_default()
    );
}

#[test]
fn yaml_metadata_and_definition_list_match_the_pandoc_3_14_reference_fixture() {
    let source = concat!(
        "---\n",
        "enabled: true\n",
        "labels:\n",
        "  - alpha\n",
        "  - beta\n",
        "---\n",
        "Term\n",
        ": definition\n",
    );
    let parsed = parse(source, &MarkdownOptions::default()).unwrap();
    let actual: Value = serde_json::from_slice(&json::encode(&parsed.document).unwrap()).unwrap();
    let expected: Value = serde_json::from_str(include_str!(
        "fixtures/pandoc-3.14-markdown-metadata-definition.json"
    ))
    .unwrap();
    assert_eq!(
        actual,
        expected,
        "{}",
        first_diff(&actual, &expected, "").unwrap_or_default()
    );
}

#[test]
fn native_div_and_table_caption_match_the_pandoc_3_14_reference_fixture() {
    let source = concat!(
        "<div class=\"box\">\n",
        "inside\n",
        "</div>\n",
        "\n",
        ": Caption text {#table}\n",
        "\n",
        "| A |\n",
        "|---|\n",
        "| x |\n",
    );
    let parsed = parse(source, &MarkdownOptions::default()).unwrap();
    let actual: Value = serde_json::from_slice(&json::encode(&parsed.document).unwrap()).unwrap();
    let expected: Value = serde_json::from_str(include_str!(
        "fixtures/pandoc-3.14-markdown-div-caption.json"
    ))
    .unwrap();
    assert_eq!(
        actual,
        expected,
        "{}",
        first_diff(&actual, &expected, "").unwrap_or_default()
    );
}

#[test]
fn nested_multiline_table_matches_the_pandoc_3_14_reference_fixture() {
    let source = concat!(
        "- table\n",
        "\n",
        "  --------------------\n",
        "    A   B\n",
        "  --- ---\n",
        "    a   b\n",
        "  --------------------\n",
    );
    let parsed = parse(source, &MarkdownOptions::default()).unwrap();
    let actual: Value = serde_json::from_slice(&json::encode(&parsed.document).unwrap()).unwrap();
    let expected: Value = serde_json::from_str(include_str!(
        "fixtures/pandoc-3.14-markdown-nested-multiline-table.json"
    ))
    .unwrap();
    assert_eq!(
        actual,
        expected,
        "{}",
        first_diff(&actual, &expected, "").unwrap_or_default()
    );
}

#[test]
fn metadata_indented_code_line_blocks_and_raw_tex_match_reference_fixture() {
    let source = concat!(
        "% Title\n",
        "% Author\n",
        "% Date\n",
        "\n",
        "    indented\n",
        "    code\n",
        "\n",
        "| line\n",
        "| block\n",
        "\n",
        "<div>\n",
        "raw\n",
        "</div>\n",
        "\n",
        "\\begin{verbatim}\n",
        "raw tex\n",
        "\\end{verbatim}\n",
    );
    let parsed = parse(source, &MarkdownOptions::default()).unwrap();
    let actual: Value = serde_json::from_slice(&json::encode(&parsed.document).unwrap()).unwrap();
    let expected: Value = serde_json::from_str(include_str!(
        "fixtures/pandoc-3.14-markdown-metadata-code-line-raw.json"
    ))
    .unwrap();
    assert_eq!(
        actual,
        expected,
        "{}",
        first_diff(&actual, &expected, "").unwrap_or_default()
    );
}

#[test]
fn backtick_code_blocks_are_independent_of_fenced_code_blocks() {
    let case: Value = serde_json::from_str(include_str!(
        "fixtures/pandoc-3.14-markdown-backtick-code-blocks.json"
    ))
    .unwrap();
    for (state, enabled) in [
        ("fenced_off_backtick_on", true),
        ("fenced_off_backtick_off", false),
    ] {
        let options = MarkdownOptions::default()
            .apply_overrides(&[
                folio_formats::registry::ExtensionOverride {
                    name: "fenced_code_blocks".into(),
                    enabled: false,
                },
                folio_formats::registry::ExtensionOverride {
                    name: "backtick_code_blocks".into(),
                    enabled,
                },
            ])
            .unwrap();
        let parsed = parse(case["source"].as_str().unwrap(), &options).unwrap();
        let actual: Value =
            serde_json::from_slice(&json::encode(&parsed.document).unwrap()).unwrap();
        let expected = &case[state];
        assert_eq!(
            actual,
            *expected,
            "{state}: {}",
            first_diff(&actual, expected, "").unwrap_or_default()
        );
    }
}

#[test]
fn inline_syntax_matches_the_pandoc_3_14_reference_fixture() {
    let source = include_str!("fixtures/pandoc-3.14-markdown-inline.md");
    let parsed = parse(source, &MarkdownOptions::default()).unwrap();
    assert!(parsed.warnings.iter().any(|warning| {
        warning.message.contains("Duplicate link reference") && warning.message.contains("[ref]")
    }));
    let actual: Value = serde_json::from_slice(&json::encode(&parsed.document).unwrap()).unwrap();
    let expected: Value =
        serde_json::from_str(include_str!("fixtures/pandoc-3.14-markdown-inline.json")).unwrap();
    assert_eq!(
        actual,
        expected,
        "{}",
        first_diff(&actual, &expected, "").unwrap_or_default()
    );
}

#[test]
fn inline_extension_on_off_matrix_matches_pandoc_3_14() {
    let matrix: Value = serde_json::from_str(include_str!(
        "fixtures/pandoc-3.14-markdown-inline-extension-matrix.json"
    ))
    .unwrap();
    for (extension, case) in matrix.as_object().unwrap() {
        let source = case["source"].as_str().unwrap();
        for (state, enabled) in [("enabled", true), ("disabled", false)] {
            let options = MarkdownOptions::default()
                .apply_overrides(&[folio_formats::registry::ExtensionOverride {
                    name: extension.to_owned(),
                    enabled,
                }])
                .unwrap();
            let parsed = parse(source, &options).unwrap();
            let actual: Value =
                serde_json::from_slice(&json::encode(&parsed.document).unwrap()).unwrap();
            let expected = &case[state];
            assert_eq!(
                actual,
                *expected,
                "{extension} ({state}): {}",
                first_diff(&actual, expected, "").unwrap_or_default()
            );
        }
    }
}

#[test]
fn core_blocks_match_the_pandoc_3_14_reference_fixture() {
    let source = concat!(
        "---\n",
        "title: Example\n",
        "---\n",
        "# Heading {#intro .lead}\n",
        "\n",
        "```rust {.checked #code}\n",
        "fn main() {}\n",
        "```\n",
        "\n",
        "> quote\n",
        ">\n",
        "> - outer\n",
        ">   - inner\n",
        "\n",
        "| A | B |\n",
        "|:--|--:|\n",
        "| left | right |\n",
    );
    let parsed = parse(source, &MarkdownOptions::default()).unwrap();
    let actual: Value = serde_json::from_slice(&json::encode(&parsed.document).unwrap()).unwrap();
    let expected: Value = serde_json::from_str(include_str!(
        "fixtures/pandoc-3.14-markdown-block-basics.json"
    ))
    .unwrap();
    assert_eq!(
        actual,
        expected,
        "{}",
        first_diff(&actual, &expected, "").unwrap_or_default()
    );
}

#[test]
fn block_structure_matches_the_pandoc_3_14_reference_fixture() {
    // Pins the block-structure parity gaps closed against Pandoc 3.14: an
    // unterminated `---` fence is a thematic break (not metadata), adjacent
    // ATX headings stay separate, and a heading, fenced block, list item, or
    // blockquote on the line after a heading/rule starts a fresh block instead
    // of being absorbed into the preceding block's text.
    let source = include_str!("fixtures/pandoc-3.14-markdown-block-structure.md");
    let parsed = parse(source, &MarkdownOptions::default()).unwrap();
    let actual: Value = serde_json::from_slice(&json::encode(&parsed.document).unwrap()).unwrap();
    let expected: Value = serde_json::from_str(include_str!(
        "fixtures/pandoc-3.14-markdown-block-structure.json"
    ))
    .unwrap();
    assert_eq!(
        actual,
        expected,
        "{}",
        first_diff(&actual, &expected, "").unwrap_or_default()
    );
}
