//! `--extract-media`: images of a document as files of their own.

use folio_core::model::{DiagnosticCode, Document, Inline, MediaAsset, MediaReference};
use folio_core::resource::ResolvedResource;
use folio_formats::ConversionContext;
use folio_formats::walk::{self, Part};
use sha1::{Digest, Sha1};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Extracted files, which only take their places when they are kept. A failed
/// conversion leaves what was there before as it was.
#[derive(Default)]
pub(crate) struct Extracted {
    /// The addresses of the files, or the archive.
    pub addresses: Vec<String>,
    /// Each file under a temporary name, and where it goes.
    files: Vec<(PathBuf, PathBuf)>,
    directories: Vec<PathBuf>,
}

impl Extracted {
    pub(crate) fn keep(mut self) -> io::Result<()> {
        while let Some((temporary, path)) = self.files.pop() {
            if let Err(error) = fs::rename(&temporary, &path) {
                self.files.push((temporary, path));
                return Err(error);
            }
        }
        self.directories.clear();
        Ok(())
    }

    /// Create a directory and its missing parents.
    fn create_directory(&mut self, path: &Path) -> io::Result<()> {
        if path.as_os_str().is_empty() || path.is_dir() {
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            self.create_directory(parent)?;
        }
        fs::create_dir(path)?;
        self.directories.push(path.to_owned());
        Ok(())
    }

