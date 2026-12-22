//! Deterministic ZIP packaging for Windows release artifacts.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipWriter};

pub fn write_zip(input_dir: &Path, output: &Path) -> Result<(), String> {
    let input_dir = input_dir
        .canonicalize()
        .map_err(|error| format!("cannot resolve {}: {error}", input_dir.display()))?;
    let mut files = Vec::new();
    collect_files(&input_dir, &input_dir, &mut files)?;
    files.sort_by(|left, right| left.0.cmp(&right.0));

    let parent = output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    let parent = parent
        .canonicalize()
        .map_err(|error| format!("cannot resolve {}: {error}", parent.display()))?;
    if parent.starts_with(&input_dir) {
        return Err("ZIP output must be outside the package input directory".to_owned());
    }
    let filename = output
        .file_name()
        .ok_or_else(|| format!("ZIP output has no filename: {}", output.display()))?;
    let output = parent.join(filename);
    let destination = File::create(&output)
        .map_err(|error| format!("cannot create {}: {error}", output.display()))?;
    let mut archive = ZipWriter::new(destination);
    let modified = DateTime::from_date_and_time(1980, 1, 1, 0, 0, 0)
        .map_err(|error| format!("cannot construct fixed ZIP timestamp: {error}"))?;
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .last_modified_time(modified)
        .unix_permissions(0o644);
    let mut buffer = Vec::new();
    for (name, path) in files {
        archive
            .start_file(name, options)
            .map_err(|error| format!("cannot add package file to ZIP: {error}"))?;
        let mut file = File::open(&path)
            .map_err(|error| format!("cannot open {}: {error}", path.display()))?;
        buffer.clear();
        file.read_to_end(&mut buffer)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        archive
            .write_all(&buffer)
            .map_err(|error| format!("cannot write ZIP entry {}: {error}", path.display()))?;
    }
    archive
        .finish()
        .map_err(|error| format!("cannot finish {}: {error}", output.display()))?;
    Ok(())
}

fn collect_files(
    root: &Path,
    directory: &Path,
    files: &mut Vec<(String, PathBuf)>,
) -> Result<(), String> {
    let mut entries = fs::read_dir(directory)
        .map_err(|error| format!("cannot read {}: {error}", directory.display()))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, io::Error>>()
        .map_err(|error| format!("cannot enumerate {}: {error}", directory.display()))?;
    entries.sort();
    for path in entries {
        let file_type = fs::symlink_metadata(&path)
            .map_err(|error| format!("cannot inspect {}: {error}", path.display()))?
            .file_type();
        if file_type.is_symlink() {
            return Err(format!("refusing to package symlink {}", path.display()));
        }
        if file_type.is_dir() {
            collect_files(root, &path, files)?;
        } else if file_type.is_file() {
            let relative = path.strip_prefix(root).map_err(|error| {
                format!(
                    "cannot make {} relative to package: {error}",
                    path.display()
                )
            })?;
            let name = relative
                .to_str()
                .ok_or_else(|| format!("package path is not UTF-8: {}", relative.display()))?
                .replace('\\', "/");
            files.push((name, path));
        } else {
            return Err(format!(
                "refusing to package special file {}",
                path.display()
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::write_zip;
    use std::fs;
    #[test]
    fn zip_archive_is_sorted_timestamped_and_reproducible() {
        let root =
            std::env::temp_dir().join(format!("folioforge-xtask-zip-{}", std::process::id()));
        let input = root.join("input");
        let first = root.join("first.zip");
        let second = root.join("second.zip");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(input.join("nested")).unwrap();
        fs::write(input.join("z.txt"), "last").unwrap();
        fs::write(input.join("nested/a.txt"), "first").unwrap();
        write_zip(&input, &first).unwrap();
        write_zip(&input, &second).unwrap();
        assert_eq!(fs::read(&first).unwrap(), fs::read(&second).unwrap());
        assert!(
            write_zip(&input, &input.join("recursive.zip"))
                .unwrap_err()
                .contains("outside the package input directory")
        );

        let mut archive = zip::ZipArchive::new(fs::File::open(&first).unwrap()).unwrap();
        let names: Vec<_> = (0..archive.len())
            .map(|index| archive.by_index(index).unwrap().name().to_owned())
            .collect();
        assert_eq!(names, ["nested/a.txt", "z.txt"]);
        fs::remove_dir_all(root).unwrap();
    }
}
