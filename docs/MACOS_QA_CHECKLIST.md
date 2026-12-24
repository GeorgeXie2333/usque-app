# macOS 測試清單與保留問題

本清單涵蓋 macOS 版本的關鍵功能與待驗收項目：虛擬網卡、系統代理、所有鏈式模式、
Windows 介面比較、預設視窗大小、Zero Trust 回調，以及 Proton 帳戶登入（註：macOS 現已移除
Proton 遊客註冊與內建 CEF 驗證瀏覽器，僅保留歷史檢查記錄供參照）。

「隔離通過」代表使用模擬後端、記憶體憑據、暫存設定檔或本機測試通道；
不代表已使用真實帳號、系統權限或外部 VPN 連線。非互動式背景測試不開啟原生視窗、
瀏覽器或權限提示，不讀寫使用者 Keychain，也不修改本機代理、DNS 或路由。

## 功能驗收

> **最新實測狀態**：維護者已於發佈前及相關提交後，在實機上完成下列功能項目（含系統級 VPN／TUN、代理模式、系統代理、各類鏈式出口、連線場景、Proton 一般帳戶登入、Zero Trust 回調與原生視窗互動）的實測驗證。自 `v0.4.0` 起，正式 DMG 已啟用系統級 VPN（`RELEASE_APPROVED = true`，需安裝隨附背景服務）；下方歷史隔離檢查與參考記錄仍保留。

| 項目 | 隔離檢查與實測狀態 | 目前交付邊界／備註 |
| --- | --- | --- |
| 虛擬網卡／系統 VPN | 隔離契約、GitHub macOS 15 實機 utun 測試及維護者實機實測均已完成 | 自 `v0.4.0` 起於正式 DMG 開放（`RELEASE_APPROVED = true`）；需在首次引導或設定安裝背景服務並通過網路預檢 |
| 系統代理 | 隔離恢復流程與維護者實機授權／套用／還原實測均已完成 | 需安裝隨附背景服務；未安裝時僅使用本機 HTTP／SOCKS5 代理 |
| HTTP／SOCKS5 鏈式出口 | 憑據交接、共享資料面檢查與維護者實機連線測試均已完成 | 沿用共用鏈式代理規則與認證模式 |
| OpenVPN 鏈式出口 | 自訂 UDP／TCP 設定準備、敏感交接檢查與維護者實機連線測試均已完成 | — |
| WireGuard／WARP WireGuard | 先前已實測設定交接與端點覆寫。中斷連線後，產生設定可用已登錄的帳戶建立臨時 WARP，註冊仍經過 MASQUE。 | 新的臨時連線流程實機驗證為 `not_run`。 |
| VPN Gate | 已連線時透過目前出口下載清單與節點設定，失敗時重用底層 WARP。中斷連線並確認清理完成後，先直接下載，失敗才建立臨時 WARP。 | 舊版已完成實機測試。新下載流程的 macOS 實機驗證為 `not_run`。 |
| 連線場景 | macOS 啟用共用的儲存、預覽、選擇、套用與復原流程；隔離與維護者實機測試均已完成 | 與 Windows／Linux 共用場景語義 |
| Proton 鏈式出口 | 先前已實測一般帳戶登入與流量。帳戶請求遇到可重試的網路錯誤時，可切換至現有或臨時 WARP。 | 新的臨時連線流程實機驗證為 `not_run`。需要瀏覽器人機驗證時可改匯入 WireGuard 設定。 |
| Zero Trust | 回調驗證、取消後重試與維護者實機組織登入測試均已完成 | 維持實驗性窄範圍定位，非完整 Cloudflare One 用戶端 |
| 四個主頁面與 Windows 比較 | 共用 Flutter 頁面、原生標題列／選單列／Cmd 快速鍵與維護者實機互動測試均已完成 | — |
| 預設視窗 | Mac 內容區域統一為 1040×760，首次置中並保留位置／尺寸；維護者實機多螢幕與視窗操作測試已完成 | 最小內容尺寸偏好為 640×480，小螢幕會自動縮減 |

## 目前保留的產品邊界與歷史說明