    /// Write `name` below `root`. Links that lead out of `root` are not followed.
    fn write(&mut self, root: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
        let path = root.join(name);
        let parent = path.parent().unwrap_or(root);
        let mut existing = parent;
        while !existing.exists() && existing != root {
            existing = existing.parent().unwrap_or(root);
        }
        let leaves_root = existing.exists()
            && !fs::canonicalize(existing)?.starts_with(fs::canonicalize(root)?)
            || fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_symlink());
        if leaves_root {
            return Err(io::Error::other("the path leads through a symbolic link"));
        }
        self.create_directory(parent)?;
        self.stage(path, bytes)
    }

    /// Write a file beside `path`, whose place it takes later.
    fn stage(&mut self, path: PathBuf, bytes: &[u8]) -> io::Result<()> {
        let not_regular = || io::Error::other(format!("{} is not a regular file", path.display()));
        // Reject an existing pipe before the write-open. std has no portable
        // nonblocking/no-follow open: this check assumes a stable directory.
        let permissions = match fs::symlink_metadata(&path) {
            Ok(metadata) if !metadata.is_file() => return Err(not_regular()),
            Ok(_) => {
                // A file that may not be written may not be replaced either.
                let file = OpenOptions::new().write(true).open(&path)?;
                let metadata = file.metadata()?;
                if !metadata.is_file() {
                    return Err(not_regular());
                }
                Some(metadata.permissions())
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        let parent = path.parent().unwrap_or(Path::new(""));
        let temporary = parent.join(format!(
            ".folioforge.{}.{}.tmp",
            std::process::id(),
            self.files.len()
        ));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        self.files.push((temporary, path));
        file.write_all(bytes)?;
        if let Some(permissions) = permissions {
            file.set_permissions(permissions)?;
        }
        Ok(())
    }
}

impl Drop for Extracted {
    fn drop(&mut self) {
        for (temporary, _) in &self.files {
            let _ = fs::remove_file(temporary);
        }
        for directory in self.directories.iter().rev() {
            let _ = fs::remove_dir(directory);
        }
    }
}

/// Write the images of `document` below `target`, or into it if it is a ZIP
/// archive, and point the document at the extracted files. Media that only
/// `from_package` documents have is extracted even if no image shows it.
pub(crate) fn extract(
    document: &mut Document,
    context: &mut ConversionContext,
    target: &Path,
    from_package: bool,
) -> Result<Extracted, String> {
    // Only a name in this case is an archive.
    let is_archive = target.as_os_str().as_encoded_bytes().ends_with(b".zip");
    let directory = if is_archive {
        ".".to_owned()
    } else {
        target.to_string_lossy().replace('\\', "/")
    };
    let address = |name: &str| {
        if directory.is_empty() {
            name.to_owned()
        } else {
            format!("{}/{name}", directory.trim_end_matches('/'))
        }
    };
    let mut names: BTreeMap<String, (String, MediaAsset)> = document
        .media_references
        .iter()
        .filter_map(|reference| {
            let asset = document.media.get(&reference.digest)?.clone();
            let name = file_name(&reference.logical_path, &asset);
            Some((reference.logical_path.clone(), (name, asset)))
        })
        .collect();
    let mut extracted = BTreeMap::new();
    let mut failure = None;
    walk::document(document, &mut |part| {
        let Part::Inline(inline) = part else { return };
        let Inline::Image(attributes, description, image) = inline else {
            return;
        };
        if !names.contains_key(&image.url) {
            match context.resolve(&image.url) {
                Ok(ResolvedResource::Embedded { asset, .. }) => {
                    let name = file_name(&image.url, &asset);
                    names.insert(image.url.clone(), (name, asset));
                }
                Err(error) if error.code.is_limit() => {
                    failure.get_or_insert(error.to_string());
                    return;
                }
                Ok(ResolvedResource::Remote(_)) | Err(_) => {}
            }
        }
        let Some((name, asset)) = names.get(&image.url) else {
            context.warn(
                DiagnosticCode::ResourceNotFound,
                format!(
                    "Could not fetch resource {}: replacing image with description",
                    image.url
                ),
                None,
            );
            let mut attributes = attributes.clone();
            attributes
                .classes
                .splice(..0, ["image".into(), "placeholder".into()]);
            attributes.key_values.splice(
                ..0,
                [
                    ("original-image-src".into(), image.url.clone()),
                    ("original-image-title".into(), image.title.clone()),
                ],
            );
            *inline = Inline::Span(attributes, std::mem::take(description));
            return;
        };
        image.url = address(name);
        extracted.insert(name.clone(), (image.url.clone(), asset.clone()));
    });
    if let Some(failure) = failure {
        return Err(failure);
    }
    // Pandoc writes the files in the order of their addresses in the document.
    let written_names: Vec<String> = names.values().map(|(name, _)| name.clone()).collect();
    for (name, asset) in names.into_values().filter(|_| from_package) {
        let url = address(&name);
        extracted.entry(name).or_insert((url, asset));
    }
    for (name, (url, asset)) in &extracted {
        let mut asset = asset.clone();
        let digest = asset.digest;
        asset.logical_paths.extend([url.clone(), name.clone()]);
        // Pages that take their media along have it under this name as well.
        if !document
            .media_references
            .iter()
            .any(|reference| reference.logical_path == *name)
        {
            document.media_references.push(MediaReference {
                logical_path: name.clone(),
                digest,
            });
        }
        document
            .media
            .insert(asset)
            .map_err(|error| error.to_string())?;
        if url != name {
            document.media_references.push(MediaReference {
                logical_path: url.clone(),
                digest,
            });
        }
    }
    let mut written = Extracted::default();
    let unwritable =
        |error: io::Error| format!("cannot extract media to {}: {error}", target.display());
    if is_archive {
        // Without media, Pandoc writes no archive.
        if extracted.is_empty() {
            return Ok(written);
        }
        let archive = archive(&extracted).map_err(unwritable)?;
        let name = target.to_string_lossy().into_owned();
        let target = fs::canonicalize(target).unwrap_or_else(|_| target.to_owned());
        written.stage(target, &archive).map_err(unwritable)?;
        written.addresses.push(name);
        return Ok(written);
    }
    if !extracted.is_empty() {
        written.create_directory(target).map_err(unwritable)?;
    }
    for name in written_names {
        let Some((url, asset)) = extracted.remove(&name) else {
            continue;
        };
        if directory.is_empty() && fs::symlink_metadata(&name).is_ok() {
            // The working directory holds the files of the user.
            let is_same = fs::metadata(&name)
                .is_ok_and(|file| file.is_file() && file.len() == asset.bytes.len() as u64)
                && fs::read(&name).is_ok_and(|bytes| bytes[..] == asset.bytes[..]);
            if !is_same {
                return Err(format!(
                    "cannot extract media to the working directory: {name} is there with other content"
                ));
            }
            written.addresses.push(url);
            continue;
        }
        let root = if directory.is_empty() {
            Path::new(".")
        } else {
            target
        };
        written
            .write(root, &name, &asset.bytes)
            .map_err(unwritable)?;
        written.addresses.push(url);
    }
    Ok(written)
}

fn archive(files: &BTreeMap<String, (String, MediaAsset)>) -> io::Result<Vec<u8>> {
    let mut archive = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, (_, asset)) in files {
        archive.start_file(name.as_str(), options)?;
        archive.write_all(&asset.bytes)?;
    }
    Ok(archive.finish()?.into_inner())
}

