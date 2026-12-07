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

#[cfg(test)]
mod tests {
    use super::ring_provider;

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
    fn ring_provider_keeps_safe_default_protocol_versions() {
        let provider = std::sync::Arc::new(ring_provider());

        assert!(
            rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .is_ok()
        );
    }
}