1. **系統級 VPN 與系統代理需要安裝 macOS 背景服務。** 自 `v0.4.0` 起正式 DMG 已開放系統級 VPN（`RELEASE_APPROVED = true`），安裝隨附背景服務並完成網路預檢即可啟用；未安裝背景服務時仍可直接使用本機 HTTP／SOCKS5 代理。
2. **Proton 遊客註冊與內建驗證瀏覽器已自 macOS 移除（歷史保留記錄）。** 早期包含 CEF 的開發版曾出現 `Authentication proxy failure did not end cleanly`；現版 macOS 已不再隨附 CEF 與遊客註冊流程，一般 Proton 帳戶登入與流量已完成實機驗證。
3. **Kill Switch 僅在啟用系統級 VPN（TUN）時生效。** 僅使用本機代理模式時，設定頁會明確說明代理模式不受系統斷網保護。

2026-11-05 修訂補上退出前確認清理與啟動失敗後保留恢復責任；取消授權或清理失敗
會保留視窗與重試入口。完整七項審查要求、實作與待驗收狀態見
[最新修訂記錄](MACOS_WINDOWS_PARITY.md#pr-147-follow-up-2026-11-05)。

## 可重現的介面比較

以下是使用 fake Engine 的無視窗 Flutter 元件渲染，**不是 Windows 或 macOS 真機截圖**。
以下比較更新於 2026-11-01。兩份內容區域均為 1040×760、英文、100% 文字大小，
均包含共用的 40 像素 Flutter 標題列。Mac 的 AppKit 原生視窗按鈕不在此渲染範圍，
左上角為這些按鈕預留空間。首頁已去掉多餘的頁面標題。

| macOS 模擬 | Windows 模擬 |
| --- | --- |
| ![macOS 首頁模擬](assets/macos-review-2026-11-01/macos-home.png) | ![Windows 首頁模擬](assets/macos-review-2026-11-01/windows-home.png) |
| ![macOS 設定模擬](assets/macos-review-2026-11-01/macos-settings.png) | ![Windows 設定模擬](assets/macos-review-2026-11-01/windows-settings.png) |

本次 PR 審查修訂及驗證範圍見[修訂記錄](MACOS_WINDOWS_PARITY.md#pr-147-follow-up-2026-11-01)。
舊圖片和來源校驗記錄仍保留，沒有以新圖片覆蓋歷史證據。

測試也覆蓋 800×600、640×480 與 200% 文字大小。畫面中的 VPN 開關差異反映目前
Mac 開發包沒有系統 VPN 能力；主要頁面與資料設定語義沿用 Windows 的共用實作。

## 2026-10-29 自動化結果（歷史記錄）

[來源與開發包驗證記錄](MACOS_QA_VALIDATION.json)綁定程式碼提交、來源雜湊、
日誌、畫面及兩份 DMG 的校驗值；較早的驗證記錄保留原樣。

| 層級 | 結果 | 範圍 |
| --- | --- | --- |
| Flutter 非 golden 全套 | 1,320 通過，1 略過 | 包含該次 17 個 Mac 介面／回調案例；使用 fake Engine |
| Rust 相關回歸 | 48 通過 | 鏈式交接 10、模擬代理恢復 10、本機通道配接器 8、provider runtime 19、底層 WARP 恢復 1 |
| 原生隔離契約 | 桌面 10 組、網路 7 組 | Foundation／暫存資料，沒有啟用延伸功能或原生視窗 |
| Proton 配接器 | harness 22、DOM／Node 15、Swift 1 項含 6 組契約 | 沒有 CEF 或瀏覽器程序；這三組結果保存於工具執行輸出，未另存日誌 |
| 封裝測試 | 12 通過 | 另檢查實際兩包各 20 個 Mach-O、581 個檔案及映像／臨時簽章完整性 |
| 靜態與編譯 | 通過 | 格式、分析、嚴格 Clippy、雙架構 Runner 型別檢查；GUI、Engine、runtime、延伸功能及 CEF 雙架構編譯 |

僅使用本機測試通道的 Engine 配接器測試，第一次受 sandbox 綁定限制而失敗；
保留原始失敗記錄，經允許的限定重跑 8 項全過。這不代表任何外部 VPN 連線成功。

相關原始碼與檢查：

- [Mac 視窗與回調契約](../apps/usque_gui/macos/RunnerTests/DesktopContractMain.swift)
- [無視窗介面與回調測試](../apps/usque_gui/test/macos_desktop_layout_test.dart)
- [Mac 網路／鏈式交接測試](../crates/usque-engine/src/macos_parity_tests.rs)
- [共享資料面與保護契約](../crates/usque-macos-runtime/tests/control.rs)
- [完整功能對照表](MACOS_WINDOWS_PARITY.md)
- [開發包及簽署限制](MACOS_DEVELOPMENT_PACKAGING.md)
