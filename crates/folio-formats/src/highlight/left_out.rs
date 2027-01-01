//! What a move to a language means that Pandoc has, but whose definition is not
//! bundled. The contexts were found by moving to them in pinned Pandoc 3.14 with
//! definitions of our own, and are described by the tokens that it gave.

use super::definition::{Language, read_language};
use std::fmt::Write as _;

/// The names of the first context, in which a lexer takes all text.
const FIRST: &[(&str, &str)] = &[
    (".desktop", "Normal"),
    ("Ada", "Default"),
    ("C", "Normal"),
    ("C#", "Normal"),
    ("ColdFusion", "Normal Text"),
    ("Diff", "Normal"),
    ("IDL", "Normal"),
    ("Jira", "Start"),
    ("Lua", "Normal"),
    ("MediaWiki", "normal"),
    ("Objective-C", "Default"),
    ("OpenCL", "Normal"),
    ("PHP/PHP", "start"),
    ("PostScript", "Normal"),
    ("R Script", "level0"),
    ("SGML", "Normal Text"),
    ("reStructuredText", "Normal"),
];

/// A context whose text is a comment, a string or plain.
struct Text {
    language: &'static str,
    name: &'static str,
    attribute: &'static str,
    /// The mark that ends it. Without one, only the end of the line does.
    end: Option<&'static str>,
    line_end: LineEnd,
    /// The rules for escapes in it.
    escapes: &'static str,
}

#[derive(Clone, Copy, PartialEq)]
enum LineEnd {
    Ends,
    /// It ends the text unless a backslash comes before it.
    EndsUnlessEscaped,
    Stays,
}

const fn line_comment(language: &'static str, name: &'static str, line_end: LineEnd) -> Text {
    Text {
        language,
        name,
        attribute: "Comment",
        end: None,
        line_end,
        escapes: "",
    }
}

const fn block_comment(language: &'static str, name: &'static str, end: &'static str) -> Text {
    Text {
        end: Some(end),
        ..line_comment(language, name, LineEnd::Stays)
    }
}

const fn plain_line(language: &'static str, name: &'static str) -> Text {
    Text {
        attribute: "Text",
        ..line_comment(language, name, LineEnd::Ends)
    }
}

const fn string(
    language: &'static str,
    name: &'static str,
    end: Option<&'static str>,
    line_end: LineEnd,
    escapes: &'static str,
) -> Text {
    Text {
        language,
        name,
        attribute: "String",
        end,
        line_end,
        escapes,
    }
}

const SPECIAL_ESCAPES: &str = r##"<HlCStringChar attribute="Special" context="#stay"/>"##;
/// Where the rules are included, a backslash at the end of a line ends them.
const CSHARP_ESCAPES: &str = r##"<LineContinue attribute="String" context="#pop"/>
    <HlCStringChar attribute="Special" context="#stay"/>"##;
const CHARACTER_ESCAPES: &str = r##"<HlCStringChar attribute="Character" context="#stay"/>"##;
/// The line after a backslash is plain.
const IDL_ESCAPES: &str = r##"<LineContinue attribute="String" context="Some Context"/>
    <HlCStringChar attribute="Character" context="#stay"/>"##;
const QUOTE_ESCAPES: &str = r##"
    <Detect2Chars attribute="Special" context="#stay" char="\" char1="'"/>
    <Detect2Chars attribute="Special" context="#stay" char="\" char1="\"/>"##;

const TEXTS: &[Text] = &[
    plain_line(".desktop", "Value"),
    plain_line("IDL", "Some Context"),
    line_comment(".desktop", "Comment", LineEnd::Ends),
    line_comment("Ada", "Comment", LineEnd::Ends),
    line_comment("C", "Commentar 1", LineEnd::EndsUnlessEscaped),
    line_comment("C#", "Commentar 1", LineEnd::Ends),
    line_comment("IDL", "Commentar 1", LineEnd::Ends),
    line_comment("Lua", "Comment", LineEnd::Ends),
    line_comment("Objective-C", "SingleLineComment", LineEnd::Ends),
    line_comment("OpenCL", "Commentar 1", LineEnd::EndsUnlessEscaped),
    line_comment("PostScript", "Comment", LineEnd::Ends),
    line_comment("R Script", "Comment", LineEnd::Ends),
    line_comment("reStructuredText", "Comment", LineEnd::Ends),
    line_comment("scilab", "Comment", LineEnd::Ends),
    block_comment("C", "Commentar 2", "*/"),
    block_comment("C#", "Commentar 2", "*/"),
    block_comment("IDL", "Commentar 2", "*/"),
    block_comment("MediaWiki", "comment", "-->"),
    block_comment("Objective-C", "MultiLineComment", "*/"),
    block_comment("OpenCL", "Commentar 2", "*/"),
    block_comment("PHP/PHP", "twolinecomment", "*/"),
    block_comment("SGML", "Comment", "-->"),
    string("Ada", "String", None, LineEnd::Ends, ""),
    string("C#", "String", Some("\""), LineEnd::Ends, CSHARP_ESCAPES),
    string("IDL", "String", Some("\""), LineEnd::Stays, IDL_ESCAPES),
    string(
        "Objective-C",
        "String",
        Some("\""),
        LineEnd::EndsUnlessEscaped,
        SPECIAL_ESCAPES,
    ),
    string(
        "OpenCL",
        "String",
        Some("\""),
        LineEnd::EndsUnlessEscaped,
        CHARACTER_ESCAPES,
    ),
    string(
        "PHP/PHP",
        "singlequotestring",
        Some("'"),
        LineEnd::Stays,
        QUOTE_ESCAPES,
    ),
    string("PostScript", "String", Some(")"), LineEnd::Stays, ""),
    string(
        "R Script",
        "string",
        Some("\""),
        LineEnd::Stays,
        SPECIAL_ESCAPES,
    ),
];

