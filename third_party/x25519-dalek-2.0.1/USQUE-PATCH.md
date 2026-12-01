# Usque patch notes

This directory contains the crates.io `x25519-dalek` 2.0.1 source from upstream
commit `4ac84dd0668b1d2e51654fcdffe4ae6a687bef00`. The published archive
has SHA-256 `c7e468321c81fb07fa7f4c636c3972b9100f0346e5b6a9f2bd0603a52f7ed277`.
The upstream manifest, original source, tests, and BSD-3-Clause license are
included. The illustrative image from the package archive is omitted.
[Published crate](https://crates.io/crates/x25519-dalek/2.0.1) ·
[Upstream source](https://github.com/dalek-cryptography/curve25519-dalek/tree/4ac84dd0668b1d2e51654fcdffe4ae6a687bef00/x25519-dalek)

Usque changes the normalized `Cargo.toml` dependency constraint to
`curve25519-dalek = "=5.1.0"`, the release that fixes RUSTSEC-2026-0620.
Usque and BoringTun's X25519 wrapper resolve to this single Curve25519 version
while keeping BoringTun's X25519 2.x API and `rand_core` 0.6 integration.
The wrapper's key generation, zeroization, and cryptographic source remain
the published version. Remove this override when the selected BoringTun
release resolves the fixed Curve25519 release itself.
[RustSec advisory](https://rustsec.org/advisories/RUSTSEC-2026-0620.html)
