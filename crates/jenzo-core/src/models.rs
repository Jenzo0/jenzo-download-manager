//! AI Model Center 2.0 — extends Hugging Face support with:
//! - **Ollama Registry** OCI manifests & layer blob resolution (`registry.ollama.ai`),
//! - **GitHub Releases** model asset discovery (`.gguf`, `.safetensors`, `.onnx`, etc.),
//! - **Local Model Library Scanner** with duplicate hash detection & disk-space preflight.
//!
//! Security guarantee: all inspection and scanning is strictly **data-only** (manifest JSON,
//! file metadata, and cryptographic hashing). Model files are never executed or loaded as code,
//! and symlinks are never followed during local library scans.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

use anyhow::{Result, anyhow};
use regex::Regex;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::manager::{Core, NewItem, StartMode};
use crate::model::DownloadItem;

pub const DEFAULT_OLLAMA_REGISTRY: &str = "https://registry.ollama.ai";
pub const DEFAULT_GITHUB_API: &str = "https://api.github.com";
pub const AI_MODELS_QUEUE_ID: &str = "huggingface";

const API_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_API_BODY: usize = 8 * 1024 * 1024;
const MAX_LOCAL_SCAN_DEPTH: usize = 4;
const MAX_LOCAL_SCAN_FILES: usize = 2_000;

static QUANT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[._-])((?:IQ|Q)[1-8]_[0-9A-Z_]+|F16|F32|FP16|BF16|INT4|INT8)(?:[._-]|$)")
        .expect("valid quant regex")
});

/// Source registry/provider for a model catalog entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelProvider {
    Ollama,
    GitHub,
    HuggingFace,
    Local,
}

/// Memory fit assessment (purely numeric estimate: ~1.2× weight bytes for KV cache + overhead).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryFit {
    pub weight_bytes: u64,
    pub estimated_ram_bytes: u64,
    pub recommended_vram_gb: u32,
}

impl MemoryFit {
    pub fn estimate(weight_bytes: u64) -> Self {
        // Quantized LLM weights typically require ~1.2x file size (runtime + context KV cache).
        let estimated_ram_bytes = weight_bytes.saturating_add(weight_bytes / 5);
        let gb = estimated_ram_bytes.div_ceil(1 << 30).max(1);
        Self {
            weight_bytes,
            estimated_ram_bytes,
            recommended_vram_gb: u32::try_from(gb).unwrap_or(u32::MAX),
        }
    }
}

/// One downloadable artifact belonging to an Ollama model or GitHub Release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelAsset {
    pub name: String,
    pub url: String,
    pub size: Option<u64>,
    /// Normalized `<algo>:<hex>` checksum when published by the provider.
    pub checksum: Option<String>,
    /// Role (`weights`, `template`, `license`, `config`, `checksum`, `other`).
    pub role: String,
    /// Detected quantization tag (e.g. `Q4_K_M`, `Q8_0`, `FP16`), if any.
    pub quantization: Option<String>,
    pub recommended: bool,
}

/// Unified inspection response for an Ollama model or GitHub Release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInspection {
    pub provider: ModelProvider,
    pub id: String,
    pub tag: String,
    pub title: String,
    pub license: Option<String>,
    pub total_bytes: u64,
    pub memory_fit: MemoryFit,
    pub assets: Vec<ModelAsset>,
}

/// Parsed Ollama model reference (`[registry/][namespace/]name[:tag]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OllamaRef {
    pub registry: String,
    pub namespace: String,
    pub name: String,
    pub tag: String,
}

