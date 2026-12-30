//! Math in the notation each `--math-method` asks for.

use super::markup::Markup;
use super::render::Renderer;
use crate::registry::MathMethod;
use folio_core::model::MathType;

pub(super) fn render(
    renderer: &mut Renderer<'_>,
    source: &str,
    kind: MathType,
    method: &MathMethod,
    out: &mut Markup,
) {
    let display = kind == MathType::DisplayMath;
    match method {
        MathMethod::Plain => match crate::texmath::tex_to_inlines(source) {
            Ok(rendered) => {
                open_span(display, out);
                renderer.inlines(&rendered, out);
                out.close("span");
            }
            Err(_) => tex_span(source, display, dollars(display), out),
        },
        MathMethod::MathML => match crate::texmath::tex_to_annotated_mathml(source, kind) {
            Ok(mathml) => out.raw(&escape_content(&mathml)),
            Err(_) => tex_span(source, display, dollars(display), out),
        },
        MathMethod::WebTeX { url } => {
            let style = if display {
                "\\displaystyle "
            } else {
                "\\textstyle "
            };
            let encoded = format!("{style}{source}")
                .bytes()
                .map(|byte| match byte {
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                        char::from(byte).to_string()
                    }
                    _ => format!("%{byte:02X}"),
                })
                .collect::<String>();
            out.void(
                "img",
                &[
                    ("style".into(), "vertical-align:middle".into()),
                    ("src".into(), format!("{url}{encoded}")),
                    ("alt".into(), source.to_owned()),
                    ("title".into(), source.to_owned()),
                    ("class".into(), span_class(display).into()),
                ],
            );
        }
        MathMethod::Katex { .. } => script_span(source, display, ("", ""), out),
        MathMethod::MathJax { .. } => {
            let delimiters = if display {
                ("\\[", "\\]")
            } else {
                ("\\(", "\\)")
            };
            script_span(source, display, delimiters, out);
        }
        MathMethod::GladTeX { .. } => {
            let environment = if display { "displaymath" } else { "math" };
            out.open("eq", &[("env".into(), environment.into())]);
            out.text(source);
            out.close("eq");
        }
    }
}

/// Write quotation marks and invisible characters in element content as
/// character references.
fn escape_content(mathml: &str) -> String {
    let mut escaped = String::with_capacity(mathml.len());
    let mut in_tag = false;
    for character in mathml.chars() {
        match character {
            '<' => in_tag = true,
            '>' => in_tag = false,
            '\'' if !in_tag => {
                escaped.push_str("&#39;");
                continue;
            }
            '"' if !in_tag => {
                escaped.push_str("&quot;");
                continue;
            }
            character if !in_tag && is_invisible_math_character(character) => {
                escaped.push_str("&#");
                escaped.push_str(&(character as u32).to_string());
                escaped.push(';');
                continue;
            }
            _ => {}
        }
        escaped.push(character);
    }
    escaped
}

fn is_invisible_math_character(character: char) -> bool {
    character.is_control() && !character.is_ascii()
        || matches!(
            character as u32,
            0x00AD
                | 0x0600..=0x0605
                | 0x061C
                | 0x06DD
                | 0x070F
                | 0x0890..=0x0891
                | 0x08E2
                | 0x180E
                | 0x200B..=0x200F
                | 0x202A..=0x202E
                | 0x2060..=0x2064
                | 0x2066..=0x206F
                | 0xFEFF
                | 0xFFF9..=0xFFFB
                | 0x110BD
                | 0x110CD
                | 0x13430..=0x1343F
                | 0x1BCA0..=0x1BCA3
                | 0x1D173..=0x1D17A
                | 0xE0001
                | 0xE0020..=0xE007F
        )
}

fn dollars(display: bool) -> (&'static str, &'static str) {
    if display { ("$$", "$$") } else { ("$", "$") }
}

fn span_class(display: bool) -> &'static str {
    if display {
        "math display"
    } else {
        "math inline"
    }
}

fn open_span(display: bool, out: &mut Markup) {
    out.open("span", &[("class".into(), span_class(display).into())]);
}

/// Math for a script to find. Unlike in other text, quotation marks are
/// character references.
fn script_span(source: &str, display: bool, (open, close): (&str, &str), out: &mut Markup) {
    open_span(display, out);
    out.text_with_quotes_escaped(&format!("{open}{source}{close}"));
    out.close("span");
}

fn tex_span(source: &str, display: bool, (open, close): (&str, &str), out: &mut Markup) {
    open_span(display, out);
    out.text(open);
    out.text(source);
    out.text(close);
    out.close("span");
}

#[cfg(test)]
mod tests {
    use super::escape_content;

    #[test]
    fn escapes_invisible_math_content_as_decimal_references() {
        assert_eq!(
            escape_content("<mi>\u{00AD}\u{200B}\u{2060}\u{2061}\u{2062}\u{FEFF}\u{0085}</mi>"),
            "<mi>&#173;&#8203;&#8288;&#8289;&#8290;&#65279;&#133;</mi>"
        );
    }

    #[test]
    fn leaves_visible_math_content_and_variation_selectors_unchanged() {
        let mathml = "<mi>\u{00A0}\u{FE0F}\u{0301}</mi>";
        assert_eq!(escape_content(mathml), mathml);
    }
}
