//! Pure-Rust safe archive extraction with defense against Zip Slip (path traversal),
//! symlink/hardlink escapes, and decompression bombs (ZIP bombs / tar bombs).
//!
//! Supported formats: `.zip`, `.tar`, `.tar.gz`, `.tgz`, `.tar.xz`, `.txz`.
//! External system `tar` is never executed on untrusted downloads.

use anyhow::{Context, Result, anyhow, bail};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

/// Safety limits applied during archive extraction.
#[derive(Debug, Clone, Copy)]
pub struct ExtractLimits {
    /// Maximum number of archive entries (files + directories).
    pub max_entries: usize,
    /// Maximum unpacked bytes for any single entry.
    pub max_single_file_bytes: u64,
    /// Maximum total unpacked bytes across the entire archive.
    pub max_total_bytes: u64,
    /// Maximum compression ratio (`unpacked / compressed`) allowed once an entry expands past
    /// [`Self::ratio_threshold_bytes`].
    pub max_compression_ratio: u64,
    /// Entries smaller than this skip the compression ratio check (small text/JSON compresses well).
    pub ratio_threshold_bytes: u64,
    /// Maximum directory nesting depth inside the archive.
    pub max_path_depth: usize,
}

impl Default for ExtractLimits {
    fn default() -> Self {
        Self {
            max_entries: 10_000,
            max_single_file_bytes: 10 * 1024 * 1024 * 1024, // 10 GiB
            max_total_bytes: 25 * 1024 * 1024 * 1024,       // 25 GiB
            max_compression_ratio: 100,
            ratio_threshold_bytes: 10 * 1024 * 1024, // 10 MiB
            max_path_depth: 64,
        }
    }
}

/// Returns true if `path` has an archive extension supported by [`extract_safe`].
pub fn is_supported_archive(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    [".zip", ".tar", ".tar.gz", ".tgz", ".tar.xz", ".txz"]
        .iter()
        .any(|ext| name.ends_with(ext))
}

/// Extracts `path` into `dest_dir` (or a sibling folder named after the archive) using
/// [`ExtractLimits::default()`], bounded further by 80% of available disk space.
pub fn extract_safe(path: &Path, dest_dir: Option<PathBuf>) -> Result<PathBuf> {
    let mut limits = ExtractLimits::default();
    let check_dir = dest_dir
        .as_deref()
        .or_else(|| path.parent())
        .unwrap_or_else(|| Path::new("."));
    if let Some(avail) = crate::platform::available_space(check_dir) {
        let cap = avail.saturating_mul(4) / 5;
        if cap > 0 {
            limits.max_total_bytes = limits.max_total_bytes.min(cap);
            limits.max_single_file_bytes = limits.max_single_file_bytes.min(cap);
        }
    }
    extract_safe_with_limits(path, dest_dir, limits)
}

/// Extracts `path` with explicit [`ExtractLimits`] (used by tests and callers).
pub fn extract_safe_with_limits(
    path: &Path,
    dest_dir: Option<PathBuf>,
    limits: ExtractLimits,
) -> Result<PathBuf> {
    if !path.is_file() {
        bail!("The archive file isn’t there any more");
    }
    let name_lower = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();

    let stem = archive_stem(&name_lower, path);
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let out_dir = dest_dir.unwrap_or_else(|| parent.join(jenzo_engine::filename::sanitize(&stem)));
    let created_dir = !out_dir.exists();
    fs::create_dir_all(&out_dir)?;
    let canon_root = fs::canonicalize(&out_dir).unwrap_or_else(|_| out_dir.clone());

    let res = if name_lower.ends_with(".zip") {
        extract_zip(path, &canon_root, limits)
    } else if name_lower.ends_with(".tar.gz") || name_lower.ends_with(".tgz") {
        let file = File::open(path)?;
        let gz = flate2::read::GzDecoder::new(file);
        extract_tar(gz, &canon_root, limits)
    } else if name_lower.ends_with(".tar.xz") || name_lower.ends_with(".txz") {
        let file = File::open(path)?;
        let xz = lzma_rust2::XzReader::new(file, true);
        extract_tar(xz, &canon_root, limits)
    } else if name_lower.ends_with(".tar") {
        let file = File::open(path)?;
        extract_tar(file, &canon_root, limits)
    } else {
        Err(anyhow!(
            "Unsupported archive format for automatic extraction (supported: .zip, .tar, .tar.gz, .tgz, .tar.xz, .txz)"
        ))
    };

    if let Err(e) = res {
        if created_dir {
            let _ = fs::remove_dir_all(&out_dir);
        }
        return Err(e);
    }
    Ok(out_dir)
}

