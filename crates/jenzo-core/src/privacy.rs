use regex::Regex;
use std::sync::LazyLock;

pub fn public_url(raw: &str) -> String {
    let Ok(mut u) = url::Url::parse(raw) else {
        return String::new();
    };
    if u.scheme() == "magnet" {
        let xt = u
            .query_pairs()
            .find(|(k, _)| k == "xt")
            .map(|(_, v)| v.into_owned());
        u.set_query(None);
        if let Some(hash) = xt {
            u.query_pairs_mut().append_pair("xt", &hash);
        }
    } else {
        u.set_query(None);
        let _ = u.set_username("");
        let _ = u.set_password(None);
    }
    u.set_fragment(None);
    u.into()
}

pub fn redact_log_line(line: &str) -> String {
    static URL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)\b(?:https?://|ftps?://|magnet:\?)[^\s"'<>]+"#).unwrap()
    });
    static HEADER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)((?:authorization|cookie|referer|x-api-key)\s*:\s*).*").unwrap()
    });
    static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)(bearer\s+|jdm_|hf_|(?:token|password|signature)=)[^\s"',};]+"#).unwrap()
    });
    let clean = URL.replace_all(line, "[URL]");
    let clean = HEADER.replace_all(&clean, "${1}[REDACTED]");
    TOKEN.replace_all(&clean, "${1}[REDACTED]").into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn credentials_and_repeated_tokens() {
        assert_eq!(
            public_url("https://u:p@host/file?sig=a#key"),
            "https://host/file"
        );
        assert_eq!(
            redact_log_line("hf_a hf_b https://host/?k=s COOKIE: foo"),
            "hf_[REDACTED] hf_[REDACTED] [URL] COOKIE: [REDACTED]"
        );
    }
}
