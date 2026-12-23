use crate::layout::blocks::{children_mut, edit_inline_lists};
use folio_core::model::{Block, Inline, Target};

/// Visit the target of every image, however deeply it is nested.
pub(super) fn for_each_image<E>(
    blocks: &mut [Block],
    visit: &mut dyn FnMut(&mut Target) -> Result<(), E>,
) -> Result<(), E> {
    let mut result = Ok(());
    edit_inline_lists(blocks, &mut |inlines| {
        if result.is_ok() {
            result = visit_inlines(inlines, visit);
        }
    });
    result
}

fn visit_inlines<E>(
    inlines: &mut [Inline],
    visit: &mut dyn FnMut(&mut Target) -> Result<(), E>,
) -> Result<(), E> {
    for inline in inlines {
        if let Inline::Image(_, _, target) = inline {
            visit(target)?;
        }
        if let Inline::Note(blocks) = inline {
            for_each_image(blocks, visit)?;
        } else if let Some(children) = children_mut(inline) {
            visit_inlines(children, visit)?;
        }
    }
    Ok(())
}
