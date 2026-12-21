use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;

use flate2::read::GzDecoder;
use tar::Archive;

const MAX_EXTRACTED_BINARY_BYTES: u64 = 128 * 1024 * 1024;

pub fn extract_binary(
    archive_path: &Path,
    asset_name: &str,
    expected_binary_name: &str,
    output_staged_path: &Path,
) -> Result<(), String> {
    if asset_name.ends_with(".tar.gz") || asset_name.ends_with(".tgz") {
        extract_tar_gz(archive_path, expected_binary_name, output_staged_path)
    } else if asset_name.ends_with(".zip") {
        extract_zip(archive_path, expected_binary_name, output_staged_path)
    } else {
        Err(format!("unsupported archive format: {asset_name}"))
    }
}

fn validate_relative_path(path: &Path) -> Result<(), String> {
    if path.is_absolute() {
        return Err("archive entry has absolute path".to_string());
    }

    for component in path.components() {
        match component {
            std::path::Component::ParentDir => {
                return Err("archive entry contains '..' traversal".to_string());
            }
            std::path::Component::Prefix(_) => {
                return Err("archive entry contains volume prefix".to_string());
            }
            std::path::Component::RootDir => {
                return Err("archive entry contains root directory".to_string());
            }
            _ => {}
        }
    }

    Ok(())
}

fn write_staged_binary<R: Read>(reader: &mut R, output_path: &Path) -> Result<(), String> {
    let mut out =
        File::create(output_path).map_err(|e| format!("failed to create staged binary: {e}"))?;

    let result = (|| {
        let copied = io::copy(&mut reader.take(MAX_EXTRACTED_BINARY_BYTES + 1), &mut out)
            .map_err(|e| format!("failed to extract staged binary: {e}"))?;

        if copied > MAX_EXTRACTED_BINARY_BYTES {
            return Err(format!(
                "extracted binary exceeds the {} MiB safety limit",
                MAX_EXTRACTED_BINARY_BYTES / (1024 * 1024)
            ));
        }

        out.flush()
            .map_err(|e| format!("failed to flush staged binary: {e}"))?;
        Ok(())
    })();

    drop(out);
    if result.is_err() {
        let _ = std::fs::remove_file(output_path);
    }
    result
}

fn extract_tar_gz(
    archive_path: &Path,
    expected_binary_name: &str,
    output_staged_path: &Path,
) -> Result<(), String> {
    let file = File::open(archive_path).map_err(|e| format!("failed to open archive: {e}"))?;
    let decoder = GzDecoder::new(file);
    let mut archive = Archive::new(decoder);

    let mut found = false;

    for entry_result in archive
        .entries()
        .map_err(|e| format!("corrupt tar archive: {e}"))?
    {
        let mut entry = entry_result.map_err(|e| format!("tar entry read error: {e}"))?;
        let entry_path = entry
            .path()
            .map_err(|e| format!("tar entry path error: {e}"))?
            .to_path_buf();

        validate_relative_path(&entry_path)?;

        let filename = entry_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("");
        if filename == expected_binary_name && entry.header().entry_type().is_file() {
            if entry.size() > MAX_EXTRACTED_BINARY_BYTES {
                return Err(format!(
                    "extracted binary exceeds the {} MiB safety limit",
                    MAX_EXTRACTED_BINARY_BYTES / (1024 * 1024)
                ));
            }
            write_staged_binary(&mut entry, output_staged_path)?;
            found = true;
            break;
        }
    }

    if !found {
        return Err(format!(
            "binary '{expected_binary_name}' not found inside archive"
        ));
    }

    validate_and_set_permissions(output_staged_path)?;
    Ok(())
}

