//! Indented XML for the package files.

use crate::html::markup::escape_text;

pub(super) enum Node {
    Element {
        name: &'static str,
        attributes: Vec<(&'static str, String)>,
        children: Vec<Node>,
    },
    Text(String),
    /// Finished markup.
    Markup(String),
}

pub(super) fn element(
    name: &'static str,
    attributes: &[(&'static str, &str)],
    children: Vec<Node>,
) -> Node {
    Node::Element {
        name,
        attributes: attributes
            .iter()
            .map(|(name, value)| (*name, (*value).to_owned()))
            .collect(),
        children,
    }
}

pub(super) fn text_element(
    name: &'static str,
    attributes: &[(&'static str, &str)],
    text: &str,
) -> Node {
    element(name, attributes, vec![Node::Text(text.to_owned())])
}

impl Node {
    /// A complete document.
    pub(super) fn document(&self) -> String {
        let mut output = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        self.write(Some(0), &mut output);
        output.push('\n');
        output
    }

    /// The node without any white space added to it.
    pub(super) fn compact(&self) -> String {
        let mut output = String::new();
        self.write(None, &mut output);
        output
    }

    fn write(&self, depth: Option<usize>, output: &mut String) {
        let (name, attributes, children) = match self {
            Self::Text(text) => {
                output.push_str(&escape_text(text));
                return;
            }
            Self::Markup(markup) => {
                output.push_str(markup);
                return;
            }
            Self::Element {
                name,
                attributes,
                children,
            } => (name, attributes, children),
        };
        output.push('<');
        output.push_str(name);
        for (name, value) in attributes {
            output.push_str(&format!(
                " {name}=\"{}\"",
                escape_text(value).replace('"', "&quot;")
            ));
        }
        if children.is_empty() {
            output.push_str(" />");
            return;
        }
        output.push('>');
        let indented = depth.filter(|_| {
            children
                .iter()
                .all(|child| matches!(child, Self::Element { .. }))
        });
        for child in children {
            if let Some(depth) = indented {
                output.push('\n');
                output.push_str(&"  ".repeat(depth + 1));
            }
            child.write(indented.map(|depth| depth + 1), output);
        }
        if let Some(depth) = indented {
            output.push('\n');
            output.push_str(&"  ".repeat(depth));
        }
        output.push_str("</");
        output.push_str(name);
        output.push('>');
    }
}
