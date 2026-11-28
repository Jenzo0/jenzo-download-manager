//! Pure-Rust Metalink v4 (RFC 5854) and Metalink v3 XML parser.
//!
//! Security hardening:
//! - Rejects documents larger than [`MAX_METALINK_BYTES`] (2 MiB).
//! - Rejects mirror URLs using schemes other than `http`, `https`, `ftp`, or `ftps`.
//! - Sanitizes every `<file name="...">` through [`crate::filename::sanitize`] to prevent path
//!   traversal attacks from untrusted Metalink manifests.
//! - Automatically selects the strongest supported cryptographic hash
//!   (`BLAKE3` > `SHA-512` > `SHA-256` > `SHA-1` > `MD5`).

use std::path::PathBuf;

use quick_xml::events::Event;
use quick_xml::{Reader, XmlVersion};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::error::EngineError;
use crate::filename;
use crate::request::{ChecksumAlgo, DownloadRequest, ExpectedChecksum};

/// Maximum accepted Metalink XML document size (2 MiB).
pub const MAX_METALINK_BYTES: usize = 2 * 1024 * 1024;

/// A single mirror URL entry inside a Metalink file description.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetalinkUrl {
    /// Mirror URL (guaranteed `http`, `https`, `ftp`, or `ftps`).
    pub url: Url,
    /// Lower values represent higher preference (RFC 5854 `priority`; Metalink v3 `preference`
    /// is inverted into the same ascending scale).
    pub priority: u32,
    /// Optional ISO 3166-1 alpha-2 country/region hint (e.g. `"us"`, `"de"`).
    pub location: Option<String>,
}

/// One downloadable file described by a Metalink document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetalinkFile {
    /// Sanitized file name.
    pub name: String,
    /// Declared file size in bytes, if present.
    pub size: Option<u64>,
    /// Optional human-readable description.
    pub description: Option<String>,
    /// All recognized hashes declared for the file.
    pub hashes: Vec<ExpectedChecksum>,
    /// Validated mirror URLs sorted from highest preference (lowest `priority`) to lowest.
    pub urls: Vec<MetalinkUrl>,
}

impl MetalinkFile {
    /// Returns the strongest supported checksum declared for this file
    /// (`BLAKE3` > `SHA-512` > `SHA-256` > `SHA-1` > `MD5`).
    pub fn best_checksum(&self) -> Option<ExpectedChecksum> {
        self.hashes
            .iter()
            .max_by_key(|h| h.algo.strength_rank())
            .cloned()
    }

    /// Converts this Metalink file into a [`DownloadRequest`] targeting `dir`, setting the
    /// highest-priority URL as primary, all remaining URLs as validated mirror candidates, the
    /// sanitized filename, and the strongest supported checksum.
    ///
    /// Returns `None` if no supported URLs were declared for this file.
    pub fn to_download_request(&self, dir: impl Into<PathBuf>) -> Option<DownloadRequest> {
        let first = self.urls.first()?;
        let mut req = DownloadRequest::new(first.url.clone(), dir);
        req.mirrors = self.urls.iter().skip(1).map(|u| u.url.clone()).collect();
        if !self.name.is_empty() {
            req.destination.file_name = Some(self.name.clone());
        }
        req.checksum = self.best_checksum();
        Some(req)
    }
}

/// Parsed Metalink v3 or v4 document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetalinkDocument {
    /// Metalink format version detected (`4` for RFC 5854, `3` for legacy Metalink v3).
    pub version: u8,
    /// Downloadable file entries in document order.
    pub files: Vec<MetalinkFile>,
}

