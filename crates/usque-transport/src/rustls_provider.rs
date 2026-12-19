//! Explicit Rustls crypto provider for auxiliary HTTPS and DNS clients.
//!
//! Tunnel handshakes use BoringSSL. Rustls only serves auxiliary paths, so the
//! workspace keeps its pinned *ring* backend instead of adding a second native
//! crypto library. Rustls 0.23.48 deprecated *ring*'s default provider because
//! *ring* has no post-quantum key exchange, and also moved P-384 ahead of
//! X25519. The key exchange order is pinned here so dependency patches cannot
//! change these ClientHellos silently.

use rustls::crypto::CryptoProvider;
use rustls::crypto::ring::kx_group;
use std::sync::Arc;

/// Builds the *ring* provider with Usque's fixed key exchange preference.
pub(crate) fn ring_provider() -> CryptoProvider {
    #[expect(
        deprecated,
        reason = "ring is the pinned Rustls backend; it lacks post-quantum key exchange"
    )]
    let mut provider = rustls::crypto::ring::default_provider();
    provider.kx_groups = vec![kx_group::X25519, kx_group::SECP256R1, kx_group::SECP384R1];
    provider
}

/// TLS for auxiliary HTTPS clients that use WebPKI roots and no client identity.
pub fn webpki_client_config() -> Result<rustls::ClientConfig, rustls::Error> {
    let roots = rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    Ok(
        rustls::ClientConfig::builder_with_provider(Arc::new(ring_provider()))
            .with_safe_default_protocol_versions()?
            .with_root_certificates(roots)
            .with_no_client_auth(),
    )
}

#[cfg(test)]
mod tests {
    use super::{ring_provider, webpki_client_config};

    #[test]
    fn ring_provider_prefers_x25519_then_nist_curves() {
        let groups = ring_provider()
            .kx_groups
            .iter()
            .map(|group| group.name())
            .collect::<Vec<_>>();

        assert_eq!(
            groups,
            [
                rustls::NamedGroup::X25519,
                rustls::NamedGroup::secp256r1,
                rustls::NamedGroup::secp384r1,
            ]
        );
    }

    #[test]
    fn webpki_client_uses_pinned_groups_with_safe_default_versions() {
        let config = webpki_client_config().expect("ring supports the safe default TLS versions");
        let provider = ring_provider();
        assert!(
            config
                .crypto_provider()
                .kx_groups
                .iter()
                .map(|group| group.name())
                .eq(provider.kx_groups.iter().map(|group| group.name()))
        );
    }
}
