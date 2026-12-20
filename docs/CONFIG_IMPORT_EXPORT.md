# Import and export config.json / 导入与导出 config.json

Usque exports an account as, and imports an account from, the same `config.json`
that the upstream [usque](https://github.com/Diniboy1123/usque) command line
reads and writes. It works for Consumer WARP® and for experimental
[Zero Trust](ZERO_TRUST_EXPERIMENTAL.md) accounts, on Windows, Linux, macOS and
Android.

Usque 导出和导入的账号文件，与上游 usque 命令行读写的 `config.json` 格式一致，
个人版 WARP® 与实验性 Zero Trust 账号在 Windows、Linux、macOS 和 Android 上均支持。
以下章节详细说明入口、字段格式、端点导入规则与错误码（正文以英文为主）。

The file holds the account's private key and access token **in plain text**.
Anyone who has it can use the account. Keep it private, and import only files
from a source you trust.

## Where to find it / 入口

- **Import:** choose **Import config.json** when you set up the first account,
  with **Add account**, or with **Set up WARP account** on an account whose
  sign-in information is missing or damaged (**Manage accounts → Accounts**).
  Pick the file with the system file dialog.
- **Export:** open **Manage accounts → Accounts**, open the account, and choose
  **Export config.json**. Confirm the warning, then choose where to save. The
  suggested name is `config.json`, so the file can be passed directly to
  `usque -c`. An older Engine that cannot import config.json still writes the
  earlier "WARP login information" format; for it the GUI exports without the
  new confirmation and suggests `usque-warp-secret.json`.

Desktop exports are written to a private temporary file in the chosen folder,
flushed, and then renamed over the destination, so no reader ever sees a
partly written file. Choosing an existing file replaces it after the save
dialog asks for confirmation; if the destination is a symbolic link, the link
itself is replaced and its target is left alone. On Unix the file is readable
only by its owner. On Android the system document picker decides where the
file goes.

## File format / 文件格式

Export writes exactly the ten keys of the upstream `config.Config` structure, in
its order, with two-space indentation, a trailing newline and no byte-order
mark. The format is checked against bytes written by the frozen upstream
snapshot (`oracle/fixtures/upstream-config.json`).

| Key | Consumer export | Zero Trust export |
| --- | --- | --- |
| `private_key`, `endpoint_pub_key`, `id`, `access_token`, `ipv4`, `ipv6` | the account's identity | the account's identity |
| `endpoint_v4`, `endpoint_v6` | the shared endpoint when it is a single custom address pair, otherwise the upstream defaults `162.159.198.1` and `2606:4700:103::` | the account's effective pair: its custom override, else the pair registered with the organization |
| `endpoint_h2_v4`, `endpoint_h2_v6` | the upstream defaults `162.159.198.2` and `""` | the same pair as `endpoint_v4` and `endpoint_v6` |
| `zero_trust_team` | not written | the organization's team name. Upstream usque ignores unknown keys; Usque uses this one to recognize the file as an organization account |

Export does not write `license`. The upstream structure has no such key, and
Usque never stores a License Key in an export. This is a change from the
earlier "WARP login information" export, which could include it.

## Device keys

New registrations use P-256 by default. During initial setup or when adding
or repairing an account, **P-384 device key (experimental)** selects P-384
for that registration only. It applies to Consumer WARP, WARP License Key
and Zero Trust. The official WARP client may reject this device key, as
[upstream documents](https://github.com/Diniboy1123/usque/blob/v5.0.0/README.md#client-key-types).
P-384 is an authentication choice separate from
[post-quantum key exchange](TLS_FINGERPRINT.md).

Import uses the curve in the file. Saving, exporting and refreshing the
endpoint pin preserve that key. The enrolled endpoint public key remains
P-256. No existing key rotates when the app updates.

首次设置、添加或修复账号时，默认使用 P-256。可为本次注册开启 **P-384 设备密钥（实验性）**，
官方 WARP 客户端可能不兼容。导入配置时自动识别文件中的设备密钥，保存、导出和刷新端点
公钥时保留原密钥。端点公钥仍为 P-256。后量子密钥交换可单独设置。

## Importing / 导入

**Accepted files.** One JSON object of at most 32 KiB, as UTF-8 with or without
a byte-order mark. Unknown keys are ignored. The account needs `private_key`
(Base64 SEC1 P-256 key or named-curve P-384 key), `endpoint_pub_key` (P-256 public key in PEM), `id`,
`access_token`, `ipv4` and `ipv6`. The keys `license`, `entitlement` and
`endpoint_h2_*` are never read.

**Account type.** The file is a Zero Trust account when any of these holds:
it contains `zero_trust_team`; the import editor's **organization (Zero Trust)
account** switch is on and a team name is entered; or the account being
repaired is already bound to an organization. Otherwise it is a Consumer
account. Upstream files do not say which kind they are, and the endpoint
address is never used to guess. Contradictions are rejected instead of
resolved silently: two different team names, or a Zero Trust file for a
Consumer account and the reverse. A Zero Trust account whose organization
record is missing cannot be repaired by import: the dialog offers no
**Import config.json** and explains that the account cannot be repaired.

**Never replaces working sign-in information.** Import creates an account or
repairs one whose credentials are missing or unusable. If the account already
has working credentials, the import is refused (`IMPORT_IDENTITY_EXISTS`). Add a
new account instead.

**Endpoints.**

- **Consumer:** the shared endpoint is never changed. When the file holds a
  custom `endpoint_v4` or `endpoint_v6`, the pair is saved, in the same atomic
  save as the identity, as a new [scene](SCENARIOS.md) bound to the account and
  named `<account name> · config.json` (the account name is shortened so the
  scene name stays within 64 characters). The scene starts from the current
  shared network settings and sets its endpoint to **Custom** with the file's
  pair; a family missing from the file keeps the shared value. The scene is
  only added to the library: nothing is selected or applied, and a running
  connection is unaffected. Use the scene from **Profiles** to connect through
  the file's pair. No scene is created when the file has neither address (an
  export from an older Usque) or only the upstream defaults `162.159.198.1` and
  `2606:4700:103::`. When the library already holds 32 scenes, or the new scene
  would exceed the library's size limit, the account is still imported, only
  without a scene; the import editor warns about a full library before you pick
  a file. After adding an account or repairing one, a notice names the saved
  scene. First-run setup creates the scene the same way but shows no notice.
- **Zero Trust:** both `endpoint_v4` and `endpoint_v6` are required
  (`IMPORT_ZERO_TRUST_ENDPOINT_REQUIRED`) and must be an IPv4 and an IPv6
  address. They become this account's registered pair, and any custom override
  or subscription on the account is cleared. **Usque does not check that they
  belong to Cloudflare**, which is the same trust you give an address typed in
  the [Zero Trust endpoint editor](NETWORK_SETTINGS.md#zero-trust-endpoint-editing--zero-trust-端点编辑).
  Because the pair is stored as the registered pair, the Home risk banner for
  hand-typed addresses does not appear. Other accounts are unaffected.
- `endpoint_h2_*` is not applied. Usque has no separate HTTP/2 address: in
  Custom mode HTTP/3 and HTTP/2 use the same pair. The upstream default
  `162.159.198.1` host only serves HTTP/3, so on a network that blocks UDP the
  HTTP/2 fallback fails closed instead of connecting.

**Verification.** A Consumer file is checked with one read-only account status
request (15 s limit). Only a 401, 403 or 404 reply rejects the file
(`IMPORT_CREDENTIALS_REJECTED`); being offline, a timeout or any other reply
still saves it, and a successful reply records the account's tier. Without a
reply the tier is unknown, and a tier recorded earlier for a repaired account
is cleared rather than carried over to the new credentials. A Zero Trust file is never checked over the
network, because no undocumented organization API may be probed.

**Trust model.** The endpoint public key and the endpoint addresses come from
the same file, so the TLS and key-pin checks hold the connection to what the
file says. A hostile file can therefore point the account at any server. This
is why the import editor repeats the warning and why only trusted files should
be imported. Zero Trust accounts whose endpoints are outside Cloudflare's
ranges still fail closed in the experimental L4 proxy mode, as they already
do for a hand-typed address.

## Things to know / 注意事项

- **One registration, two clients.** The device registration in the file is
  shared by Usque and by whatever else uses it. If the two sides hold different
  endpoint keys, a key refresh (the enrollment update call) from one side
  replaces the key registered for the device, and the other side's key stops
  matching. Register a separate device for each client when both must keep
  working.
- **Zero Trust export reveals organization-issued device credentials.** Deleting
  the account in Usque does not revoke the registration. An administrator must
  remove the device in the Zero Trust dashboard.
- **No License Key.** A License Key is neither exported nor imported, so the
  imported account starts without one. Keep your own copy of the key and apply
  it again with **Change License Key** if the account needs it.
- **One file at a time.** There is no batch import and no paste-text import.

## Error codes / 错误码

Messages are fixed text. They never repeat file contents or backend details.

| Code | Meaning |
| --- | --- |
| `IMPORT_CONFIG_INVALID` | not a usable config.json: bad JSON, missing or malformed keys, wrong key type, or contradictory account type |
| `IMPORT_CONFIG_TOO_LARGE` | more than 32 KiB |
| `IMPORT_ZERO_TRUST_TEAM_REQUIRED` | the file is an organization account but no team name was given |
| `IMPORT_ZERO_TRUST_ENDPOINT_REQUIRED` | an organization file lacks `endpoint_v4` or `endpoint_v6` |
| `IMPORT_CREDENTIALS_REJECTED` | Cloudflare answered 401, 403 or 404 for the credentials |
| `IMPORT_IDENTITY_EXISTS` | the target account already has working credentials |
| `ZERO_TRUST_TEAM_INVALID` | the team name is not a valid Cloudflare team name |
| `IDENTITY_PROVIDER_CHANGE_UNSUPPORTED` | the file's account type or organization differs from the account being repaired |

## Implementation notes

- Parsing and export live in `usque-core` (`upstream_config`). The Dart side
  never parses the secret: it sends the file's bytes and wipes them afterwards.
- The wire protocol reuses the provisioning method `IMPORT_SECRET` (value 2) and
  its `warp_secret` field, which now carry the file (at most 32 KiB). The
  capability `warp_config_import` (field 64) advertises support.
- The persisted first-run journal keeps its existing method labels: a Consumer
  import is recorded as `register` and a Zero Trust import as `zeroTrust`. A
  failed import is journaled as `INITIAL_IDENTITY_COMMIT_FAILED`, never as a
  registration failure, because nothing was registered. A first-run import
  that carries a License Key is rejected before anything is journaled. No
  configuration schema change was needed; an imported endpoint is an ordinary
  scene.
- An imported identity is not registered by Usque, so a local failure never
  unbinds or deregisters anything remotely. That is why `license` is dropped.
- Android keeps the secret in the Keystore-backed vault. The Rust library
  converts the file and the vault record in both directions; Kotlin never
  writes the converted export to disk before the user chooses a destination.
- The file pickers return the file's name and bytes, never its path, and wipe
  their buffers after use.
