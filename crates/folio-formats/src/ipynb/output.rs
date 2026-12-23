//! `--ipynb-output`: which representations of a cell output are kept.
use crate::registry::IpynbOutput;
use folio_core::model::{Block, Inline};

pub(super) fn select(blocks: &mut [Block], mode: IpynbOutput, target: &str) {
    if mode == IpynbOutput::All {
        return;
    }
    for block in blocks {
        let Block::Div(attr, children) = block else {
            continue;
        };
        if attr.classes.first().is_none_or(|class| class != "output") {
            select(children, mode, target);
        } else if mode == IpynbOutput::None {
            children.clear();
        } else if target != "ipynb" {
            keep_best(children, target_family(target));
        }
    }
}

fn keep_best(children: &mut Vec<Block>, family: &str) {
    let Some(best) = (0..children.len()).min_by_key(|index| rank(&children[*index], family)) else {
        return;
    };
    let mut best = children.swap_remove(best);
    if let Block::CodeBlock(_, code) = &mut best {
        *code = without_ansi_escapes(code);
    }
    children.clear();
    children.push(best);
}

fn target_family(target: &str) -> &str {
    match target {
        "html" | "html4" | "html5" | "s5" | "slidy" | "slideous" | "dzslides" | "revealjs"
        | "epub" | "epub2" | "epub3" | "chunkedhtml" => "html",
        "latex" | "beamer" | "pdf" => "latex",
        _ => target,
    }
}

/// Smaller is better; ties keep the order of the MIME bundle.
fn rank(block: &Block, family: &str) -> u8 {
    match block {
        Block::RawBlock(format, _) if format == family => 0,
        Block::RawBlock(format, _)
            if family == "markdown" && matches!(format.as_str(), "html" | "latex") =>
        {
            2
        }
        Block::RawBlock(..) => 3,
        Block::Para(content) if matches!(content.as_slice(), [Inline::Image(..)]) => 1,
        _ => 2,
    }
}

/// Drop everything from `ESC [` to the next `m`.
fn without_ansi_escapes(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("\x1b[") {
        output.push_str(&rest[..start]);
        rest = rest[start..]
            .split_once('m')
            .map_or("", |(_, remainder)| remainder);
    }
    output.push_str(rest);
    output
}
