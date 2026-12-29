<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/branding/usque-readme-banner-dark.png">
    <img src="assets/branding/usque-readme-banner.png" alt="Usque — Cloudflare® WARP® サービスと互換性のある非公式クライアント" width="100%">
  </picture>
</p>

<p align="center">
  <a href="README.md">English</a>
  ·
  <a href="README.zh-CN.md">简体中文</a>
  ·
  <a href="README.zh-Hant.md">繁體中文</a>
  ·
  日本語
  ·
  <a href="README.ko.md">한국어</a>
  ·
  <a href="README.ru.md">Русский</a>
  ·
  <a href="README.fa.md">فارسی</a>
  ·
  <a href="README.tr.md">Türkçe</a>
</p>

<p align="center">
  Windows、macOS、Linux、Android / Android TV 向けの Cloudflare® WARP® サービスと互換性のある非公式クライアントです。<br>
  ネイティブの Flutter インターフェースと Rust 製の MASQUE エンジンで動作します。
</p>

<p align="center">
  <a href="https://github.com/GeorgeXie2333/usque-app/releases/latest"><img alt="最新版をダウンロード" src="https://img.shields.io/github/v/release/GeorgeXie2333/usque-app?style=for-the-badge&label=Download&color=C2500C"></a>
</p>

<p align="center">
  <a href="https://github.com/GeorgeXie2333/usque-app/releases"><img alt="累計ダウンロード数" src="https://img.shields.io/github/downloads/GeorgeXie2333/usque-app/total?color=C2500C"></a>
  <img alt="対応プラットフォーム：Windows、macOS、Linux、Android" src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20Android-555555">
  <a href="LICENSE.md"><img alt="MIT ライセンス" src="https://img.shields.io/badge/license-MIT-C2500C.svg"></a>
</p>

<p align="center">
  <a href="https://trendshift.io/repositories/203867?utm_source=repository-badge&amp;utm_medium=badge&amp;utm_campaign=badge-repository-203867" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/repositories/203867" alt="GeorgeXie2333%2Fusque-app | Trendshift" width="250" height="55"/></a>
</p>

<p align="center">
  <sub>独立したプロジェクトです。Cloudflare, Inc. との提携関係はなく、同社からの支援や推奨も受けていません。</sub>
</p>

<table>
  <tr>
    <td align="center" valign="top">
      <p><strong>Windows</strong></p>
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/usque-windows-home-dark.png">
        <img src="assets/screenshots/usque-windows-home.png" alt="Windows 版 Usque のホーム画面" width="720">
      </picture>
    </td>
    <td align="center" valign="top">
      <p><strong>Android</strong></p>
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/usque-android-connect-dark.gif">
        <img src="assets/screenshots/usque-android-connect.gif" alt="Android 版 Usque の接続の様子" width="280">
      </picture>
    </td>
  </tr>
</table>

<p align="center"><sub>現在のソースから描画した英語インターフェースのプレビューです（サンプルデータ）。</sub></p>

## 概要

- **パフォーマンス** — Rust 製の MASQUE エンジンが HTTP/3 を使い、HTTP/2 へ自動でフォールバックします。Android と Linux での UDP 一括送受信と UDP セグメンテーションオフロード（Linux/Android GSO、Windows 送信オフロード）、Windows と Android での大きな UDP 送受信バッファを備え、輻輳制御では BBRv2 や実験的な BBRv3 も選べます。
- **VPN とローカルプロキシ** — システム VPN（仮想ネットワークアダプター）、SOCKS5、HTTP プロキシが 1 つの WARP 接続を共有し、同時に使用できます。
- **[WARP の出口地域](docs/WARP_EXIT_REGION.md)** — WARP の出口の国を選べます。通信は Cloudflare WARP に直接つながったままです。一時サーバー（内蔵 IPv6、Proton VPN、VPN Gate、Firefox IP Protection）は接続の確立にだけ使われ、その後切断されるため、チェーンプロキシと違って第三者が通信を中継しません。接続がお使いのネットワークに戻ると通信を開始し、その後に出口の国を確認します。異なる場合は別のサーバーで再接続します。**ホーム**で出口の場所を選ぶとすばやく切り替えられ、**プロキシ**やシーンでも設定できます。一時サーバーを手動で選ぶと、接続時に測定したサーバーの地域が表示されます。
- **チェーンプロキシ** — WARP の先に OpenVPN、WireGuard、Proton VPN、VPN Gate、HTTP、SOCKS5 の出口を追加できます。
- **ルーティングと広告ブロック** — ドメインと CIDR に対する DIRECT／REJECT／PROXY ルール、Ads、国別の直結ルーティング。
- **暗号化 DNS** — WARP 出口と直結規則の問い合わせに DoH または DoT を使用できます。
- **ネットワーク診断** — 遅延、パケットロス、直近 60 秒の推移。詳細検査は確認後にのみ実行します。
- **シーン** — よく使うネットワーク設定を **プロファイル** に保存して切り替えられます。
- **エンドポイントサブスクリプション** — WARP アカウント種別（**Free**、**WARP+**、**Zero Trust**）ごとに HTTPS テキストの MASQUE エンドポイント一覧を取り込み、実際のハンドシェイク遅延を計測して、**プロファイル** や **ホーム** から素早く切り替えたりシーンに紐付けたりできます（[詳細](docs/ENDPOINT_SUBSCRIPTIONS.md)）。
- **プライバシー** — サーバー公開鍵の検証を必須とし、認証情報は OS の資格情報ストアに保存し、診断はローカルで生成して機密情報を除去します。利用状況の分析はありません。
- **プラットフォーム連携** — デスクトップのトレイやショートカット（Windows、Linux、macOS）、Android のクイック設定タイルと TV のリモコン操作。21 言語とライト・ダークテーマ。