/// Where a file goes: at its own path if that stays inside the directory,
/// else at a name made from its content.
fn file_name(url: &str, asset: &MediaAsset) -> String {
    relative_path(url).unwrap_or_else(|| {
        let digest = Sha1::digest(&asset.bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let extension = asset
            .media_type
            .as_deref()
            .and_then(folio_core::media_types::extension);
        extension.map_or(digest.clone(), |extension| format!("{digest}.{extension}"))
    })
}

/// `url` as a plain relative path, if it is one that stays where it starts.
fn relative_path(url: &str) -> Option<String> {
    let url = url.replace('\\', "/");
    if url.starts_with('/') || url.contains(['%', ':', '\0', '?', '#']) {
        return None;
    }
    let mut parts = Vec::new();
    for part in url.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    let path = parts.join("/");
    folio_core::resource::validate_media_name(&path)
        .is_ok()
        .then_some(path)
}

#[cfg(test)]
mod tests {
    use super::{Extracted, relative_path};
    use std::fs;
    use std::path::PathBuf;

    fn directory(label: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("folioforge-media-{}-{label}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn only_paths_that_stay_inside_are_kept() {
        assert_eq!(relative_path("./a//b/../c.png").as_deref(), Some("a/c.png"));
        for url in ["../a.png", "a/../../b", "/a.png", "a%20b.png", "c:/a", ""] {
            assert_eq!(relative_path(url), None, "{url}");
        }
    }

    #[test]
    fn unkept_files_are_removed_and_kept_ones_stay() {
        let root = directory("removal");
        let target = root.join("x/y");
        let mut extracted = Extracted::default();
        extracted.create_directory(&target).unwrap();
        extracted.write(&target, "z/a.png", b"a").unwrap();
        drop(extracted);
        assert!(!root.join("x").exists());
        let mut extracted = Extracted::default();
        extracted.create_directory(&target).unwrap();
        extracted.write(&target, "a.png", b"a").unwrap();
        extracted.keep().unwrap();
        assert!(target.join("a.png").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_socket_in_the_way_is_refused() {
        let root = directory("socket");
        let _socket = std::os::unix::net::UnixListener::bind(root.join("a.png")).unwrap();
        let mut extracted = Extracted::default();
        let error = extracted.write(&root, "a.png", b"a").unwrap_err();
        assert!(error.to_string().contains("not a regular file"));
        drop(extracted);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn links_out_of_the_directory_are_refused() {
        let root = directory("links");
        let (outside, inside) = (root.join("outside"), root.join("inside"));
        fs::create_dir_all(&outside).unwrap();
        fs::create_dir_all(&inside).unwrap();
        std::os::unix::fs::symlink(&outside, inside.join("link")).unwrap();
        std::os::unix::fs::symlink(outside.join("new"), inside.join("a.png")).unwrap();
        let mut extracted = Extracted::default();
        assert!(extracted.write(&inside, "link/sub/a.png", b"a").is_err());
        assert!(extracted.write(&inside, "a.png", b"a").is_err());
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
        fs::remove_dir_all(root).unwrap();
    }
}
