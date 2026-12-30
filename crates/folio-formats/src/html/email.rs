//! Mail links that address harvesters cannot read.

use super::attributes::{attributes, borrow_pairs, is_writable_name, push_identifier};
use super::markup::{Attributes, Markup, escape_attribute};
use super::render::Renderer;
use super::tags::decode_text;
use crate::registry::EmailObfuscation;
use crate::writer::WrapMode;
use folio_core::model::{Attr, Inline};

impl Renderer<'_> {
    /// Render a mail link in the requested disguise. Returns whether it is one.
    pub(super) fn obfuscated_link(
        &mut self,
        attr: &Attr,
        label: &[Inline],
        url: &str,
        out: &mut Markup,
    ) -> bool {
        let Some(address) = url.strip_prefix("mailto:").filter(|_| {
            // Pandoc has no use for scripts in books.
            self.options.email_obfuscation != EmailObfuscation::None
                && !self.needs_alternative_text()
        }) else {
            return false;
        };
        let mut content = Markup::default();
        self.in_link = true;
        self.inlines(label, &mut content);
        self.in_link = false;
        let content = content.render(WrapMode::None, 0);
        if self.options.email_obfuscation == EmailObfuscation::References {
            let mut attr = attr.clone();
            attr.classes.insert(0, "email".into());
            out.raw("<a");
            out.space();
            out.raw(&format!("href=\"{}\"", character_references(url)));
            for (name, value) in attributes(&attr, self.naming()) {
                out.space();
                out.raw(&format!("{name}=\"{}\"", escape_attribute(&value)));
            }
            out.raw(&format!(">{}</a>", disguised_text(&content)));
            return true;
        }
        let (user, host) = address.split_once('@').unwrap_or((address, ""));
        let spelled = format!("{user} at {}", host.replace('.', " dot "));
        let (link_text, alternative) = if content == address {
            ("e".to_owned(), character_references(&spelled))
        } else {
            let text = disguised_text(&content);
            (
                format!("'{}'", text.replace("</", "<\\/")),
                format!("{text}{}", character_references(&format!(" ({spelled})"))),
            )
        };
        let mut classes = String::new();
        for class in &attr.classes {
            classes.push(' ');
            classes.push_str(&escape_attribute(class));
        }
        let mut others = Attributes::new();
        push_identifier(&mut others, self.naming(), &attr.identifier);
        // The script gets these as they are, also those with the same name.
        let pairs = borrow_pairs(attr).filter(|(name, _)| is_writable_name(name));
        others.extend(pairs.map(|(name, value)| (name.to_owned(), value.to_owned())));
        let others = others
            .iter()
            .map(|(name, value)| format!(" {name}=\"{}\"", escape_attribute(value)))
            .collect::<String>();
        out.raw("<script");
        out.space();
        out.raw("type=\"text/javascript\">");
        out.verbatim(&format!(
            "\n<!--\nh='{}';a='&#64;';n='{}';e=n+a+h;\n\
             document.write('<a h'+'ref'+'=\"ma'+'ilto'+':'+e+'\" clas'+'s=\"em' + 'ail{classes}\"{others}>'+{link_text}+'<\\/'+'a'+'>');\n\
             // -->\n",
            character_references(host),
            character_references(user),
        ));
        out.raw(&format!("</script><noscript>{alternative}</noscript>"));
        true
    }
}

fn character_references(text: &str) -> String {
    text.chars()
        .map(|character| {
            let code = u32::from(character);
            if code % 2 == 0 {
                format!("&#{code};")
            } else {
                format!("&#x{code:x};")
            }
        })
        .collect()
}

/// Rewrite the text of markup, leaving the tags alone.
fn disguised_text(markup: &str) -> String {
    let mut output = String::new();
    let mut rest = markup;
    while !rest.is_empty() {
        let tag = rest.find('<').unwrap_or(rest.len());
        output.push_str(&character_references(&decode_text(&rest[..tag])));
        rest = &rest[tag..];
        let end = rest.find('>').map_or(rest.len(), |end| end + 1);
        output.push_str(&rest[..end]);
        rest = &rest[end..];
    }
    output
}

#[cfg(test)]
mod tests {
    use super::{character_references, disguised_text};

    #[test]
    fn text_is_disguised_and_tags_are_not() {
        assert_eq!(character_references("ab"), "&#x61;&#98;");
        assert_eq!(
            disguised_text("<em title=\"a&gt;\">b</em>&amp;"),
            "<em title=\"a&gt;\">&#98;</em>&#38;"
        );
    }
}
