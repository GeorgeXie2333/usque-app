<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/branding/usque-readme-banner-dark.png">
    <img src="assets/branding/usque-readme-banner.png" alt="Usque — 相容 Cloudflare® WARP® 服務的非官方用戶端" width="100%">
  </picture>
</p>

<p align="center">
  <a href="README.md">English</a>
  ·
  <a href="README.zh-CN.md">简体中文</a>
  ·
  繁體中文
  ·
  <a href="README.ja.md">日本語</a>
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
  相容 Cloudflare® WARP® 服務的非官方用戶端，支援 Windows、macOS、Linux 與 Android / Android TV，<br>
  採用原生 Flutter 介面與 Rust MASQUE 引擎。
</p>

<p align="center">
  <a href="https://github.com/GeorgeXie2333/usque-app/releases/latest"><img alt="下載最新版本" src="https://img.shields.io/github/v/release/GeorgeXie2333/usque-app?style=for-the-badge&label=Download&color=C2500C"></a>
</p>

<p align="center">
  <a href="https://github.com/GeorgeXie2333/usque-app/releases"><img alt="總下載量" src="https://img.shields.io/github/downloads/GeorgeXie2333/usque-app/total?color=C2500C"></a>
  <img alt="平台：Windows、macOS、Linux、Android" src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20Android-555555">
  <a href="LICENSE.md"><img alt="MIT 授權" src="https://img.shields.io/badge/license-MIT-C2500C.svg"></a>
</p>

<p align="center">
  <a href="https://trendshift.io/repositories/203867?utm_source=repository-badge&amp;utm_medium=badge&amp;utm_campaign=badge-repository-203867" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/repositories/203867" alt="GeorgeXie2333%2Fusque-app | Trendshift" width="250" height="55"/></a>
</p>

<p align="center">
  <sub>獨立專案，與 Cloudflare, Inc. 無隸屬、贊助或背書關係。</sub>
</p>

<table>
  <tr>
    <td align="center" valign="top">
      <p><strong>Windows</strong></p>
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/usque-windows-home-dark.png">
        <img src="assets/screenshots/usque-windows-home.png" alt="Usque Windows 首頁" width="720">
      </picture>
    </td>
    <td align="center" valign="top">
      <p><strong>Android</strong></p>
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/usque-android-connect-dark.gif">
        <img src="assets/screenshots/usque-android-connect.gif" alt="Usque Android 連線過程" width="280">
      </picture>
    </td>
  </tr>
</table>

<p align="center"><sub>以下為使用範例資料算繪的英文介面預覽。</sub></p>

## 概覽

- **效能** — Rust 編寫的 MASQUE 引擎，基於 HTTP/3 並自動回退到 HTTP/2；支援 Android/Linux 批次收發與 UDP 分段卸載（Linux/Android GSO、Windows 傳送卸載），Windows 與 Android 申請更大的 UDP 收發緩衝，擁塞控制可選 BBRv2 和實驗性 BBRv3。
- **VPN 與本機代理** — 系統 VPN（虛擬網卡）、SOCKS5 和 HTTP 代理共用一條 WARP 連線，可以同時使用。
- **[WARP 出口地區](docs/WARP_EXIT_REGION.md)** — 選擇 WARP 的出口國家。流量始終直連 Cloudflare WARP：輔助節點（內建 IPv6、Proton VPN、VPN Gate 或 Firefox IP Protection）只用於建立連線，隨後中斷；與鏈式代理不同，沒有第三方節點轉送你的流量。連線遷回你的網路後即開始承載流量，隨後驗證出口國家，不符時自動切換到其他輔助節點並重新連線。在**首頁**點選出口位置即可快速切換，也可在**代理**或場景中設定。也可手動指定輔助節點，查看建立連線時測得的節點地區。
- **鏈式代理** — 在 WARP 之後經 OpenVPN、WireGuard、Proton VPN、VPN Gate、HTTP 或 SOCKS5 出口存取網路。
- **分流與廣告攔截** — 針對網域名稱和 CIDR 的 DIRECT／REJECT／PROXY 規則、Ads 廣告攔截和依國家直連。
- **加密 DNS** — WARP 出口和直連規則的網域名稱查詢都可以使用 DoH 或 DoT。
- **網路診斷** — 延遲、封包遺失和最近 60 秒趨勢；深度檢查需要你確認後才會執行。
- **情境** — 在 **設定檔** 頁儲存常用網路設定並隨時切換。
- **端點訂閱** — 依 WARP 帳戶類型（**Free**、**WARP+**、**Zero Trust**）匯入 HTTPS 純文字 MASQUE 端點清單，支援真實握手測速，可在 **設定檔** 和 **首頁** 快速切換端點並與情境動態繫結。請參閱[端點訂閱說明](docs/ENDPOINT_SUBSCRIPTIONS.md)。
- **隱私** — 強制驗證伺服器公鑰，認證資料存放在系統認證資料庫，診斷在本機產生並移除敏感資訊，不做使用統計。
- **平台整合** — 桌面端系統匣與快捷鍵（Windows、Linux、macOS）、Android 快速設定圖塊和電視遙控器導覽；21 種語言，淺色、深色主題。