fn extract_zip(
    archive_path: &Path,
    expected_binary_name: &str,
    output_staged_path: &Path,
) -> Result<(), String> {
    let file = File::open(archive_path).map_err(|e| format!("failed to open zip archive: {e}"))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("corrupt zip archive: {e}"))?;

    let mut found = false;

    for i in 0..zip.len() {
        let mut file = zip
            .by_index(i)
            .map_err(|e| format!("zip entry read error: {e}"))?;
        if file.is_dir() {
            continue;
        }

        let enclosed_name = file
            .enclosed_name()
            .ok_or("zip entry path traversal detected")?;
        validate_relative_path(&enclosed_name)?;

        let filename = enclosed_name
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("");
        if filename == expected_binary_name {
            if file.size() > MAX_EXTRACTED_BINARY_BYTES {
                return Err(format!(
                    "extracted binary exceeds the {} MiB safety limit",
                    MAX_EXTRACTED_BINARY_BYTES / (1024 * 1024)
                ));
            }
            write_staged_binary(&mut file, output_staged_path)?;
            found = true;
            break;
        }
    }

    if !found {
        return Err(format!(
            "binary '{expected_binary_name}' not found inside zip"
        ));
    }

    validate_and_set_permissions(output_staged_path)?;
    Ok(())
}

fn validate_and_set_permissions(path: &Path) -> Result<(), String> {
    let result = (|| {
        let metadata =
            std::fs::metadata(path).map_err(|e| format!("staged binary metadata error: {e}"))?;
        if metadata.len() == 0 {
            return Err("extracted binary is empty".to_string());
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = metadata.permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(path, perms)
                .map_err(|e| format!("failed to set executable permissions: {e}"))?;
        }

        Ok(())
    })();

    if result.is_err() {
        let _ = std::fs::remove_file(path);
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::{SimpleFileOptions, ZipWriter};

    #[test]
    fn test_extract_zip_success() {
        let temp = tempfile::tempdir().unwrap();
        let zip_path = temp.path().join("archive.zip");
        let output_path = temp.path().join("moviebox-tui.exe");

        let file = File::create(&zip_path).unwrap();
        let mut zip = ZipWriter::new(file);
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("moviebox-tui.exe", options).unwrap();
        zip.write_all(b"binary-content-windows").unwrap();
        zip.finish().unwrap();

        extract_zip(&zip_path, "moviebox-tui.exe", &output_path).unwrap();
        let content = std::fs::read(&output_path).unwrap();
        assert_eq!(content, b"binary-content-windows");
    }

    #[test]
    fn test_extract_zip_missing_binary() {
        let temp = tempfile::tempdir().unwrap();
        let zip_path = temp.path().join("archive.zip");
        let output_path = temp.path().join("output.exe");

        let file = File::create(&zip_path).unwrap();
        let mut zip = ZipWriter::new(file);
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("other.exe", options).unwrap();
        zip.write_all(b"other-content").unwrap();
        zip.finish().unwrap();

        let err = extract_zip(&zip_path, "moviebox-tui.exe", &output_path).unwrap_err();
        assert!(err.contains("not found inside zip"));
    }

    #[test]
    fn test_zip_extraction_rejects_path_traversal() {
        let temp = tempfile::tempdir().unwrap();
        let zip_path = temp.path().join("traversal.zip");
        let output_path = temp.path().join("moviebox-tui.exe");

        let file = File::create(&zip_path).unwrap();
        let mut zip = ZipWriter::new(file);
        zip.start_file("../moviebox-tui.exe", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"not-a-binary").unwrap();
        zip.finish().unwrap();

        let err = extract_zip(&zip_path, "moviebox-tui.exe", &output_path).unwrap_err();
        assert!(err.contains("path traversal"));
        assert!(!output_path.exists());
    }

    #[test]
    fn test_empty_staged_binary_is_removed_after_validation() {
        let temp = tempfile::tempdir().unwrap();
        let output_path = temp.path().join("empty-binary");

        write_staged_binary(&mut &b""[..], &output_path).unwrap();
        let err = validate_and_set_permissions(&output_path).unwrap_err();

        assert!(err.contains("is empty"));
        assert!(!output_path.exists());
    }

    #[test]
    fn test_staged_binary_extraction_is_size_limited_and_cleans_partial_file() {
        let temp = tempfile::tempdir().unwrap();
        let output_path = temp.path().join("staged-binary");
        let oversized = vec![0u8; (MAX_EXTRACTED_BINARY_BYTES + 1) as usize];

        let err = write_staged_binary(&mut oversized.as_slice(), &output_path).unwrap_err();
        assert!(err.contains("safety limit"));
        assert!(!output_path.exists());
    }
}