impl OllamaRef {
    /// Parses `llama3.2`, `qwen2.5:7b-instruct-q4_K_M`, `user/model:tag`, or
    /// `https://ollama.com/library/llama3.2:latest`.
    pub fn parse(input: &str) -> Result<Self> {
        let mut s = input.trim();
        if s.is_empty() {
            return Err(anyhow!("Empty Ollama model reference"));
        }
        if let Some(rest) = s
            .strip_prefix("https://ollama.com/")
            .or_else(|| s.strip_prefix("http://ollama.com/"))
            .or_else(|| s.strip_prefix("ollama://"))
        {
            s = rest.trim_matches('/');
        }
        let (path_part, tag) = match s.rsplit_once(':') {
            Some((lhs, rhs)) if !rhs.is_empty() && !rhs.contains('/') => (lhs, rhs.to_string()),
            _ => (s, "latest".to_string()),
        };
        if !valid_oci_segment(&tag) {
            return Err(anyhow!("Invalid Ollama tag: {tag}"));
        }
        let segments: Vec<&str> = path_part.split('/').filter(|p| !p.is_empty()).collect();
        let (registry, namespace, name) = match segments.as_slice() {
            [name] => (
                DEFAULT_OLLAMA_REGISTRY.to_string(),
                "library".to_string(),
                (*name).to_string(),
            ),
            [ns, name] => (
                DEFAULT_OLLAMA_REGISTRY.to_string(),
                (*ns).to_string(),
                (*name).to_string(),
            ),
            [reg, ns, name] => {
                if !reg.contains('.') {
                    return Err(anyhow!("Invalid Ollama registry host: {reg}"));
                }
                let candidate = format!("https://{reg}");
                crate::automation::validate_public_download_url(&candidate, false).map_err(
                    |e| anyhow!("Ollama registry host blocked by SSRF guard ({reg}): {e}"),
                )?;
                (candidate, (*ns).to_string(), (*name).to_string())
            }
            _ => return Err(anyhow!("Invalid Ollama model reference: {input}")),
        };
        if !valid_oci_segment(&namespace) || !valid_oci_segment(&name) {
            return Err(anyhow!("Invalid Ollama model name: {namespace}/{name}"));
        }
        Ok(Self {
            registry,
            namespace,
            name,
            tag,
        })
    }
}

/// Parsed GitHub repository release reference (`owner/repo`, `owner/repo@tag`, or GitHub URL).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHubReleaseRef {
    pub owner: String,
    pub repo: String,
    pub tag: Option<String>,
}

impl GitHubReleaseRef {
    pub fn parse(input: &str) -> Result<Self> {
        let s = input.trim();
        if s.is_empty() {
            return Err(anyhow!("Empty GitHub release reference"));
        }
        if s.contains("://") {
            let u = Url::parse(s).map_err(|e| anyhow!("Invalid GitHub URL: {e}"))?;
            let host = u.host_str().unwrap_or("").to_ascii_lowercase();
            if host != "github.com" && host != "www.github.com" {
                return Err(anyhow!("Expected a github.com URL, got {host}"));
            }
            let segs: Vec<&str> = u
                .path_segments()
                .map(|it| it.filter(|p| !p.is_empty()).collect())
                .unwrap_or_default();
            if segs.len() < 2 {
                return Err(anyhow!("GitHub URL must contain owner/repo"));
            }
            let owner = segs[0];
            let repo = segs[1].strip_suffix(".git").unwrap_or(segs[1]);
            let tag = if segs.len() >= 5 && segs[2] == "releases" && segs[3] == "tag" {
                Some(segs[4].to_string())
            } else {
                None
            };
            return Self::validate(owner, repo, tag);
        }
        let (base, tag) = match s.split_once('@') {
            Some((lhs, rhs)) if !rhs.trim().is_empty() => (lhs, Some(rhs.trim().to_string())),
            _ => (s, None),
        };
        let parts: Vec<&str> = base.trim_matches('/').split('/').collect();
        if parts.len() != 2 {
            return Err(anyhow!(
                "Expected GitHub repo as owner/repo[@tag], got {input}"
            ));
        }
        Self::validate(parts[0], parts[1], tag)
    }