/// Parses a Metalink v4 (`application/metalink4+xml`) or Metalink v3 (`application/metalink+xml`)
/// XML document into structured file and mirror entries.
pub fn parse_metalink(xml: &[u8]) -> Result<MetalinkDocument, EngineError> {
    if xml.len() > MAX_METALINK_BYTES {
        return Err(EngineError::InvalidUrl {
            message: format!(
                "metalink document exceeds maximum size ({} bytes)",
                MAX_METALINK_BYTES
            ),
        });
    }

    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(true);

    let mut version: u8 = 4;
    let mut files: Vec<MetalinkFile> = Vec::new();
    let mut current_file: Option<MetalinkFile> = None;

    enum ActiveTag {
        None,
        Size,
        Description,
        Hash(Option<ChecksumAlgo>),
        Url {
            priority: u32,
            location: Option<String>,
        },
    }
    let mut active = ActiveTag::None;
    let mut text_buf = String::new();
    let mut saw_metalink_root = false;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let local = local_name_lower(e.name().as_ref());
                match local.as_str() {
                    "metalink" => {
                        saw_metalink_root = true;
                        for attr in e.attributes().flatten() {
                            let k = local_name_lower(attr.key.as_ref());
                            let v = attr.value.as_ref();
                            if (k == "version" && v.trim().starts_with('3'))
                                || (k == "xmlns" && v.contains("metalinker.org"))
                            {
                                version = 3;
                            }
                        }
                    }
                    "file" => {
                        let mut raw_name = String::new();
                        for attr in e.attributes().flatten() {
                            if local_name_lower(attr.key.as_ref()) == "name" {
                                raw_name = attr
                                    .normalized_value(XmlVersion::Implicit1_0)
                                    .unwrap_or(attr.value)
                                    .into_owned();
                            }
                        }
                        let name = if raw_name.trim().is_empty() {
                            String::new()
                        } else {
                            // Use only the leaf component before sanitizing so nested relative
                            // paths inside untrusted Metalinks cannot traverse directories.
                            let leaf = raw_name
                                .rsplit(['/', '\\'])
                                .find(|seg| !seg.is_empty())
                                .unwrap_or(&raw_name);
                            filename::sanitize(leaf)
                        };
                        current_file = Some(MetalinkFile {
                            name,
                            size: None,
                            description: None,
                            hashes: Vec::new(),
                            urls: Vec::new(),
                        });
                    }
                    "size" if current_file.is_some() => {
                        text_buf.clear();
                        active = ActiveTag::Size;
                    }
                    "description" if current_file.is_some() => {
                        text_buf.clear();
                        active = ActiveTag::Description;
                    }
                    "hash" if current_file.is_some() => {
                        let mut algo = None;
                        for attr in e.attributes().flatten() {
                            if local_name_lower(attr.key.as_ref()) == "type" {
                                let v = attr
                                    .normalized_value(XmlVersion::Implicit1_0)
                                    .unwrap_or(attr.value);
                                algo = ChecksumAlgo::parse(&v);
                            }
                        }
                        text_buf.clear();
                        active = ActiveTag::Hash(algo);
                    }
                    "url" if current_file.is_some() => {
                        // Default priority sits after explicit priorities (1..=999_999).
                        let mut priority: u32 = 100_000;
                        let mut location: Option<String> = None;
                        let mut v3_type_ok = true;
                        for attr in e.attributes().flatten() {
                            let k = local_name_lower(attr.key.as_ref());
                            let v = attr
                                .normalized_value(XmlVersion::Implicit1_0)
                                .unwrap_or(attr.value);
                            match k.as_str() {
                                "priority" => {
                                    if let Ok(p) = v.trim().parse::<u32>() {
                                        priority = p.max(1);
                                    }
                                }
                                "preference" => {
                                    // Metalink v3 preference is 1..=100 (higher = preferred).
                                    if let Ok(p) = v.trim().parse::<u32>() {
                                        priority = 101u32.saturating_sub(p.min(100));
                                    }
                                }
                                "location" => {
                                    let loc = v.trim().to_ascii_lowercase();
                                    if !loc.is_empty() {
                                        location = Some(loc);
                                    }
                                }
                                "type" => {
                                    let t = v.trim().to_ascii_lowercase();
                                    if !t.is_empty()
                                        && !matches!(t.as_str(), "http" | "https" | "ftp" | "ftps")
                                    {
                                        v3_type_ok = false;
                                    }
                                }
                                _ => {}
                            }
                        }
                        text_buf.clear();
                        if v3_type_ok {
                            active = ActiveTag::Url { priority, location };
                        } else {
                            active = ActiveTag::None;
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(e)) => {
                if !matches!(active, ActiveTag::None) {
                    text_buf.push_str(e.as_ref());
                }
            }
            Ok(Event::CData(e)) => {
                if !matches!(active, ActiveTag::None) {
                    text_buf.push_str(e.as_ref());
                }
            }
            Ok(Event::GeneralRef(e)) => {
                if !matches!(active, ActiveTag::None) {
                    if let Ok(Some(ch)) = e.resolve_char_ref() {
                        text_buf.push(ch);
                    } else {
                        match e.as_ref() {
                            "amp" => text_buf.push('&'),
                            "lt" => text_buf.push('<'),
                            "gt" => text_buf.push('>'),
                            "quot" => text_buf.push('"'),
                            "apos" => text_buf.push('\''),
                            _ => {}
                        }
                    }
                }
            }
            Ok(Event::End(e)) => {
                let local = local_name_lower(e.name().as_ref());
                match local.as_str() {
                    "size" => {
                        if let (Some(file), ActiveTag::Size) = (&mut current_file, &active)
                            && let Ok(sz) = text_buf.trim().parse::<u64>()
                        {
                            file.size = Some(sz);
                        }
                        active = ActiveTag::None;
                        text_buf.clear();
                    }
                    "description" => {
                        if let (Some(file), ActiveTag::Description) = (&mut current_file, &active) {
                            let d = text_buf.trim();
                            if !d.is_empty() {
                                file.description = Some(d.to_string());
                            }
                        }
                        active = ActiveTag::None;
                        text_buf.clear();
                    }
                    "hash" => {
                        if let (Some(file), ActiveTag::Hash(Some(algo))) =
                            (&mut current_file, &active)
                        {
                            let hex = text_buf.trim().to_ascii_lowercase();
                            if !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit()) {
                                file.hashes.push(ExpectedChecksum { algo: *algo, hex });
                            }
                        }
                        active = ActiveTag::None;
                        text_buf.clear();
                    }
                    "url" => {
                        if let (Some(file), ActiveTag::Url { priority, location }) = (
                            &mut current_file,
                            std::mem::replace(&mut active, ActiveTag::None),
                        ) && let Ok(parsed) = Url::parse(text_buf.trim())
                            && matches!(parsed.scheme(), "http" | "https" | "ftp" | "ftps")
                            && !file.urls.iter().any(|u| u.url == parsed)
                        {
                            file.urls.push(MetalinkUrl {
                                url: parsed,
                                priority,
                                location,
                            });
                        }
                        text_buf.clear();
                    }
                    "file" => {
                        if let Some(mut file) = current_file.take() {
                            // Prefer HTTPS over HTTP when priorities tie.
                            file.urls.sort_by(|a, b| {
                                a.priority.cmp(&b.priority).then_with(|| {
                                    let rank = |u: &Url| match u.scheme() {
                                        "https" => 0u8,
                                        "ftps" => 1,
                                        "http" => 2,
                                        _ => 3,
                                    };
                                    rank(&a.url).cmp(&rank(&b.url))
                                })
                            });
                            if !file.urls.is_empty() {
                                files.push(file);
                            }
                        }
                        active = ActiveTag::None;
                        text_buf.clear();
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(EngineError::InvalidUrl {
                    message: format!("invalid metalink XML: {e}"),
                });
            }
            _ => {}
        }
    }

    if !saw_metalink_root {
        return Err(EngineError::InvalidUrl {
            message: "not a valid Metalink XML document (missing <metalink> root)".into(),
        });
    }
    if files.is_empty() {
        return Err(EngineError::InvalidUrl {
            message: "metalink document contains no downloadable files with supported URLs".into(),
        });
    }
    Ok(MetalinkDocument { version, files })
}

fn local_name_lower(raw: &str) -> String {
    let local = raw.rsplit_once(':').map_or(raw, |(_, rhs)| rhs);
    local.to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_metalink_v4_priority_and_strongest_hash() {
        let xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<metalink xmlns="urn:ietf:params:xml:ns:metalink">
  <file name="ubuntu-24.04.iso">
    <size>1048576</size>
    <description>Ubuntu ISO</description>
    <hash type="md5">900150983cd24fb0d6963f7d28e17f72</hash>
    <hash type="sha-256">ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad</hash>
    <hash type="blake3">6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85</hash>
    <url location="de" priority="20">https://mirror-de.example.com/ubuntu.iso</url>
    <url location="us" priority="5">http://mirror-us-http.example.com/ubuntu.iso</url>
    <url location="us" priority="5">https://mirror-us-https.example.com/ubuntu.iso</url>
    <url priority="1">file:///etc/passwd</url>
    <url priority="2">javascript:alert(1)</url>
  </file>
</metalink>"#;

        let doc = parse_metalink(xml).unwrap();
        assert_eq!(doc.version, 4);
        assert_eq!(doc.files.len(), 1);
        let f = &doc.files[0];
        assert_eq!(f.name, "ubuntu-24.04.iso");
        assert_eq!(f.size, Some(1048576));
        assert_eq!(f.urls.len(), 3, "unsafe schemes must be filtered out");
        assert_eq!(
            f.urls[0].url.as_str(),
            "https://mirror-us-https.example.com/ubuntu.iso"
        );
        assert_eq!(
            f.urls[1].url.as_str(),
            "http://mirror-us-http.example.com/ubuntu.iso"
        );
        assert_eq!(
            f.urls[2].url.as_str(),
            "https://mirror-de.example.com/ubuntu.iso"
        );
        let best = f.best_checksum().unwrap();
        assert_eq!(best.algo, ChecksumAlgo::Blake3);

        let req = f.to_download_request("/tmp").unwrap();
        assert_eq!(
            req.url.as_str(),
            "https://mirror-us-https.example.com/ubuntu.iso"
        );
        assert_eq!(req.mirrors.len(), 2);
        assert_eq!(
            req.destination.file_name.as_deref(),
            Some("ubuntu-24.04.iso")
        );
        assert_eq!(req.checksum.unwrap().algo, ChecksumAlgo::Blake3);
    }

    #[test]
    fn parses_metalink_v3_and_sanitizes_traversal_filename() {
        let xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<metalink version="3.0" xmlns="http://www.metalinker.org/">
  <files>
    <file name="../../evil/archive.tar.gz">
      <size>42</size>
      <verification>
        <hash type="sha512">ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f</hash>
      </verification>
      <resources>
        <url type="http" preference="50">https://slow.example.com/a.tar.gz</url>
        <url type="https" preference="95">https://fast.example.com/a.tar.gz</url>
        <url type="bittorrent" preference="100">https://ignored-bt.example.com/a.torrent</url>
      </resources>
    </file>
  </files>
</metalink>"#;

        let doc = parse_metalink(xml).unwrap();
        assert_eq!(doc.version, 3);
        let f = &doc.files[0];
        assert_eq!(f.name, "archive.tar.gz");
        assert!(!f.name.contains(".."));
        assert_eq!(f.urls.len(), 2);
        assert_eq!(f.urls[0].url.as_str(), "https://fast.example.com/a.tar.gz");
        assert_eq!(f.best_checksum().unwrap().algo, ChecksumAlgo::Sha512);
    }

    #[test]
    fn rejects_oversized_or_non_metalink_xml() {
        assert!(parse_metalink(b"<html><body>not metalink</body></html>").is_err());
        let huge = vec![b' '; MAX_METALINK_BYTES + 1];
        assert!(parse_metalink(&huge).is_err());
    }
}
