//! Indented XML for the package files.

use crate::html::markup::escape_attribute;
use crate::xml_tree::{self, Content};
use folio_core::model::ValidationLimits;

pub(super) enum Node {
    Element {
        name: String,
        attributes: Vec<(String, String)>,
        children: Vec<Node>,
    },
    Text(String),
}

pub(super) fn element(
    name: &'static str,
    attributes: &[(&'static str, &str)],
    children: Vec<Node>,
) -> Node {
    Node::Element {
        name: name.to_owned(),
        attributes: attributes
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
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

/// Read inline markup back. Markup that is not XML gives nothing.
pub(super) fn parse(markup: &str) -> Vec<Node> {
    fn convert(content: Content, namespace: &str) -> Node {
        let element = match content {
            Content::Text(text) => return Node::Text(text),
            Content::Element(element) => element,
        };
        let name = element.qualified_name();
        let mut attributes = element.attributes;
        if element.prefix.is_empty() && *element.namespace != *namespace {
            attributes.push(("xmlns".into(), element.namespace.to_string()));
        }
        Node::Element {
            name,
            attributes,
            children: element
                .children
                .into_iter()
                .map(|child| convert(child, &element.namespace))
                .collect(),
        }
    }
    xml_tree::parse(markup, ValidationLimits::default())
        .unwrap_or_default()
        .into_iter()
        .map(|content| convert(content, ""))
        .collect()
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
                output.push_str(&escape_attribute(text));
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
            output.push_str(&format!(" {name}=\"{}\"", escape_attribute(value)));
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