    fn validate(owner: &str, repo: &str, tag: Option<String>) -> Result<Self> {
        if !valid_oci_segment(owner) || !valid_oci_segment(repo) {
            return Err(anyhow!("Invalid GitHub owner/repo: {owner}/{repo}"));
        }
        if let Some(ref t) = tag
            && (t.contains('/') || t.contains("..") || t.len() > 128)
        {
            return Err(anyhow!("Invalid GitHub release tag: {t}"));
        }
        Ok(Self {
            owner: owner.to_string(),
            repo: repo.to_string(),
            tag,
        })
    }
}

fn valid_oci_segment(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && !s.contains("..")
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

pub fn detect_quantization(name: &str) -> Option<String> {
    QUANT_RE
        .captures(name)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_ascii_uppercase())
}

fn is_model_filename(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".gguf")
        || lower.ends_with(".safetensors")
        || lower.ends_with(".onnx")
        || lower.ends_with(".bin")
        || lower.ends_with(".pth")
        || lower.ends_with(".pt")
        || lower.ends_with(".mlmodel")
}

fn http_client(allow_private: bool) -> Result<reqwest::Client> {
    let policy = if allow_private {
        jenzo_engine::SsrfPolicy::AllowAll
    } else {
        jenzo_engine::SsrfPolicy::StrictPublic
    };
    reqwest::Client::builder()
        .timeout(API_TIMEOUT)
        .dns_resolver(std::sync::Arc::new(jenzo_engine::SsrfGuardResolver::new(
            policy, false,
        )))
        .redirect(reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= 5 {
                attempt.error("too many redirects")
            } else if crate::automation::validate_public_download_url(
                attempt.url().as_str(),
                allow_private,
            )
            .is_err()
            {
                attempt.error("Model registry redirect blocked by SSRF guard")
            } else {
                attempt.follow()
            }
        }))
        .user_agent(format!("Jenzo/{}", crate::APP_VERSION))
        .build()
        .map_err(Into::into)
}

async fn read_bounded_json<T: serde::de::DeserializeOwned>(resp: reqwest::Response) -> Result<T> {
    let status = resp.status();
    if !status.is_success() {
        return Err(anyhow!("Provider returned HTTP {}", status.as_u16()));
    }
    if let Some(cl) = resp.content_length()
        && cl > MAX_API_BODY as u64
    {
        return Err(anyhow!("Provider response exceeds size cap"));
    }
    let bytes = resp.bytes().await?;
    if bytes.len() > MAX_API_BODY {
        return Err(anyhow!("Provider response exceeds size cap"));
    }
    serde_json::from_slice(&bytes).map_err(|e| anyhow!("Invalid provider JSON: {e}"))
}

#[derive(Deserialize)]
struct OciManifest {
    #[serde(default)]
    layers: Vec<OciLayer>,
}

#[derive(Deserialize)]
struct OciLayer {
    #[serde(rename = "mediaType", default)]
    media_type: String,
    #[serde(default)]
    digest: String,
    #[serde(default)]
    size: u64,
}

