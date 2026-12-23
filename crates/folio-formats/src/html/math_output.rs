//! Math in the notation each `--math-method` asks for.

use super::markup::Markup;
use crate::registry::MathMethod;
use folio_core::model::MathType;

pub(super) fn render(source: &str, kind: MathType, method: &MathMethod, out: &mut Markup) {
    let display = kind == MathType::DisplayMath;
    match method {
        MathMethod::Plain => match crate::math::tex_to_plain_html(source) {
            Ok(rendered) => {
                open_span(display, out);
                out.raw(&rendered);
                out.close("span");
            }
            Err(_) => tex_span(source, display, dollars(display), out),
        },
        MathMethod::MathML => match crate::math::tex_to_mathml(source, kind) {
            Ok(mathml) => out.raw(&mathml),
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
        MathMethod::Katex { .. } => tex_span(source, display, ("", ""), out),
        MathMethod::MathJax { .. } => {
            let delimiters = if display {
                ("\\[", "\\]")
            } else {
                ("\\(", "\\)")
            };
            tex_span(source, display, delimiters, out);
        }
        MathMethod::GladTeX { .. } => {
            let environment = if display { "displaymath" } else { "math" };
            out.open("eq", &[("env".into(), environment.into())]);
            out.text(source);
            out.close("eq");
        }
    }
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

fn tex_span(source: &str, display: bool, (open, close): (&str, &str), out: &mut Markup) {
    open_span(display, out);
    out.text(open);
    out.text(source);
    out.text(close);
    out.close("span");
}