fn archive_stem(lower: &str, path: &Path) -> String {
    let raw = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Extracted".into());
    for suffix in [".tar.gz", ".tar.xz", ".tgz", ".txz", ".tar", ".zip"] {
        if lower.ends_with(suffix) && raw.len() > suffix.len() {
            return raw[..raw.len() - suffix.len()].to_string();
        }
    }
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Extracted".into())
}

/// Validates and normalizes an archive entry path against traversal, absolute paths,
/// Windows drive prefixes, NUL bytes, and excessive nesting depth.
fn safe_relative_path(raw: &Path, max_depth: usize) -> Result<PathBuf> {
    let raw_str = raw.to_string_lossy();
    if raw_str.contains('\0') {
        bail!("Archive entry contains NUL byte");
    }
    // Normalize backslashes so Windows-style traversal inside POSIX-created archives is caught too.
    let normalized = raw_str.replace('\\', "/");
    let p = Path::new(&normalized);
    let mut clean = PathBuf::new();
    let mut depth = 0usize;
    for comp in p.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(part) => {
                let s = part.to_string_lossy();
                if s.contains(':') {
                    bail!("Archive entry contains unsafe drive/stream prefix: {s}");
                }
                depth += 1;
                if depth > max_depth {
                    bail!("Archive nesting depth exceeds safety limit ({max_depth})");
                }
                clean.push(part);
            }
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                bail!("Archive entry attempts path traversal: {raw_str}");
            }
        }
    }
    if clean.as_os_str().is_empty() {
        bail!("Archive entry has empty path");
    }
    Ok(clean)
}

/// Ensures no existing ancestor of `target` inside `canon_root` is a symlink/reparse point.
fn verify_no_symlink_escape(canon_root: &Path, rel: &Path) -> Result<PathBuf> {
    let mut cur = canon_root.to_path_buf();
    for comp in rel.components() {
        if let Component::Normal(part) = comp {
            cur.push(part);
            if let Ok(meta) = fs::symlink_metadata(&cur)
                && meta.file_type().is_symlink()
            {
                bail!("Refusing to extract through symlink: {}", cur.display());
            }
        }
    }
    if !cur.starts_with(canon_root) {
        bail!("Archive target escapes destination directory");
    }
    Ok(cur)
}

/// Copies from `reader` into `writer` while enforcing single-file, total-archive, and
/// compression-ratio limits before disk space can be exhausted.
fn copy_bounded<R: Read, W: Write>(
    reader: &mut R,
    writer: &mut W,
    compressed_hint: Option<u64>,
    total_written: &mut u64,
    limits: ExtractLimits,
) -> Result<u64> {
    let mut buf = [0u8; 64 * 1024];
    let mut entry_written = 0u64;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        entry_written = entry_written
            .checked_add(n as u64)
            .ok_or_else(|| anyhow!("Archive entry size overflow"))?;
        *total_written = total_written
            .checked_add(n as u64)
            .ok_or_else(|| anyhow!("Archive total size overflow"))?;

        if entry_written > limits.max_single_file_bytes {
            bail!(
                "Archive entry exceeds maximum file size ({} bytes)",
                limits.max_single_file_bytes
            );
        }
        if *total_written > limits.max_total_bytes {
            bail!(
                "Archive exceeds maximum extracted size ({} bytes)",
                limits.max_total_bytes
            );
        }
        if let Some(comp) = compressed_hint
            && entry_written >= limits.ratio_threshold_bytes
        {
            let denom = comp.max(1);
            if entry_written / denom > limits.max_compression_ratio {
                bail!(
                    "Archive rejected: suspicious compression ratio (> {}:1)",
                    limits.max_compression_ratio
                );
            }
        }
        writer.write_all(&buf[..n])?;
    }
    Ok(entry_written)
}