/// Inspects an Ollama model manifest via OCI v2 Registry API.
pub async fn inspect_ollama(
    model_ref: &str,
    registry_override: Option<&str>,
) -> Result<ModelInspection> {
    let parsed = OllamaRef::parse(model_ref)?;
    let allow_private = cfg!(test) && registry_override.is_some();
    let base = registry_override
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.trim_end_matches('/').to_string())
        .unwrap_or_else(|| parsed.registry.clone());
    crate::automation::validate_public_download_url(&base, allow_private)?;
    let manifest_url = format!(
        "{base}/v2/{}/{}/manifests/{}",
        parsed.namespace, parsed.name, parsed.tag
    );
    let client = http_client(allow_private)?;
    let resp = client
        .get(&manifest_url)
        .header(
            reqwest::header::ACCEPT,
            "application/vnd.docker.distribution.manifest.v2+json, application/vnd.oci.image.manifest.v1+json",
        )
        .send()
        .await?;
    let manifest: OciManifest = read_bounded_json(resp).await?;
    if manifest.layers.is_empty() {
        return Err(anyhow!(
            "Ollama manifest for {}/{}:{} contains no layers",
            parsed.namespace,
            parsed.name,
            parsed.tag
        ));
    }

    let safe_base = jenzo_engine::filename::sanitize(&format!("{}-{}", parsed.name, parsed.tag));
    let mut assets = Vec::new();
    let mut weight_bytes = 0u64;
    let mut total_bytes = 0u64;
    let mut license = None;

    for (idx, layer) in manifest.layers.into_iter().enumerate() {
        let digest = layer.digest.trim().to_string();
        if !digest.starts_with("sha256:") || digest.len() < 15 {
            continue;
        }
        let blob_url = format!(
            "{base}/v2/{}/{}/blobs/{digest}",
            parsed.namespace, parsed.name
        );
        let (role, ext, recommended) = if layer.media_type.contains("image.model") {
            weight_bytes = weight_bytes.saturating_add(layer.size);
            ("weights", "gguf", true)
        } else if layer.media_type.contains("image.license") {
            license = Some("Bundled Ollama license layer".to_string());
            ("license", "license.txt", true)
        } else if layer.media_type.contains("image.template") {
            ("template", "template.txt", true)
        } else if layer.media_type.contains("image.params") {
            ("config", "params.json", true)
        } else if layer.media_type.contains("image.system") {
            ("config", "system.txt", false)
        } else {
            ("other", "blob", false)
        };
        total_bytes = total_bytes.saturating_add(layer.size);
        let short_hash = &digest[7..15.min(digest.len())];
        let name = if role == "weights" {
            format!("{safe_base}-{short_hash}.gguf")
        } else {
            format!("{safe_base}-{idx:02}-{ext}")
        };
        assets.push(ModelAsset {
            name: jenzo_engine::filename::sanitize(&name),
            url: blob_url,
            size: Some(layer.size),
            checksum: Some(digest),
            role: role.to_string(),
            quantization: detect_quantization(&parsed.tag),
            recommended,
        });
    }

    if assets.is_empty() {
        return Err(anyhow!("Ollama manifest had no downloadable SHA-256 blobs"));
    }
    let fit_basis = if weight_bytes > 0 {
        weight_bytes
    } else {
        total_bytes
    };
    Ok(ModelInspection {
        provider: ModelProvider::Ollama,
        id: format!("{}/{}", parsed.namespace, parsed.name),
        tag: parsed.tag.clone(),
        title: format!("{}:{}", parsed.name, parsed.tag),
        license,
        total_bytes,
        memory_fit: MemoryFit::estimate(fit_basis),
        assets,
    })
}

#[derive(Deserialize)]
struct GhRelease {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    size: u64,
    /// Newer GitHub API includes `"digest": "sha256:..."` on release assets.
    #[serde(default)]
    digest: Option<String>,
}

