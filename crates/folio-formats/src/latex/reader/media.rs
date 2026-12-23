use super::{error, finish};
use folio_core::model::{Block, Inline, MediaReference, MediaStore};
use folio_core::resource::{ConversionContext, ResolvedResource};

/// Embed the local images that granted roots make available.
pub(super) fn resolve(
    blocks: &mut [Block],
    context: &mut ConversionContext,
    media: &mut MediaStore,
    references: &mut Vec<MediaReference>,
) -> Result<(), crate::registry::FormatError> {
    let mut failure = None;
    finish::walk(blocks, &mut |_| {}, &mut |inline| {
        if let Inline::Image(_, _, target) = inline
            && failure.is_none()
        {
            failure = embed(&target.url, context, media, references).err();
        }
    });
    failure.map_or(Ok(()), Err)
}

fn embed(
    url: &str,
    context: &mut ConversionContext,
    media: &mut MediaStore,
    references: &mut Vec<MediaReference>,
) -> Result<(), crate::registry::FormatError> {
    // Without access to the file, the image stays a reference.
    let Ok(ResolvedResource::Embedded { asset, .. }) = context.resolve(url) else {
        return Ok(());
    };
    let logical_path = asset
        .logical_paths
        .first()
        .cloned()
        .ok_or_else(|| error("resolved image has no logical media path"))?;
    let digest = asset.digest;
    media
        .insert(asset)
        .map_err(|diagnostic| error(diagnostic.to_string()))?;
    references.push(MediaReference {
        logical_path,
        digest,
    });
    Ok(())
}