## 介面一覽

<table>
  <tr>
    <td align="center" valign="top" width="25%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/usque-gallery-scenes-dark.png">
        <img src="assets/screenshots/usque-gallery-scenes.png" alt="設定檔頁的情境清單" width="200">
      </picture>
      <br><strong>情境</strong>
      <br><sub>切換已儲存的網路設定</sub>
    </td>
    <td align="center" valign="top" width="25%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/usque-gallery-chain-dark.png">
        <img src="assets/screenshots/usque-gallery-chain.png" alt="使用 WireGuard 出口的鏈式代理" width="200">
      </picture>
      <br><strong>鏈式代理</strong>
      <br><sub>OpenVPN、WireGuard 與代理出口</sub>
    </td>
    <td align="center" valign="top" width="25%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/usque-gallery-routing-dark.png">
        <img src="assets/screenshots/usque-gallery-routing.png" alt="帶分流規則的分流設定" width="200">
      </picture>
      <br><strong>分流設定</strong>
      <br><sub>按規則直連、攔截或代理</sub>
    </td>
    <td align="center" valign="top" width="25%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/usque-gallery-quality-dark.png">
        <img src="assets/screenshots/usque-gallery-quality.png" alt="網路品質頁面" width="200">
      </picture>
      <br><strong>網路品質</strong>
      <br><sub>延遲、封包遺失與吞吐量</sub>
    </td>
  </tr>
</table>

## 運作原理

應用程式透過你開啟的 VPN 或代理接入 Usque。Usque 經 MASQUE 將流量送到 WARP，再直接存取網路，或經可選的鏈式出口離開。明確指定的直連規則會讓匹配的流量改走目前網路。

```mermaid
flowchart LR
  apps["應用程式與系統流量"]
  usque(["Usque"])
  warp["WARP"]
  chain["可選鏈式出口<br/>OpenVPN · WireGuard<br/>Proton VPN · VPN Gate<br/>HTTP · SOCKS5"]
  local["目前網路"]
  net(("網際網路"))

  apps -->|"VPN/TUN<br/>SOCKS5 · HTTP"| usque
  usque -->|"MASQUE<br/>HTTP/3 · HTTP/2"| warp
  warp --> net
  warp -.-> chain -.-> net
  usque -.->|"直連規則"| local -.-> net

  classDef brand fill:#C2500C,stroke:#C2500C,color:#ffffff
  class usque brand
```

## 下載

**v0.4.1** — 支援選擇 WARP 出口地區、依城市瀏覽 Proton VPN 節點，並讓 VPN Gate 在指定國家自動選擇節點。Windows 新增個別應用程式直連。升級前請備份資料及認證資訊，舊版無法讀取新版設定。

| 平台 | 最低系統 | 安裝套件 |
| --- | --- | --- |
| Windows | Windows 10 2004，Build 19041 | x64-v2 或 ARM64 安裝程式 EXE |
| macOS | macOS 13 或以上版本 | Apple Silicon（arm64）及 Intel（x86_64）DMG |
| Linux（自 v0.3.3 起） | Ubuntu 22.04+、Debian 12+、受支援的 Fedora；systemd | amd64 或 arm64 的 AppImage、deb 或 rpm |
| Android / Android TV | Android 8.0，API 26 | arm64-v8a、x86_64 或 armeabi-v7a APK，或通用 APK |