/// Inspects a GitHub Release (`owner/repo`, `owner/repo@tag`, or URL) and classifies AI model assets.
pub async fn inspect_github_release(
    repo_ref: &str,
    api_base_override: Option<&str>,
) -> Result<ModelInspection> {
    let parsed = GitHubReleaseRef::parse(repo_ref)?;
    let api_base = api_base_override
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.trim_end_matches('/').to_string())
        .unwrap_or_else(|| DEFAULT_GITHUB_API.to_string());
    let url = match &parsed.tag {
        Some(tag) => format!(
            "{api_base}/repos/{}/{}/releases/tags/{tag}",
            parsed.owner, parsed.repo
        ),
        None => format!(
            "{api_base}/repos/{}/{}/releases/latest",
            parsed.owner, parsed.repo
        ),
    };
    let allow_private = cfg!(test) && api_base_override.is_some();
    let client = http_client(allow_private)?;
    let resp = client
        .get(&url)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await?;
    let rel: GhRelease = read_bounded_json(resp).await?;

    let mut assets = Vec::new();
    let mut weight_bytes = 0u64;
    let mut total_bytes = 0u64;
    let mut has_recommended_weight = false;

    for a in rel.assets {
        let Ok(parsed_url) = Url::parse(&a.browser_download_url) else {
            continue;
        };
        if !matches!(parsed_url.scheme(), "http" | "https") {
            continue;
        }
        let lower = a.name.to_ascii_lowercase();
        let is_weight = is_model_filename(&a.name);
        let is_checksum = lower.contains("sha256")
            || lower.contains("sha512")
            || lower.contains("blake3")
            || lower.ends_with(".sha256");
        let is_config = lower.ends_with(".json")
            || lower.ends_with(".model")
            || lower.contains("tokenizer")
            || lower.contains("license");
        if !is_weight && !is_checksum && !is_config {
            continue;
        }
        let quant = detect_quantization(&a.name);
        let role = if is_weight {
            "weights"
        } else if is_checksum {
            "checksum"
        } else {
            "config"
        };
        let recommended = if is_weight {
            let prefer_q4 = quant.as_deref().is_some_and(|q| q.starts_with("Q4_K"));
            if prefer_q4 && !has_recommended_weight {
                has_recommended_weight = true;
                true
            } else {
                false
            }
        } else {
            is_config
        };
        if is_weight {
            weight_bytes = weight_bytes.saturating_add(a.size);
        }
        total_bytes = total_bytes.saturating_add(a.size);
        let checksum = a
            .digest
            .as_deref()
            .and_then(jenzo_engine::ExpectedChecksum::parse)
            .map(|c| format!("{}:{}", c.algo.as_str(), c.hex));
        assets.push(ModelAsset {
            name: jenzo_engine::filename::sanitize(&a.name),
            url: parsed_url.to_string(),
            size: Some(a.size),
            checksum,
            role: role.to_string(),
            quantization: quant,
            recommended,
        });
    }

    // If no Q4_K quantization existed, recommend the first weight file.
    if !has_recommended_weight
        && let Some(first_weight) = assets.iter_mut().find(|a| a.role == "weights")
    {
        first_weight.recommended = true;
    }

    let recommended_weight_bytes: u64 = assets
        .iter()
        .filter(|a| a.role == "weights" && a.recommended)
        .filter_map(|a| a.size)
        .sum();
    let fit_basis = if recommended_weight_bytes > 0 {
        recommended_weight_bytes
    } else if weight_bytes > 0 {
        weight_bytes
    } else {
        total_bytes
    };

    let tag = if rel.tag_name.is_empty() {
        parsed.tag.unwrap_or_else(|| "latest".into())
    } else {
        rel.tag_name
    };
    let title = if rel.name.trim().is_empty() {
        format!("{}/{} ({tag})", parsed.owner, parsed.repo)
    } else {
        rel.name
    };
    Ok(ModelInspection {
        provider: ModelProvider::GitHub,
        id: format!("{}/{}", parsed.owner, parsed.repo),
        tag,
        title,
        license: None,
        total_bytes,
        memory_fit: MemoryFit::estimate(fit_basis),
        assets,
    })
}

/// One local AI model file found by [`scan_local_library`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalModelEntry {
    pub path: PathBuf,
    pub file_name: String,
    pub format: String,
    pub size: u64,
    pub quantization: Option<String>,
    pub blake3: Option<String>,
    pub memory_fit: MemoryFit,
}

/// Summary of the local AI model library directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalLibraryReport {
    pub root: PathBuf,
    pub files: Vec<LocalModelEntry>,
    pub total_bytes: u64,
    pub free_bytes: Option<u64>,
    /// Groups of identical files (same BLAKE3 hash) when hashing is enabled.
    pub duplicate_groups: Vec<Vec<PathBuf>>,
}

/// Disk-space preflight check before downloading multi-gigabyte model weights.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskPreflight {
    pub target_dir: PathBuf,
    pub required_bytes: u64,
    pub required_with_margin_bytes: u64,
    pub available_bytes: Option<u64>,
    pub ok: bool,
}