/// The name that the context of a move has in the definition below. `None` means that
/// what Pandoc does there is not known.
pub(super) fn context_of_move(language: &str, context: &str) -> Option<&'static str> {
    if context.is_empty() || FIRST.contains(&(language, context)) {
        return Some("");
    }
    if (language, context) == ("PHP/PHP", "phpsource") {
        return Some("phpsource");
    }
    let mut texts = TEXTS.iter();
    texts
        .find(|text| text.language == language && text.name == context)
        .map(|text| text.name)
}

/// Whether the definition below has the rules of this context.
pub(super) fn has_rules(language: &str, context: &str) -> bool {
    let mut texts = TEXTS.iter();
    texts.any(|text| text.language == language && text.name == context)
}

/// The lexer that takes all text in a context of the definition below.
pub(super) fn lexer_after_move(language: &str, context: &str) -> Option<&'static str> {
    match (language, context) {
        ("PHP/PHP", "") => Some("php start"),
        ("PHP/PHP", "phpsource") => Some("php source"),
        (".desktop", "") => Some(".desktop start"),
        (_, "") => super::bundled::lexer(language),
        _ => None,
    }
}

/// A definition with the contexts of the language that moves can lead to. Those with
/// a lexer have no rules.
pub(super) fn definition(language: &str) -> Language {
    let mut contexts =
        String::from(r##"<context name="" attribute="Text" lineEndContext="#stay"/>"##);
    if language == "PHP/PHP" {
        contexts += r##"<context name="phpsource" attribute="Text" lineEndContext="#stay"/>"##;
    }
    for text in TEXTS.iter().filter(|text| text.language == language) {
        write_context(text, &mut contexts);
    }
    let definition = format!(
        r##"<language name="{language}" section="Sources" extensions="">
  <highlighting>
    <contexts>{contexts}</contexts>
    <itemDatas>
      <itemData name="Text" defStyleNum="dsNormal"/>
      <itemData name="Comment" defStyleNum="dsComment"/>
      <itemData name="String" defStyleNum="dsString"/>
      <itemData name="Character" defStyleNum="dsChar"/>
      <itemData name="Special" defStyleNum="dsSpecialChar"/>
    </itemDatas>
  </highlighting>
</language>"##
    );
    read_language(&definition, "left-out").expect("the definition is right")
}

fn write_context(text: &Text, output: &mut String) {
    let Text {
        name, attribute, ..
    } = text;
    let line_end = match text.line_end {
        LineEnd::Stays => "#stay",
        LineEnd::Ends | LineEnd::EndsUnlessEscaped => "#pop",
    };
    let _ = write!(
        output,
        r#"<context name="{name}" attribute="{attribute}" lineEndContext="{line_end}">"#
    );
    if text.line_end == LineEnd::EndsUnlessEscaped {
        let _ = write!(
            output,
            r##"<LineContinue attribute="{attribute}" context="#stay"/>"##
        );
    }
    if (text.language, *name) == ("reStructuredText", "Comment") {
        // Where the rules are included, the start of a line ends them.
        output.push_str(
            r##"<RegExpr attribute="Comment" context="#pop" String="^." lookAhead="true"/>"##,
        );
    }
    output.push_str(text.escapes);
    if let Some(end) = text.end {
        let end = end.replace('"', "&quot;").replace('>', "&gt;");
        let _ = write!(
            output,
            r##"<StringDetect attribute="{attribute}" context="#pop" String="{end}"/>"##
        );
    }
    if *attribute == "Comment" {
        // This shows where another context includes the rules and has its own color.
        if !matches!(text.language, "C" | "C#" | "reStructuredText") {
            output.push_str(r##"<DetectSpaces attribute="Comment" context="#stay"/>"##);
        }
        output.push_str(r###"<IncludeRules context="##Comments"/>"###);
        if matches!(text.language, "Ada" | "Lua" | "MediaWiki") {
            output.push_str(r##"<DetectIdentifier attribute="Comment" context="#stay"/>"##);
        }
    }
    output.push_str("</context>");
}
