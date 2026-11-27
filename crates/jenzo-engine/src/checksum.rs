//! Streaming file checksums (`BLAKE3`, `SHA-512`, `SHA-256`, plus legacy `SHA-1` & `MD5`).

use std::io::Read;
use std::path::Path;

use sha2::Digest;

use crate::request::ChecksumAlgo;

/// Lower-case hex encoding.
pub(crate) fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(DIGITS[(b >> 4) as usize] as char);
        s.push(DIGITS[(b & 15) as usize] as char);
    }
    s
}

fn hash_reader<D: Digest>(mut r: impl Read) -> std::io::Result<String> {
    let mut h = D::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

fn hash_blake3(mut r: impl Read) -> std::io::Result<String> {
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().to_hex().to_string())
}

/// Computes a streaming file digest (blocking; run inside `spawn_blocking`).
/// Returns lower-case hexadecimal text.
pub fn hash_file(path: &Path, algo: ChecksumAlgo) -> std::io::Result<String> {
    let f = std::fs::File::open(path)?;
    match algo {
        ChecksumAlgo::Md5 => hash_reader::<md5::Md5>(f),
        ChecksumAlgo::Sha1 => hash_reader::<sha1::Sha1>(f),
        ChecksumAlgo::Sha256 => hash_reader::<sha2::Sha256>(f),
        ChecksumAlgo::Sha512 => hash_reader::<sha2::Sha512>(f),
        ChecksumAlgo::Blake3 => hash_blake3(f),
    }
}

/// Normalizes a user-supplied hex digest for comparison.
pub(crate) fn normalize_hex(s: &str) -> String {
    s.trim().to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::request::ExpectedChecksum;

    #[test]
    fn known_digests() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("abc");
        std::fs::write(&p, b"abc").unwrap();
        assert_eq!(
            hash_file(&p, ChecksumAlgo::Md5).unwrap(),
            "900150983cd24fb0d6963f7d28e17f72"
        );
        assert_eq!(
            hash_file(&p, ChecksumAlgo::Sha1).unwrap(),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            hash_file(&p, ChecksumAlgo::Sha256).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hash_file(&p, ChecksumAlgo::Sha512).unwrap(),
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
        );
        assert_eq!(
            hash_file(&p, ChecksumAlgo::Blake3).unwrap(),
            "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85"
        );
        assert_eq!(normalize_hex(" ABcd "), "abcd");
        assert!(ChecksumAlgo::Md5.is_legacy());
        assert!(ChecksumAlgo::Sha1.is_legacy());
        assert!(!ChecksumAlgo::Sha256.is_legacy());
        assert!(!ChecksumAlgo::Sha512.is_legacy());
        assert!(!ChecksumAlgo::Blake3.is_legacy());
        assert_eq!(
            ExpectedChecksum::parse("blake3:6437B3AC").unwrap().algo,
            ChecksumAlgo::Blake3
        );
        assert_eq!(
            ExpectedChecksum::parse("sha-512:DDAF").unwrap().algo,
            ChecksumAlgo::Sha512
        );
    }
}
