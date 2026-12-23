//! Formatted text segments to inline content.
use super::{Content, Properties, Segment};
use folio_core::model::{Attr, Inline, Target};
use std::rc::Rc;

type Wrap = fn(Vec<Inline>) -> Inline;

pub(super) fn format_segments(segments: Vec<Segment>) -> Vec<Inline> {
    let mut output = Vec::new();
    for segment in segments {
        for inline in format_segment(segment) {
            append(&mut output, inline);
        }
    }
    output
}

/// Join an inline to the one before it. Only the outermost layer joins, so the
/// contents of two joined wrappers stay side by side.
fn append(output: &mut Vec<Inline>, inline: Inline) {
    let Some(last) = output.last_mut() else {
        output.push(inline);
        return;
    };
    match (last, inline) {
        (Inline::Space, Inline::Space)
        | (Inline::SoftBreak | Inline::LineBreak, Inline::Space | Inline::SoftBreak) => {}
        (last @ Inline::Space, inline @ (Inline::SoftBreak | Inline::LineBreak))
        | (last @ Inline::SoftBreak, inline @ Inline::LineBreak) => *last = inline,
        (Inline::Str(left), Inline::Str(right)) => left.push_str(&right),
        (Inline::Emph(left), Inline::Emph(right))
        | (Inline::Strong(left), Inline::Strong(right))
        | (Inline::Subscript(left), Inline::Subscript(right))
        | (Inline::Superscript(left), Inline::Superscript(right))
        | (Inline::Strikeout(left), Inline::Strikeout(right))
        | (Inline::Underline(left), Inline::Underline(right)) => left.extend(right),
        (_, inline) => output.push(inline),
    }
}

fn format_segment(segment: Segment) -> Vec<Inline> {
    let Segment {
        properties,
        content,
    } = segment;
    let base = match content {
        Content::Text(text) if &*text == "\n" => return vec![Inline::LineBreak],
        _ if properties.hidden => return Vec::new(),
        Content::Note(blocks, _) => {
            return vec![Inline::Note(Rc::unwrap_or_clone(blocks))];
        }
        content if properties.monospace => {
            let text = apply_capitals(&properties, content.text());
            vec![Inline::Code(Attr::empty(), text)]
        }
        Content::Image(image) => {
            let (attributes, target) = Rc::unwrap_or_clone(image);
            vec![Inline::Image(
                attributes,
                vec![Inline::Str(apply_capitals(&properties, "image"))],
                target,
            )]
        }
        Content::Text(text) => words(&apply_capitals(&properties, &text)),
    };
    let mut inlines = base;
    if let Some(anchor) = &properties.anchor {
        let attributes = Attr {
            identifier: anchor.to_string(),
            ..Attr::empty()
        };
        inlines = vec![Inline::Span(attributes, inlines)];
    }
    if let Some(link) = &properties.link {
        let target = Target {
            url: link.to_string(),
            title: String::new(),
        };
        inlines = vec![Inline::Link(Attr::empty(), inlines, target)];
    }
    for (applies, wrap) in [
        (properties.underline, Inline::Underline as Wrap),
        (properties.small_caps, Inline::SmallCaps),
        (properties.superscript, Inline::Superscript),
        (properties.subscript, Inline::Subscript),
        (properties.strikeout, Inline::Strikeout),
        (properties.italic, Inline::Emph),
        (properties.bold, Inline::Strong),
    ] {
        if applies {
            inlines = vec![wrap(inlines)];
        }
    }
    inlines
}

fn apply_capitals(properties: &Properties, text: &str) -> String {
    if properties.capitals {
        text.to_uppercase()
    } else {
        text.to_owned()
    }
}

fn words(text: &str) -> Vec<Inline> {
    let is_break = |character: char| matches!(character, ' ' | '\t' | '\n' | '\r');
    let mut output = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let blank = is_break(first);
        let end = rest
            .find(|character| is_break(character) != blank)
            .unwrap_or(rest.len());
        let (run, tail) = rest.split_at(end);
        output.push(if !blank {
            Inline::Str(run.to_owned())
        } else if run.contains(['\n', '\r']) {
            Inline::SoftBreak
        } else {
            Inline::Space
        });
        rest = tail;
    }
    output
}

fn is_blank(inline: &Inline) -> bool {
    matches!(inline, Inline::Space | Inline::SoftBreak)
}

pub(super) fn trim_spaces(mut inlines: Vec<Inline>) -> Vec<Inline> {
    while inlines.last().is_some_and(is_blank) {
        inlines.pop();
    }
    let leading = inlines.iter().take_while(|inline| is_blank(inline)).count();
    inlines.drain(..leading);
    inlines
}

/// Trim a paragraph, which also loses one line break from its end.
pub(super) fn ends_paragraph(inlines: Vec<Inline>) -> Vec<Inline> {
    let mut inlines = trim_spaces(inlines);
    if matches!(inlines.last(), Some(Inline::LineBreak)) {
        inlines.pop();
    }
    inlines
}

/// Bold and italics that cover a whole heading come from its style.
pub(super) fn without_common_emphasis(mut segments: Vec<Segment>) -> Vec<Segment> {
    let bold = segments.iter().all(|segment| segment.properties.bold);
    let italic = segments.iter().all(|segment| segment.properties.italic);
    for segment in &mut segments {
        segment.properties.bold &= !bold;
        segment.properties.italic &= !italic;
    }
    segments
}