/// Checks whether `target_dir` has enough free space for `required_bytes` plus a 5% safety margin.
pub fn disk_preflight(target_dir: &Path, required_bytes: u64) -> DiskPreflight {
    let margin = required_bytes.saturating_add(required_bytes / 20);
    let available = crate::platform::available_space(target_dir);
    let ok = available.is_none_or(|avail| avail >= margin);
    DiskPreflight {
        target_dir: target_dir.to_path_buf(),
        required_bytes,
        required_with_margin_bytes: margin,
        available_bytes: available,
        ok,
    }
}

/// Scans `root` recursively (read-only, bounded depth & entry count, never following symlinks)
/// for local AI model files (`.gguf`, `.safetensors`, `.onnx`, `.bin`, `.pth`, `.pt`, `.mlmodel`).
/// When `compute_hashes` is `true`, computes fast streaming `BLAKE3` digests and detects duplicates.
pub fn scan_local_library(root: &Path, compute_hashes: bool) -> Result<LocalLibraryReport> {
    let mut files = Vec::new();
    let mut total_bytes = 0u64;

    fn walk(
        dir: &Path,
        depth: usize,
        compute_hashes: bool,
        files: &mut Vec<LocalModelEntry>,
        total_bytes: &mut u64,
    ) {
        if depth > MAX_LOCAL_SCAN_DEPTH || files.len() >= MAX_LOCAL_SCAN_FILES {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in rd.flatten() {
            if files.len() >= MAX_LOCAL_SCAN_FILES {
                break;
            }
            let path = entry.path();
            // Never follow symlinks when scanning user directories.
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                walk(&path, depth + 1, compute_hashes, files, total_bytes);
            } else if meta.is_file() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !is_model_filename(&name) {
                    continue;
                }
                let size = meta.len();
                let format = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("bin")
                    .to_ascii_lowercase();
                let blake3 = if compute_hashes {
                    jenzo_engine::checksum::hash_file(&path, jenzo_engine::ChecksumAlgo::Blake3)
                        .ok()
                } else {
                    None
                };
                *total_bytes = total_bytes.saturating_add(size);
                files.push(LocalModelEntry {
                    path,
                    quantization: detect_quantization(&name),
                    file_name: name,
                    format,
                    size,
                    blake3,
                    memory_fit: MemoryFit::estimate(size),
                });
            }
        }
    }

    if root.exists() {
        walk(root, 0, compute_hashes, &mut files, &mut total_bytes);
    }
    files.sort_by(|a, b| {
        b.size
            .cmp(&a.size)
            .then_with(|| a.file_name.cmp(&b.file_name))
    });

    let mut duplicate_groups = Vec::new();
    if compute_hashes {
        let mut by_hash: HashMap<&str, Vec<PathBuf>> = HashMap::new();
        for f in &files {
            if let Some(ref h) = f.blake3 {
                by_hash.entry(h.as_str()).or_default().push(f.path.clone());
            }
        }
        for (_, group) in by_hash {
            if group.len() > 1 {
                duplicate_groups.push(group);
            }
        }
    }

    Ok(LocalLibraryReport {
        root: root.to_path_buf(),
        files,
        total_bytes,
        free_bytes: crate::platform::available_space(root),
        duplicate_groups,
    })
}

/// Request to queue selected assets from an Ollama or GitHub Release inspection.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelDownloadRequest {
    pub provider: ModelProvider,
    pub id: String,
    pub tag: String,
    pub assets: Vec<ModelAsset>,
    pub save_dir: Option<PathBuf>,
    #[serde(default = "default_true")]
    pub start: bool,
}

fn default_true() -> bool {
    true
}

impl Core {
    /// Inspect an Ollama Registry model (`llama3.2`, `qwen2.5:7b-instruct-q4_K_M`, etc.).
    pub async fn inspect_ollama_model(&self, model_ref: &str) -> Result<ModelInspection> {
        inspect_ollama(model_ref, None).await
    }

