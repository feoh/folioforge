//! EPUB 2 output keeps HTML 4 attributes plus RDFa and XML attributes Pandoc preserves.

use super::walk::Rewrite;
use folio_core::model::{Attr, Block, Inline};

#[rustfmt::skip]
const EPUB2_ATTRIBUTES: &[&str] = &[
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
    "onsubmit", "onunload", "prefix", "profile", "prompt", "readonly", "rel", "rev", "rows",
    "rowspan",
    "rules", "scheme", "scope", "scrolling", "selected", "shape", "size", "span", "src", "standby",
    "start", "style", "summary", "tabindex", "target", "text", "title", "usemap", "valign",
    "value", "valuetype", "version", "vlink", "vocab", "vspace", "width", "xml:base",
    "xml:lang", "xml:space",
];

/// Attributes that direct the HTML writer and are not written themselves.
const DIRECTIVES: &[&str] = &["entry-spacing", "startFrom", "start-from", "wrapper"];

pub(super) struct Html4Attributes;

fn restrict(attr: &mut Attr) {
    attr.key_values.retain(|(name, _)| {
        EPUB2_ATTRIBUTES.binary_search(&name.as_str()).is_ok()
            || DIRECTIVES.contains(&name.as_str())
    });
}

fn drop_spacing(attr: &mut Attr) {
    attr.key_values.retain(|(name, _)| name != "entry-spacing");
}

/// Visit the attributes of a block and of the parts of a table.
pub(super) fn visit_block_attributes(block: &mut Block, visit: &mut dyn FnMut(&mut Attr)) {
    match block {
        Block::Header(_, attr, _)
        | Block::Div(attr, _)
        | Block::CodeBlock(attr, _)
        | Block::Figure(attr, ..) => visit(attr),
        Block::Table(table) => {
            visit(&mut table.attr);
            visit(&mut table.head.attr);
            visit(&mut table.foot.attr);
            let mut rows = table
                .head
                .rows
                .iter_mut()
                .chain(&mut table.foot.rows)
                .collect::<Vec<_>>();
            for body in &mut table.bodies {
                visit(&mut body.attr);
                rows.extend(&mut body.intermediate_head);
                rows.extend(&mut body.body_rows);
            }
            for row in rows {
                visit(&mut row.attr);
                for cell in &mut row.cells {
                    visit(&mut cell.attr);
                }
            }
        }
        _ => {}
    }
}

pub(super) fn visit_inline_attributes(inline: &mut Inline, visit: &mut dyn FnMut(&mut Attr)) {
    if let Inline::Code(attr, _)
    | Inline::Link(attr, _, _)
    | Inline::Image(attr, _, _)
    | Inline::Span(attr, _) = inline
    {
        visit(attr);
    }
}

impl Rewrite for Html4Attributes {
    fn block(&mut self, block: &mut Block) {
        if let Block::Header(_, attr, _) = block {
            // The contents show this number, the heading does not.
            let number = attr.key_values.iter().find(|(name, _)| name == "number");
            let number = number.cloned();
            restrict(attr);
            attr.key_values.extend(number);
            drop_spacing(attr);
            return;
        }
        visit_block_attributes(block, &mut restrict);
        // Only a list of references has a use for its spacing.
        if !matches!(block, Block::Div(..)) {
            visit_block_attributes(block, &mut drop_spacing);
        }
    }

    fn inline(&mut self, inline: &mut Inline) {
        visit_inline_attributes(inline, &mut restrict);
        visit_inline_attributes(inline, &mut drop_spacing);
    }
}

#[cfg(test)]
mod tests {
    use super::EPUB2_ATTRIBUTES;

    #[test]
    fn attribute_names_are_sorted() {
        assert!(EPUB2_ATTRIBUTES.is_sorted());
    }
}
