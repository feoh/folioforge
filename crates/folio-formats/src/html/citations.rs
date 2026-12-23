//! Stylesheet for a bibliography in HTML.

// From styles.citations.html in Pandoc 3.14's templates (BSD-3-Clause, see
// LICENSES.md).
const OPENING: &str = "/* CSS for citations */
div.csl-bib-body { }
div.csl-entry {
  clear: both;
";
const CLOSING: &str = "}
.hanging-indent div.csl-entry {
  margin-left:2em;
  text-indent:-2em;
}
div.csl-left-margin {
  min-width:2em;
  float:left;
}
div.csl-right-inline {
  margin-left:2em;
  padding-left:1em;
}
div.csl-indent {
  margin-left: 2em;
}";

/// The stylesheet for a bibliography with this many ems between entries.
pub(crate) fn stylesheet(entry_spacing: Option<i64>) -> String {
    let spacing = entry_spacing.map_or_else(String::new, |value| {
        format!("  margin-bottom: {value}em;\n")
    });
    format!("{OPENING}{spacing}{CLOSING}")
}
