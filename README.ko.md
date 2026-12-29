<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/branding/usque-readme-banner-dark.png">
    <img src="assets/branding/usque-readme-banner.png" alt="Usque — Cloudflare® WARP® 서비스와 호환되는 비공식 클라이언트" width="100%">
  </picture>
</p>

<p align="center">
  <a href="README.md">English</a>
  ·
  <a href="README.zh-CN.md">简体中文</a>
  ·
  <a href="README.zh-Hant.md">繁體中文</a>
  ·
  <a href="README.ja.md">日本語</a>
  ·
  한국어
  ·
  <a href="README.ru.md">Русский</a>
  ·
  <a href="README.fa.md">فارسی</a>
  ·
  <a href="README.tr.md">Türkçe</a>
</p>

<p align="center">
  Windows, macOS, Linux 및 Android / Android TV에서 Cloudflare® WARP® 서비스와 호환되는 비공식 클라이언트입니다.<br>
  네이티브 Flutter 인터페이스와 Rust로 구현한 MASQUE 엔진으로 동작합니다.
</p>

<p align="center">
  <a href="https://github.com/GeorgeXie2333/usque-app/releases/latest"><img alt="최신 버전 다운로드" src="https://img.shields.io/github/v/release/GeorgeXie2333/usque-app?style=for-the-badge&label=Download&color=C2500C"></a>
</p>

<p align="center">
  <a href="https://github.com/GeorgeXie2333/usque-app/releases"><img alt="총 다운로드 수" src="https://img.shields.io/github/downloads/GeorgeXie2333/usque-app/total?color=C2500C"></a>
  <img alt="지원 플랫폼: Windows, macOS, Linux, Android" src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20Android-555555">
  <a href="LICENSE.md"><img alt="MIT 라이선스" src="https://img.shields.io/badge/license-MIT-C2500C.svg"></a>
</p>

<p align="center">
  <a href="https://trendshift.io/repositories/203867?utm_source=repository-badge&amp;utm_medium=badge&amp;utm_campaign=badge-repository-203867" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/repositories/203867" alt="GeorgeXie2333%2Fusque-app | Trendshift" width="250" height="55"/></a>
</p>

<p align="center">
  <sub>독립 프로젝트입니다. Cloudflare, Inc.와 제휴 관계가 없으며, 해당 회사의 후원이나 추천을 받지 않습니다.</sub>
</p>

<table>
  <tr>
    <td align="center" valign="top">
      <p><strong>Windows</strong></p>
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/usque-windows-home-dark.png">
        <img src="assets/screenshots/usque-windows-home.png" alt="Windows용 Usque 홈 화면" width="720">
      </picture>
    </td>
    <td align="center" valign="top">
      <p><strong>Android</strong></p>
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/usque-android-connect-dark.gif">
        <img src="assets/screenshots/usque-android-connect.gif" alt="Android용 Usque 연결 과정" width="280">
      </picture>
    </td>
  </tr>
</table>

<p align="center"><sub>현재 소스에서 렌더링한 영어 인터페이스 미리보기이며, 샘플 데이터를 사용합니다.</sub></p>

## 개요

- **성능** — Rust로 구현한 MASQUE 엔진이 HTTP/3을 사용하고 HTTP/2로 자동 폴백합니다. Android와 Linux의 UDP 일괄 송수신 및 UDP 세그멘테이션 오프로드(Linux/Android GSO, Windows 송신 오프로드), Windows와 Android의 더 큰 UDP 송수신 버퍼를 제공하며, 혼잡 제어로 BBRv2와 실험적 BBRv3도 선택할 수 있습니다.
- **VPN과 로컬 프록시** — 시스템 VPN(가상 네트워크 어댑터), SOCKS5, HTTP 프록시가 하나의 WARP 연결을 공유하며 동시에 사용할 수 있습니다.
- **[WARP 출구 지역](docs/WARP_EXIT_REGION.md)** — WARP의 출구 국가를 선택합니다. 트래픽은 계속 Cloudflare WARP에 직접 연결됩니다. 임시 서버(내장 IPv6, Proton VPN, VPN Gate, Firefox IP Protection)는 연결을 여는 데만 쓰이고 이후 끊어지므로, 체인 프록시와 달리 제3자가 트래픽을 중계하지 않습니다. 연결이 내 네트워크로 옮겨지면 바로 트래픽을 전송하고, 이어서 출구 국가를 확인합니다. 다르면 다른 서버로 다시 연결합니다. **홈**에서 출구 위치를 눌러 빠르게 바꾸거나 **프록시** 또는 시나리오에서 설정할 수 있습니다. 임시 서버를 직접 선택하면 연결 시 측정한 서버 위치를 볼 수 있습니다.
- **체인 프록시** — WARP 뒤에 OpenVPN, WireGuard, Proton VPN, VPN Gate, HTTP 또는 SOCKS5 출구를 연결합니다.
- **라우팅과 광고 차단** — 도메인과 CIDR에 대한 DIRECT/REJECT/PROXY 규칙, Ads, 국가별 직접 연결 라우팅.
- **암호화 DNS** — WARP 출구와 직접 연결 규칙의 질의에 DoH 또는 DoT를 사용할 수 있습니다.
- **네트워크 진단** — 지연 시간, 패킷 손실, 최근 60초 추이. 심층 검사는 확인을 받은 뒤에만 실행합니다.
- **시나리오** — 자주 쓰는 네트워크 설정을 **프로필**에 저장하고 전환할 수 있습니다.
- **엔드포인트 구독** — WARP 계정 등급(**Free**, **WARP+**, **Zero Trust**)별로 HTTPS 일반 텍스트 MASQUE 엔드포인트 목록을 가져와 실제 핸드셰이크 지연을 측정하고, **프로필**과 **홈**에서 빠르게 전환하거나 시나리오에 연결할 수 있습니다([설명서](docs/ENDPOINT_SUBSCRIPTIONS.md)).
- **개인정보 보호** — 서버 공개 키 검증을 강제하고, 인증 정보는 운영체제의 자격 증명 저장소에 보관하며, 진단은 로컬에서 생성해 민감한 정보를 제거합니다. 사용 분석은 없습니다.
- **플랫폼 통합** — 데스크톱 트레이 및 단축키(Windows, Linux, macOS), Android 빠른 설정 타일과 TV 리모컨 탐색. 21개 언어와 밝은 테마 및 어두운 테마.