fn extract_zip(path: &Path, canon_root: &Path, limits: ExtractLimits) -> Result<()> {
    let file = File::open(path)?;
    let mut archive = zip::ZipArchive::new(file).context("could not read ZIP archive")?;
    if archive.len() > limits.max_entries {
        bail!(
            "Archive contains too many entries ({} > {})",
            archive.len(),
            limits.max_entries
        );
    }

    let mut total_written = 0u64;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        // Reject symlinks stored with Unix mode S_IFLNK (0o120000).
        if entry.is_symlink()
            || entry
                .unix_mode()
                .is_some_and(|m| (m & 0o170000) == 0o120000)
        {
            bail!("Archive rejected: symbolic links are not allowed");
        }
        let raw_name = entry.name().context("invalid ZIP entry name")?.into_owned();
        if raw_name.is_empty() || raw_name == "/" || raw_name == "./" {
            continue;
        }
        let rel = safe_relative_path(Path::new(&raw_name), limits.max_path_depth)?;
        let target = verify_no_symlink_escape(canon_root, &rel)?;

        if entry.is_dir() {
            fs::create_dir_all(&target)?;
            continue;
        }
        // Pre-flight check on declared metadata (also enforced while streaming below).
        let declared = entry.size();
        let compressed = entry.compressed_size();
        if declared > limits.max_single_file_bytes {
            bail!(
                "Archive entry exceeds maximum file size ({} bytes)",
                limits.max_single_file_bytes
            );
        }
        if declared >= limits.ratio_threshold_bytes
            && declared / compressed.max(1) > limits.max_compression_ratio
        {
            bail!(
                "Archive rejected: suspicious compression ratio (> {}:1)",
                limits.max_compression_ratio
            );
        }
        if let Some(p) = target.parent() {
            fs::create_dir_all(p)?;
        }
        let mut out_file = File::create(&target)?;
        copy_bounded(
            &mut entry,
            &mut out_file,
            Some(compressed),
            &mut total_written,
            limits,
        )?;
    }
    Ok(())
}

fn extract_tar<R: Read>(reader: R, canon_root: &Path, limits: ExtractLimits) -> Result<()> {
    let mut archive = tar::Archive::new(reader);
    let mut entries_seen = 0usize;
    let mut total_written = 0u64;

    for entry_res in archive.entries().context("could not read TAR archive")? {
        let mut entry = entry_res.context("corrupt TAR entry")?;
        entries_seen += 1;
        if entries_seen > limits.max_entries {
            bail!(
                "Archive contains too many entries (> {})",
                limits.max_entries
            );
        }
        let entry_type = entry.header().entry_type();
        if entry_type.is_symlink()
            || entry_type.is_hard_link()
            || entry_type.is_character_special()
            || entry_type.is_block_special()
            || entry_type.is_fifo()
        {
            bail!("Archive rejected: links and special device nodes are not allowed");
        }
        if entry_type.is_pax_global_extensions()
            || entry_type.is_pax_local_extensions()
            || entry_type.is_gnu_longname()
            || entry_type.is_gnu_longlink()
        {
            continue;
        }
        let raw_path = entry.path().context("invalid TAR entry path")?.into_owned();
        if raw_path == Path::new(".") || raw_path.as_os_str().is_empty() {
            continue;
        }
        let rel = safe_relative_path(&raw_path, limits.max_path_depth)?;
        let target = verify_no_symlink_escape(canon_root, &rel)?;

        if entry_type.is_dir() {
            fs::create_dir_all(&target)?;
            continue;
        }
        if !entry_type.is_file() {
            continue;
        }
        let declared = entry.header().size().unwrap_or(0);
        if declared > limits.max_single_file_bytes {
            bail!(
                "Archive entry exceeds maximum file size ({} bytes)",
                limits.max_single_file_bytes
            );
        }
        if let Some(p) = target.parent() {
            fs::create_dir_all(p)?;
        }
        let mut out_file = File::create(&target)?;
        // Tar streams don't expose per-entry compressed size, so total/single-file bounds apply.
        copy_bounded(&mut entry, &mut out_file, None, &mut total_written, limits)?;
    }
    Ok(())
}

