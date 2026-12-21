<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="brand/wordmark-dark.svg">
  <img src="brand/wordmark-light.svg" alt="Basa" height="72">
</picture>

**일반 Markdown 파일을 사용하는 Notion 스타일의 작업 공간입니다. 사람과 AI 에이전트가 같은 노트에서 함께 작업할 수 있습니다.**

[![CI](https://github.com/jonathanbae1/basa/actions/workflows/ci.yml/badge.svg)](https://github.com/jonathanbae1/basa/actions/workflows/ci.yml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue)](LICENSE)

</div>

[English](README.md) | 한국어

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/board-dark.png">
  <img src="docs/images/board-light.png" alt="macOS에서 상태별 보드로 구직 데이터베이스를 표시한 Basa 페이지">
</picture>

## Basa란 무엇인가요?

Basa는 Notion과 비슷한 노트 및 지식 관리 앱이지만 두 가지 차이가 있습니다.

- **노트가 파일로 저장됩니다.** 보관함은 로컬 디스크에 있는 일반 `.md` 파일의 폴더입니다. 페이지, 데이터베이스, 뷰와 템플릿은 Markdown과 frontmatter로 저장되므로 다른 편집기에서 열고 git으로 관리하며 오프라인으로 사용할 수 있습니다. 선택적으로 직접 운영하는 허브에 동기화용 사본을 보관할 수 있습니다.
- **에이전트도 정식 작성자입니다.** CLI와 MCP 서버를 통해 AI 에이전트가 앱과 같은 규칙으로 보관함을 읽고 수정합니다. 각 쓰기 작업은 기준으로 삼은 버전을 지정하므로 에이전트가 사용자의 입력을 덮어쓰지 않습니다. 에이전트의 변경 사항은 앱의 수신함에 나타나며 차이를 확인하고 Revert 버튼으로 되돌릴 수 있습니다.

## Basa를 만든 이유

Notion은 정보를 정리하기에 좋은 도구이지만, 몇 가지 부분은 작업을 방해합니다. 데이터베이스가 커지면 느려집니다. 오프라인에서는 어떤 페이지를 쓸 수 있을지 미리 생각해 두어야 합니다. 노트는 Notion의 서버에 저장됩니다. 그리고 AI 에이전트에게 페이지 편집을 맡기려면, 에이전트가 보지 못한 변경 사항을 덮어쓰지 않으리라고 믿어야 합니다.

Basa는 블록으로 구성된 페이지와 테이블, 보드, 캘린더, 타임라인으로 볼 수 있는 데이터베이스처럼 Notion의 유용한 점을 유지합니다. 각 페이지는 로컬 디스크의 일반 Markdown 파일이므로 다른 편집기에서 열 수 있고 네트워크 없이도 작동합니다. 에이전트는 자신이 보지 못한 변경 사항을 덮어쓰지 않는 규칙에 따라 기록합니다.

**Obsidian은 어떤가요?** Obsidian도 가장 중요한 점을 잘 해결했습니다. 노트가 사용자가 소유한 폴더의 Markdown 파일입니다. Obsidian이 맞는다면 좋은 선택입니다. Basa는 다음 세 가지가 필요한 사람을 위한 도구입니다.

- **Notion 방식의 작업:** 블록 단위로 편집하고 관계, 롤업, 수식, 템플릿이 있는 데이터베이스를 구성할 수 있습니다.
- **사용자의 변경을 덮어쓰지 않는 에이전트:** 에이전트는 Obsidian에도 CLI 도구나 연결 도구, 플러그인을 통해 접근할 수 있습니다. Basa에서는 모든 에이전트 편집이 읽은 버전을 지정하고 사용자 입력과 같은 잠금 및 병합 절차를 거칩니다. 그 사이 페이지가 바뀌었다면 Basa가 변경 사항을 병합하고, 실제 충돌이 생기면 양쪽을 보존합니다. 에이전트의 편집은 수신함에서 차이를 확인하고 되돌릴 수 있습니다.
- **직접 운영하는 동기화 서버:** Obsidian Sync는 유료 부가 기능입니다. 이 저장소에는 Apache-2.0 라이선스로 제공되는 Basa 동기화 서버가 포함되어 있어 직접 운영할 수 있습니다.

## Notion과 비교

| 항목 | Basa | Notion |
|---|---|---|
| 노트가 저장되는 곳 | 내 디스크에 있는 폴더의 Markdown 파일입니다. 허브를 운영한다면 허브에 사본이 하나 더 있습니다. | Notion의 서버 |
| 오프라인 | 앱이 디스크의 파일을 직접 읽고 쓰므로 언제나 모든 페이지를 사용할 수 있습니다. | 미리 오프라인용으로 내려받은 페이지 |
| 대규모 데이터베이스 | 서버를 거치지 않고 내 컴퓨터에서 조회합니다(아래 측정값 참고). | Notion의 서버에서 불러옵니다. |
| 다운로드 용량 | Mac용 DMG는 약 20 MB, Windows 설치 파일은 약 22 MB, Linux용 AppImage는 약 24 MB입니다. | 웹 런타임 위에서 동작하는 데스크톱 앱 |
| AI 에이전트 | 어떤 에이전트든 CLI나 MCP로 연결할 수 있습니다. 각 쓰기 작업은 읽었던 버전과 대조되며, 수신함에서 하나씩 되돌릴 수 있습니다. | Notion AI와 Notion API를 사용하는 연동 기능 |
| 동기화 | 직접 운영하는 서버를 사용하며 Apache-2.0 라이선스입니다. | Notion의 호스팅 서비스 |
| 종속성 | 파일 자체가 형식이므로 어떤 편집기에서든 읽을 수 있습니다. | Markdown이나 HTML로 내보낼 수 있습니다. |

앱과 CLI가 함께 사용하는 코어는 Rust로 작성되었습니다. Apple M4 Pro에서 코어 벤치마크를 실행하면, 10,000행 데이터베이스를 필터링하고 정렬하는 데 약 4 ms가 걸리고 상태별로 묶는 데 0.3 ms 미만이 걸립니다. 페이지 5,000개를 검색하는 데에는 약 5 ms가 걸리고, 페이지 5,000개가 있는 보관함을 여는 데에는 약 130 ms가 걸립니다. 이 값은 엔진을 측정한 결과이며, 화면에 표시되기까지 걸리는 시간은 아닙니다.

Basa에는 없고 Notion에는 있는 기능도 있습니다. 다른 사람과 함께 실시간으로 편집하는 기능, 댓글, 공유와 권한 관리, 웹 앱, Android 앱이 그렇습니다. 허브는 내 기기들 사이에서 보관함을 맞춰 줄 뿐이며, 여러 사람이 함께 쓰는 워크스페이스가 아닙니다.

## 앞으로 만들고 싶은 것

현재 AI 답변은 여러 채팅 기록에 흩어지거나 사람이 직접 노트에 복사해야 합니다. Basa는 답변을 얻은 도구에서 내용을 수집하고 주제별로 정리하며 출처를 보존하는 작업 공간을 목표로 합니다. 새 답변이 기존 내용과 중복되거나 모순되는지도 알아내고 나중에 자신의 말로 검색할 수 있도록 하려 합니다. 자동으로 정리된 내용은 모두 확인하고 되돌릴 수 있어야 합니다.

아래에 설명한 작업 공간과 안전한 에이전트 접근은 이를 위한 기반입니다. 답변을 자동으로 수집하고 정리하는 기능은 다음 단계이며 아직 구현되지 않았습니다.

## 현재 사용할 수 있는 기능

- **페이지와 블록:** 변경한 블록만 다시 쓰는 Markdown 기반 블록 편집기입니다. 변경하지 않은 파일 형식은 바이트 단위로 유지합니다.
- **워크스페이스:** 파일을 옮기지 않고 페이지를 폴더 노트로 정리합니다. 노트를 오른쪽 클릭해 **폴더로 전환**을 고르거나 **워크스페이스 → + → 새 폴더**를 선택하세요. 폴더 이름을 누르면 개요가 열리고, **페이지 열기**로 원래 노트를 열거나 **집중**으로 트리, 검색, 연결된 할 일을 그 폴더로 제한할 수 있습니다.
- **프로젝트:** 폴더에 저장소, 로컬 디렉터리, 웹사이트를 연결합니다. 연결 이름과 일반 웹 링크는 동기화되지만 로컬 경로는 각 기기에만 남으며, **위치 지정…** 버튼을 누르면 다른 기기에서 로컬 사본을 고를 수 있습니다. 동기화된 프로젝트 연결을 해제하면 프로젝트 파일은 그대로 둔 채 모든 기기에서 연결만 사라집니다.
- **홈과 겉모습:** 워크스페이스 아이콘과 색을 바꿉니다. 홈의 **사용자 지정**에서 섹션을 표시하거나 숨기고 순서를 바꿀 수 있습니다. 폴더 사진 위에 포인터를 올리면 나타나는 **사진 변경**으로 사진을 **맞춤**이나 **채우기**로 조정하고 확대하거나 위치를 옮길 수 있으며, 사진을 저장해도 원본 이미지 파일은 그대로 남습니다.
- **데이터베이스:** 테이블, 보드, 목록, 갤러리, 캘린더, 차트, 타임라인 뷰와 수식, 관계, 롤업, 하위 항목, 템플릿을 지원합니다. 각 행은 페이지이며 스키마는 데이터베이스 페이지의 frontmatter에 저장됩니다. 창보다 넓은 표는 화살표 버튼, Shift + 휠, 키보드로 가로로 스크롤할 수 있고, 데이터베이스 페이지는 넓은 창을 가득 채웁니다.
- **기본 템플릿:** 템플릿 화면의 **기본 템플릿** 탭에서 일기, 프로젝트 개요, 가계부, 구직 관리, 독서 목록, 요리 노트를 포함한 새 템플릿 열 가지를 제공합니다. 홈이나 템플릿 화면에서 미리 본 뒤 사본을 만드세요. 이미 보관함에 있는 페이지는 바뀌지 않습니다.
- **리치 블록:** 상태와 출처 콜아웃, `stats`, `timeline`, `chart`(막대, 선, 영역, 도넛), `agent-run` 보고서 블록이 편집기에서 시각적으로 표시됩니다. 이 블록은 일반 Markdown으로 작성되므로 다른 편집기에서는 평범한 콜아웃과 코드로 보이고, 페이지를 열 때 실행되는 것은 없습니다. [spec/FORMAT.md](spec/FORMAT.md)를 참고하세요.
- **편집기:** 슬래시 메뉴에서 차트와 카드를 넣고, 차트 데이터와 `stats`, 비교, 타임라인을 표에서 편집합니다. 데이터베이스 차트는 두 번째 그룹화와 캘린더 히트맵을 지원합니다. 스프레드시트나 CSV를 붙여넣어 표나 데이터베이스로 만들고, 웹 주소를 붙여넣어 북마크로 바꾸며, 백링크에서 연결되지 않은 언급을 페이지에 연결하고 편집기에서 페이지 링크를 복사합니다.
- **할 일:** 독립된 할 일 관리 도구입니다. 연체된 할 일을 포함한 **오늘**에서 시작하며, **예정**, **날짜 없음**, **전체**, **완료**와 목록, 저장한 보기도 제공합니다. 할 일에는 마감 날짜와 시간, 알림, 반복, 우선순위, 태그, 메모, 하위 할 일과 연결된 페이지를 지정할 수 있습니다. 할 일은 보관함의 `Basa Tasks/` 폴더에 파일로 저장되어 페이지처럼 동기화됩니다. 페이지의 체크박스는 **페이지 할 일**에 모여 표시되며, 체크리스트(`+ [ ]`)는 할 일 목록에 포함되지 않는 체크박스입니다. 빠른 추가는 영어와 한국어 날짜를 인식합니다(`검토 내일 오후 3시`). 방향키로 이동하고 Space로 완료하며 D로 일정을 바꾸고 Enter로 열 수 있습니다. 할 일을 **오늘**, **예정**, **날짜 없음**으로 끌어다 놓아도 일정이 바뀝니다.
- **캘린더:** 일, 주, 월 보기를 제공하며 현재 시각 표시선, 종일 일정 줄, 일정이 많은 날의 “+N개 더 보기”가 있습니다. 할 일과 날짜가 있는 페이지가 캘린더 일정과 함께 표시되며, 항목 종류별로 표시하거나 숨길 수 있습니다. 끌어서 일정을 바꾸고, 빈 시간대를 눌러 그 시간에 할 일이나 페이지를 만들 수 있으며, **날짜로 이동**으로 원하는 날짜를 바로 열 수 있습니다. 한 주의 시작 요일과 시간대는 **설정 → 캘린더**에서 정합니다.
- **파일:** 보관함의 첨부 파일을 미리 보기와 연결된 페이지와 함께 한 화면에서 볼 수 있습니다. 파일을 페이지의 아무 곳에나 끌어다 놓으면 그 페이지에 첨부됩니다.
- **Markdown 가져오기:** `.md` 파일을 사이드바에 끌어다 놓으면 페이지가 되며, Finder에서 Basa로 열 수도 있습니다.
- **검색, 백링크와 그래프:** 페이지 사이의 연결을 확인할 수 있습니다.
- **에이전트 접근:** `basa` CLI와 `basa mcp`가 같은 도구를 사용합니다. 동시 편집은 블록 단위로 병합되며 충돌하면 양쪽 버전을 보존합니다. 에이전트는 `basa blocks --schema`로 블록 스키마를 읽을 수 있고, 리비전을 확인하면서 할 일의 일정을 바꿀 수 있습니다. Mac에서는 **설정 → 에이전트**에서 `basa`를 설치하고 Claude Code, Codex, Claude Desktop, Cursor에 연결할 수 있습니다. [spec/AGENT-API.md](spec/AGENT-API.md)를 참고하세요.
- **Notion 가져오기:** Notion의 “Markdown & CSV” 내보내기를 가져옵니다. [scripts/notion](scripts/notion/README.md)의 수집 스크립트를 사용하면 뷰와 속성 유형을 포함한 데이터베이스도 복원합니다.
- **동기화:** **설정 → 동기화**에서 **동기화 안 함**(기본값), **이 기기를 허브로 사용**, 직접 운영하는 **서버 또는 VPS 사용**(`basa serve`) 중에서 고릅니다. 서버에 연결하거나 이 컴퓨터를 허브로 만드는 과정은 단계별로 안내되며, 설정을 마치면 동기화 상태와 함께 **지금 동기화**와 **일시 중지**가 표시됩니다. 저장된 충돌 사본은 **변경 사항 검토 → 검토 완료로 표시**로 한 번만 처리하면, 0.2.1 이상을 사용하는 모든 동기화 기기에서 알림이 사라집니다. 받은 편지함에서 읽은 변경은 0.2.2 이상 버전의 허브로 동기화하는 다른 기기에서도 읽은 것으로 표시됩니다. Mac과 Linux에서는 창을 닫아도 Basa가 계속 동기화하고 메뉴 막대나 시스템 트레이에 동기화 상태를 표시하며, **설정 → 일반**의 **로그인 시 열기**를 켜면 로그인할 때 Basa가 백그라운드에서 시작됩니다.
- **영어와 한국어:** 시스템 언어를 따르거나, 데스크톱의 **설정 → 일반**에서 언어를 따로 고를 수 있습니다. 본문은 Inter와 한글용 Pretendard로, 코드는 JetBrains Mono와 D2Coding으로 표시하므로 어느 컴퓨터에서나 한글이 똑같이 보입니다.

## Basa 다운로드

Basa 0.2.3에서는 노트를 워크스페이스 폴더로 정리하고 파일을 옮기지 않고도 프로젝트를 연결할 수 있습니다. 홈 화면을 원하는 대로 구성하고, 새로워진 기본 템플릿 갤러리를 사용하며 페이지에서 차트와 카드를 바로 편집할 수도 있습니다. [변경 사항 보기](CHANGELOG.md#023)
[최신 릴리스](https://github.com/jonathanbae1/basa/releases/latest)에서 운영체제에 맞는 파일을 받으세요.

| 플랫폼 | 설치 방법 |
|---|---|
| Mac · Apple silicon · macOS 13 이상 | `Basa-0.2.3.dmg`를 열고 **Basa**를 **응용 프로그램** 폴더로 드래그하세요. 앱과 디스크 이미지 모두 서명과 공증을 마쳤습니다. |
| Windows 11 · x64 | `Basa-Setup-0.2.3.exe`를 실행하세요. 현재 사용자 계정에 설치되며, 이전 버전이 있으면 같은 위치에서 업그레이드합니다. WebView2가 없으면 설치 프로그램이 내려받아 설치합니다. |
| Linux · x86_64 · Wayland | `chmod +x Basa-Linux-0.2.3-x86_64.AppImage`로 실행 권한을 부여한 뒤 AppImage를 실행하세요. 또는 `Basa-Linux-0.2.3-x86_64.tar.gz`의 압축을 풀고 해당 폴더에서 `./install.sh`를 실행하세요. |

**Windows SmartScreen:** Windows 설치 파일에는 전자 서명이 없습니다. **Windows의 PC 보호** 경고가 표시되면 다운로드 폴더에서 PowerShell을 열고 `Get-FileHash .\Basa-Setup-0.2.3.exe`를 실행하세요. 공식 릴리스에서 받은 파일이고 해시가 `SHA256SUMS`의 값과 일치할 때만 **추가 정보**(More info) → **실행**(Run anyway)을 선택하세요.

**Linux 다시 받기:** `Basa-Linux-0.2.3-x86_64.AppImage`와 `Basa-Linux-0.2.3-x86_64.tar.gz`는 공개 후 보관함을 열었을 때 워크스페이스 사이드바가 비어 있을 수 있던 문제를 고쳐 교체했습니다. 파일 이름은 그대로이며 `SHA256SUMS`에는 교체된 파일의 해시가 들어 있습니다. 두 파일 중 하나를 먼저 받았다면 다시 내려받아 새 `SHA256SUMS`와 해시를 확인하세요. 업데이트 전에 Basa를 완전히 종료한 뒤, 새로 받은 AppImage를 실행하거나 새 압축을 풀어 `./install.sh`를 다시 실행하고 Basa를 여세요. 실행 중인 Basa는 종료할 때까지 이전 프로그램을 계속 사용합니다.

Linux에서는 Vulkan, glibc 2.39 이상, GTK 4.18 이상, libadwaita 1.5 이상, WebKitGTK 6.0, libsecret, libsoup 3을 지원하는 Wayland 세션이 필요합니다. 동기화하려면 Secret Service 키링도 필요합니다.

Mac에서는 Basa가 직접 업데이트합니다. **설정 → 정보**가 하루에 한 번 GitHub에서 새 버전을 확인하고, 내려받은 뒤 서명과 공증을 확인하여 다시 시작할 때 설치합니다. Windows와 Linux에서는 같은 화면에 다운로드 링크가 표시되며, 내려받은 파일을 기존 버전 위에 설치하면 됩니다. Linux에서는 다시 설치하기 전에 Basa를 종료하세요(교체된 0.2.3 파일은 위 안내를 참고하세요).

릴리스에는 macOS와 Linux용 `basa` CLI도 포함되어 있습니다. iPhone 앱은 iOS 26 이상에서 소스 코드로만 제공됩니다. 로컬 보관함, 선택적 허브 동기화, 데스크톱과 같은 편집기와 기본 템플릿, 공유 확장 프로그램과 제어 센터 컨트롤을 포함합니다. 이 데스크톱 릴리스에는 iPhone 설치 파일이 없습니다.
Xcode 26 이상을 설치한 Apple Silicon Mac에서 `scripts/build-ios.sh --help`로 필요한 도구(XcodeGen, Node, Rust 타깃 포함)를 확인한 후
`scripts/build-ios.sh prepare`를 실행하면 `apple/Basa.xcodeproj`가 생성됩니다. Xcode에서 `BasaiOS` 스킴과 iPhone 시뮬레이터를 선택해 실행하세요. `DEVELOPMENT_TEAM`을 설정하고 서명 인증서와 프로파일을 준비한 뒤 `scripts/build-ios.sh archive`를 실행하면 기기용 아카이브가 만들어집니다. 업로드나 배포는 자동으로 하지 않습니다.

먼저 [예제 보관함](examples/README.md)에서 사용해 보고, 그다음 자신의 노트 사본을 사용하세요.

## 소스에서 빌드하기

CLI를 빌드하려면 [rust-toolchain.toml](rust-toolchain.toml)에 지정된 Rust 도구 모음이 필요합니다. 편집기를 빌드하려면 Node 22를 설치하고 이 저장소에서 `rustup target add wasm32-unknown-unknown`을 실행하세요.

```sh
cargo run -p basa -- page list --vault examples/demo-vault
cargo run -p basa -- search "marketing" --vault examples/demo-vault
cargo run -p basa -- import notion ~/Downloads/Export.zip --vault ~/notes-from-notion
cargo run -p basa -- mcp --vault ~/notes --writer claude
```

GPUI 데스크톱 앱의 소스는 별도의 `basa-linux` 저장소에 있습니다. 접근 권한이 있다면 `basa`와 같은 상위 폴더에 `basa-linux`를 체크아웃하고, `basa-linux`에서는 Rust 1.100.1을 사용하세요. Xcode 명령줄 도구가 설치된 Apple silicon Mac에서 앱을 빌드하고 열려면 `basa` 폴더에서 다음 명령을 실행하세요.

```sh
cd ../basa-linux
bash gpui/macos.sh production
open target/release-mac/Basa.app
```

## CLI와 MCP

[최신 릴리스](https://github.com/jonathanbae1/basa/releases/latest)에서 `basa` 압축 파일을 다운로드하세요. macOS Apple silicon 및 Intel과 Linux x86-64용 파일을 제공합니다. 압축을 풀고 `basa` 실행 파일을 `PATH`에 추가합니다. 소스 체크아웃에서는 `cargo install --path crates/app`으로 설치하거나 `cargo build --release -p basa`로 빌드한 뒤 `target/release/basa`를 사용할 수 있습니다.

다음 예제는 [예제 보관함](examples/README.md)의 사본을 사용합니다.

```sh
cp -R examples/demo-vault /tmp/basa-demo
basa page list --vault /tmp/basa-demo
basa search "marketing" --vault /tmp/basa-demo
basa page create --title "First note" --content "Hello" --vault /tmp/basa-demo
basa page read "First note.md" --vault /tmp/basa-demo
basa page edit "First note.md" --base-revision "$REVISION" --content "Updated" --vault /tmp/basa-demo
basa tasks --vault /tmp/basa-demo
basa db rows "Job Search" --vault /tmp/basa-demo
basa import notion ~/Downloads/Export.zip --vault ~/notes-from-notion
basa guide
```

편집하기 전에 읽기 결과의 `revision`을 `REVISION`에 설정하세요. 가져오기에는 Notion의 Markdown & CSV 내보내기와 비어 있거나 아직 존재하지 않는 대상 보관함이 필요합니다. 명령은 기본적으로 한 줄에 JSON 문서 하나를 출력합니다. `watch`는 JSON 줄을 연속으로 출력하며 도움말과 `guide`는 텍스트를 출력합니다. 페이지를 수정하기 전에 읽고 반환된 리비전을 `--base-revision`으로 전달하세요. Basa는 서로 겹치지 않는 변경을 병합합니다. 편집이 겹치면 페이지를 변경하지 않고 일반적으로 충돌 사본을 저장합니다. 결과를 확인하고 충돌을 해결하기 전에 다시 읽으세요. 자세한 내용은 [에이전트 API](spec/AGENT-API.md)와 [에이전트 가이드](docs/agent-guide.md)를 참고하세요.

`basa mcp`는 표준 입력과 출력으로 MCP 통신을 합니다. 에이전트마다 고정된 `--writer` 이름을 지정하세요. 앱의 수신함에서 해당 이름으로 변경 사항을 확인하고 되돌릴 수 있습니다. 아래 경로는 사용하는 컴퓨터의 절대 경로로 바꾸세요.

Claude Desktop(`claude_desktop_config.json`)과 Cursor(`.cursor/mcp.json`) 설정은 다음과 같습니다.

```json
{
  "mcpServers": {
    "basa": {
      "command": "/usr/local/bin/basa",
      "args": ["mcp", "--vault", "/path/to/vault", "--writer", "claude"]
    }
  }
}
```

Claude Code 설정은 다음과 같습니다.

```sh
claude mcp add basa -- /usr/local/bin/basa mcp --vault /path/to/vault --writer claude
```

Codex(`~/.codex/config.toml`) 설정은 다음과 같습니다.

```toml
[mcp_servers.basa]
command = "/usr/local/bin/basa"
args = ["mcp", "--vault", "/path/to/vault", "--writer", "codex"]
```

## 허브 직접 운영하기

**설정 → 동기화**에서 **동기화 안 함**을 고르면 보관함이 이 기기에만 남고 연결을 받는 서비스도 실행되지 않습니다. **이 기기를 허브로 사용**을 고르면 Basa가 실행 중이고 이 컴퓨터가 켜져 있는 동안 열어 둔 보관함을 제공합니다. Mac과 Linux에서는 **설정 → 동기화 → 백그라운드**에서 끄지 않는 한 창을 닫아도 Basa가 계속 실행됩니다. 설정은 세 단계로 진행됩니다. **허브 시작**은 보관함에 Git 저장소가 없을 때 만들고 없는 페이지 ID를 추가하며, 허브는 `127.0.0.1:7420`에서만 연결을 받습니다. **접속 가능하게 설정**은 Tailscale 설치 여부만 확인하며 Tailscale을 설정하지는 않습니다. Tailscale Serve 또는 HTTPS 역방향 프록시가 `127.0.0.1:7420`으로 연결되도록 설정한 뒤 그 HTTPS 주소를 입력하세요. **기기 추가**는 기기의 액세스 키를 휴대폰용 QR 코드와 함께 한 번만 표시합니다. 그다음 같은 화면에서 연결된 기기를 확인하고 접근 권한을 취소할 수 있습니다. **일시 중지**하면 이 컴퓨터의 서비스가 멈추며, 다른 기기는 파일을 그대로 보관하고 서비스가 **재개**되면 다시 시도할 수 있습니다. 모드를 바꿔도 로컬 보관함은 삭제되지 않습니다. 사이드바에서 워크스페이스 폴더와 연결 항목을 보려면 Basa 0.2.3이 필요합니다. 항상 켜 두는 별도의 호스트를 쓰려면 아래 절차를 따르세요.

허브는 보관함 하나를 위한 동기화 서버입니다. 서버에 `basa`와 `git`을 설치하고 보관함 디렉터리를 만든 다음 초기화하세요. 기기마다 별도의 토큰을 발급합니다.

```sh
mkdir -p /srv/basa/vault /srv/basa/state
export BASA_STATE_DIR=/srv/basa/state
basa serve init --vault /srv/basa/vault
basa serve token add laptop --vault /srv/basa/vault
basa serve token list --vault /srv/basa/vault
basa serve token revoke laptop --vault /srv/basa/vault
basa serve --vault /srv/basa/vault --listen 127.0.0.1:7420
```

`token add`는 토큰을 한 번만 출력하고, 허브에는 토큰의 해시만 남습니다. 따라서 토큰은 해당 기기가 읽을 수 있는 곳에 보관하세요. 토큰의 이름은 그 토큰으로 이루어진 모든 변경의 작성자로 기록됩니다. `token revoke`는 다음 요청부터 적용됩니다. `init`은 보관함에서 `git init`을 실행하며, 허브는 변경이 안정되면(기본 5초 후, `--git-debounce-ms`로 변경할 수 있습니다) 그 변경을 커밋합니다. 허브 자체의 상태(에포크, 순번, 토큰 해시)는 상태 디렉터리에 저장됩니다. `BASA_STATE_DIR`은 이 디렉터리를 지정하므로 `init`, 토큰 명령, 서버 실행에 같은 값을 사용해야 합니다. 서버는 루프백 주소에만 바인딩하며(기본값 `127.0.0.1:7420`) 일반 HTTP로 통신합니다.

예를 들어 `basa` 서비스 사용자로 초기화한 후 다음 systemd 유닛으로 허브를 실행할 수 있습니다.

```ini
[Unit]
Description=Basa sync hub
After=network.target

[Service]
User=basa
Environment=BASA_STATE_DIR=/srv/basa/state
ExecStart=/usr/local/bin/basa serve --vault /srv/basa/vault --listen 127.0.0.1:7420
Restart=on-failure

[Install]
WantedBy=multi-user.target
```

서비스 사용자가 두 디렉터리에 접근할 수 있도록 설정하세요. 예를 들어 Caddy에서 `127.0.0.1:7420`으로 역방향 프록시를 설정하거나 Tailscale Serve를 사용하여 허브에 HTTPS를 적용하세요. Basa 동기화 전송은 `127.0.0.1`로 보내는 HTTP를 제외하면 HTTPS로만 토큰을 전송합니다. Mac, Windows, Linux에서 **설정 → 동기화 → 서버 또는 VPS 사용**을 선택하고 허브 URL을 입력한 다음, 기기 이름과 액세스 키(`token add`가 출력한 토큰이며, 이 단계에 명령이 표시됩니다)를 입력하고 **연결하고 동기화**를 눌러 첫 동기화를 실행하세요. Basa는 Mac에서는 키체인에, Windows에서는 자격 증명 관리자에, Linux에서는 Secret Service에 토큰을 저장합니다. 주소의 프로토콜, 호스트 또는 포트가 바뀌면 새 토큰을 입력하세요. CLI 기기에서는 토큰만 들어 있는 비공개 파일을 저장한 후 동기화를 실행합니다.

```sh
chmod 600 /path/to/token
basa sync --vault /path/to/local-vault --hub https://basa.example.com --token-file /path/to/token --device laptop
```

첫 동기화에서 허브 URL과 기기 이름이 저장되며, 토큰 파일은 실행할 때마다 읽습니다. 백업하려면 허브를 중지한 다음 보관함(`.git` 포함)과 상태 디렉터리를 복사하세요. 복사본은 노트와 비밀번호를 보호하듯이 보호해야 합니다.

### 허브를 통한 에이전트 연결

허브는 `/mcp`에서 HTTP 기반 MCP를 제공하고, 모든 도구를 `POST /v1/call/<tool>`로도 제공합니다. 따라서 다른 컴퓨터에 있는 에이전트도 로컬 사본 없이 보관함에서 작업할 수 있습니다. 에이전트에게는 `--agent`로 만든 전용 토큰을 주고(이 토큰으로는 동기화 경로를 사용할 수 없습니다), 클라이언트가 그 토큰을 `Authorization: Bearer <token>` 헤더로 보내도록 설정하세요.

```sh
basa serve token add assistant --agent --vault /srv/basa/vault
claude mcp add --transport http basa https://basa.example.com/mcp --header "Authorization: Bearer <token>"
```

이 에이전트가 만든 변경은 각 기기의 수신함에 토큰 이름으로 표시됩니다. `--schema`로 만든 토큰이 아니면 데이터베이스의 스키마를 변경할 수 없습니다. `Origin` 헤더가 있는 요청은 `--allow-origin`으로 허용한 출처가 아니면 거부됩니다.

## 구성

| 구성 요소 | 역할 |
|---|---|
| `crates/core` | Markdown과 블록 변환, frontmatter, 링크, 검색, 데이터베이스 쿼리, 3방향 병합을 담당합니다. 파일 입출력 없이 WebAssembly로도 빌드됩니다. |
| `crates/vault` | 보관함의 파일 읽기와 쓰기, 원자적 쓰기, 잠금, 기록, 파일 감시를 담당합니다. |
| `crates/app` | CLI, MCP 서버, `basa serve`를 제공하는 `basa` 실행 파일입니다. |
| `crates/sync` | 동기화 프로토콜과 클라이언트입니다. |
| `crates/ffi`, `crates/wasm` | 데스크톱 앱과 iPhone 앱이 호출하는 보관함 라이브러리, UniFFI Swift 바인딩과 WebAssembly 코어를 제공합니다. |
| `apple/` | iOS 26 이상에서 실행되는 iPhone 앱, 공유 확장 프로그램과 제어 센터 컨트롤이 있습니다. |
| `editor/` | WebAssembly 코어를 사용하는 페이지 편집기와 데이터베이스 뷰입니다. TypeScript와 Tiptap으로 작성되었습니다. |
| `resources/` | 앱에서 공유하는 시작 템플릿과 색상 테마가 있습니다. |
| `spec/` | 보관함 형식, 에이전트 API와 브리지 계약 및 적합성 테스트 데이터가 있습니다. |
| `examples/` | 자신의 노트를 사용하지 않고 Basa를 시험할 수 있는 예제 보관함입니다. |

[spec/FORMAT.md](spec/FORMAT.md)에 페이지와 데이터베이스의 저장 형식이 정확히 설명되어 있습니다.

## 이 프로젝트의 AI 활용

Basa는 AI 코딩 에이전트와 함께 작성합니다. 저는 무엇을 만들지 결정하고 명세와 인수 검사를 작성하며 변경 사항을 검토하고 병합된 모든 코드에 책임을 집니다. 에이전트는 코드와 테스트 대부분을 작성합니다. [CI](.github/workflows/ci.yml)의 테스트, 린트, 형식 검사를 통과하지 못한 변경 사항은 반영하지 않으며, 검사를 통과시키기 위해 검사 기준을 완화하지 않습니다.

AI 도구를 사용한 기여도 환영합니다. 같은 규칙에 따라 제출한 내용에 책임을 지고 동일한 검사를 통과해야 합니다. [CONTRIBUTING.md](CONTRIBUTING.md)와 코딩 에이전트를 위한 [AGENTS.md](AGENTS.md)를 참고하세요.

## 라이선스

Apache-2.0 라이선스를 사용합니다. [LICENSE](LICENSE)와 [NOTICE](NOTICE)를 참고하세요. 보안 문제는 [SECURITY.md](SECURITY.md)를 참고하세요.
