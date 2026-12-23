//! EPUB 2 pages only have the attributes that HTML 4 defines.

use super::walk::Rewrite;
use folio_core::model::{Attr, Block, Inline};

#[rustfmt::skip]
const HTML4_ATTRIBUTES: &[&str] = &[
    "abbr", "accept", "accept-charset", "accesskey", "action", "align", "alink", "alt", "archive",
    "axis", "background", "bgcolor", "border", "cellpadding", "cellspacing", "char", "charoff",
    "charset", "checked", "cite", "class", "classid", "clear", "code", "codebase", "codetype",
    "color", "cols", "colspan", "compact", "content", "coords", "data", "datetime", "declare",
    "defer", "dir", "disabled", "enctype", "face", "for", "frame", "frameborder", "headers",
    "height", "href", "hreflang", "hspace", "http-equiv", "id", "ismap", "label", "lang",
    "language", "link", "longdesc", "marginheight", "marginwidth", "maxlength", "media", "method",
    "multiple", "name", "nohref", "noresize", "noshade", "nowrap", "object", "onblur", "onchange",
    "onclick", "ondblclick", "onfocus", "onkeydown", "onkeypress", "onkeyup", "onload",
    "onmousedown", "onmousemove", "onmouseout", "onmouseover", "onmouseup", "onreset", "onselect",
    "onsubmit", "onunload", "profile", "prompt", "readonly", "rel", "rev", "rows", "rowspan",
    "rules", "scheme", "scope", "scrolling", "selected", "shape", "size", "span", "src", "standby",
    "start", "style", "summary", "tabindex", "target", "text", "title", "usemap", "valign",
    "value", "valuetype", "version", "vlink", "vspace", "width", "xml:lang",
];

/// Attributes that direct the HTML writer and are not written themselves.
const DIRECTIVES: &[&str] = &["startFrom", "start-from", "wrapper"];

pub(super) struct Html4Attributes;

fn restrict(attr: &mut Attr) {
    attr.key_values.retain(|(name, _)| {
        HTML4_ATTRIBUTES.binary_search(&name.as_str()).is_ok()
            || DIRECTIVES.contains(&name.as_str())
    });
}

impl Rewrite for Html4Attributes {
    fn block(&mut self, block: &mut Block) {
        match block {
            Block::Header(_, attr, _)
            | Block::Div(attr, _)
            | Block::CodeBlock(attr, _)
            | Block::Figure(attr, ..) => restrict(attr),
            Block::Table(table) => {
                restrict(&mut table.attr);
                restrict(&mut table.head.attr);
                restrict(&mut table.foot.attr);
                let mut rows = table
                    .head
                    .rows
                    .iter_mut()
                    .chain(&mut table.foot.rows)
                    .collect::<Vec<_>>();
                for body in &mut table.bodies {
                    restrict(&mut body.attr);
                    rows.extend(&mut body.intermediate_head);
                    rows.extend(&mut body.body_rows);
                }
                for row in rows {
                    restrict(&mut row.attr);
                    for cell in &mut row.cells {
                        restrict(&mut cell.attr);
                    }
                }
            }
            _ => {}
        }
    }

    fn inline(&mut self, inline: &mut Inline) {
        if let Inline::Code(attr, _)
        | Inline::Link(attr, _, _)
        | Inline::Image(attr, _, _)
        | Inline::Span(attr, _) = inline
        {
            restrict(attr);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::HTML4_ATTRIBUTES;

    #[test]
    fn attribute_names_are_sorted() {
        assert!(HTML4_ATTRIBUTES.is_sorted());
    }
}
