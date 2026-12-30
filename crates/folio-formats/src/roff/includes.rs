//! The files that a manual page names with `.so`.

use crate::repetition;
use folio_core::model::{ContentDigest, DiagnosticCode, MediaAsset};
use folio_core::resource::{ConversionContext, ResolvedResource};
use std::{collections::HashMap, path::Path, rc::Rc};

const MAX_INCLUDE_DEPTH: usize = 16;
const MAX_INCLUDED_BYTES: usize = 16 * 1024 * 1024;
/// How many characters may be moved to make room for included text.
const MAX_MOVED: usize = 1 << 31;

/// Reads files through the grants and quotas of the conversion.
pub(super) struct Includes<'c> {
    context: &'c mut ConversionContext,
    /// What each target named so far led to, so that a file is opened once
    /// however often a page names it. `None` stands for one without a file.
    known: HashMap<String, Option<Rc<MediaAsset>>>,
    remaining_bytes: usize,
    remaining_moves: usize,
}

/// The files whose text is being read, outermost first, each with the number of
/// characters after the end of its text. The same text would include the same
/// files again, as paths do not depend on the file that names them.
#[derive(Clone, Default)]
pub(super) struct OpenFiles(Vec<(ContentDigest, usize)>);

impl OpenFiles {
    /// The files around a part of the text that is read by itself.
    pub(super) fn around_part(&self) -> Self {
        Self(self.0.iter().map(|(digest, _)| (*digest, 0)).collect())
    }

    /// Forget the files that end before `at` in a text of `length` characters.
    pub(super) fn close_before(&mut self, at: usize, length: usize) {
        while self.0.last().is_some_and(|(_, after)| length - after <= at) {
            self.0.pop();
        }
    }
}

impl<'c> Includes<'c> {
    pub(super) fn new(context: &'c mut ConversionContext) -> Self {
        Self {
            context,
            known: HashMap::new(),
            remaining_bytes: MAX_INCLUDED_BYTES,
            remaining_moves: MAX_MOVED,
        }
    }

    /// The file that a target names, if it can be read.
    fn find(&mut self, target: &str) -> Result<Option<Rc<MediaAsset>>, String> {
        if let Some(known) = self.known.get(target) {
            self.context
                .check_time()
                .map_err(|error| error.to_string())?;
            return Ok(known.clone());
        }
        let found = match self.context.resolve(target) {
            Ok(ResolvedResource::Embedded { asset, .. }) => Some(Rc::new(asset)),
            Ok(ResolvedResource::Remote(_)) => None,
            Err(error) if error.code.is_limit() || error.code == DiagnosticCode::ResourceCycle => {
                return Err(error.to_string());
            }
            Err(_) => None,
        };
        self.known.insert(target.to_owned(), found.clone());
        Ok(found)
    }

    /// Put the text of a file at `at`. Returns whether it can be read; loops
    /// and exceeded limits are failures with a message.
    pub(super) fn insert(
        &mut self,
        target: &str,
        chars: &mut Vec<char>,
        request: usize,
        at: usize,
        open: &mut OpenFiles,
    ) -> Result<bool, String> {
        let Some(asset) = self.find(target)? else {
            return Ok(false);
        };
        let Ok(text) = std::str::from_utf8(&asset.bytes) else {
            return Ok(false);
        };
        open.close_before(request, chars.len());
        let open = &mut open.0;
        if open.iter().any(|(digest, _)| *digest == asset.digest) {
            return Err(format!("the file {target:?} includes itself"));
        }
        if open.len() > MAX_INCLUDE_DEPTH {
            return Err("includes are nested too deeply".into());
        }
        let after = chars.len() - at;
        let remaining = self.remaining_bytes.checked_sub(text.len());
        let moves = self.remaining_moves.checked_sub(after);
        let (Some(remaining), Some(moves)) = (remaining, moves) else {
            return Err("included files exceed the limit of the reader".into());
        };
        (self.remaining_bytes, self.remaining_moves) = (remaining, moves);
        let path = asset.logical_paths.first().map_or(target, String::as_str);
        if !repetition::may_include(Path::new(path), text) {
            return Err(format!("the file {target:?} is included too many times"));
        }
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        chars.splice(at..at, text.chars().filter(|character| *character != '\r'));
        open.push((asset.digest, after));
        Ok(true)
    }
}