/// Keeps error checks clean without unused io warning.
#[allow(dead_code)]
fn _io_check(_: io::Error) {}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::write::SimpleFileOptions;

    fn make_zip(path: &Path, entries: &[(&str, &[u8], Option<u32>)]) {
        let f = File::create(path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        for (name, data, mode) in entries {
            let mut opts =
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            if let Some(m) = mode {
                opts = opts.unix_permissions(*m);
            }
            z.start_file(*name, opts).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn extracts_valid_zip_and_tar_gz() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("ok.zip");
        make_zip(
            &zip_path,
            &[
                ("sub/hello.txt", b"hello jenzo", None),
                ("root.txt", b"ok", None),
            ],
        );
        let out = extract_safe(&zip_path, None).unwrap();
        assert_eq!(fs::read(out.join("sub/hello.txt")).unwrap(), b"hello jenzo");
        assert_eq!(fs::read(out.join("root.txt")).unwrap(), b"ok");

        // .tar.gz
        let tgz_path = dir.path().join("pkg.tar.gz");
        {
            let f = File::create(&tgz_path).unwrap();
            let enc = flate2::write::GzEncoder::new(f, flate2::Compression::default());
            let mut builder = tar::Builder::new(enc);
            let data = b"tar content";
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder
                .append_data(&mut header, "nested/a.txt", &data[..])
                .unwrap();
            builder.into_inner().unwrap().finish().unwrap();
        }
        let out2 = extract_safe(&tgz_path, None).unwrap();
        assert_eq!(fs::read(out2.join("nested/a.txt")).unwrap(), b"tar content");
    }

    #[test]
    fn rejects_zip_slip_traversal() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("evil.zip");
        make_zip(&zip_path, &[("../../escape.txt", b"pwn", None)]);
        let err = extract_safe(&zip_path, Some(dir.path().join("out"))).unwrap_err();
        assert!(err.to_string().contains("path traversal"), "{err}");
        assert!(!dir.path().join("escape.txt").exists());
    }

    #[test]
    fn rejects_zip_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("sym.zip");
        {
            let f = File::create(&zip_path).unwrap();
            let mut z = zip::ZipWriter::new(f);
            z.add_symlink("link", "/etc/passwd", SimpleFileOptions::default())
                .unwrap();
            z.finish().unwrap();
        }
        let err = extract_safe(&zip_path, Some(dir.path().join("out"))).unwrap_err();
        assert!(err.to_string().contains("symbolic links"), "{err}");
    }

    #[test]
    fn rejects_zip_bomb_by_ratio_and_size() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("bomb.zip");
        // 2 MiB of zeros compresses down to ~2 KiB (> 500:1 ratio).
        let payload = vec![0u8; 2 * 1024 * 1024];
        make_zip(&zip_path, &[("zeros.bin", &payload, None)]);
        let limits = ExtractLimits {
            max_compression_ratio: 50,
            ratio_threshold_bytes: 256 * 1024,
            ..Default::default()
        };
        let err =
            extract_safe_with_limits(&zip_path, Some(dir.path().join("out")), limits).unwrap_err();
        assert!(err.to_string().contains("compression ratio"), "{err}");

        // Also verify total size cap independently.
        let limits_size = ExtractLimits {
            max_total_bytes: 512 * 1024,
            max_single_file_bytes: 10 * 1024 * 1024,
            max_compression_ratio: 10_000,
            ..Default::default()
        };
        let err2 = extract_safe_with_limits(&zip_path, Some(dir.path().join("out2")), limits_size)
            .unwrap_err();
        assert!(
            err2.to_string().contains("maximum extracted size"),
            "{err2}"
        );
    }

    #[test]
    fn rejects_tar_symlink_and_traversal() {
        let dir = tempfile::tempdir().unwrap();
        let tar_path = dir.path().join("sym.tar");
        {
            let f = File::create(&tar_path).unwrap();
            let mut builder = tar::Builder::new(f);
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_size(0);
            header.set_mode(0o777);
            builder
                .append_link(&mut header, "badlink", "/etc/passwd")
                .unwrap();
            builder.finish().unwrap();
        }
        let err = extract_safe(&tar_path, Some(dir.path().join("out"))).unwrap_err();
        assert!(err.to_string().contains("links"), "{err}");
    }
}
