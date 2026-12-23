//! Complex fields: instruction text and the result it stands for.
use super::{
    Converter,
    inlines::{Wrapper, combine, settle, stack},
};
use folio_core::model::{Attr, Inline, Target};

/// A field between its begin and end marks.
#[derive(Debug, Default)]
pub(super) struct FieldFrame {
    instruction: String,
    /// The separator was seen, so text is the field's result.
    in_result: bool,
    link: Option<Target>,
    content: Vec<Inline>,
}

fn next_argument(rest: &mut &str) -> Option<String> {
    let trimmed = rest.trim_start();
    if trimmed.is_empty() {
        *rest = "";
        return None;
    }
    if let Some(quoted) = trimmed.strip_prefix('"') {
        let (value, after) = quoted.split_once('"').unwrap_or((quoted, ""));
        *rest = after;
        return Some(value.to_owned());
    }
    let end = trimmed.find(char::is_whitespace).unwrap_or(trimmed.len());
    *rest = &trimmed[end..];
    Some(trimmed[..end].to_owned())
}

/// The link a field instruction stands for, if it is one.
pub(super) fn field_link(instruction: &str) -> Option<Target> {
    let mut rest = instruction;
    let kind = next_argument(&mut rest)?;
    let mut url = String::new();
    match kind.as_str() {
        "HYPERLINK" => {
            let mut anchor = None;
            while let Some(argument) = next_argument(&mut rest) {
                match argument.as_str() {
                    "\\l" => anchor = next_argument(&mut rest),
                    "\\o" | "\\t" => {
                        next_argument(&mut rest);
                    }
                    switch if switch.starts_with('\\') => {}
                    _ if url.is_empty() => url = argument,
                    _ => {}
                }
            }
            if let Some(anchor) = anchor {
                url.push('#');
                url.push_str(&anchor);
            }
        }
        "PAGEREF" | "REF" => {
            let bookmark = next_argument(&mut rest)?;
            let mut is_link = false;
            while let Some(argument) = next_argument(&mut rest) {
                is_link |= argument == "\\h";
            }
            if !is_link {
                return None;
            }
            url = format!("#{bookmark}");
        }
        _ => return None,
    }
    Some(Target {
        url,
        title: String::new(),
    })
}

impl Converter<'_> {
    /// Add content where the innermost open field sends it.
    pub(super) fn emit(&mut self, output: &mut Vec<Inline>, content: Vec<Inline>) {
        match self.fields.last_mut() {
            Some(field) if !field.in_result => {}
            Some(field) if field.link.is_some() => combine(&mut field.content, content),
            _ => combine(output, content),
        }
    }

    pub(super) fn field_mark(&mut self, kind: Option<&str>, output: &mut Vec<Inline>) {
        match kind {
            Some("begin") => self.fields.push(FieldFrame::default()),
            Some("separate") => {
                if let Some(field) = self.fields.last_mut() {
                    field.in_result = true;
                    field.link = field_link(&field.instruction);
                }
            }
            Some("end") => {
                if let Some(mut field) = self.fields.pop()
                    && let Some(target) = field.link
                {
                    settle(&mut field.content);
                    let link = stack(vec![Wrapper::Link(Attr::empty(), target)], field.content);
                    combine(output, link);
                }
            }
            _ => {}
        }
    }

    pub(super) fn field_instruction(&mut self, text: &str) {
        if let Some(field) = self.fields.last_mut()
            && !field.in_result
        {
            field.instruction.push_str(text);
        }
    }

    /// End the paragraph's share of the links that stay open after it.
    pub(super) fn flush_fields(&mut self, output: &mut Vec<Inline>) {
        for field in &mut self.fields {
            if let Some(target) = &field.link {
                let mut content = std::mem::take(&mut field.content);
                settle(&mut content);
                let link = stack(vec![Wrapper::Link(Attr::empty(), target.clone())], content);
                combine(output, link);
            }
        }
    }
}
