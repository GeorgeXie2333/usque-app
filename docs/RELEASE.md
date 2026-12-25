# Release process

This is a maintainer reference for the checked-in release workflow, not a
record that the current checkout has been published. The authoritative
executable contracts are [release.yml](../.github/workflows/release.yml) and
[release_contract.py](../tool/release_contract.py).

The checked-in application metadata and workflow target `v0.4.1` /
`0.4.1+34`. The [v0.4.0 tag](https://github.com/GeorgeXie2333/usque-app/releases/tag/v0.4.0)
is the baseline for the next stable release notes. Updating the template does
not change the release target or authorize a new release.
[v0.3.3](https://github.com/GeorgeXie2333/usque-app/releases/tag/v0.3.3) was
published as the stable Latest on 2026-10-26 (UTC) from
`1d44597ddb6dee7fca6700c0442e0d3856eea31b` with 34 public assets.
[v0.3.2](https://github.com/GeorgeXie2333/usque-app/releases/tag/v0.3.2) was
published on 2026-10-17 from `02685ee399debf93731751f59b33cdfaef49dcdf`.
See [Preparing v0.4.1](#preparing-v041). Published release tags must not
be moved or reused. A stable tag must match the current main tip and its
successful CI and CodeQL push runs. On promotion, those runs can verify
completed dev checks for the same commit. Only the maintainer creates the tag.
Signing and publish jobs run in GitHub Environments that need approval. If a
required file, signing input, or CI result is missing, the workflow fails. A
local bundle, MSI, or APK cannot replace a failed Actions build.

The current source retains the newer-Agent-first Windows upgrade sequence
and complete payload replacement introduced in v0.2.5. Those fixes are not part
of the original v0.2.4 release. The multilingual EXE installer and hidden-bundle
uninstall lifecycle are new in v0.2.6, not the original v0.2.5 MSI-only release.
Read each release's tagged documentation and notes for its delivered behavior.
This guide does not authorize moving or reusing a
published tag; a subsequent release needs a separately reviewed version and
workflow update and the existing approval gates. Static and compile-only
checks are not evidence of a successful real-machine upgrade.

## Preparing v0.4.1

The 14 workspace packages use `0.4.1` and the 21 catalogs show Usque 0.4.1.
Android universal/ARMv7/ARM64/x86_64 use 34000/34001/34002/34004. The MSI
version is `0.4.199`, the Agent PE version is `0.4.199.0`, and macOS uses build
34. Back up data before migrating to schema 31. See the
[upgrade guide](INSTALLATION.md#configuration-compatibility-when-upgrading).

Require successful candidate CI, CodeQL and the regular Build gate, followed
by the main push checks. Verify the seven platform jobs, the second signing
review for the six connectors, and all 51 staged files before approving
publication. Keep symbols in `dist/flutter-symbols/0.4.1+34/<SHA>/`.

## Preparing v0.4.0

The candidate uses thirteen Cargo packages at `0.4.0`, Flutter `0.4.0+33`, and
21 catalogs. Android universal/ARMv7/ARM64/x86_64 version codes are
33000/33001/33002/33004. The MSI ProductVersion is `0.4.99` (`patch 0 * 100 + 99`),
Agent PE is `0.4.99.0`, and Windows bundle and Linux deb/rpm/AppImage package
versions are `0.4.0`. macOS uses `0.4.0` for `CFBundleShortVersionString`, `33`
for `CFBundleVersion`, and `0.4.0` for `UsqueReleaseVersion`. Configuration is
schema 30 (migrated from v0.3.5's schema 28 through schema 29; shared with
v0.3.6-beta.1), Agent protocol is 3, Windows/Linux recovery journals are 7/1,
and recovery export is 2. Both macOS Engine and Agent set
`RELEASE_APPROVED = true`, enabling production system-wide TUN and system proxy
after background-service installation alongside local proxies; DMGs retain the
pinned project self-signature and are not Apple-notarized.

```shell
python tool/release_contract.py verify-version --root . --tag v0.4.0 --android-version-code 33
```

Require exact-candidate CI, Build and CodeQL and then `main` push CI and
CodeQL (which can reuse verified `dev` checks for the same commit). Publish a
non-draft stable Latest release with 16 packages and 38 public assets (39 staged
files including the two internal Linux ELF reports). Later releases add six
connector packages; see [Artifact flow](#artifact-flow). Reuse the attested Windows
engine producer when its inputs match, retain both engine restore receipts, PDBs
and the three Flutter symbol archives under `dist/flutter-symbols/0.4.0+33/<SHA>/`,
batch the seven-job `release-signing` review, and keep `release-publish` as a
separate approval after staging verification. Protected laboratory checks remain
optional and `not_run` when absent.

## Preparing v0.3.6-beta.1

This historical prerelease used thirteen Cargo packages at `0.3.6-beta.1`, Flutter
`0.3.6-beta.1+32` and Android APK version codes 32000/32001/32002/32004
(universal/ARMv7/ARM64/x86_64). MSI ProductVersion was `0.3.601`, Agent PE was
`0.3.601.0`, and Windows BundleVersion was `0.3.6-beta.1`. Debian and RPM
package metadata used `0.3.6~beta.1`; filenames and signed metadata kept the
SemVer. macOS used `0.3.6` for CFBundleShortVersionString, `32` for
CFBundleVersion and the exact Beta for UsqueReleaseVersion.

It used the exact push CI and CodeQL of `release/v0.3.6-beta.1` and a successful
Build of the same commit, publishing a non-draft pre-release with 16 packages and
38 public assets for manual installation. It introduced configuration schema 30
and Windows recovery journal 7 while retaining Agent protocol 3 and Linux
recovery journal 1.

CI scans the shipping lockfiles and blocks on high, critical, and unclassified
OSV findings. It validates the reason and expiry of each configured exception.
The archived Go oracle has a separate informational report.

## Preparing v0.3.5

The candidate uses thirteen Cargo packages at `0.3.5`, Flutter `0.3.5+31`,
and 21 catalogs. Android universal/ARMv7/ARM64/x86_64 version codes are
31000/31001/31002/31004. The MSI ProductVersion is `0.3.599`, Agent PE is
`0.3.599.0`, and Windows bundle and Linux package versions are `0.3.5`.
Configuration schema 28 adds the shared connection count with a migration
default of one; Agent protocol 3, Windows/Linux journals 6/1 and recovery
export 2 remain unchanged. macOS release DMGs provide local proxy mode, use
the pinned project self-signature and are not Apple-notarized.

Require exact-candidate CI, Build and CodeQL and then main push CI and
CodeQL. The main push can reuse verified dev checks for the same commit. The
Windows release reuses only the pinned, attested producer when its actual
engine inputs match; a mismatch, missing artifact or provenance failure stops
the candidate without a fresh build fallback. Retain both engine restore
receipts, PDBs and the three existing Flutter symbol archives. Wait for all
seven signing jobs and approve them together; publish remains a separate
approval after staging verification. The 39 staged files include two internal
Linux ELF reports; the final 38 public assets contain sixteen packages,
sixteen SPDX SBOMs, four Linux signature metadata files, the candidate
manifest and SHA256SUMS. Protected laboratory checks remain optional and
`not_run` when absent.

The v0.3.5 candidate retained `chrono` for UTC timestamps and RFC 3339
parsing. Its OSV exception for the `chrono` maintenance advisory expired on
2026-11-30. CI checked the advisory text and metadata before applying the
exception. [RUSTSEC-2026-0543](https://github.com/RustSec/advisory-db/blob/main/crates/chrono/RUSTSEC-2026-0543.md)

## Preparing v0.3.4

This historical candidate used twelve Cargo packages at `0.3.4`, Flutter `0.3.4+30`, and
21 catalogs. Android universal/ARMv7/ARM64/x86_64 version codes are
30000/30001/30002/30004. The MSI ProductVersion is `0.3.499`, Agent PE version
is `0.3.499.0`, and Windows bundle and Linux package versions are `0.3.4`.
See the [readiness record](RELEASE_V0.3.4_READINESS.md); preparation is not
evidence of a published release or successful final-candidate validation.

That candidate used configuration schema 27 for [connection scenes](SCENARIOS.md),
Agent protocol 3, Windows/Linux recovery journals 6/1 and recovery export 2.
Require exact-candidate CI, Build and CodeQL. Wait for the main push CI and
CodeQL results after promotion as described [below](#before-signing-starts). The
reviewed Windows engine inputs are reused only after the pinned producer,
artifact and provenance checks described in [engine reuse](FLUTTER_WINDOWS_TIMER.md).
Retain both engine restore receipts, PDBs and Flutter symbol archives. Keep the
signing and publish approvals separate and verify all staged assets before
publishing. Protected laboratory checks remain optional and `not_run` when absent.

## Preparing v0.3.3

This section records the preparation of the published v0.3.3 release. It does
not authorize reusing its tag for later changes.

Synchronize all 12 Cargo packages, Flutter `0.3.3+29` and 21 catalogs. The
Android base is 29: universal/ARMv7/ARM64/x86_64 are 29000/29001/29002/29004.
MSI/Agent PE are `0.3.399` / `0.3.399.0`; BundleVersion and Linux package
versions are `0.3.3`. Review the [release readiness record](RELEASE_V0.3.3_READINESS.md).

```shell
python tool/release_contract.py verify-version --root . --tag v0.3.3 --android-version-code 29
```

After candidate CI, Build and CodeQL pass, fast-forward main and require its
exact-SHA push CI and CodeQL. The official non-draft release is Latest. Batch
the signing review once all five platforms are ready, then independently
approve publishing after verifying the staged candidate. Preserve the 14
packages, 14 SPDX SBOMs, 28 attestations, 35 staged files, 34 public assets
and three Windows/Android Flutter symbol groups under
`dist/flutter-symbols/0.3.3+29/<SHA>/`. Configuration 26, Agent 3,
Windows/Linux journals 6/1 and recovery export 2 stay unchanged.

## Preparing v0.3.3-beta.2

This section records the historical beta.2 preparation and its branch policy.

Use the short-lived `release/v0.3.3-beta.2` branch from dev; no main PR or
promotion is applicable. Require its exact-SHA push CI and CodeQL and one
successful Build. See the [Beta readiness review](RELEASE_V0.3.3-beta.2_READINESS.md).
Synchronize all 12 Cargo packages, Flutter `0.3.3-beta.2+28` and 21 catalogs.
MSI/Agent PE are `0.3.302` / `0.3.302.0`; BundleVersion retains SemVer.
The Android base is 28: universal/ARMv7/ARM64/x86_64 are
28000/28001/28002/28004. Future Beta/stable builds must increase the base.
Linux deb/rpm metadata uses `0.3.3~beta.2` (RPM Release `1`); filenames,
signed manifests and installed records retain `0.3.3-beta.2`. Compare numeric
Beta ordinals, with `beta.1 < beta.2 < beta.10 < stable`; refuse rollback,
malformed versions and mixed package formats. Windows accepts an installed
Beta only as the source of a newer stable update, not as an update target.

```shell
python tool/release_contract.py verify-version --root . --tag v0.3.3-beta.2 --android-version-code 28
```

Keep the short bilingual notes, twelve user download entries and manual-test/
backup/privacy limits. Publish non-draft with `prerelease: true` and
`make_latest: false`; v0.3.2 remains stable Latest. There is no new Beta
update channel or separate app identity. Preserve configuration 26, Agent 3,
Windows/Linux journals 6/1 and recovery export 2. Do not claim real-machine
upgrade, live Proton routing, leak or performance acceptance from fixtures.

Require both protected approvals, fourteen signed packages, fourteen SPDX
SBOMs and 28 provenance/SPDX attestations. Verify 35 staged files (including
two ELF reports) and 34 public assets (ELF reports excluded, checksums added).
Retain the three Windows/Android Flutter symbol groups under
`dist/flutter-symbols/0.3.3-beta.2+28/<SHA>/`; Linux symbol separation is not
claimed. After verification, ordinary-merge the candidate back into dev,
preserving concurrent commits; delete the release branch with an exact-head
lease only after confirming candidate ancestry. Keep main unchanged.

## Preparing v0.3.3-beta.1

This historical anchor describes beta.1, published from
`38bb4e93db319cbcd72b388b58ee5956e1da6093` with build number 27.
It introduced Linux desktop packages and experimental native Proton exits.
Its [readiness review](RELEASE_V0.3.3-beta.1_READINESS.md) retains the original
sources, checks and limitations; beta.2 evidence must be recorded separately.

## Beta packaging changes

Linux desktop packages and the F-Droid packaging fixes were added after the
v0.3.2 tag and first shipped in beta.1. v0.3.2 published no Linux
package. Existing v0.3.2 APKs and their version codes remain historical
release artifacts.

New APK version codes use `base build number * 1000 + ABI suffix`, with
suffixes 0 (universal), 1 (ARMv7), 2 (ARM64), and 4 (x86_64). For example,
base build 27 produces 27000/27001/27002/27004. Every APK from the next base
build advances past every prior ABI code, including universal builds.
Switching from a split APK to universal within the same release can still be
rejected by Android's monotonic version check; do not bypass it or describe
source arithmetic as a real upgrade.

F-Droid's new release recipes must use matching `VercodeOperation` entries
`%c * 1000 + 1`, `%c * 1000 + 2`, and `%c * 1000 + 4`. ABI-first codes are
unsuitable for automatic updates: after metadata is sorted by versionCode,
copying the last three recipes can select different releases of the same ABI.
Keep historical recipes bound to their original source and version codes.

AGP dependency information is disabled for APKs and app bundles. Both APK
build workflows verify the actual manifest versionCode and reject the opaque
`DependencyInfoBlock` in the APK signing block. This read-only check does not
replace `apksigner` signature and identity verification. Public dependency
SBOM generation remains enabled.

## Preparing v0.3.2

This section records preparation of the published v0.3.2 release. It does not
authorize reusing its tag for the later packaging changes above.

The [v0.3.2 readiness review](RELEASE_V0.3.2_READINESS.md) separates baseline
checks from final-candidate evidence. Synchronize all 12 first-party Cargo
packages and lock entries to `0.3.2`, Flutter to `0.3.2+26`, all 21 registered
catalogs to `Usque 0.3.2`, and the workflow trigger/environment/CI contract
to `v0.3.2` and Android base versionCode `26`.

```shell
python tool/release_contract.py verify-version --root . --tag v0.3.2 --android-version-code 26
```

Review Cargo.lock and the CI invocation separately: the version helper does not
inspect them. The v0.3.2 APK code scheme was 1026 (ARMv7), 2026 (ARM64),
4026 (x86_64), and 26 (universal), advancing v0.3.1's 1025/2025/4025/25.

Configuration advances from v0.3.1's schema 24 to 26. Schema 25 adds the shared
MASQUE TLS fingerprint; new/missing values and migration from schema 24 default
to Chrome 155, while explicit saved choices remain. Schema 26 initializes older
settings without an active IPv6 preset. Agent protocol stays 3 and recovery
export stays 2; recovery journal advances to 6 and conservatively reads compatible
records 2–5 without inventing newer preset authorization. Older engines and
Agents reject newer schemas. Preserve recoverable pre-upgrade data; do not
downgrade over migrated records or edit schema numbers to bypass validation.

Replace the previous highlights with Chrome 155, IPv6 presets, live Ads
maintenance, registration fallback/deadlines, DNS/direct-family recovery,
Android consent/UI-process lifecycle, shared layouts and latest-stable updates.
Retain English-first bilingual text, blank lines between bilingual items, six
download entries and separate folded supplemental sections. Keep TLS and
physical preset-DNS privacy limits explicit, and retain historical version
attribution for earlier Windows fixes.

The maintainer selected ordinary merge of origin/main into dev, followed by
direct fast-forward promotion through the existing owner exception.
Save `codex/main-before-v0.3.2-release` and `codex/dev-before-v0.3.2-sync`;
keep local main unchanged. Verify main's ancestor relationship and bind the
promotion lease to its exact old SHA. Stop on concurrent changes or protection
rejection; do not change rules. There is no PR or Squash:
`PR Check / gate` is `not_run`, not passed.

The final dev push starts CI and CodeQL; dispatch Build only when no successful
run exists for that exact candidate. Require exact-SHA main **push** CI and
CodeQL after promotion. The release contract verifies the CI workflow path,
main branch, push event, full SHA, completed status and successful conclusion;
a successful dev run with the same SHA is insufficient. Keep all signing,
supply-chain and approval requirements.

## Preparing v0.3.1

This historical anchor remains for review links. v0.3.1 was published from
`6916ae97575f01664b4c227978d791597951cf7a`, using `0.3.1+25`,
configuration schema 24 and recovery journal 5. Its
[tagged release guide](https://github.com/GeorgeXie2333/usque-app/blob/v0.3.1/docs/RELEASE.md)
and [readiness review](RELEASE_V0.3.1_READINESS.md) retain their original scope
and limits; later source changes do not retroactively alter its validation.

## Preparing v0.3.0

This anchor is retained for historical review links. v0.3.0 was published on
2026-10-07 from `274bc3c2a51f78d141972ea78d0828b7d43f8f8e`, using `0.3.0+24`
and configuration schema 23. Its [tagged release guide](https://github.com/GeorgeXie2333/usque-app/blob/v0.3.0/docs/RELEASE.md)
and [published release](https://github.com/GeorgeXie2333/usque-app/releases/tag/v0.3.0)
define that version's scope. The earlier [readiness review](RELEASE_V0.3.0_READINESS.md)
retains its original source and unavailable checks; later publication does not
retroactively make that review final-candidate validation.

Which signatures count as official, how fingerprints are published, and what happens if a key is lost or leaked are in [CODE_SIGNING.md](CODE_SIGNING.md). Repository rules around this workflow are in [GITHUB_GOVERNANCE.md](GITHUB_GOVERNANCE.md).

## Before signing starts

- Complete the preparation for the next version first. The accepted tag must
  match `release.yml`; a stable tag must point to the exact main tip, and a Beta
  tag to the exact `release/<tag>` tip.
- Before promoting dev to main, wait for CI, CodeQL and Build on the exact
  candidate. When both tips match, each main push workflow independently checks
  the latest dev push of its own workflow for that SHA in the same repository.
  CI requires a successful `CI / gate`. CodeQL requires successful Actions,
  C/C++, Python and Rust analysis jobs. The main run summary links the verified
  dev run attempt. A different tip, incomplete evidence or lookup error runs
  the corresponding workflow in full.
- CodeQL results reused from dev remain associated with dev. Scheduled and
  manually dispatched CodeQL runs still analyze main when run on main.
  PRs and `release/<tag>` pushes keep their normal checks. A Beta candidate
  requires its own release-branch push CI and CodeQL and a successful Build.
- `release-signing` and `release-publish` both require approval.
- Android Developer Console must show `io.github.georgexie2333.usque` and the certificate fingerprint in `ANDROID_SIGNER_SHA256` as **Registered**.
- Signing material stays in environment secrets. Do not put it in repository variables, files, artifacts, logs, or caches.

Review the live `main` ruleset, tag restrictions and both environment approval
settings before tagging. A checked-in document cannot establish their current
GitHub configuration. `PR Check / gate`, `CI / gate` and `Build / gate` are the
documented merge checks. Before signing, the tag workflow checks the latest
`ci.yml` and `codeql.yml` **push** runs for the exact tag SHA on the current
source branch (`main` for stable, `release/<tag>` for Beta). Both must have
completed successfully. `publish` depends only on `stage-candidate`
and requires `release-publish` approval; protected reliability jobs are not
dependencies of publication.

### Batch the signing review

For the next tag, wait until **all seven** platform signing
jobs (Windows x64-v2/ARM64, macOS arm64/x86_64, Linux amd64/arm64 and Android) are awaiting review, then
approve `release-signing` together. Do not approve the first arriving job and
then repeatedly approve later platforms. The release-gate summary supplies a
candidate-bound command; it does not approve anything:

```shell
python tool/release_signing_review.py --repo OWNER/REPO --run-id RUN_ID --attempt 1 --tag TAG --commit FULL_SHA --wait-seconds 900
```

This defaults to read-only observation. It requires the exact tag-push Release
workflow, candidate and run attempt, a successful release-gate, unchanged
annotated tag/source branch, all seven job review requests and permission to
review `release-signing`. Missing/queued jobs wait within the time bound; failure,
an already-started subset or changed identity stops without approval. Exit 2
means the full batch is not ready; never treat it as approval or success.

Only with explicit maintainer authorization, add `--approve --tag-object
RECORDED_TAG_OBJECT_SHA` to the command. It fetches the full snapshot again,
then sends **one** environment-review request containing only `release-signing`.
It expects seven distinct approved deployments for the same candidate. A changed
snapshot, uncertain response, timeout or partial approval must be inspected in
GitHub; do not automatically retry or approve the remaining jobs one by one.
Reruns must use the explicitly reviewed attempt number, not earlier evidence.

The Cloudflare Tunnel connector job needs a second `release-signing` review. Its
package headers contain the hashes of the signed Windows and macOS images, so it
can start only after all seven platform jobs succeed. Run the same command with
`--stage connector`. This stage requires those seven successes and exactly one
waiting job, and `--approve` expects one deployment. The job signs the six
headers with the Linux release key on a Linux runner, which keeps that key off
the Windows and macOS runners.

GitHub still protects each job individually, so this targets a single review
batch rather than promising a single deployment object. See GitHub's
[deployment reviews](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/review-deployments)
and [environment protection](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/control-deployments).
Keep all platform environment bindings and environment-scoped signing secrets;
do not replace them with an unprotected downstream job, export keys through
outputs/artifacts, auto-approve with a workflow token, bypass protection, or
change reviewer rules. If the platform matrix changes, update the helper's
expected batch and its offline tests in the same change.

`release-publish` is never part of this batch. It retains its independent review
after signatures, package checks, staged manifest, provenance/SBOM and symbols
have passed. No build job, CI gate or protected-lab requirement is changed, and
previously published tags and records remain immutable.

## Signing inputs

The `release-signing` environment holds these secrets:

| Name | Meaning |
| --- | --- |
| `WINDOWS_SIGNING_PFX_BASE64` | Base64 of the stable self-signed Authenticode PFX |
| `WINDOWS_SIGNING_PFX_PASSWORD` | PFX password |
| `MACOS_SIGNING_P12_BASE64` | Base64 of the encrypted project self-signed identity |
| `MACOS_SIGNING_P12_PASSWORD` | PKCS#12 password |
| `ANDROID_RELEASE_KEYSTORE_BASE64` | Base64 of the fixed Android release keystore |
| `ANDROID_RELEASE_STORE_PASSWORD` | Keystore password |
| `ANDROID_RELEASE_KEY_ALIAS` | Release key alias |
| `ANDROID_RELEASE_KEY_PASSWORD` | Release key password |
| `LINUX_SIGNING_KEY_BASE64` | Base64 of the fixed Ed25519 PEM key matching the checked-in Linux public key |

These non-secret variables come from the repository or the same environments:

| Name | Required value |
| --- | --- |
| `WINDOWS_SIGNER_SHA256` | SHA-256 of the raw Authenticode signer certificate, 64 hex characters |
| `ANDROID_SIGNER_SHA256` | SHA-256 of the Android signing certificate, 64 hex characters |

Keep encrypted offline backups of all four platform signing identities. Pre-1.0 packages use these fixed project identities. A v1.0.0 signing change is a separate release.

The Windows job imports the private identity only into the runner user's personal certificate store. It does not add the certificate to Root or TrustedPublisher. It records the imported identity before checking the fingerprint or locating SignTool, so those failures still reach cleanup. Verification accepts the expected untrusted-root result and checks the DER SHA-256 fingerprint. An `always()` step removes both the certificate and its private key with `-DeleteKey`; its `finally` block deletes the temporary PFX even if certificate removal fails. Cleanup errors fail the job. The workflow never re-signs the official Wintun DLL. The Android job deletes its temporary keystore afterward.

Android builds verify the Gradle 9.5.1 distribution against its published SHA-256, use the checked-in `app/gradle.lockfile`, and check resolved artifacts against `gradle/verification-metadata.xml`. Updating an Android dependency means reviewing and regenerating both files by hand. CI and release jobs must not use `--write-locks` or `--write-verification-metadata`.

The Windows bundle and MSI do not install the publisher certificate into the
machine Root or TrustedPublisher stores. At runtime the Agent accepts Windows'
successful Authenticode result (`0`) or the `CERT_E_UNTRUSTEDROOT` result
expected for this self-signed identity, after the digest and signature checks.
It then requires the embedded certificate fingerprint to match
`WINDOWS_SIGNER_SHA256`. Every other trust result is fatal; success never
bypasses the fingerprint check.

## Artifact flow

1. The tag job builds signed x64-v2 and ARM64 installer bundles, their signed update MSIs, and signed arm64-v8a, x86_64, armeabi-v7a, and universal APKs, plus native Ubuntu 22.04 amd64/arm64 AppImage/deb/rpm packages with Ed25519 manifests in the signing environment.
2. Each platform job checks the certificate identity and creates GitHub build provenance.
   Both Build and Release use the shared read-only APK packaging validator:
   native libraries must be compressed, the application must explicitly enable
   extraction, 64-bit ELF LOAD segments must support 16 KiB alignment, and ZIP
   alignment must pass. Wrong ABIs, duplicate entries, shipped symbols and native
   debug information are rejected before candidate upload. No APK is installed.
   Each desktop job also builds the [Cloudflare Tunnel connector](../companions/cloudflared/README.md)
   for its own architecture. Windows and macOS sign it with the platform identity
   and check that it still starts. Linux starts it inside the Engine's sandbox.
   The connector job then signs six headers and assembles six `.utb` packages.
3. The two native Mac jobs sign and verify the app and DMG with the pinned project certificate. Staging checks each DMG's GitHub provenance against the exact tag, workflow and commit, requires all 22 packages and generates their SPDX SBOM attestations. See [macOS verification](CODE_SIGNING.md#configure-and-verify-macos-release-signing).
4. The publish job rechecks the staged manifest, calculates final checksums and publishes fourteen user-facing installers, two update-only MSIs, six connector packages, the manifest, checksums, 22 SPDX SBOMs and four Linux signature metadata files: 50 public assets from 51 staged files. The staged candidate also holds two internal Linux ELF reports, and the checksums are written at publication.
   Separately retain the three matching Flutter symbol artifacts for the
   supported lifetime of this release, following [Flutter release symbols](FLUTTER_SYMBOLS.md).
   Verify their source SHA, version, AOT/build-ID and symbol hashes against the
   actual packages. Symbols stay outside the 50 public Release assets and must
   not be deleted with temporary package-verification downloads.
5. Only in a private repository, and when repository variable `RUN_PROTECTED_RELEASE_VALIDATION` is exactly `true`, five protected self-hosted runner classes separately exercise the staged candidate: separate Windows and Linux snapshot VMs, a dedicated Android device, an independent network observer, and a controlled performance lab. The public repository skips these jobs even if the variable is enabled; its Actions artifacts cannot provide a restricted evidence store.
6. Protected validation is supplemental and does not gate publication. In the private execution context, the aggregator emits `reliability-report.json` and `device-matrix.md` only when every required report and evidence file passes its exact-candidate and isolation checks. These artifacts inherit the private repository's read permissions. Skipped or unavailable validation is `not_run`, not a pass. Missing infrastructure, `failed`, and `not_run` never become release approval.

## Build-time reuse

The native Linux jobs keep their baseline CPU flags consistent across Rust,
Flutter and the later Rust/native fixtures. On hosted x64 Ubuntu 22.04 runners,
the known Azure APT mirror entry is replaced with Ubuntu's primary HTTPS
archive. Package installation omits optional recommendations, uses bounded
network timeouts and retries, and requires every package-index update to
succeed. Ubuntu's signed package indexes and package verification remain
required; the baseline distribution and explicit build dependencies are
unchanged.

Build and Release use a shared Android compiler symbol-output path for the
split and universal APK builds. Each build immediately snapshots its symbols
separately, as described in [Flutter release symbols](FLUTTER_SYMBOLS.md).
Matching AOT work can be reused within the same job; each final package still
passes architecture, packaging, signer and symbol-identity checks before
upload. Signing identities retain their existing protected environments and
cleanup steps, and publication retains its separate review.

## Release-note format

[The release template](../.github/RELEASE_NOTES_TEMPLATE.md) is the source of
the GitHub Release body. Review it before creating a tag.

1. Compare the candidate with the **previous stable release**. Review the
   tagged behavior and the final diff alongside the commit log. Write about
   what users gain when they upgrade. Include fixes only for problems users
   could encounter in the previous stable version. For features introduced
   during this cycle, describe the final behavior once. Omit bugs introduced
   and fixed during development, intermediate designs and internal changes.
2. Update the English summary, upgrade warning and Full changelog comparison
   base. Verify migration and rollback advice, compatibility, platform limits,
   privacy implications and any optional components against the candidate.
   Check any configuration schema, Agent protocol, recovery journal and
   export version numbers against the source.
3. Keep the four headings in order with the emoji first.
   `## ✨ Highlights`, `## 📥 Downloads`, `## 🔐 Verify before installing`
   and `## 💬 Feedback`. Use English throughout except for the single
   collapsed Simplified Chinese translation at the end of Highlights.
4. Group detailed changes under `###` headings by feature, fix or platform.
   Describe one change per line, beginning with a relevant emoji and a space.
   Bold the key phrase. End each line except the last in a group with
   `<br>` so GitHub preserves line breaks. Leave a blank line around each
   heading. Cover new features, improvements and fixes without a fixed quota.
5. Mirror every group and item in the Chinese `<details>` block, keeping
   the same order and emoji. Leave the block closed by default. Check the
   translations by hand. The renderer checks structure and character usage,
   but cannot verify meaning or whether a bug affected the previous release.
6. Keep the installer table, EXE guidance, verification and feedback visible.
   Keep additional connection and privacy information in a separate collapsed
   English section. Update release-specific assertions in
   `tool/test_release_contract.py` and run the
   [required checks](../CONTRIBUTING.md#markdown-only-changes).

The release renderer accepts only the version, official repository URL, and
the three validated certificate fingerprints (Windows, macOS, Android) and the checked-in Linux Ed25519 public key as template values. It rejects missing
or unknown template values. Links must stay in this repository except for the
exact reference project credited alongside issue #228 in the English and
Chinese WARP exit region highlights. This keeps the
published body free of community-group links, sponsorships, advertisements,
affiliate links, and referral codes. The release gate runs the release-note
tests before signing. The publish job renders the checked-in template again
and fails if validation fails. GitHub-generated notes stay disabled to avoid
appending an unreviewed changelog.

Download badges and platform icons live in `docs/assets/release/` and use
repository image URLs pinned to the release tag. Keep all fourteen installer links,
accurate system requirements, and descriptive image alt text when updating the
table. All download buttons use one SVG size (168×40) so they scale evenly on
narrow screens; the release tests enforce it. Do not add third-party badge
services or update-only MSI download buttons.

The current workflow's primary files, shown with a `vX.Y.Z` placeholder for the
next reviewed version (official only after approved publication):

- `usque-vX.Y.Z-windows-x64-v2.exe`
- `usque-vX.Y.Z-windows-arm64.exe`
- `usque-vX.Y.Z-windows-x64-v2.msi`
- `usque-vX.Y.Z-windows-arm64.msi`
- `usque-vX.Y.Z-macos-arm64.dmg`
- `usque-vX.Y.Z-macos-x86_64.dmg`
- `usque-vX.Y.Z-linux-amd64.AppImage`
- `usque-vX.Y.Z-linux-amd64.deb`
- `usque-vX.Y.Z-linux-amd64.rpm`
- `usque-vX.Y.Z-linux-arm64.AppImage`
- `usque-vX.Y.Z-linux-arm64.deb`
- `usque-vX.Y.Z-linux-arm64.rpm`
- `usque-vX.Y.Z-android-arm64-v8a.apk`
- `usque-vX.Y.Z-android-x86_64.apk`
- `usque-vX.Y.Z-android-armeabi-v7a.apk`
- `usque-vX.Y.Z-android-universal.apk`
- `usque-tunnel-host-vX.Y.Z-{linux,windows,macos}-{x86_64,aarch64}.utb`

The two EXEs, two Mac DMGs, six Linux files and four APKs are user-facing packages; the two MSIs are
update payloads consumed by the signed Windows updater. Desktop apps download
their own `.utb` connector when a user asks for it. In addition to these 22
primary artifacts, the public release includes `release-manifest.json`,
`SHA256SUMS`, each artifact's SPDX SBOM, and two Linux manifests with detached
Ed25519 signatures. Common release-manifest schema 1 is preserved for existing
Windows/Android updaters; Linux entries and the public key are appended. A public
release requires the usual CI, architecture, signature, package, checksum,
SBOM, and provenance checks. Protected-runner validation is optional and
non-blocking; its environments, evidence contract, and privacy boundary are
documented in [RELIABILITY_TESTING.md](RELIABILITY_TESTING.md).

The published v0.3.2 release predates Linux packaging. It contains only the
eight Windows/Android primary files (`usque-v0.3.2-windows-*` and
`usque-v0.3.2-android-*`), their SPDX SBOMs, `release-manifest.json` and
`SHA256SUMS`: 18 public assets and no Linux files.

## Linux package rules

The reusable [Linux workflow](../.github/workflows/linux.yml) builds on native
Ubuntu 22.04 amd64/arm64 runners, verifies ELF architecture and symbol baselines,
and round-trips all package contents before signing package manifests. The
AppImage service manifest signs a fixed allowlist independently. The service
runs only from root-owned installed paths. Mixed installation formats and
version rollbacks are rejected; personal data survives upgrades and removal.
See [Linux desktop](LINUX_DESKTOP.md) for package identity, first-install trust,
XDG/keyring behavior, recovery and the validation matrix. Local/test signatures
cannot satisfy the release verifier.

## Windows package rules

These rules describe the current authoring and verification code. The Agent
file-version check and late related-product removal sequence were added after
the original v0.2.4 tag; they must not be presented as properties already
verified in that older package. User-facing applicability is recorded in
[Installation and removal](INSTALLATION.md#version-scope).

WiX is locked through `.config/dotnet-tools.json`. Windows Installer has no SemVer prerelease field, so `tool/build_windows_msi.ps1` maps a release as:

```text
MSI build = SemVer patch * 100 + beta ordinal
stable ordinal = 99
```

Stable `v0.3.3` maps to MSI ProductVersion `0.3.399` and Agent PE file version
`0.3.399.0`; `v0.3.3-beta.2` mapped to `0.3.302`. Prior v0.3.2 maps to
`0.3.299` / `0.3.299.0`, and a v0.3.4 package would map to `0.3.499`, so each
patch release advances the build component.
The real SemVer stays in
ProductName and the filenames, and packaging
rejects an unversioned or mismatched Agent. Equal-version major upgrades are
enabled so a validation build can replace the same product instead of
installing a second copy under `Program Files\Usque`. WiX validation suppresses
only ICE61, which assumes upgrades must raise the version; every other standard
ICE check stays on.

The user-facing Windows artifact is a WiX Burn bundle with the repository's
native C++ setup window. It contains the signed native setup EXE, signed English
MSI and 20 language transforms. It initially uses the current Windows UI
language, permits a language change before installation, and falls back to
English for unsupported languages. The bundle suppresses the inner MSI UI;
direct MSI deployments retain the custom MSI UI. Every localized MSI is
compiled and fully ICE-validated from the same ProductCode before its transform
is generated.
`MajorUpgrade/@IgnoreLanguage` is required so a direct update MSI can replace
an installation created with any transform. The tag workflow signs the base
MSI first, builds the bundle, detaches and signs the Burn engine, reattaches it,
then signs and re-verifies the final EXE. The base MSI remains a release asset
only because the in-app updater validates and invokes MSI directly. Localized
installs set `TRANSFORMSSECURE=1` so Windows Installer retains the selected
transform for elevated major upgrades and the custom uninstall path.

`RemoveExistingProducts` runs after `InstallExecute` and before
`InstallFinalize`. This transactionally installs the fixed, versioned Agent
before a cached older MSI invokes its fail-closed `--recover-state` action. It
is the compatibility bridge for installed `v0.2.4` packages affected by the
asynchronous Wintun-removal check. Keep the Agent's component GUID, KeyPath,
installation path, recovery CLI, and supported journal schema compatible across
this late-removal upgrade. Do not restore early related-product removal while a
supported client may upgrade directly from `v0.2.4`; otherwise that client
would execute the broken Agent before the replacement file exists.

The Agent is installed as demand-start and is not started by the MSI. Its
`MsiLockPermissionsEx` descriptor gives `SYSTEM` and Administrators full service
control and gives the well-known `INTERACTIVE` SID only
`SERVICE_QUERY_STATUS | SERVICE_START`. The package must contain no legacy
`LockPermissions` table. At runtime every non-clean recovery phase maps to Auto
start, and only a durably Clean journal maps back to Demand start. Engine cold
start waits up to 30 seconds for the named pipe; Clean idle exit is 10 seconds
and tunnel reattachment grace is 30 seconds.

The Start Menu shortcut is deliberately non-advertised and lives in its own
HKCU-KeyPath component. Repair, Modify, and Patch are unsupported: the UI shows
an explanation, and an execute-sequence error action rejects command-line
maintenance before `StopServices`. Normal uninstall and major upgrade remain
allowed.

The GUI accepts Restart Manager's `ENDSESSION_CLOSEAPP` query and commit
messages as a maintenance-only disconnect-and-exit request, bypassing the normal
close-to-tray behavior. The MSI sets `MSIRMSHUTDOWN=1` so a pre-protocol or hung
process is force-closed only after Restart Manager's bounded graceful timeout,
and sets `MSIDISABLERMRESTART=1` so an old process is never relaunched after an
uninstall or in the middle of a major upgrade.

### Package rejection checks

The release fails if any of these checks fail:

| Area | Rejected package contents or metadata |
| --- | --- |
| Binaries | Unsigned project EXE/DLL files, a signer mismatch, an unversioned or version-mismatched Agent, a modified Wintun DLL, or a missing `usque-update.exe`. |
| Payload layout | PDBs, reparse points or a 32-bit component. |
| Service and shortcuts | A wrong service command, start type or DACL; an advertised shortcut; or a missing maintenance guard. |
| Upgrade and removal | Early related-product removal, a language-sensitive upgrade row, or a wrong uninstall action/condition sequence. |
| Bundle and localization | A missing or malformed language transform, a visible duplicate Burn uninstall entry, a direct quiet-MSI uninstall registration that would leave Burn registered, or an ICE failure. |

The signed update helper uses the Agent's offline Authenticode verifier. Before
starting Windows Installer it also checks the MSI SHA-256, UpgradeCode, mapped
stable ProductVersion, summary architecture and `USQUE_UPDATE_VARIANT`.

True uninstall runs emergency WFP cleanup, journal recovery, optional
current-user data cleanup and clean-state finalization after stopping the service
and before removing its binary. A major upgrade runs only the first two actions;
it preserves user data and the machine-state directory for the replacement service.

The installer exposes `INSTALLFOLDER` and records the selected path in the
64-bit machine registry for the next major upgrade.

### Visible uninstall entry

Uninstall keeps the current user's profiles, preferences, logs, caches, and
Credential Manager records by default. Settings does not host the MSI wizard,
so the package hides the Windows Installer ARP entry (`ARPSYSTEMCOMPONENT`) and
registers `usque-uninstall.exe` as the visible uninstall command. The bundle
also sets `DisableModify=yes` and `DisableRemove=yes`, which keeps its Burn
registration out of Programs and Features instead of creating a second
uninstall route. The helper asks for confirmation in the Windows UI language,
then copies itself out of the install directory before removal begins. The
temporary Rust/Win32 window remains open while the MSI worker reports progress,
files-in-use questions, cancellation availability and the final result.
Uninstall, current-user data deletion and hidden-bundle cleanup have separate
results; an incomplete cleanup or restart requirement cannot become a false
success. Window cancellation is disabled during irreversible deletion and
registration cleanup.

### Hidden bundle cleanup

The helper resolves the hidden bundle through the architecture-specific stable Burn
provider key, requires the cached EXE to remain in its bundle-ID cache directory
and have the same Authenticode signer, uninstalls the current MSI, then runs the
cached bundle quietly so Burn removes its own registration and cache.
Windows Installer and Burn own separate per-machine elevation boundaries, so
Windows may request administrator approval for each phase; the helper itself
is never elevated from its user-writable temporary path.

### Quiet uninstall

The registered `QuietUninstallString` embeds the repository's quiet launcher
in a hidden system PowerShell host. It stages the signed helper, waits for the
installed staging process to exit, locks the copy against changes, rechecks
its signer using the installed verifier, and then waits for the temporary
worker's final exit code. Thus no installed image stays mapped during removal,
and callers receive failures and reboot requirements instead of asynchronous
success. Installation paths are passed as process filenames, never script
source; no execution-policy override is used. Direct `--quiet` from the install
directory fails closed rather than detaching. The registered command keeps
data.

### Data retention and MSI-only deployments

An administrator may request deletion explicitly; deletion covers
only that user's Usque directories and credential namespace. A direct
`msiexec /x` command is reserved for MSI-only deployments because it cannot
clean an EXE bundle registration. The shared Wintun driver package is not
removed.

### WiX argument handling

The quiet launcher's fixed executable prefix and quotes are authored in WXS.
Only its Base64 script token crosses the WiX `-define` command-line boundary;
passing the complete quoted command loses quotes under PowerShell's Legacy
native argument passing. The MSI verifier still compares the full resulting
Registry value against the trusted launcher, and CI compiles real inert MSIs
under all three PowerShell 7 argument-passing modes.

User-facing install and uninstall steps are in [INSTALLATION.md](INSTALLATION.md).

## In-app update verification

The app offers only non-prerelease GitHub Releases. It requires the exact update
MSI (Windows) or APK (Android) and `release-manifest.json` from the same release.
It streams the package into a private `.part` file, checks the declared size and
SHA-256, and atomically exposes the completed file. Cancellation and failure
remove partial downloads; abandoned update packages expire after seven days.

On Windows, **Restart and update** flushes local settings, disconnects the Engine normally, and starts the signed `usque-update.exe` helper. The helper checks the MSI digest, Authenticode signer, UpgradeCode, ProductVersion, architecture, and installed variant before waiting for the GUI to exit and running Windows Installer in passive, no-restart mode. It deletes the MSI at a terminal result and starts the installed application again unless Windows requires a reboot. Validate the real upgrade and failure-recovery paths only in a snapshot-enabled VM.

On Android, **Install update** verifies that the APK stays in Usque's private cache and has the same package name and signing identity, a higher version code, the advertised version, and native code for the running ABI. Android may first open the permission page for installing unknown apps; Usque then submits the APK with `PackageInstaller` and Android shows its normal confirmation UI. Success, failure, cancellation, package replacement, and the next startup all clean the cached APK. Validate this path only on a dedicated phone or TV.

These checks complement the user-facing [update steps](INSTALLATION.md#updates).
They do not authorize a development workstation to install or exercise a package.

## Runner isolation boundary

GitHub-hosted runners compile, test, sign, inspect, hash, inventory, attest, and
aggregate the release. They do not run an installer bundle, install an MSI, start Windows VPN/TUN,
change runner networking, or install APKs on devices.

The separate, opt-in protected self-hosted jobs perform destructive lifecycle,
independent-network, and performance testing only in the environments described
in [RELIABILITY_TESTING.md](RELIABILITY_TESTING.md). They are supplemental and
do not gate publication. Do not provision those runner labels on a developer
workstation, and do not treat an environment variable or label as proof of
isolation.
