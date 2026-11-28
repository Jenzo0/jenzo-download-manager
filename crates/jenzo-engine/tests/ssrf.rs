//! Engine-layer SSRF enforcement integration tests (initial URL, redirects, HLS AES-128 key URI).

mod common;

use common::*;
use jenzo_engine::{DownloadRequest, EngineError, MediaRequest, SsrfPolicy, Url};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn strict_public_blocks_loopback_before_connecting() {
    let srv = default_server().await;
    let dir = tempfile::tempdir().unwrap();
    let mut req = DownloadRequest::new(
        Url::parse(&srv.url("/file/secret.bin?size=4096&seed=1")).unwrap(),
        dir.path(),
    );
    req.ssrf_policy = SsrfPolicy::StrictPublic;
    let h = engine().start(req, None, vec![]);
    let err = h
        .wait()
        .await
        .expect_err("StrictPublic must block 127.0.0.1");
    assert!(
        matches!(err, EngineError::InvalidUrl { ref message } if message.contains("SSRF")),
        "expected SSRF InvalidUrl error, got: {err:?}"
    );
    assert_eq!(
        srv.stats().total_connections(),
        0,
        "engine must not open any TCP connection to blocked loopback target"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn default_policy_blocks_cloud_metadata_and_metadata_redirects() {
    let srv = default_server().await;
    let dir = tempfile::tempdir().unwrap();

    // 1. Direct cloud metadata URL is blocked even under default NoCrossOriginToPrivate.
    let direct = DownloadRequest::new(
        Url::parse("http://169.254.169.254/latest/meta-data/").unwrap(),
        dir.path(),
    );
    let err = engine()
        .start(direct, None, vec![])
        .wait()
        .await
        .expect_err("metadata direct URL must be blocked");
    assert!(
        matches!(err, EngineError::InvalidUrl { ref message } if message.contains("metadata")),
        "expected metadata SSRF error, got: {err:?}"
    );

    // 2. HTTP 302 redirect targeting 169.254.169.254 is blocked inside reqwest redirect policy.
    let redir_url = srv.url("/redirect/1?to=http%3A%2F%2F169.254.169.254%2Flatest%2Fmeta-data%2F");
    let req = DownloadRequest::new(Url::parse(&redir_url).unwrap(), dir.path());
    let err = engine()
        .start(req, None, vec![])
        .wait()
        .await
        .expect_err("redirect to 169.254.169.254 must be blocked");
    let msg = err.to_string();
    assert!(
        msg.contains("SSRF") || msg.contains("metadata"),
        "expected SSRF/metadata redirect rejection, got: {msg}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn media_strict_public_blocks_loopback_manifest() {
    let srv = default_server().await;
    let dir = tempfile::tempdir().unwrap();
    let mut req = MediaRequest::new(
        Url::parse(&srv.url("/hls/master.m3u8")).unwrap(),
        dir.path(),
    );
    req.ssrf_policy = SsrfPolicy::StrictPublic;
    let err = engine()
        .start_media(req, None, vec![])
        .wait()
        .await
        .expect_err("StrictPublic media request must block loopback");
    assert!(
        matches!(err, EngineError::InvalidUrl { ref message } if message.contains("SSRF")),
        "expected SSRF InvalidUrl error, got: {err:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn manual_lan_download_still_works_under_default_policy() {
    let srv = default_server().await;
    let dir = tempfile::tempdir().unwrap();
    let req = DownloadRequest::new(
        Url::parse(&srv.url("/file/lan.bin?size=65536&seed=7")).unwrap(),
        dir.path(),
    );
    let done = engine().start(req, None, vec![]).wait().await.unwrap();
    assert_eq!(done.size, 65536);
}