    /// Inspect a GitHub Release (`owner/repo`, `owner/repo@v1.0`, or full GitHub URL) for AI model assets.
    pub async fn inspect_github_model_release(&self, repo_ref: &str) -> Result<ModelInspection> {
        inspect_github_release(repo_ref, None).await
    }

    /// Scan the configured local AI models directory (or `override_dir`) read-only.
    pub fn scan_local_models(
        &self,
        override_dir: Option<PathBuf>,
        compute_hashes: bool,
    ) -> Result<LocalLibraryReport> {
        let root = override_dir.unwrap_or_else(|| {
            let st = self.0.state.lock();
            if !st.settings.hugging_face.folder.trim().is_empty() {
                PathBuf::from(st.settings.hugging_face.folder.trim())
            } else {
                st.settings.downloads.default_dir.join("Models")
            }
        });
        scan_local_library(&root, compute_hashes)
    }

    /// Queue selected AI model assets into JDM with disk-space preflight and verified checksums.
    pub fn add_model_assets(&self, req: ModelDownloadRequest) -> Result<Vec<DownloadItem>> {
        if req.assets.is_empty() {
            return Err(anyhow!("No model assets selected"));
        }
        let base_dir = req.save_dir.unwrap_or_else(|| {
            let st = self.0.state.lock();
            if !st.settings.hugging_face.folder.trim().is_empty() {
                PathBuf::from(st.settings.hugging_face.folder.trim())
            } else {
                st.settings.downloads.default_dir.join("Models")
            }
        });
        let folder =
            jenzo_engine::filename::sanitize(&format!("{}-{}", req.id.replace('/', "--"), req.tag));
        let target_dir = base_dir.join(folder);
        let required_bytes: u64 = req.assets.iter().filter_map(|a| a.size).sum();
        let preflight = disk_preflight(&base_dir, required_bytes);
        if !preflight.ok {
            return Err(anyhow!(
                "Insufficient free disk space: need ~{} bytes (including 5% safety margin), available {:?}",
                preflight.required_with_margin_bytes,
                preflight.available_bytes
            ));
        }

        let new_items: Vec<NewItem> = req
            .assets
            .into_iter()
            .filter_map(|a| {
                let u = crate::automation::validate_public_download_url(&a.url, false).ok()?;
                if !matches!(u.scheme(), "http" | "https") {
                    return None;
                }
                Some(NewItem {
                    url: u.to_string(),
                    file_name: Some(jenzo_engine::filename::sanitize(&a.name)),
                    save_dir: Some(target_dir.clone()),
                    size: a.size,
                    checksum: a.checksum,
                    description: format!("{:?} {}/{} ({})", req.provider, req.id, req.tag, a.role),
                    ssrf_policy: jenzo_engine::SsrfPolicy::StrictPublic,
                    ..NewItem::default()
                })
            })
            .collect();
        if new_items.is_empty() {
            return Err(anyhow!("No valid HTTP(S) asset URLs in model selection"));
        }
        let mode = if req.start {
            StartMode::Now
        } else {
            StartMode::Later
        };
        self.add_items(new_items, mode)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, routing::get};