## 화면

<table>
  <tr>
    <td align="center" valign="top" width="25%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/usque-gallery-scenes-dark.png">
        <img src="assets/screenshots/usque-gallery-scenes.png" alt="프로필의 시나리오 목록" width="200">
      </picture>
      <br><strong>시나리오</strong>
      <br><sub>저장한 네트워크 설정 전환</sub>
    </td>
    <td align="center" valign="top" width="25%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/usque-gallery-chain-dark.png">
        <img src="assets/screenshots/usque-gallery-chain.png" alt="WireGuard 출구를 사용하는 체인 프록시" width="200">
      </picture>
      <br><strong>체인 프록시</strong>
      <br><sub>OpenVPN, WireGuard, 프록시 출구</sub>
    </td>
    <td align="center" valign="top" width="25%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/usque-gallery-routing-dark.png">
        <img src="assets/screenshots/usque-gallery-routing.png" alt="라우팅 규칙이 있는 우회 설정" width="200">
      </picture>
      <br><strong>우회 설정</strong>
      <br><sub>규칙별 직접 연결·차단·프록시</sub>
    </td>
    <td align="center" valign="top" width="25%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/usque-gallery-quality-dark.png">
        <img src="assets/screenshots/usque-gallery-quality.png" alt="네트워크 품질 페이지" width="200">
      </picture>
      <br><strong>네트워크 품질</strong>
      <br><sub>지연 시간, 패킷 손실, 처리량</sub>
    </td>
  </tr>
</table>

## 작동 방식

앱은 켜 둔 VPN이나 프록시를 통해 Usque에 연결됩니다. Usque는 트래픽을 MASQUE로 WARP까지 전달하고, 그대로 인터넷으로 보내거나 선택한 체인 출구를 거쳐 내보냅니다. 명시적인 직접 연결 규칙과 일치하는 트래픽은 대신 현재 네트워크를 사용합니다.

```mermaid
flowchart LR
  apps["앱과 시스템 트래픽"]
  usque(["Usque"])
  warp["WARP"]
  chain["선택적 체인 출구<br/>OpenVPN · WireGuard<br/>Proton VPN · VPN Gate<br/>HTTP · SOCKS5"]
  local["현재 네트워크"]
  net(("인터넷"))

  apps -->|"VPN/TUN<br/>SOCKS5 · HTTP"| usque
  usque -->|"MASQUE<br/>HTTP/3 · HTTP/2"| warp
  warp --> net
  warp -.-> chain -.-> net
  usque -.->|"직접 연결 규칙"| local -.-> net

  classDef brand fill:#C2500C,stroke:#C2500C,color:#ffffff
  class usque brand
```

## 다운로드

**v0.4.1** — WARP 출구 지역을 선택하고 도시별로 Proton VPN 서버를 찾거나 VPN Gate에서 선택한 국가의 서버를 자동으로 찾을 수 있습니다. Windows에서는 앱별 직접 연결을 지원합니다. 이전 버전은 새 설정을 읽을 수 없으므로 업데이트 전에 데이터와 인증 정보를 백업하세요.

| 플랫폼 | 최소 OS | 패키지 |
| --- | --- | --- |
| Windows | Windows 10 2004, 빌드 19041 | x64-v2 또는 ARM64 EXE 설치 프로그램 |
| macOS | macOS 13 이상 | Apple Silicon(arm64) 및 Intel(x86_64) DMG |
| Linux(v0.3.3부터) | Ubuntu 22.04+, Debian 12+, 지원 중인 Fedora; systemd | amd64 또는 arm64용 AppImage, deb, rpm |
| Android / Android TV | Android 8.0, API 26 | arm64-v8a, x86_64 또는 armeabi-v7a APK, 또는 범용 APK |

Windows x64에는 **x86-64-v2**를 지원하는 CPU가 필요하며, ARM64 Windows에는 네이티브 ARM64 패키지를 사용합니다. Android ABI를 모르면 ABI 3종을 모두 포함하고 용량이 더 큰 범용 APK를 사용할 수 있습니다. 각 릴리스에는 앱 내 업데이트 전용 Windows MSI 2개도 있습니다. Windows를 직접 설치할 때는 EXE를 사용하세요.