## 画面

<table>
  <tr>
    <td align="center" valign="top" width="25%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/usque-gallery-scenes-dark.png">
        <img src="assets/screenshots/usque-gallery-scenes.png" alt="プロファイルのシーン一覧" width="200">
      </picture>
      <br><strong>シーン</strong>
      <br><sub>保存したネットワーク設定を切り替え</sub>
    </td>
    <td align="center" valign="top" width="25%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/usque-gallery-chain-dark.png">
        <img src="assets/screenshots/usque-gallery-chain.png" alt="WireGuard 出口を使うチェーンプロキシ" width="200">
      </picture>
      <br><strong>チェーンプロキシ</strong>
      <br><sub>OpenVPN・WireGuard・プロキシの出口</sub>
    </td>
    <td align="center" valign="top" width="25%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/usque-gallery-routing-dark.png">
        <img src="assets/screenshots/usque-gallery-routing.png" alt="ルーティングルールを含むバイパス設定" width="200">
      </picture>
      <br><strong>バイパス設定</strong>
      <br><sub>ルールで直結・ブロック・プロキシ</sub>
    </td>
    <td align="center" valign="top" width="25%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/usque-gallery-quality-dark.png">
        <img src="assets/screenshots/usque-gallery-quality.png" alt="ネットワーク品質ページ" width="200">
      </picture>
      <br><strong>ネットワーク品質</strong>
      <br><sub>遅延、パケットロス、スループット</sub>
    </td>
  </tr>
</table>

## しくみ

アプリは、オンにした VPN またはプロキシを通じて Usque に接続します。Usque は通信を MASQUE で WARP へ運び、そのままインターネットへ、または任意のチェーン出口を経由して送り出します。明示的な直結規則に一致した通信は、代わりに現在のネットワークを通ります。

```mermaid
flowchart LR
  apps["アプリとシステムの通信"]
  usque(["Usque"])
  warp["WARP"]
  chain["任意のチェーン出口<br/>OpenVPN · WireGuard<br/>Proton VPN · VPN Gate<br/>HTTP · SOCKS5"]
  local["現在のネットワーク"]
  net(("インターネット"))

  apps -->|"VPN/TUN<br/>SOCKS5 · HTTP"| usque
  usque -->|"MASQUE<br/>HTTP/3 · HTTP/2"| warp
  warp --> net
  warp -.-> chain -.-> net
  usque -.->|"直結規則"| local -.-> net

  classDef brand fill:#C2500C,stroke:#C2500C,color:#ffffff
  class usque brand
```

## ダウンロード

**v0.4.1** — WARP の出口地域の選択、都市別の Proton VPN サーバー検索、指定した国での VPN Gate サーバーの自動選択に対応しました。Windows ではアプリごとに直接接続を設定できます。旧版では新しい設定を読み込めないため、更新前にデータと認証情報をバックアップしてください。

| プラットフォーム | 最低 OS 要件 | パッケージ |
| --- | --- | --- |
| Windows | Windows 10 2004、ビルド 19041 | x64-v2 または ARM64 の EXE インストーラー |
| macOS | macOS 13 以降 | Apple Silicon（arm64）用と Intel（x86_64）用 DMG |
| Linux（v0.3.3 以降） | Ubuntu 22.04+、Debian 12+、サポート中の Fedora、systemd | amd64 または arm64 の AppImage、deb、rpm |
| Android / Android TV | Android 8.0、API 26 | arm64-v8a、x86_64、armeabi-v7a の APK、またはユニバーサル APK |

