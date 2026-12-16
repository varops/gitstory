//! TLS for every connection GitStory makes: model APIs and the S3 store.
//!
//! rustls with the aws-lc-rs provider, in strict post-quantum mode. Key
//! exchange must be an ML-KEM hybrid: X25519MLKEM768 (ML-KEM-768 combined
//! with X25519), or SECP256R1MLKEM768 for servers that only offer the P-256
//! hybrid. There is no fallback to a classical group, so a server without a
//! hybrid fails the handshake and nothing is sent. The hybrid groups exist
//! only in TLS 1.3, so the TLS 1.2 cipher suites are removed too (ureq
//! compiles them in, so they are dropped here rather than by crate feature).
//! `ring` has no ML-KEM, so it is not compiled in, and the provider is set
//! explicitly rather than picked up from crate features.
//!
//! Plain `http://` endpoints on this machine have no TLS and are unaffected.

use std::sync::Arc;

use rustls::crypto::CryptoProvider;
use rustls::crypto::aws_lc_rs::{default_provider, kx_group};

pub fn provider() -> Arc<CryptoProvider> {
    let mut p = default_provider();
    p.kx_groups = vec![kx_group::X25519MLKEM768, kx_group::SECP256R1MLKEM768];
    p.cipher_suites
        .retain(|s| s.version() == &rustls::version::TLS13);
    Arc::new(p)
}

pub fn config() -> ureq::tls::TlsConfig {
    ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .unversioned_rustls_crypto_provider(provider())
        .build()
}

/// A failed request's error, with the reason spelled out when TLS failed: a
/// server without a hybrid key exchange fails the handshake, and rustls's own
/// message does not say why.
pub fn explain(e: &ureq::Error) -> String {
    let tls = match e {
        ureq::Error::Rustls(_) | ureq::Error::Tls(_) => true,
        ureq::Error::Io(io) => io
            .get_ref()
            .is_some_and(|inner| inner.is::<rustls::Error>()),
        _ => false,
    };
    if tls {
        format!(
            "{e} (GitStory requires post-quantum TLS, X25519MLKEM768 or \
             SECP256R1MLKEM768, and refuses servers that offer neither)"
        )
    } else {
        e.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::NamedGroup;

    #[test]
    fn only_post_quantum_hybrids_are_offered() {
        let p = provider();
        let groups: Vec<_> = p.kx_groups.iter().map(|g| g.name()).collect();
        assert_eq!(
            groups,
            [NamedGroup::X25519MLKEM768, NamedGroup::secp256r1MLKEM768]
        );
    }

    #[test]
    fn only_tls13_suites_are_offered() {
        let p = provider();
        assert!(!p.cipher_suites.is_empty());
        assert!(
            p.cipher_suites
                .iter()
                .all(|s| s.version() == &rustls::version::TLS13)
        );
    }

    /// Live check against real servers: `cargo test -- --ignored live_`.
    /// The model API and S3 offer X25519MLKEM768; github.com offers only X25519.
    #[test]
    #[ignore = "network"]
    fn live_hybrid_server_connects_and_classical_server_is_refused() {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .tls_config(config())
            .http_status_as_error(false)
            .build()
            .into();
        for url in ["https://api.anthropic.com/", "https://s3.amazonaws.com/"] {
            let ok = agent.get(url).call();
            assert!(ok.is_ok(), "{url}: {:?}", ok.err());
        }
        let refused = agent.get("https://github.com/").call().unwrap_err();
        eprintln!("github.com refused: {}", explain(&refused));
        assert!(
            explain(&refused).contains("post-quantum TLS"),
            "{refused:?}"
        );
    }
}