> [!IMPORTANT]
> **공식 패키지는 [GitHub Releases](https://github.com/GeorgeXie2333/usque-app/releases)에서만 다운로드하세요.** Pull Request 산출물, 로컬 빌드, 태그가 없는 바이너리는 공식 릴리스가 아닙니다.
>
> **설치 전에 검증하세요.** 패키지의 SHA-256을 `SHA256SUMS` 및 GitHub에 표시된 파일 다이제스트와 대조하고, 릴리스 노트에 명시된 서명자 지문도 확인하세요. Linux에서는 Ed25519 서명 매니페스트도 검증하세요. 하나라도 일치하지 않으면 설치를 중단하세요.
>
> **경고를 우회하지 마세요.** 1.0 이전 Windows, macOS, Android 패키지는 프로젝트에서 관리하는 고정된 자체 서명 인증서를 사용합니다. Windows에는 알 수 없는 게시자 경고가 나타날 수 있고, macOS DMG는 Apple 공증을 받지 않았으며, Android 패키지는 Google Play 밖에서 설치합니다. 경고를 우회하려고 백신, Gatekeeper 또는 방화벽을 끄거나 비공식 패키지에 포함된 인증서를 가져오지 마세요.

- **업그레이드 시 구성은 한 방향으로만 마이그레이션됩니다.** v0.3.2와 v0.3.3은 구성 스키마 26을 사용하며(v0.3.1의 스키마 24에서 마이그레이션), v0.3.4는 스키마 27로, v0.3.5는 스키마 28로, v0.3.6-beta.1 / v0.4.0은 스키마 29를 거쳐 스키마 30으로 마이그레이션되어 v0.3.5 이하에서는 읽을 수 없습니다. 이전 버전을 다시 설치해도 마이그레이션은 되돌려지지 않으므로, 업그레이드 전에 [구성 호환성](docs/INSTALLATION.md#configuration-compatibility-when-upgrading)을 확인하고 설정을 백업하세요.
- **Linux:** AppImage에서 처음 VPN을 설정할 때 관리자 승인으로 백그라운드 서비스를 설치합니다. 인증 정보에는 잠금 해제된 Secret Service 키링이 필요합니다. GNOME/KDE, X11/Wayland, 복구 및 테스트 범위는 [Linux 데스크톱 가이드](docs/LINUX_DESKTOP.md)를 참고하세요.
- **업데이트**는 다운로드 전에 확인이 필요하며, 플랫폼 설치 프로그램으로 설치합니다. 사용자 확인 없이 자동으로 설치하지 않습니다.
- 업그레이드, 제거, 복구, Android 개발자 인증에 관한 설명은 [설치 및 제거](docs/INSTALLATION.md)를, 공식 서명에 사용하는 인증서 정보는 [코드 서명](docs/CODE_SIGNING.md)을 참고하세요.

**[iOS용 Usque](https://github.com/huangyebiaoke/usque-ios)**는 커뮤니티 구성원 @huangyebiaoke 님이 독립적으로 관리합니다. 설치하기 전에 IPA 파일에 직접 서명해야 합니다. 빌드 및 서명 방법은 해당 저장소를 참고하세요.

## 빠른 시작

1. [검증된 공식 패키지](docs/INSTALLATION.md#verify-before-installing)를 설치하고 Usque를 엽니다.
2. 첫 실행의 권한 및 약관 단계를 완료한 뒤 개인용 WARP® 계정을 등록하거나(필요하면 WARP 라이선스 키 입력), usque 또는 다른 Usque 앱이 만든 `config.json`을 가져옵니다. 설정이 중단되었다면 다시 등록하거나 가져오기 전에 저장된 결과를 확인하세요.
3. **프록시**를 엽니다. 필요에 따라 **이 기기의 트래픽**에서 **가상 네트워크 어댑터**(Android는 **VPN**, macOS는 초기 설정이나 **설정**에서 백그라운드 서비스 설치 후)를 켜고, **SOCKS5 프록시**·**HTTP 프록시**는 각 섹션 맨 위의 스위치로 켠 다음 **홈**에서 연결합니다.

Android 설정에서는 선택 사항인 알림 권한만 요청합니다. VPN 출력으로 연결할 때 VPN 권한을 요청하며 다른 VPN이 끊길 수 있습니다. 프록시 전용 연결은 요청하지 않습니다. 이 스위치들은 즉시 적용됩니다. 수신 대기 주소나 포트를 수정했다면 **변경 적용**이 필요합니다.

| 연결 방식 | 용도 |
| --- | --- |
| VPN/TUN | Windows, macOS(백그라운드 서비스 설치 시), Linux, Android에서 우회 규칙과 Android 앱별 설정에 따라 시스템 트래픽을 터널로 보냅니다. |
| SOCKS5 | 지원하는 앱에 로컬 TCP/UDP 프록시를 제공합니다. 기본적으로 원격 DNS 조회를 사용합니다. |
| HTTP 프록시 | 지원하는 앱에 로컬 HTTP 프록시를 제공하며, CONNECT를 통한 HTTPS도 지원합니다. |
| 시스템 프록시(Windows/Linux, macOS는 백그라운드 서비스 설치 시) | Windows, GNOME/KDE/Cinnamon/DDE 또는 macOS(백그라운드 서비스 설치 시) 프록시 설정을 Usque의 HTTP 프록시로 지정합니다. HTTP 연결 방식이 켜져 있어야 합니다. |

VPN/TUN(Windows, Linux, Android 및 백그라운드 서비스가 설치된 macOS), SOCKS5, HTTP는 기본적으로 켜져 있고, 시스템 프록시는 꺼져 있습니다. 켜진 출력들은 하나의 WARP 연결을 공유하며 동시에 사용할 수 있습니다. 모두 끄면 WARP 연결은 유지되지만 앱 트래픽은 이 연결을 사용하지 않습니다. 인증 정보는 계정별로 저장하며, 한 번에 하나의 계정만 연결할 수 있습니다. 네트워크 설정은 모든 계정이 공유합니다.

## 기능 상세

### 성능과 전송

- **처리량:** 엔진은 Android와 Linux에서 UDP를 일괄 송수신(`sendmmsg`/`recvmmsg`)하고 UDP 세그멘테이션 오프로드(Linux/Android `UDP_SEGMENT`, Windows `UDP_SEND_MSG_SIZE`) 및 TUN/프록시 업로드 배치 처리를 사용하며, Windows와 Android에서는 더 큰 [UDP 송수신 버퍼](docs/UDP_RECEIVE_BUFFER.md)를 요청합니다. [HTTP/3 혼잡 제어](docs/congestion-control.md)는 기본값 Cubic 외에 BBRv2, 실험적 BBRv3, Reno를 선택할 수 있습니다.
- **자동 전송:** HTTP/3 자동 연결과 실패 시 HTTP/2 폴백. IPv4와 IPv6 연결 시도로 접근 가능한 엔드포인트를 찾으며, 지원되는 네트워크 변경에서는 H3 연결을 이동할 수 있습니다. [경로 동작](docs/h3-path-infrastructure.md)을 참고하세요.
- **[실험적 L4 모드](docs/L4_PROXY.md)**(직접 켜서 사용)는 HTTP/3을 통해 TCP를 프록시합니다. OpenVPN TCP 체인 출구가 없으면 일반 UDP를 전달하지 않으므로, UDP가 필요한 앱은 작동하지 않을 수 있습니다. 자동 모드는 L4를 선택하지 않습니다.

### 시나리오와 계정

- **[로컬 연결 시나리오](docs/SCENARIOS.md)**는 **프로필**에 저장되며 계정 연결, 체인 프록시, 엔드포인트, 엔드포인트 IP 선호 설정 및 전송 방식을 포함합니다. 적용 전에 변경 내용을 확인하고 최근 전환을 복원할 수 있습니다. 가상 네트워크 어댑터 및 프록시 스위치, 라우팅, DNS는 전역 설정을 사용합니다. 시나리오를 저장해도 현재 연결은 바뀌지 않으며 저장 상태와 적용 상태를 구분합니다. 계정은 **계정 관리 → 계정**에서 관리합니다.
- **config.json 가져오기 및 내보내기:** 개인용 WARP®와 실험적 Zero Trust 계정을 업스트림 [usque](https://github.com/Diniboy1123/usque) 명령줄과 같은 형식의 `config.json`으로 가져오고 내보낼 수 있습니다. 가져오기는 계정을 추가하거나 누락되었거나 잘못된 로그인 정보를 복구할 때 쓰며, 정상 작동하는 로그인 정보는 바꾸지 않습니다. 개인용 가져오기에서는 파일의 비기본 엔드포인트로 공유 엔드포인트를 덮어쓰지 않고 해당 계정에 연결된 미선택 시나리오로 저장하며, Zero Trust 가져오기에서는 파일에 등록된 엔드포인트를 해당 계정에 적용합니다. 내보내기는 확인 후 진행되며 자격 증명이 평문으로 기록됩니다. 자세한 내용은 [config.json 가져오기 및 내보내기](docs/CONFIG_IMPORT_EXPORT.md)를 참고하세요.

### 체인 프록시

- **프록시 → 체인 프록시**에서 **OpenVPN**, **WireGuard**, [**WireGuard를 통한 WARP**](docs/WARP_WIREGUARD.md), [**Proton VPN**](docs/PROTON_VPN.md), **VPN Gate**, **HTTP**, **SOCKS5**를 WARP 뒤의 출구로 선택할 수 있습니다. VPN 구성을 가져오거나 프록시 서버를 추가한 뒤 하나를 선택하고 적용합니다. 기본값은 꺼짐입니다. [체인 프록시 가이드](docs/CHAIN_PROXY.md)를 참고하세요.
- VPN, SOCKS5, HTTP는 같은 최종 출구를 사용하며, 명시적인 직접 연결 규칙은 계속 적용됩니다.
- 네이티브 Proton VPN은 WireGuard UDP 출구를 지원합니다(Windows, Linux, Android에서는 계정 로그인, TOTP 2단계 인증 및 사람 인증 퍼즐을 포함한 게스트 등록을 지원하며, macOS에서는 일반 계정 로그인만 지원합니다). 자세한 내용은 [Proton VPN 가이드](docs/PROTON_VPN.md)를 참고하세요.

### 라우팅, 차단, DNS

- 전체 터널 VPN, 터널 내 DNS, Kill Switch, LAN 접근 및 [DIRECT/REJECT/PROXY 분할 라우팅과 Ads](docs/ROUTING.md). 도메인과 CIDR은 더 구체적인 예외를 지원하며 저장 전에 충돌을 검사합니다.
- **설정 → 분할 라우팅 설정**에서 [서비스와 MRS 규칙 집합별로](docs/GROUP_ROUTING.md) WARP 국가 또는 체인 프록시를 선택합니다. 홈의 **그룹별 출구**에서 검증 상태와 예비 출구를 확인할 수 있습니다.
- 호스트나 서브넷을 추가하고 규칙 충돌과 Fake-IP 예외를 확인할 수 있습니다. 새로 설치한 경우 처음 활성화할 때 전체 목록을 권장합니다. 구독을 승인하면 자동 업데이트가 시작되며, 업그레이드 시 기존 DNS 설정은 유지됩니다.
- 연결이 안정된 상태에서 사용자 지정 규칙을 바꾸면 재연결 없이 새 흐름에 적용됩니다. 기존 TCP/CONNECT 연결과 활성 UDP 대상은 경로를 유지합니다. 적용 결과에서 보류 또는 실패 여부를 확인하세요.
- 광고 차단을 켜고 적용하면 규칙을 자동 준비하고 앱 실행 중 7일마다 업데이트를 확인합니다. 재연결 없이 새 요청에 적용되며 **규칙 세부 정보**에서 상태, 출처와 수동 업데이트를 확인할 수 있습니다.
- 선택적인 국가별 직접 연결 라우팅. 선택한 국가의 GeoIP 데이터와 전체 GeoSite 목록을 별도로 다운로드합니다. 도메인 이름이 보이면 도메인 규칙을, 그렇지 않으면 IP 규칙을 사용합니다. 분류하지 못한 대상은 계속 터널을 사용합니다.
- 사용자 지정 [WARP 출구 DNS](docs/WARP_DNS.md): **설정 → 고급 네트워크 설정 → WARP DNS**를 열어 일반 DNS, DoH 또는 DoT를 선택하고 **변경 적용**을 누릅니다. DNS를 변경하면 연결 중인 세션이 다시 연결되며, 최종 체인 출구는 자체 DNS 정책을 유지합니다.

### 진단

- 로컬 [네트워크 진단](docs/network-doctor.md)과 **네트워크 품질** 페이지. 지연 시간, 패킷 손실과 측정 가능 여부, 대기열, 최근 60초 추이를 표시합니다. **표준** 검사는 로컬 상태만 읽으며, **심층** 검사는 확인을 받은 뒤 테스트 요청을 보냅니다.

### 데스크톱과 Android

- **데스크톱(Windows, Linux, macOS):** Windows는 트레이(상태 배지, 가상 네트워크 어댑터와 시스템 프록시 스위치), 백그라운드 알림(5초 이상 이어지는 재연결, 연결 오류, 중단 후 복구), 단일 인스턴스 활성화, 시작 시 실행, 창을 닫을 때 트레이로 최소화, 창 위치 기억 및 단축키(**Ctrl+1~4** 페이지 전환, **Ctrl+S** 변경 적용, **F5** VPN Gate 또는 진단 새로 고침, [트레이 및 키보드 조작](docs/INSTALLATION.md#tray-and-keyboard-controls))를 지원합니다. Linux는 GNOME/KDE/Cinnamon/DDE 통합과 systemd 백그라운드 서비스를 지원하며, macOS는 창 크기와 위치를 유지하고 네이티브 메뉴 막대와 통합됩니다.
- **Android:** 빠른 설정 타일, 런처 바로가기, 재부팅 후 복구, TV 리모컨 탐색.
- **Android 앱별 프록시**는 모든 계정에 걸쳐 앱 전체에 적용됩니다. **모든 앱이 VPN을 사용합니다**, **선택한 앱만 프록시**(새로 설치한 앱은 직접 선택해야 함), **선택한 앱 제외**(선택한 앱은 Usque의 DNS, 광고 차단, 라우팅 규칙을 거치지 않고 직접 연결되며, 새 앱을 포함한 다른 모든 앱은 VPN을 사용) 중에서 고를 수 있습니다. 각 모드는 자체 앱 목록을 유지합니다. Android의 **VPN 없는 연결 차단**도 켜져 있으면, VPN을 사용하지 않는 앱은 터널을 우회하는 대신 연결이 차단됩니다.
- [Windows 앱별 프록시](docs/DESKTOP_PER_APP.md)를 사용하면 현재 VPN 연결에서 지정한 데스크톱 앱의 직접 연결을 허용할 수 있습니다. 목록에 없는 앱은 계속 터널을 사용합니다. Kill Switch를 켜도 직접 연결한 사이트에는 원래 공인 IP 주소가 노출될 수 있습니다. 듀얼 스택 CONNECT-IP 터널, 터널 DNS, Kill Switch가 필요하며 Windows에서 IPv4와 IPv6 라우팅 정책이 모두 활성화되어 있어야 합니다. 목록을 저장하는 것만으로는 경로가 바뀌지 않습니다.
- **모든 플랫폼:** 21개 언어와 밝은 테마 및 어두운 테마를 지원합니다.

## 개인정보 보호와 보안

- **서버 검증.** WARP 서버의 공개 키가 등록된 키와 일치해야 합니다. 검증을 건너뛰는 옵션은 없습니다.
- **인증 정보 보호.** 인증 정보는 Windows 자격 증명 관리자, macOS 키체인, Linux Secret Service 키링 또는 Android Keystore에 보관합니다. Windows, Linux, macOS(선택적 백그라운드 Agent 설치 시)에서는 별도 Agent가 권한이 필요한 네트워크 작업을 처리하며, Android에서는 VPN을 전용 프로세스에서 실행합니다.
- **로컬 프록시.** 프록시는 기본적으로 루프백 주소에서만 수신 대기합니다. SOCKS5와 HTTP는 선택적인 사용자 이름·비밀번호 인증을 지원하며, 인증 정보를 설정하지 않으면 인증을 요구하지 않습니다. 프록시 전용 모드는 시스템 전체의 VPN Kill Switch를 제공하지 않습니다.
- **분석 없음.** 진단은 로컬에서 생성하고 민감한 정보를 제거합니다. 사용 분석이나 자동 업로드는 없으며, 품질 기록은 메모리에만 보관합니다. 기본 로그 수준은 INFO이고, 보관 한도는 7일 또는 20 MiB입니다. 인증 정보나 원본 진단 묶음을 공개 Issue에 올리지 마세요. 취약점은 [SECURITY.md](SECURITY.md)의 절차에 따라 비공개로 신고하세요.

### 제한 사항

- Android의 앱 내 Kill Switch는 VPN 프로세스가 종료된 뒤에는 트래픽을 보호할 수 없습니다. VPN Gate의 종료를 유발하는 오류도 연결을 끝냅니다. VPN이 끝난 뒤에도 앱 연결을 차단하려면 시스템의 **연결 유지 VPN**과 **VPN 없는 연결 차단**을 모두 켜세요. [Android 설정](docs/INSTALLATION.md#android-and-android-tv)을 참고하세요.
- 여러 경로를 묶어 대역폭을 늘리는 기능은 없습니다. HTTP/2 패킷 손실과 PMTU 등 일부 품질 지표는 측정할 수 없습니다. 로컬 진단으로는 트래픽 누출을 감지할 수 없습니다.

### DNS 개인정보 보호

- **직접 연결 규칙은 기본적으로 현재 네트워크 DNS를 사용합니다.** 국가 및 사용자 지정 도메인의 직접 연결 규칙은 기본적으로 **현재 네트워크 DNS**를 사용합니다. 일치하는 도메인 질의는 VPN 밖에 있는 현재 네트워크의 DNS 서버로 전송됩니다. 대신 **DoH**에는 전체 HTTPS URL을, **DoT**에는 서버 이름과 포트를 입력할 수 있습니다. 새 초안에는 Cloudflare가 미리 입력되며, 저장된 사용자 지정 설정은 유지됩니다. 이 리졸버가 질의를 받으며, 연결에 실패해도 평문 DNS로 바뀌지 않습니다. [설정 단계와 예시](docs/encrypted-direct-dns.md)를 참고하세요.
- **그 밖의 원격 VPN 질의**는 WARP 터널 또는 선택한 최종 체인 출구를 사용합니다. HTTP/SOCKS5 체인 DNS는 기본적으로 해당 프록시를 통해 TLS를 검증하는 Cloudflare® DoH를 사용합니다. 사용자 지정 DNS나 기본값과 다른 상속 DNS는 TCP DNS를 유지합니다. 이 두 출구에서는 앱이 선택한 리졸버로 보내는 UDP/53 질의를 같은 리졸버로 보내는 TCP 질의로 변환하며, 물리 네트워크 DNS로 폴백하지 않습니다. [체인 DNS 선택지](docs/CHAIN_PROXY.md#http-and-socks5-exits--http-与-socks5-出口)를 참고하세요.
- **앱 자체의 암호화 DNS를 사용하면** Usque가 도메인 이름을 볼 수 없으므로, 직접 연결 라우팅에는 IP 규칙을 사용합니다.
- 연결이 끊긴 상태의 규칙 다운로드도 Android Lockdown 및 Windows에 남아 있는 Kill Switch의 제한을 따릅니다.

### 실험적 기능과 지원하지 않는 범위

[Zero Trust 등록](docs/ZERO_TRUST_EXPERIMENTAL.md)은 실험적 기능입니다. 조직의 ID로 MASQUE 인터넷 터널을 구성하지만, Cloudflare One™ Client의 모든 기능과 호환되지는 않습니다.
iOS, 앱 스토어 배포, 공개 CLI는 이번 릴리스 범위에 포함되지 않습니다.

Zero Trust 계정은 고급 네트워크 설정에서 사설 CIDR과 도메인별 DNS를 켜고 원격 리소스에 접속할 수 있습니다. WARP-to-WARP 수신 연결은 기본적으로 꺼져 있습니다. 연결을 받을 기기마다 해당 계정에서 켜세요.

데스크톱의 설정 → [Cloudflare Tunnel](docs/CLOUDFLARE_TUNNEL.md)에서 사설망 또는 웹사이트 공유를 구성할 수 있습니다. 공유는 기본적으로 꺼져 있고 앱 종료 시 중지됩니다. 처음 시작하기 전에 같은 화면에서 ‘서명된 커넥터 다운로드’를 선택하세요.

### macOS

공식 macOS 패키지(macOS 13 이상용 Apple Silicon `arm64` 및 Intel `x86_64` DMG)는 프로젝트 자체 서명 인증서로 서명되어 [GitHub Releases](https://github.com/GeorgeXie2333/usque-app/releases)에 배포됩니다(Apple 공증 미적용).

- **시스템 전체 TUN/VPN 및 시스템 프록시(v0.4.0부터):** 초기 설정이나 **설정**에서 macOS 백그라운드 서비스를 설치하면 시스템 전체 TUN/VPN(PF 보호 및 DNS/라우트 복구 포함)과 시스템 프록시를 사용할 수 있습니다. 백그라운드 서비스를 설치하지 않아도 로컬 HTTP 및 SOCKS5 프록시를 바로 사용할 수 있습니다.
- **단일 키체인 승인:** 계정과 공유 비밀 값은 단일 키체인 보관함 키로 암호화되어 저장되므로, 앱 업데이트 후 항목별로 묻지 않고 한 번만 승인을 요청합니다.
- **Proton VPN:** 일반 계정 로그인, 인증기 코드 및 저장된 계정 관리를 지원하지만, macOS에는 게스트 등록과 내장 인증 브라우저가 포함되지 않습니다. 브라우저 인증이 필요한 경우 Proton WireGuard 구성을 가져와 사용하세요.
- **기능 현황:** 플랫폼 세부 비교와 실기기 테스트 현황은 [macOS 기능 비교표](docs/MACOS_WINDOWS_PARITY.md), [설치 안내](docs/INSTALLATION.md#choose-a-package), [macOS 테스트 체크리스트](docs/MACOS_QA_CHECKLIST.md)를 참고하세요.

## 기본 네트워크 설정

| 설정 | 기본값 |
| --- | --- |
| 개인용 엔드포인트 선택 | 자동 선택. 기존 구성은 사용자 지정 유지 |
| 저장된 사용자 지정 IPv4 엔드포인트 | `162.159.198.2` |
| 저장된 사용자 지정 IPv6 엔드포인트 | `2606:4700:103::2` |
| 포트 / SNI | `443` / `speed.cloudflare.com` |
| 전송 | 자동: HTTP/3, 그다음 HTTP/2 |
| HTTP/3 혼잡 제어 | `cubic`. BBRv2, 실험적 BBRv3, `reno`도 선택 가능 |
| MASQUE 다중화 연결 수 | `1`; HTTP/2와 HTTP/3 / L4에서 `1~8`을 직접 입력 가능 |
| QUIC UDP 송수신 버퍼 | Windows/Android의 H3와 L4에서 송수신 각각 [2 MiB를 목표](docs/UDP_RECEIVE_BUFFER.md)로 요청. 실제 용량은 OS에 따라 다름 |
| TUN MTU | `1280` |
| 폴백 DNS | `1.1.1.1`, `2606:4700:4700::1111` |
| SOCKS5 | `127.0.0.1:1080`, `[::1]:1080` |
| HTTP 프록시 | `127.0.0.1:8080`, `[::1]:8080` |

<details>
<summary><strong>프록시, 엔드포인트, 혼잡 제어 변경이 적용되는 시점</strong></summary>

<br>

프록시 주소와 포트 수정은 변경을 적용하기 전까지 초안입니다. 프록시 DNS는 기본적으로 현재 출구를 사용합니다. 고급 설정에서 [WARP DNS](docs/WARP_DNS.md)를, 체인 설정에서 최종 출구 DNS를 구성하세요. 프록시 화면에는 DNS 설정 항목이 없습니다. 이전 버전에서 저장한 프록시 DNS 설정은 계속 적용됩니다.

고급 설정의 초기화는 기본값을 초안에 불러올 뿐 즉시 적용하지 않습니다.

**고급 네트워크 설정 → MASQUE 다중화 연결 수**에 **1~8**(기본값 **1**)을 입력한 뒤 **변경 적용**을 누르세요. 연결 수를 바꾸면 다시 연결합니다. 서로 다른 흐름을 여러 MASQUE 연결에 분산하며 각 흐름은 같은 연결을 유지합니다. HTTP/2, HTTP/3 CONNECT-IP와 L4(HTTP/3 TCP CONNECT)에 적용됩니다. [연결 동작](docs/NETWORK_SETTINGS.md#parallel-masque-connections)을 참고하세요.

고급 네트워크 설정의 자동 선택은 계정에서 사용 가능한 엔드포인트에 병렬로 연결을 시도하며, 사용자 지정은 수동 주소를 유지합니다. 포트와 SNI는 두 모드 모두 수정할 수 있습니다. [자동 엔드포인트 선택](docs/NETWORK_SETTINGS.md#automatic-endpoints--自动选择端点)을 참고하세요.

Zero Trust는 처음에 등록된 주소를 사용합니다. 고급 네트워크 설정에서 **Zero Trust 엔드포인트 편집**을 선택하고 빨간색 전체 화면 경고를 읽은 뒤 위험과 사용 권한을 확인하여 IPv4/IPv6를 편집하고 **변경 적용**을 누르세요. 초기화는 등록된 주소를 초안에 불러오며, 다시 로그인하면 등록된 주소가 복원되고 사용자 지정 주소가 제거됩니다. 선택한 계정에 사용자 지정 Zero Trust 주소가 설정되어 있거나 현재 ZT 연결이 해당 주소를 사용하는 동안 홈에 닫을 수 없는 위험 안내가 표시됩니다.

혼잡 제어 변경은 저장된 뒤 다음 수동 연결이나 재시도에서 적용됩니다. 현재 세션과 그 세션의 자동 재연결에는 적용하지 않습니다. HTTP/2는 시스템 TCP를 사용합니다. [HTTP/3 혼잡 제어](docs/congestion-control.md)를 참고하세요.

</details>

## 문서와 개발

설정과 실용적인 사용 방법은 [Wiki](https://github.com/GeorgeXie2333/usque-app/wiki/Home)에서 시작하세요. 전체 참고 자료는 [문서 목록](docs/README.md)에 있으며, 기술 문서는 대부분 영어입니다.

| 필요한 정보 | 읽을 문서 |
| --- | --- |
| 설치, 업데이트, 제거, 복구 | [설치](docs/INSTALLATION.md) |
| 네이티브 Proton 게스트/계정 설정 | [Proton VPN 가이드와 현재 제한](docs/PROTON_VPN.md) |
| WARP를 통해 Proton VPN에 연결 | [WireGuard over MASQUE 튜토리얼](https://github.com/GeorgeXie2333/usque-app/wiki/Proton-VPN-over-MASQUE) |
| 로컬 품질 검사의 의미 | [Network Doctor](docs/network-doctor.md) |
| 변경 사항의 안전한 빌드 및 테스트 | [기여 안내](CONTRIBUTING.md) |
| Codex 또는 Claude Code로 개발에 참여하기 | [Usque App 개발 스킬](plugins/usque-app/README.md) |
| 구현 및 검증 상태 | [구현 현황](docs/IMPLEMENTATION.md) |
| 공식 릴리스 관리 | [릴리스 절차](docs/RELEASE.md) |

기여 안내에 고정된 도구 체인과 변경 범위별 검사를 따르세요. 개발용 PC에서 안전하게 실행할 수 있는 범위는 컴파일 검증과 결정론적 단위 테스트까지입니다. 개발 패키지 설치나 VPN 수명 주기 검증에는 지정된 격리 환경이 필요합니다.

## 업스트림과 라이선스

프로토콜 동작은 [Diniboy1123/usque](https://github.com/Diniboy1123/usque)를 참고합니다. 이 저장소는 상호 운용성 테스트를 위해 해당 클라이언트의 스냅샷을 `oracle/go`에 보관합니다. Flutter UI와 Rust 엔진은 새로 구현한 코드입니다. 업스트림 저작권 표시는 라이선스에 유지합니다.

프로젝트 소스는 [MIT](LICENSE.md) 라이선스입니다. 서드파티 구성 요소는 각자의 라이선스를 유지합니다. 선택적인 [체인 프록시](docs/CHAIN_PROXY.md)는 MPL-2.0의 OpenVPN 3 Core와 Apache-2.0의 Mbed TLS를 포함합니다. 해당 소스, 검토한 패치, 라이선스 전문은 `third_party`에 있으며, 앱의 VPN Gate 페이지에서 라이선스 고지를 확인할 수 있습니다. WireGuard는 BoringTun 0.7.1(BSD-3-Clause)을, 로컬 SVG 아이콘은 flutter_svg 2.5.1(MIT)을 사용합니다. 해당 고지는 앱의 라이선스 목록에도 포함되어 있습니다.

독립 Proton SRP 구현은 Proton go-srp(MIT)를 참조합니다. [저작권 고지와 전체 라이선스](apps/usque_gui/assets/licenses/proton-srp.txt)는 소스, 테스트 벡터와 앱 라이선스 목록에 보존됩니다.

## Star History

<p align="center">
  <a href="https://star-history.com/#GeorgeXie2333/usque-app&Date">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=GeorgeXie2333/usque-app&type=Date&theme=dark">
      <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/svg?repos=GeorgeXie2333/usque-app&type=Date">
      <img alt="Star History 차트" src="https://api.star-history.com/svg?repos=GeorgeXie2333/usque-app&type=Date">
    </picture>
  </a>
</p>

---

<sub>Usque는 독립 프로젝트입니다. Cloudflare, Inc.와 제휴 관계가 없으며, 해당 회사의 후원이나 추천을 받지 않습니다. 개인용 WARP 서비스 사용에는 여전히 Cloudflare의 이용 약관과 개인정보 처리방침이 적용됩니다. Cloudflare, WARP 및 Cloudflare One은 미국 및 기타 관할 지역에서 Cloudflare, Inc.의 상표 또는 등록 상표입니다.</sub>
