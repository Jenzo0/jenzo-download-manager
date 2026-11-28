//! Integration tests for `jenzo-torrent` session config, sources, and metadata handling.

use jenzo_torrent::{TorrentEngine, TorrentSessionConfig, TorrentSource};

#[test]
fn session_config_defaults_and_serde_roundtrip() {
    let cfg = TorrentSessionConfig::default();
    assert_eq!(cfg.listen_port, 0);
    assert!(cfg.enable_dht);
    assert!(cfg.enable_upnp);
    assert!(cfg.enable_lsd);

    let custom = TorrentSessionConfig {
        listen_port: 51413,
        enable_upnp: false,
        enable_dht: true,
        enable_lsd: false,
    };
    let json = serde_json::to_string(&custom).unwrap();
    let parsed: TorrentSessionConfig = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed, custom);
}

#[test]
fn torrent_source_url_and_file_serde_roundtrip() {
    let magnet =
        TorrentSource::Url("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".into());
    let j = serde_json::to_string(&magnet).unwrap();
    assert_eq!(serde_json::from_str::<TorrentSource>(&j).unwrap(), magnet);

    let file = TorrentSource::File(vec![b'd', b'4', b':', b'i', b'n', b'f', b'o', b'e']);
    let j2 = serde_json::to_string(&file).unwrap();
    assert_eq!(serde_json::from_str::<TorrentSource>(&j2).unwrap(), file);
}

#[tokio::test]
async fn engine_starts_offline_session_and_rejects_corrupt_torrent_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let eng = TorrentEngine::start_offline(dir.path().to_path_buf())
        .await
        .expect("offline torrent session should initialize cleanly");
    let err = eng
        .inspect(&TorrentSource::File(
            b"not a valid bencoded torrent".to_vec(),
        ))
        .await;
    assert!(
        err.is_err(),
        "corrupt .torrent bytes must return an error, never panic"
    );
}