Windows x64 需要支援 **x86-64-v2** 的 CPU；ARM64 Windows 使用原生 ARM64 安裝套件。不清楚 Android 裝置架構時，可使用體積更大、包含全部三種 ABI 的通用 APK。每個版本另有兩個僅供應用程式內更新使用的 Windows MSI 檔案；手動安裝 Windows 版請使用 EXE。

> [!IMPORTANT]
> **請僅從 [GitHub Releases](https://github.com/GeorgeXie2333/usque-app/releases) 下載正式安裝套件。** Pull Request 建置、本機建置及未加標籤的二進位檔案均非正式發佈。
>
> **安裝前先驗證。** 將套件 SHA-256 與 `SHA256SUMS` 及 GitHub 顯示的檔案校驗值比對，再驗證發行說明中的簽署者指紋；Linux 還需驗證 Ed25519 簽章清單。任何一項不一致都應停止安裝。
>
> **不要繞過安全警告。** 1.0 之前的 Windows、macOS 和 Android 安裝套件均使用專案自行管理的固定自我簽署憑證：Windows 可能顯示「未知發佈者」警告，macOS DMG 未經 Apple 公證，Android 安裝套件亦不經 Google Play 發佈。請勿透過關閉防毒軟體、Gatekeeper、防火牆或匯入非官方安裝套件憑證來繞過警告。

- **升級會單向遷移設定。** v0.3.2 和 v0.3.3 使用設定 schema 26（由 v0.3.1 的 schema 24 遷移而來），v0.3.4 遷移至 schema 27，v0.3.5 遷移至 schema 28，v0.3.6-beta.1 / v0.4.0 經 schema 29 遷移至 schema 30（v0.3.5 及更早用戶端無法讀取）。重新安裝舊版不會逆轉遷移，升級前請先查看[設定相容性](docs/INSTALLATION.md#configuration-compatibility-when-upgrading)並備份設定。
- **Linux：** AppImage 首次使用 VPN 時需要管理員授權安裝背景服務；認證資料依賴已解鎖的 Secret Service 鑰匙串。[Linux 桌面指南](docs/LINUX_DESKTOP.md) 說明 GNOME/KDE、X11/Wayland、復原流程與已測試範圍。
- **更新**下載需要使用者確認，安裝透過平台安裝程式完成，不會未經確認自動安裝。
- 升級、解除安裝、復原及 Android 開發者驗證說明請參閱[安裝指南](docs/INSTALLATION.md)，官方簽署身分請參閱[程式碼簽署策略](docs/CODE_SIGNING.md)。

**[Usque iOS 版](https://github.com/huangyebiaoke/usque-ios)** 由社群成員 @huangyebiaoke 獨立維護。建置及簽署說明請參閱該儲存庫。安裝前須自行簽署 IPA 檔案。

## 快速上手

1. 按[安裝指南](docs/INSTALLATION.md#verify-before-installing)驗證正式安裝套件，安裝後開啟 Usque。
2. 完成首次啟動的權限與條款步驟，然後註冊個人版 WARP® 帳戶（也可以填寫 WARP 授權金鑰），或匯入 usque 及其他 Usque 應用程式產生的 `config.json`。若設定中斷，先檢查已儲存結果再重新註冊或匯入。
3. 開啟 **代理**。依需要在 **本機流量** 中開啟 **虛擬網卡**（Android 為 **VPN**；macOS 需先在引導頁或設定中安裝背景服務），並在各自區段頂部開啟 **SOCKS5 代理** 或 **HTTP 代理**，然後在 **首頁** 連線。

Android 引導只申請可選通知權限，連線需要 VPN 輸出時才申請系統授權，授權可能中斷其他 VPN；僅本機代理連線不申請。這些開關立即生效，監聽位址和連接埠的修改需要按 **套用變更**。

| 連線方式 | 用途 |
| --- | --- |
| VPN/TUN | 在 Windows、macOS（安裝背景服務後）、Linux 和 Android 上讓系統流量經過隧道，並遵循直連規則和 Android 個別應用程式設定。 |
| SOCKS5 | 為支援它的應用程式提供本機 TCP/UDP 代理，預設透過遠端 DNS 查詢網域名稱。 |
| HTTP 代理 | 為支援它的應用程式提供本機 HTTP 代理，也支援透過 CONNECT 存取 HTTPS。 |
| 系統代理（Windows/Linux；macOS 需安裝背景服務） | 將 Windows、GNOME/KDE/Cinnamon/DDE 或 macOS（已安裝背景服務時）的代理設定指向 Usque；需同時啟用 HTTP 代理。 |

Windows、Linux、Android（以及安裝背景服務後的 macOS）預設開啟 VPN/TUN、SOCKS5 和 HTTP，系統代理預設關閉。開啟的出口共用一條 WARP 連線，可以同時使用。全部關閉後，WARP 連線仍會保持，但不再承載任何應用程式流量。每個帳戶單獨儲存認證資料，一次只能使用一個帳戶連線；網路設定由所有帳戶共享。

## 功能詳解

### 效能與傳輸

- **吞吐量：** 引擎在 Android 和 Linux 上批次收發 UDP（`sendmmsg`/`recvmmsg`），啟用 UDP 分段卸載（Linux/Android `UDP_SEGMENT`、Windows `UDP_SEND_MSG_SIZE`），跨平台批次處理就緒的 TUN/代理上行封包，在 Windows 和 Android 上申請更大的 [UDP 收發緩衝](docs/UDP_RECEIVE_BUFFER.md)，並提供[可選的 HTTP/3 擁塞控制](docs/congestion-control.md)：預設 Cubic，另有 BBRv2、實驗性 BBRv3 和 Reno。
- **自動傳輸：** 先嘗試 HTTP/3，失敗時回退到 HTTP/2，並嘗試透過 IPv4 和 IPv6 尋找可達端點；H3 在支援的網路切換情境下可以遷移連線，詳見[路徑行為](docs/h3-path-infrastructure.md)。
- **[實驗性 L4 模式](docs/L4_PROXY.md)**（需手動啟用）透過 HTTP/3 代理 TCP 流量。未啟用 OpenVPN TCP 鏈式出口時，它不轉發一般 UDP 流量，需要 UDP 的應用程式可能無法正常使用。自動模式不會選擇 L4。

### 情境與帳戶

- **[本機網路情境](docs/SCENARIOS.md)**在 **設定檔** 頁儲存帳戶綁定、鏈式代理、端點、端點 IP 偏好與傳輸協定。可預覽後使用，並還原切換前的設定；虛擬網卡與代理開關、分流與 DNS 沿用全域設定。儲存情境不改變目前連線，頁面明確區分已儲存和已套用。帳戶在 **帳戶管理 → 帳戶** 中管理。
- **匯入與匯出 config.json：** 個人版 WARP® 與實驗性 Zero Trust 帳戶都可以匯入、匯出為與上游 [usque](https://github.com/Diniboy1123/usque) 命令列相同格式的 `config.json`。匯入用於新增帳戶或修復缺失、無效的登入資訊，不會取代仍可使用的登入資訊：個人版匯入會將檔案中的非預設端點另存為繫結該帳戶的未選取情境（不直接覆蓋共用端點），Zero Trust 匯入則寫入該帳戶登記的端點。匯出需先確認，認證資料以明文寫入檔案。詳見[匯入與匯出 config.json](docs/CONFIG_IMPORT_EXPORT.md)。

### 鏈式代理

- 在 **代理 → 鏈式代理** 中選擇 **OpenVPN**、**WireGuard**、[**WARP via WireGuard**](docs/WARP_WIREGUARD.md)、[**Proton VPN**](docs/PROTON_VPN.md)、**VPN Gate**、**HTTP** 或 **SOCKS5** 作為 WARP 之後的出口。VPN 設定支援檔案或文字匯入，HTTP/SOCKS5 透過表單新增，儲存後選用並套用。此功能預設關閉，詳見[鏈式代理指南](docs/CHAIN_PROXY.md)。
- VPN、SOCKS5 和 HTTP 共用最終出口，明確指定的直連規則仍然生效。
- 原生 Proton VPN 支援 WireGuard UDP 出口（Windows、Linux 和 Android 支援帳戶登入、TOTP 兩步驟驗證及帶人機拼圖驗證的遊客註冊；macOS 支援一般帳戶登入，不含遊客註冊和內建驗證瀏覽器）。詳見 [Proton VPN 指南](docs/PROTON_VPN.md)。

### 分流、攔截與 DNS

- 全通道 VPN、隧道內 DNS、Kill Switch（斷網保護）、區域網路存取和 [DIRECT／REJECT／PROXY 分流及 Ads 廣告攔截](docs/ROUTING.md)。自訂網域名稱、IP 和 CIDR 支援更具體的例外規則，儲存時檢查衝突。
- 在 **設定 → 群組分流** 中[依服務與 MRS 規則集分流](docs/GROUP_ROUTING.md)，為不同群組選擇 WARP 國家或串連代理。首頁的 **群組出口** 會顯示驗證與備用出口的狀態。
- 在 **我的分流** 新增主機或網段、檢查衝突及設定 Fake-IP 例外。新安裝首次啟用時建議使用完整版，確認訂閱後才會自動更新。升級保留原本的 DNS 選擇。
- 連線穩定時，自訂分流規則直接用於新流量，無需重新連線；已有 TCP／CONNECT 連線和活躍 UDP 目標保持原路徑。請查看套用結果，確認是否仍待套用或套用失敗。
- 開啟廣告攔截並套用後自動準備規則，應用程式執行期間每 7 天檢查更新，新請求無需重新連線即可生效；**規則詳情** 提供狀態、來源和手動更新。
- 可選的依國家直連：單獨下載所選國家的 GeoIP 資料和全域 GeoSite 網域名稱規則。能看到網域名稱時按網域名稱判斷，否則按 IP 判斷；無法辨識的目標繼續走隧道。
- 自訂 [WARP 出口 DNS](docs/WARP_DNS.md)：開啟 **設定 → 進階網路設定 → WARP DNS**，選擇一般 DNS、DoH 或 DoT，再按 **套用變更**。修改 DNS 會重新連線目前工作階段；最終鏈式出口仍使用自己的 DNS 策略。

### 診斷

- 本機[網路診斷](docs/network-doctor.md)和 **網路品質** 頁面，展示延遲、封包遺失率及其測量狀態、佇列和最近 60 秒的趨勢。**標準** 檢查只讀取本機狀態；**深度** 檢查會在你確認後傳送測試請求。

### 桌面與 Android

- **桌面端（Windows、Linux、macOS）：** Windows 系統匣提供狀態標記以及虛擬網卡與系統代理開關；視窗在背景時，如果重新連線超過 5 秒、連線出錯或中斷後恢復，都會彈出系統通知；同時支援單一執行個體、開機啟動、關閉視窗最小化到系統匣、記住視窗位置及快捷鍵（**Ctrl+1～4** 切換頁面，**Ctrl+S** 套用變更，**F5** 重新整理 VPN Gate 或診斷，詳見[系統匣與快捷鍵操作](docs/INSTALLATION.md#tray-and-keyboard-controls)）。Linux 支援 GNOME/KDE/Cinnamon/DDE 桌面整合與 systemd 背景服務；macOS 會保留視窗位置與尺寸並整合系統選單列。
- **Android：** 快速設定圖塊、啟動器捷徑、開機恢復和電視遙控器導覽。
- **Android 個別應用程式代理** 對所有帳戶生效。可選擇 **所有應用程式皆使用 VPN**、**僅代理所選應用程式**（新安裝的應用程式需要手動勾選）或 **略過所選應用程式**（所選應用程式直接連線，不經過 Usque 的 DNS、廣告封鎖與分流規則；其他應用程式包括新安裝的都使用 VPN）。兩種模式各自保存應用程式清單。如果同時啟用了系統的「封鎖未使用 VPN 的連線」，不使用 VPN 的應用程式將無法連線至網路。
- [Windows 個別應用程式代理](docs/DESKTOP_PER_APP.md)可在本次 VPN 連線期間允許指定的桌面程式直接連線。未列出的程式仍會使用通道。即使開啟 Kill Switch，直接連線也可能讓網站看到原本的公用 IP 位址。需要雙棧 CONNECT-IP 通道、通道 DNS 和 Kill Switch，且 Windows 已為 IPv4 和 IPv6 啟用路由原則。只儲存清單不會改變流量走向。
- **全平台：** 提供 21 種語言，以及淺色、深色主題。應用程式內可選擇「繁體中文（香港）」或「繁體中文（台灣）」，分別使用當地用語；本 README 使用通用繁體中文。

## 隱私與安全

- **驗證伺服器。** 強制驗證 WARP 伺服器公鑰，不提供跳過驗證的選項。
- **保護認證資料。** 認證資料儲存在 Windows 認證管理員、macOS 鑰匙圈、Linux Secret Service 鑰匙串或 Android Keystore 中。Windows、Linux 和 macOS（已安裝可選背景 Agent 時）由獨立 Agent 執行需要管理員權限的網路操作；Android 使用獨立的 VPN 處理程序。
- **本機代理。** 代理預設僅供本機使用。SOCKS5 和 HTTP 支援可選的使用者名稱、密碼認證；未設定認證資料時不要求認證。僅使用代理不能提供系統級 VPN 斷網保護。
- **不做統計。** 診斷在本機產生並移除敏感資訊，不進行使用者行為統計，也不自動上傳。網路品質歷史只保留在記憶體中。記錄預設為 INFO，最多保留 7 天或 20 MiB。不要將認證資料或原始診斷包放入公開 Issue；漏洞請透過 [SECURITY.md](SECURITY.md) 私下回報。

### 限制

- Android 應用程式內的斷網保護無法在 VPN 處理程序結束後繼續工作。VPN Gate 無法繼續連線時，也會中斷 VPN。如果需要在 VPN 結束後繼續阻止應用程式連線至網路，請同時開啟系統的「一律啟用 VPN」和「封鎖未使用 VPN 的連線」。操作方法見 [Android 安裝說明](docs/INSTALLATION.md#android-and-android-tv)。
- Usque 不會透過多條路徑疊加頻寬。部分指標無法測量，例如 HTTP/2 的封包遺失率和 PMTU。本機診斷無法偵測流量洩漏。

### DNS 隱私

- **直連規則預設使用目前網路的 DNS。** 依國家及自訂網域名稱直連預設使用 **目前網路的 DNS**：符合規則的網域名稱查詢會傳送給目前網路使用的 DNS 伺服器，位於 VPN 隧道之外。也可以選擇 **DoH** 並填寫完整 HTTPS 位址，或選擇 **DoT** 並填寫伺服器網域名稱和連接埠。新草稿預填 Cloudflare，已儲存的自訂設定保持不變。查詢會傳送給該伺服器；連線失敗時不會改用明文 DNS。詳見[設定步驟與範例](docs/encrypted-direct-dns.md)。
- **其他遠端 VPN 查詢**經由 WARP 隧道或所選的最終鏈式出口解析。使用 HTTP/SOCKS5 鏈式出口時，DNS 預設透過該代理存取經過 TLS 驗證的 Cloudflare® DoH；自訂或繼承的非預設 DNS 則改走 TCP，應用程式發起的 UDP/53 查詢也會轉為送往該解析器的 TCP 請求，不會回退到實體網路 DNS。詳見[鏈式出口 DNS 說明](docs/CHAIN_PROXY.md#http-and-socks5-exits--http-与-socks5-出口)。
- **應用程式自行使用加密 DNS 時**，Usque 看不到網域名稱，此時按 IP 判斷是否直連。
- 中斷連線後下載規則，也仍受 Android 系統封鎖設定和尚未解除的 Windows 斷網保護約束。

### 實驗性功能與支援範圍

[Zero Trust 註冊](docs/ZERO_TRUST_EXPERIMENTAL.md)仍屬實驗性功能：可以用組織身分建立 MASQUE 公開網際網路通道，
但不提供完整的 Cloudflare One™ Client 功能。
主儲存庫目前不發布 iOS 版，也不透過應用程式商店散布或提供公開命令列工具。

Zero Trust 帳號可在進階網路設定中啟用私人 CIDR 和依網域分流的 DNS，主動存取遠端資源。WARP-to-WARP 連入預設關閉，可在每台接收裝置上為目前帳號單獨啟用。

桌面版可在設定 → [Cloudflare Tunnel](docs/CLOUDFLARE_TUNNEL.md) 中分享私人網路或網站。首次啟動分享前，請先在該頁面下載已簽署的連接器。分享預設關閉，結束程式時停止。

### macOS

正式 macOS 安裝套件（適用於 macOS 13 及以上版本的 Apple Silicon `arm64` 和 Intel `x86_64` DMG）在 [GitHub Releases](https://github.com/GeorgeXie2333/usque-app/releases) 發佈，使用專案固定自我簽署憑證（未經 Apple 公證）。

- **系統層級 TUN/VPN 與系統代理（自 v0.4.0 起）：** 在首次引導或 **設定** 中安裝 macOS 背景服務後，即可啟用系統層級 TUN/VPN（含 PF 保護與 DNS/路由復原）和系統代理；未安裝背景服務時仍可直接使用本機 HTTP 和 SOCKS5 代理。
- **單一鑰匙圈授權：** 帳戶與共用認證資料以單一鑰匙圈保險庫金鑰密封儲存，更新應用程式後只需授權一次，無需逐項彈窗。
- **Proton VPN：** 支援一般帳戶登入、驗證器代碼和已儲存帳戶管理，但不包含遊客註冊和內建驗證瀏覽器；若登入需要瀏覽器人機驗證，可改用匯入 Proton WireGuard 設定的方式連線。
- **功能與實測說明：** 平台能力對照與實機測試情況請見 [macOS 功能對照表](docs/MACOS_WINDOWS_PARITY.md)、[安裝指南](docs/INSTALLATION.md#choose-a-package) 與 [macOS 測試清單](docs/MACOS_QA_CHECKLIST.md)。

## 預設網路設定

| 設定 | 預設值 |
| --- | --- |
| 個人版端點模式 | 自動選擇；升級保留已有自訂設定 |
| 儲存的自訂端點 IPv4 | `162.159.198.2` |
| 儲存的自訂端點 IPv6 | `2606:4700:103::2` |
| 連接埠 / SNI | `443` / `speed.cloudflare.com` |
| 傳輸 | 自動：先 HTTP/3，再 HTTP/2 |
| HTTP/3 擁塞控制 | `cubic`；可選擇 BBRv2、實驗性 BBRv3 和 `reno` |
| MASQUE 多工連線數 | `1`；HTTP/2、HTTP/3 / L4 均可手動填寫 `1–8` |
| QUIC UDP 收發緩衝 | Windows/Android 的 H3、L4 均以 [2 MiB 為目標](docs/UDP_RECEIVE_BUFFER.md)申請收發緩衝；實際容量由系統決定 |
| TUN MTU | `1280` |
| 備用 DNS | `1.1.1.1`、`2606:4700:4700::1111` |
| SOCKS5 | `127.0.0.1:1080`、`[::1]:1080` |
| HTTP 代理 | `127.0.0.1:8080`、`[::1]:8080` |

<details>
<summary><strong>代理、端點與擁塞控制的修改何時生效</strong></summary>

<br>

修改代理位址和連接埠後，需要按 **套用變更** 才會提交。代理預設透過目前出口解析：在進階設定中設定 [WARP DNS](docs/WARP_DNS.md)，或在鏈式設定中設定最終出口 DNS。代理頁不再提供 DNS 設定；舊版本儲存的代理 DNS 選擇繼續生效。

進階設定中的重設只會填入預設值，仍需提交才會生效。

開啟 **進階網路設定 → MASQUE 多工連線數**，填寫 **1–8**（預設 **1**），再按 **套用變更**。連線數變更會重新連線；不同流量會分配到不同 MASQUE 連線，同一條流量固定使用一條連線。該設定適用於 HTTP/2、HTTP/3 CONNECT-IP 和 L4（HTTP/3 TCP CONNECT）。詳見[連線行為](docs/NETWORK_SETTINGS.md#parallel-masque-connections)。

進階網路設定的「自動選擇」會同時嘗試連線至帳戶可用的端點；「自訂」保留手動位址。連接埠和 SNI 在兩種模式均可修改。詳見[自動選擇端點](docs/NETWORK_SETTINGS.md#automatic-endpoints--自动选择端点)。

Zero Trust 端點初始使用註冊位址。在進階網路設定中選擇 **編輯 Zero Trust 端點**，閱讀紅色全螢幕警告，勾選確認風險及使用授權後編輯 IPv4/IPv6，再按 **套用變更**。還原預設值會暫存註冊位址；重新登入會恢復註冊位址並移除自訂位址。目前帳戶設定自訂 Zero Trust 位址，或目前 ZT 連線仍在使用自訂位址時，首頁會常駐不可關閉的風險提示。

擁塞控制的更改會儲存，並在下一次手動連線或重試時生效，不影響目前工作階段及其自動重新連線。HTTP/2 使用系統 TCP。詳見 [HTTP/3 擁塞控制](docs/congestion-control.md)。

</details>

## 文件與開發

從 [Wiki 使用指南（簡體中文）](https://github.com/GeorgeXie2333/usque-app/wiki/Home-zh-CN)開始，查找設定步驟與實用教學；完整參考請見[文件索引](docs/README.md)，技術文件目前以英文為主。

| 需要瞭解 | 閱讀文件 |
| --- | --- |
| 安裝、更新、解除安裝與復原 | [安裝指南](docs/INSTALLATION.md) |
| 原生 Proton 遊客／帳戶準備 | [Proton VPN 使用指南與目前限制](docs/PROTON_VPN.md) |
| 透過 WARP 隧道連線 Proton VPN | [WireGuard over MASQUE 教學（簡體中文）](https://github.com/GeorgeXie2333/usque-app/wiki/Proton-VPN-over-MASQUE-zh-CN) |
| 本機網路品質檢查 | [Network Doctor](docs/network-doctor.md) |
| 安全地建置和測試改動 | [貢獻指南](CONTRIBUTING.md) |
| 使用 Codex 或 Claude Code 參與開發 | [Usque App 開發技能](plugins/usque-app/README.md) |
| 實作與驗證狀態 | [實作進度](docs/IMPLEMENTATION.md) |
| 維護正式發佈 | [發佈流程](docs/RELEASE.md) |

請遵循貢獻指南中固定的工具鏈版本，並按改動範圍執行對應檢查。一般開發機僅適合進行編譯檢查和確定性單元測試；安裝開發套件或測試 VPN 生命週期必須在規定的隔離環境中進行。

## 上游與授權

協定與行為參考 [Diniboy1123/usque](https://github.com/Diniboy1123/usque)。本倉庫在 `oracle/go` 中儲存一份快照，供互通測試使用。Flutter 介面與 Rust 引擎為本專案自行實作。上游版權聲明見授權條款。

第一方原始碼採用 [MIT License](LICENSE.md)，第三方元件保留各自授權條款。可選的[鏈式代理](docs/CHAIN_PROXY.md)內嵌 OpenVPN 3 Core（MPL-2.0）和 Mbed TLS（Apache-2.0）。對應原始碼、修補程式和授權文字儲存在 `third_party`；應用程式中的 VPN Gate 頁面可查看原生相依元件的授權聲明。WireGuard 使用 BoringTun 0.7.1（BSD-3-Clause），本機 SVG 圖示使用 flutter_svg 2.5.1（MIT）；相應聲明已納入應用程式授權條款清單。

獨立 Proton SRP 實作參考 Proton go-srp（MIT）；其[版權聲明與完整授權](apps/usque_gui/assets/licenses/proton-srp.txt)保留在原始碼、測試向量及應用程式授權條款清單中。

## Star History

<p align="center">
  <a href="https://star-history.com/#GeorgeXie2333/usque-app&Date">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=GeorgeXie2333/usque-app&type=Date&theme=dark">
      <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/svg?repos=GeorgeXie2333/usque-app&type=Date">
      <img alt="Star History 圖表" src="https://api.star-history.com/svg?repos=GeorgeXie2333/usque-app&type=Date">
    </picture>
  </a>
</p>

---

<sub>Usque 為獨立專案，與 Cloudflare, Inc. 無隸屬、贊助或背書關係。使用個人版 WARP 服務仍須遵守 Cloudflare 的適用條款與隱私政策。Cloudflare、WARP 和 Cloudflare One 是 Cloudflare, Inc. 在美國及其他司法管轄區的商標和/或註冊商標。</sub>