    #[test]
    fn parses_ollama_and_github_references() {
        let o1 = OllamaRef::parse("qwen2.5:7b-instruct-q4_K_M").unwrap();
        assert_eq!(o1.namespace, "library");
        assert_eq!(o1.name, "qwen2.5");
        assert_eq!(o1.tag, "7b-instruct-q4_K_M");

        let o2 = OllamaRef::parse("https://ollama.com/deepseek/deepseek-r1:14b").unwrap();
        assert_eq!(o2.namespace, "deepseek");
        assert_eq!(o2.name, "deepseek-r1");
        assert_eq!(o2.tag, "14b");
        assert!(OllamaRef::parse("../evil:latest").is_err());
        // Private/loopback/metadata custom Ollama registries must be rejected by SSRF guard.
        assert!(OllamaRef::parse("127.0.0.1:5000/ns/model:latest").is_err());
        assert!(OllamaRef::parse("localhost:11434/ns/model:latest").is_err());
        assert!(OllamaRef::parse("169.254.169.254/ns/model:latest").is_err());
        assert!(OllamaRef::parse("192.168.1.10/ns/model:latest").is_err());

        let g1 = GitHubReleaseRef::parse("ggerganov/llama.cpp@b4000").unwrap();
        assert_eq!(g1.owner, "ggerganov");
        assert_eq!(g1.repo, "llama.cpp");
        assert_eq!(g1.tag.as_deref(), Some("b4000"));

        let g2 =
            GitHubReleaseRef::parse("https://github.com/org/model-repo/releases/tag/v1.2").unwrap();
        assert_eq!(g2.owner, "org");
        assert_eq!(g2.repo, "model-repo");
        assert_eq!(g2.tag.as_deref(), Some("v1.2"));
        assert!(GitHubReleaseRef::parse("https://evil.example/a/b").is_err());
    }

    #[tokio::test]
    async fn inspects_mock_ollama_and_github_and_scans_duplicates() {
        let app = Router::new()
            .route(
                "/v2/library/qwen2.5/manifests/7b-q4_K_M",
                get(|| async {
                    r#"{
                      "layers": [
                        {"mediaType":"application/vnd.ollama.image.model","digest":"sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef","size":4294967296},
                        {"mediaType":"application/vnd.ollama.image.license","digest":"sha256:fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210","size":1024}
                      ]
                    }"#
                }),
            )
            .route(
                "/repos/org/weights/releases/latest",
                get(|| async {
                    r#"{
                      "tag_name": "v1.0",
                      "name": "Weights v1.0",
                      "assets": [
                        {"name":"demo-Q4_K_M.gguf","browser_download_url":"https://example.com/demo-Q4_K_M.gguf","size":2147483648,"digest":"sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"},
                        {"name":"demo-Q8_0.gguf","browser_download_url":"https://example.com/demo-Q8_0.gguf","size":4294967296},
                        {"name":"ignored.exe","browser_download_url":"https://example.com/ignored.exe","size":100}
                      ]
                    }"#
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let base = format!("http://{addr}");
        let ollama = inspect_ollama("qwen2.5:7b-q4_K_M", Some(&base))
            .await
            .unwrap();
        assert_eq!(ollama.provider, ModelProvider::Ollama);
        assert_eq!(ollama.assets.len(), 2);
        assert_eq!(ollama.assets[0].role, "weights");
        assert_eq!(ollama.assets[0].quantization.as_deref(), Some("Q4_K_M"));
        assert!(ollama.memory_fit.recommended_vram_gb >= 5);

        let gh = inspect_github_release("org/weights", Some(&base))
            .await
            .unwrap();
        assert_eq!(gh.provider, ModelProvider::GitHub);
        assert_eq!(gh.assets.len(), 2, "non-model .exe must be filtered out");
        assert!(gh.assets[0].recommended);
        assert_eq!(gh.assets[0].quantization.as_deref(), Some("Q4_K_M"));
        assert!(
            gh.assets[0]
                .checksum
                .as_deref()
                .unwrap()
                .starts_with("sha256:")
        );

        srv.abort();

        // Local scanner + BLAKE3 duplicate detection
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("model-Q4_K_M.gguf"), b"same-model-bytes").unwrap();
        std::fs::create_dir_all(dir.path().join("copy")).unwrap();
        std::fs::write(
            dir.path().join("copy").join("dup-Q4_K_M.gguf"),
            b"same-model-bytes",
        )
        .unwrap();
        std::fs::write(dir.path().join("notes.txt"), b"not a model").unwrap();

        let report = scan_local_library(dir.path(), true).unwrap();
        assert_eq!(report.files.len(), 2);
        assert_eq!(report.duplicate_groups.len(), 1);
        assert_eq!(report.duplicate_groups[0].len(), 2);
        assert!(disk_preflight(dir.path(), 1024).ok);
    }
}