Windows x64 には **x86-64-v2** 対応 CPU が必要で、ARM64 Windows にはネイティブ ARM64 パッケージを使用します。Android の ABI が不明な場合は、3 種類の ABI をすべて含む、サイズの大きいユニバーサル APK を使用できます。各リリースにはアプリ内更新専用の Windows MSI も 2 個含まれます。Windows を手動でインストールする場合は EXE を使用してください。

> [!IMPORTANT]
> **正式なパッケージは [GitHub Releases](https://github.com/GeorgeXie2333/usque-app/releases) からのみダウンロードしてください。** Pull Request の成果物、ローカルビルド、タグのないバイナリは正式リリースではありません。
>
> **インストール前に検証してください。** パッケージの SHA-256 を `SHA256SUMS` と GitHub に表示されるファイルのダイジェストに照合し、リリースノートに記載された署名者のフィンガープリントも確認してください。Linux では Ed25519 署名付きマニフェストも検証してください。いずれかが一致しない場合は、インストールを中止してください。
>
> **警告を回避しないでください。** 1.0 より前の Windows、macOS、Android パッケージは、プロジェクトで管理する固定の自己署名証明書を使用します。Windows では発行元が不明という警告が表示されることがあり、macOS DMG は Apple の公証を受けておらず、Android パッケージは Google Play 外からインストールします。警告を回避するためにウイルス対策、Gatekeeper、ファイアウォールを無効にしたり、非公式パッケージに付属する証明書をインポートしたりしないでください。

- **アップグレードによる設定の移行は一方向です。** v0.3.2 と v0.3.3 は設定スキーマ 26 を使用します（v0.3.1 のスキーマ 24 から移行）。v0.3.4 はスキーマ 27 へ、v0.3.5 はスキーマ 28 へ、v0.3.6-beta.1 / v0.4.0 はスキーマ 29 を経てスキーマ 30 へ移行し、v0.3.5 以前では読み込めません。旧版の再インストールでは移行を元に戻せないため、アップグレード前に[設定の互換性](docs/INSTALLATION.md#configuration-compatibility-when-upgrading)を確認し、設定をバックアップしてください。
- **Linux：** AppImage の初回 VPN 設定では管理者承認でバックグラウンドサービスを導入します。認証情報にはロック解除済みの Secret Service キーリングが必要です。GNOME/KDE、X11/Wayland、復旧手順とテスト範囲は [Linux デスクトップガイド](docs/LINUX_DESKTOP.md) を参照してください。
- **更新** のダウンロードには確認が必要で、インストールには各プラットフォームのインストーラーを使用します。無人での自動インストールは行いません。
- アップグレード、アンインストール、復旧、Android の開発者確認については[インストールと削除](docs/INSTALLATION.md)、正式な署名に使う証明書については[コード署名](docs/CODE_SIGNING.md)を参照してください。

**[Usque の iOS 版](https://github.com/huangyebiaoke/usque-ios)** は、コミュニティメンバーの @huangyebiaoke が独自にメンテナンスしています。インストール前に IPA ファイルにご自身で署名する必要があります。ビルドと署名の手順はリンク先のリポジトリをご覧ください。

## クイックスタート

1. [検証済みの正式パッケージ](docs/INSTALLATION.md#verify-before-installing)をインストールし、Usque を開きます。
2. 初回起動の権限と利用規約の手順を完了し、個人向け WARP® アカウントを登録します。必要に応じて WARP ライセンスキーを入力するか、usque や他の Usque アプリで作成した `config.json` をインポートします。セットアップが中断された場合は、再登録やインポートの前に保存済みの結果を確認してください。
3. **プロキシ** を開きます。必要に応じて **このデバイスの通信** で **仮想ネットワークアダプター**（Android では **VPN**。macOS では初回設定または **設定** でバックグラウンドサービスを導入）をオンにし、**SOCKS5 プロキシ** / **HTTP プロキシ** は各セクション先頭のスイッチでオンにしてから、**ホーム** で接続します。

Android のセットアップでは任意の通知許可のみを求めます。VPN 出力で接続するときに VPN の許可を求め、別の VPN が切断される場合があります。プロキシのみの接続では求めません。これらのスイッチは即座に反映されます。待ち受けアドレスやポートを編集した場合は、**変更を適用** が必要です。

| 接続方式 | 用途 |
| --- | --- |
| VPN/TUN | Windows、macOS（バックグラウンドサービス導入時）、Linux、Android でバイパス規則と Android のアプリ別設定に従い、システムの通信をトンネル経由にします。 |
| SOCKS5 | 対応するアプリにローカル TCP/UDP プロキシを提供します。DNS は既定でリモート解決を使用します。 |
| HTTP プロキシ | 対応するアプリにローカル HTTP プロキシを提供します。CONNECT による HTTPS 接続も利用できます。 |
| システムプロキシ（Windows/Linux、macOS はバックグラウンドサービス導入時） | Windows、GNOME/KDE/Cinnamon/DDE、または macOS（バックグラウンドサービス導入時）のプロキシ設定を Usque の HTTP プロキシに向けます。HTTP の接続方式を有効にする必要があります。 |

VPN/TUN（Windows、Linux、Android、およびバックグラウンドサービス導入後の macOS）、SOCKS5、HTTP は既定で有効、システムプロキシは無効です。有効な接続方式は 1 つの WARP 接続を共有し、同時に使用できます。すべて無効にしても WARP 接続は維持されますが、アプリの通信には使われません。認証情報はアカウントごとに保存し、一度に接続できるアカウントは 1 つです。ネットワーク設定はすべてのアカウントで共有します。

## 機能の詳細

### パフォーマンスと転送

- **スループット：** エンジンは Android と Linux で UDP を一括送受信（`sendmmsg`/`recvmmsg`）し、UDP セグメンテーションオフロード（Linux/Android の `UDP_SEGMENT`、Windows の `UDP_SEND_MSG_SIZE`）と TUN/プロキシ送信のバッチ処理を使用します。Windows と Android ではより大きな [UDP 送受信バッファ](docs/UDP_RECEIVE_BUFFER.md)を要求し、[HTTP/3 輻輳制御](docs/congestion-control.md)は既定の Cubic のほか、BBRv2、実験的な BBRv3、Reno を選べます。
- **自動の転送方式：** HTTP/3 に自動接続し、失敗時は HTTP/2 にフォールバックします。IPv4 と IPv6 の接続試行で到達可能なエンドポイントを探し、対応するネットワーク変更では H3 接続を移行できます。[経路の動作](docs/h3-path-infrastructure.md)を参照してください。
- **[実験的な L4 モード](docs/L4_PROXY.md)**（手動で有効化）は HTTP/3 経由で TCP をプロキシします。OpenVPN TCP のチェーン出口がない場合、通常の UDP は転送しないため、UDP が必要なアプリは動作しないことがあります。自動モードでは L4 を選びません。

### シーンとアカウント

- **[ローカルの接続シーン](docs/SCENARIOS.md)**は **プロファイル** に保存し、アカウント紐付け、チェーンプロキシ、エンドポイント、エンドポイントの IP 優先設定、転送方式を含みます。適用前に変更を確認でき、直前の切り替えも復元できます。仮想ネットワークアダプターとプロキシのスイッチ、ルーティング、DNS は全体設定を使います。シーンを保存しても現在の接続は変わらず、保存済みと適用済みを区別します。アカウントは **アカウント管理 → アカウント** で管理します。
- **config.json のインポートとエクスポート：** 個人向け WARP® と試験的な Zero Trust のアカウントを、上流の [usque](https://github.com/Diniboy1123/usque) コマンドラインと同じ形式の `config.json` として入出力できます。インポートはアカウントの追加、または欠落・無効なログイン情報の修復に使い、動作中のログイン情報は置き換えません。個人向けインポートでは、ファイル内の非既定エンドポイントは共有エンドポイントを上書きせず、そのアカウントに紐付いた未選択のシーンとして保存します。Zero Trust インポートでは、ファイル内の登録エンドポイントをそのアカウントに適用します。エクスポートは確認後に行われ、認証情報は平文で書き出されます。詳細は[config.json のインポートとエクスポート](docs/CONFIG_IMPORT_EXPORT.md)を参照してください。

### チェーンプロキシ

- **プロキシ → チェーンプロキシ** から、**OpenVPN**、**WireGuard**、[**WireGuard 経由の WARP**](docs/WARP_WIREGUARD.md)、[**Proton VPN**](docs/PROTON_VPN.md)、**VPN Gate**、**HTTP**、**SOCKS5** を WARP の先の出口として選べます。VPN 設定をインポートするかプロキシサーバーを追加し、1 つを選択して適用します。既定では無効です。[チェーンプロキシのガイド](docs/CHAIN_PROXY.md)を参照してください。
- VPN、SOCKS5、HTTP は同じ最終出口を使用します。明示的な直結規則は引き続き適用されます。
- ネイティブ Proton VPN は WireGuard UDP 出口に対応します（Windows、Linux、Android ではアカウントサインイン、TOTP 二段階認証、人間認証パズル付きのゲスト登録に対応し、macOS では通常アカウントのサインインのみ対応します）。詳細は [Proton VPN ガイド](docs/PROTON_VPN.md)を参照してください。

### ルーティング、ブロック、DNS

- フルトンネル VPN、トンネル内 DNS、Kill Switch、LAN アクセス、[DIRECT／REJECT／PROXY ルールと Ads](docs/ROUTING.md)。ドメインと CIDR は具体的な例外に対応し、保存前に競合を確認します。
- **設定 → 振り分け設定** で[サービスや MRS ルールセットごとに](docs/GROUP_ROUTING.md) WARP の国またはチェーンプロキシを選択できます。ホームの **グループ別の出口** に確認状況と予備の出口が表示されます。
- ホストやサブネットを追加し、ルールの重複や Fake-IP の例外を確認できます。新規インストールでは初回に完全版を提案します。購読を承認すると自動更新が始まります。更新時は既存の DNS 設定を引き継ぎます。
- 接続が安定している間、カスタムルールの変更は再接続せず新しいフローに適用されます。既存の TCP／CONNECT 接続と使用中の UDP 宛先は経路を維持します。適用結果で保留や失敗を確認してください。
- 広告ブロックを有効にして適用するとルールを自動準備し、アプリ実行中は 7 日ごとに更新を確認します。再接続せず新しいリクエストに適用され、**ルールの詳細** で状態・提供元・手動更新を確認できます。
- 任意の国別直結ルーティング。選択した国の GeoIP データと全体の GeoSite カタログを別々にダウンロードします。ドメイン名が見える場合はドメイン規則、それ以外は IP 規則で判定し、分類できない宛先はトンネル経由のままにします。
- [WARP 出口 DNS](docs/WARP_DNS.md) をカスタマイズ：**設定 → 高度なネットワーク設定 → WARP DNS** を開き、通常の DNS、DoH、DoT を選んで **変更を適用** します。DNS を変更すると接続中のセッションを再接続します。最終チェーン出口は独自の DNS 方針を維持します。

### 診断

- ローカルの[ネットワーク診断](docs/network-doctor.md)と **ネットワーク品質** ページ。遅延、パケットロスと測定の可否、キュー、直近 60 秒の推移を表示します。**標準** 検査はローカル状態の読み取りのみです。**詳細** 検査は確認後にテストリクエストを送信します。

### デスクトップと Android

- **デスクトップ（Windows、Linux、macOS）：** Windows ではタスクトレイ（状態バッジ、仮想ネットワークアダプターとシステムプロキシのスイッチ）、バックグラウンド時のシステム通知（5 秒以上続く再接続、接続エラー、中断後の復旧）、単一インスタンス、起動時の自動実行、ウィンドウを閉じてトレイへ最小化する機能、ウィンドウ位置の記憶に対応します。**Ctrl+1～4** でページ切替、**Ctrl+S** で変更適用、**F5** で VPN Gate または診断を更新します（[トレイとキーボード操作](docs/INSTALLATION.md#tray-and-keyboard-controls)）。Linux は GNOME/KDE/Cinnamon/DDE 連携と systemd バックグラウンドサービスに対応し、macOS はウィンドウ位置・サイズを保持してネイティブメニューバーと連携します。
- **Android：** クイック設定タイル、ランチャーのショートカット、再起動後の復帰、TV のリモコン操作。
- **Android のアプリごとのプロキシ** は、アカウントに関係なくアプリ全体に適用されます。**すべてのアプリが VPN を使用**、**選択したアプリのみプロキシ**（新しくインストールしたアプリは手動で選択が必要）、**選択したアプリを除外**（選択したアプリは Usque の DNS、広告ブロック、ルーティングルールを通らずに直接接続し、新しいアプリを含む他のアプリはすべて VPN を使用）から選べます。各モードは個別のアプリリストを保持します。Android の **VPN 以外の接続のブロック** も有効にしている場合、VPN を使わないアプリはトンネルを迂回するのではなく通信をブロックされます。
- [Windows のアプリごとのプロキシ](docs/DESKTOP_PER_APP.md)では、今回の VPN 接続中に限り、指定したデスクトップアプリの直接接続を許可できます。一覧にないアプリは引き続きトンネルを使います。Kill Switch が有効でも、直接接続先には通常のグローバル IP アドレスが見える場合があります。デュアルスタックの CONNECT-IP トンネル、トンネル経由の DNS、Kill Switch、および Windows で IPv4 と IPv6 の両方のルーティングポリシーが有効であることが必要です。一覧を保存しただけでは経路は変わりません。
- **全プラットフォーム：** 21 言語とライト・ダークテーマに対応しています。

## プライバシーとセキュリティ

- **サーバーの検証。** WARP サーバーの公開鍵は登録済みの鍵と一致する必要があります。検証を省略する設定はありません。
- **認証情報の保護。** 認証情報は Windows 資格情報マネージャー、macOS キーチェーン、Linux の Secret Service キーリング、または Android Keystore に保存します。Windows、Linux、macOS（任意のバックグラウンド Agent 導入時）では別の Agent が特権を必要とするネットワーク操作を行い、Android では専用プロセスで VPN を実行します。
- **ローカルのプロキシ。** プロキシの待ち受けは既定でループバックのみです。SOCKS5 と HTTP は任意のユーザー名・パスワード認証に対応し、認証情報を設定しなければ認証を要求しません。プロキシのみのモードでは、システム全体を対象とする VPN Kill Switch は提供されません。
- **分析なし。** 診断はローカルで生成し、機密情報を除去します。利用状況の分析や自動アップロードは行わず、品質履歴はメモリ内にのみ保持します。ログの既定レベルは INFO で、保存上限は 7 日または 20 MiB です。認証情報や未処理の診断バンドルを公開 Issue に投稿しないでください。脆弱性は [SECURITY.md](SECURITY.md) の手順で非公開報告してください。

### 制限

- Android のアプリ内 Kill Switch は、VPN プロセスの終了後には通信を保護できません。VPN Gate で接続を継続できない障害が起きた場合も、接続は終了します。VPN 終了後もアプリの通信をブロックするには、システムの **常時接続 VPN** と **VPN 以外の接続のブロック** の両方を有効にしてください。[Android のセットアップ](docs/INSTALLATION.md#android-and-android-tv)を参照してください。
- 複数の経路を束ねて帯域幅を増やすことはできません。HTTP/2 のパケットロスや PMTU など、利用できない品質指標があります。ローカル診断では通信漏れを検出できません。

### DNS のプライバシー

- **直結規則は既定で現在のネットワークの DNS を使用します。** 国別規則とカスタムドメインによる直結では、既定で **現在のネットワークの DNS** を使用します。規則に一致したドメインの問い合わせは、VPN の外側にある現在のネットワークの DNS サーバーへ送られます。代わりに **DoH** では完全な HTTPS URL、**DoT** ではサーバー名とポートを指定できます。新しい下書きには Cloudflare が入力され、保存済みのカスタム設定は維持されます。そのリゾルバーが問い合わせを受け取り、接続失敗時に平文 DNS へ切り替えることはありません。[設定手順と例](docs/encrypted-direct-dns.md)を参照してください。
- **その他のリモート VPN 問い合わせ** には WARP トンネルまたは選択した最終チェーン出口を使用します。HTTP/SOCKS5 のチェーン DNS は、既定でそのプロキシ経由の TLS 検証付き Cloudflare® DoH を使用します。カスタム DNS や既定値以外の継承 DNS は TCP DNS を維持します。この 2 種類の出口では、アプリが選んだリゾルバーへの UDP/53 問い合わせを、同じリゾルバーへの TCP 問い合わせに変換します。物理ネットワークの DNS にはフォールバックしません。[チェーン DNS の選択肢](docs/CHAIN_PROXY.md#http-and-socks5-exits--http-与-socks5-出口)を参照してください。
- **アプリが独自の暗号化 DNS を使用すると**、Usque にはドメイン名が見えないため、直結ルーティングには IP 規則を使用します。
- 切断中の規則ダウンロードも、Android の Lockdown と Windows に残る Kill Switch の制約に従います。

### 実験的な機能と未対応の範囲

[Zero Trust 登録](docs/ZERO_TRUST_EXPERIMENTAL.md)は実験的な機能です。組織の ID を使って MASQUE インターネットトンネルを構成しますが、Cloudflare One™ Client の全機能との互換性は提供しません。
iOS、アプリストアでの配布、公開 CLI は今回のリリース範囲に含まれません。

Zero Trust アカウントでは高度なネットワーク設定でプライベート CIDR とドメイン別 DNS を有効にして接続を開始できます。WARP-to-WARP の着信は既定で無効です。受信する端末ごとに対象のアカウントで有効にしてください。

デスクトップ版の設定 → [Cloudflare Tunnel](docs/CLOUDFLARE_TUNNEL.md) でプライベートネットワークやウェブサイトの共有を設定できます。共有は既定で無効で、アプリ終了時に停止します。初めて開始する前に、同じ画面で「署名済みコネクタをダウンロード」を選んでください。

### macOS

正式な macOS パッケージ（macOS 13 以降向けの Apple Silicon `arm64` および Intel `x86_64` 用 DMG）は、プロジェクトの自己署名証明書を用いて [GitHub Releases](https://github.com/GeorgeXie2333/usque-app/releases) で公開されています（Apple の公証は未取得です）。

- **システム全体の TUN/VPN とシステムプロキシ（v0.4.0 以降）：** 初回設定または **設定** で macOS バックグラウンドサービスを導入すると、システム全体の TUN/VPN（PF 保護と DNS/経路の復旧を含む）とシステムプロキシを利用できます。バックグラウンドサービス未導入でも、ローカル HTTP / SOCKS5 プロキシをそのまま利用できます。
- **1 回のキーチェーン承認：** アカウントと共有シークレットは 1 つのキーチェーン保管庫鍵で暗号化されるため、更新後の承認は項目ごとではなく 1 回で済みます。
- **Proton VPN：** 通常アカウントでのサインイン、認証コード、保存済みアカウント管理に対応しています。ゲスト登録と内蔵認証ブラウザーは macOS には含まれないため、ブラウザー認証が必要な場合は Proton の WireGuard 設定をインポートして利用してください。
- **機能状況：** プラットフォーム別の機能詳細と実機テスト状況は、[macOS 機能対応表](docs/MACOS_WINDOWS_PARITY.md)、[インストールガイド](docs/INSTALLATION.md#choose-a-package)、[macOS テストチェックリスト](docs/MACOS_QA_CHECKLIST.md)を参照してください。

## 既定のネットワーク設定

| 設定 | 既定値 |
| --- | --- |
| 個人向けエンドポイントの選択 | 自動選択。既存の設定はカスタムを維持 |
| 保存済みカスタム IPv4 エンドポイント | `162.159.198.2` |
| 保存済みカスタム IPv6 エンドポイント | `2606:4700:103::2` |
| ポート / SNI | `443` / `speed.cloudflare.com` |
| トランスポート | 自動: HTTP/3、次に HTTP/2 |
| HTTP/3 輻輳制御 | `cubic`。BBRv2、実験的な BBRv3、`reno` も選択可能 |
| MASQUE 多重化接続数 | `1`。HTTP/2 と HTTP/3 / L4 で `1～8` を手動入力可能 |
| QUIC UDP 送受信バッファ | Windows/Android の H3 と L4 で送受信それぞれ [2 MiB を目標](docs/UDP_RECEIVE_BUFFER.md)として要求。実際の容量は OS に依存 |
| TUN MTU | `1280` |
| フォールバック DNS | `1.1.1.1`、`2606:4700:4700::1111` |
| SOCKS5 | `127.0.0.1:1080`、`[::1]:1080` |
| HTTP プロキシ | `127.0.0.1:8080`、`[::1]:8080` |

<details>
<summary><strong>プロキシ、エンドポイント、輻輳制御の変更が反映される時期</strong></summary>

<br>

プロキシのアドレスとポートの編集は、変更を適用するまで下書きです。プロキシ DNS は既定で現在の出口を使用します。高度な設定で [WARP DNS](docs/WARP_DNS.md)、またはチェーン設定で最終出口の DNS を設定します。プロキシ画面に DNS の設定項目はありません。旧バージョンで保存したプロキシ DNS の設定は引き続き有効です。

高度な設定のリセットは既定値を下書きに読み込むだけで、即座には適用しません。

**高度なネットワーク設定 → MASQUE 多重化接続数** に **1～8**（既定値 **1**）を入力し、**変更を適用** します。接続数を変更すると再接続します。異なるフローを複数の MASQUE 接続に分散し、各フローは同じ接続を使い続けます。HTTP/2、HTTP/3 CONNECT-IP と L4（HTTP/3 TCP CONNECT）に適用されます。[接続の動作](docs/NETWORK_SETTINGS.md#parallel-masque-connections)を参照してください。

高度なネットワーク設定の自動選択は、アカウントで利用可能なエンドポイントへの接続を並行して試みます。カスタムでは手動のアドレスを維持します。ポートと SNI はどちらでも編集できます。[自動エンドポイント選択](docs/NETWORK_SETTINGS.md#automatic-endpoints--自动选择端点)を参照してください。

Zero Trust は初期状態で登録時のアドレスを使用します。高度なネットワーク設定で **Zero Trust エンドポイントを編集** を選び、赤い全画面の警告を読み、リスクと利用権限を確認してから IPv4/IPv6 を編集し、**変更を適用** します。リセットは登録時のアドレスを下書きに戻し、再ログインはカスタムアドレスを削除して登録時のアドレスを復元します。選択中のアカウントにカスタム Zero Trust アドレスがある場合、または現在の ZT 接続がそれを使用している間は、ホームに閉じられないリスク警告が表示されます。

輻輳制御の変更は保存され、次の手動接続または再試行で有効になります。現在のセッションとその自動再接続には適用されません。HTTP/2 はシステムの TCP を使用します。[HTTP/3 輻輳制御](docs/congestion-control.md)を参照してください。

</details>

## 文書と開発

セットアップや実用的な手順は [Wiki](https://github.com/GeorgeXie2333/usque-app/wiki/Home) から始めてください。[文書一覧](docs/README.md)にはすべての参考資料があります。技術文書の多くは英語です。

| 知りたいこと | 参照先 |
| --- | --- |
| インストール、更新、削除、復旧 | [インストール](docs/INSTALLATION.md) |
| ネイティブ Proton のゲスト／アカウント設定 | [Proton VPN ガイドと現在の制限](docs/PROTON_VPN.md) |
| WARP 経由で Proton VPN に接続 | [WireGuard over MASQUE チュートリアル](https://github.com/GeorgeXie2333/usque-app/wiki/Proton-VPN-over-MASQUE) |
| ローカル品質検査の意味 | [Network Doctor](docs/network-doctor.md) |
| 変更を安全にビルド・テスト | [貢献ガイド](CONTRIBUTING.md) |
| Codex または Claude Code で開発に参加する | [Usque App 開発スキル](plugins/usque-app/README.md) |
| 実装と検証の状況 | [実装状況](docs/IMPLEMENTATION.md) |
| 正式リリースの保守 | [リリース手順](docs/RELEASE.md) |

貢献ガイドに記載された固定バージョンのツールチェーンと、変更範囲に応じた検査を使用してください。開発用 PC で安全に実行できるのはコンパイル確認と決定論的なテストまでです。開発パッケージのインストールや VPN ライフサイクルの検証には、指定された隔離環境が必要です。

## 上流プロジェクトとライセンス

プロトコルの動作は [Diniboy1123/usque](https://github.com/Diniboy1123/usque) を参考にしています。このリポジトリは相互運用性テスト用に、そのクライアントのスナップショットを `oracle/go` に保存しています。Flutter UI と Rust エンジンは新たに実装したものです。上流の著作権表示はライセンスに残しています。

本プロジェクトのソースは [MIT](LICENSE.md) ライセンスです。サードパーティのコンポーネントはそれぞれのライセンスを維持します。任意の[チェーンプロキシ](docs/CHAIN_PROXY.md)は、MPL-2.0 の OpenVPN 3 Core と Apache-2.0 の Mbed TLS を組み込みます。対応するソース、レビュー済みのパッチ、ライセンス本文は `third_party` に含まれ、アプリの VPN Gate ページからライセンス表示を確認できます。WireGuard は BoringTun 0.7.1（BSD-3-Clause）、ローカル SVG アイコンは flutter_svg 2.5.1（MIT）を使用します。これらのライセンス表示もアプリのライセンス一覧に含まれています。

独立実装の Proton SRP は Proton go-srp（MIT）を参照しています。[著作権表示とライセンス全文](apps/usque_gui/assets/licenses/proton-srp.txt)はソース、テストベクトル、アプリのライセンス一覧に保持されています。

## Star History

<p align="center">
  <a href="https://star-history.com/#GeorgeXie2333/usque-app&Date">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=GeorgeXie2333/usque-app&type=Date&theme=dark">
      <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/svg?repos=GeorgeXie2333/usque-app&type=Date">
      <img alt="Star History チャート" src="https://api.star-history.com/svg?repos=GeorgeXie2333/usque-app&type=Date">
    </picture>
  </a>
</p>

---

<sub>Usque は独立したプロジェクトです。Cloudflare, Inc. との提携関係はなく、同社からの支援や推奨も受けていません。個人向け WARP サービスの利用には、引き続き Cloudflare の利用規約とプライバシーポリシーが適用されます。Cloudflare、WARP および Cloudflare One は、米国およびその他の法域における Cloudflare, Inc. の商標または登録商標です。</sub>
