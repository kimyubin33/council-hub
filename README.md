# Council Hub · 학생회 통합 프로그램

## Windows 시험판 다운로드 · 0.1.0-alpha.3

**[다운로드 페이지 열기](https://kimyubin33.github.io/council-hub/)** · 처음 설치할 때는 이 페이지에서 설치 방법과 파일 확인 절차를 함께 볼 수 있습니다.

**[Windows 10·11 x64 설치 파일](https://github.com/kimyubin33/council-hub/releases/download/v0.1.0-alpha.3/Council-Hub-0.1.0-alpha.3-windows-x64-setup.exe)** · [무설치 ZIP](https://github.com/kimyubin33/council-hub/releases/download/v0.1.0-alpha.3/Council-Hub-0.1.0-alpha.3-windows-x64.zip) · [릴리스 설명과 SHA-256](https://github.com/kimyubin33/council-hub/releases/tag/v0.1.0-alpha.3)

**공개 시험용입니다.** 누구나 다운로드하고 **체험 모드로 둘러보기**를 눌러 가상 자료를 볼 수 있습니다. 학생회 업무에는 [서버 연결 설정](apps/desktop/README.md#시험-서버에-로그인)과 초대받은 계정이 필요합니다. 학교 승인 전에는 실제 학생 정보와 회계 자료를 넣지 마세요.

1. 이 페이지의 링크에서 받으세요. **Windows 게시자 인증서가 없어 경고가 표시될 수 있습니다.** [파일 확인 방법](docs/updates.md#설치-전-파일-확인)을 따라 검사하고 출처가 불분명하거나 보안 경고가 뜨면 실행을 중단하세요.
2. 기존 사용자는 작업을 저장하고 모든 앱 창을 닫으세요. 설치 파일은 현재 사용자용입니다. 이전 설치 경로를 유지하세요. 무설치 ZIP은 새 폴더에 모두 풀고 `council-desktop.exe`를 여세요.
3. **도움말**에서 `0.1.0-alpha.3`을 확인하세요. alpha.1·alpha.2에서 이번 시험판으로 옮길 때는 직접 설치해야 합니다. 설치형은 실행 시와 6시간마다 새 **정식판**을 확인하고, 서명을 검증한 다음 앱을 다시 열 때 적용합니다. [자동 업데이트 안내](docs/updates.md)

WebView2가 필요합니다. 서버·데이터베이스·AI 모델은 설치 파일에 포함되지 않습니다. [자체 AI 설치 안내](docs/local-ai.md)

![학생회 업무실 체험 화면](docs/screenshots/home.png)

## 프로젝트 소개

학생회의 회계·결재·대화·파일·일정·회의를 통합하는 프로그램입니다. 구현 기준은 [PLAN.md](PLAN.md) v1.5와 이후 사용자 확인 사항입니다. [규율.md](규율.md) v0.1 초안을 수령해 대조했으며, 원문은 수정하지 않았습니다. 구성원 전체의 공식 기록 열람과 대화·작성 권한을 구분하는 정책을 PLAN에 반영했습니다.

## 데스크톱 앱

[로그인](docs/screenshots/login.png) · [체험용 현황](docs/screenshots/home.png) · [부서 방](docs/screenshots/rooms.png) · [공식 기록](docs/screenshots/records.png) · [실행과 시험 로그인](apps/desktop/README.md)

Windows에서 이미 빌드한 경우 `target\desktop\debug\council-desktop.exe`를 엽니다. **체험 모드로 둘러보기**를 누르면 서버나 계정 없이 방, 예시 서류, 일정, 규율 초안을 볼 수 있습니다.

시험 서버에 로그인하면 선택한 임기의 직책에 따라 메뉴와 방 목록이 달라집니다. **방 → 대화**에서 [실시간 대화·답글·언급·자료 첨부](docs/chat.md)를, **파일** 탭에서 [파일 공유·버전 복구·휴지통](docs/files.md)을 사용할 수 있습니다. 대화 상단의 [회의 시작과 회의 목록](docs/meetings.md)에서 안건을 논의하고 표결한 뒤 회의록을 확정합니다. **공식 기록**에서 모든 방에 공개된 서류·장부·회의록·보고를 검색할 수 있습니다. 다른 부서의 기록을 열어도 그 방의 대화나 작성 권한은 달라지지 않습니다.

**일정**에서 [월 달력과 목록, 반복 일정, 알림과 ICS 구독](docs/calendar.md)을 사용합니다. 마감 달력에서 결재 기한, 증빙 촬영, 정산, 회의에서 맡은 일을 확인하고 원본을 열 수 있습니다.

**현황**에서 [업무 카드와 내 할 일, 통합 검색, 개인 설정, 감사 로그](docs/hub.md)를 확인합니다. 새 할 일과 회의록에서 등록한 업무는 일정의 마감 목록에도 표시됩니다.

**현황 → 최근 4주 분담**에서 구성원별 업무량을 확인합니다. **내 할 일**에서 [넘김을 요청하거나 무게를 수정](docs/work-sharing.md)할 수 있습니다.

**규율 → 가져오기**에서 [제정 또는 개정](docs/rules.md)을 시작할 수 있습니다. 원문과 변경점을 먼저 확인하고, **발의·이력**에서 서명과 공고를 확인합니다. 전체 광장 회의에서 의결하면 시행일에 맞춰 표시되는 판과 연결된 설정이 바뀝니다.

**현황 → 정기 회의·주간 점검**에서 학회장단이 첫 회의 일시를 설정합니다. 회의가 없는 주에는 일요일까지 한 일·할 일·막힌 일을 제출합니다. [정기 회의 안내](docs/regular-meetings.md)에서 전체 광장 소집, 진행자 순번, 개회 자료, 안건별 의견과 특별 표결 기준을 확인하세요.

**전체 광장 → 결정·공동 과제·보고**에서 [공동 과제와 외부 보고, 긴급 조치, 재논의](docs/council.md)를 진행합니다. 방별 **결정**은 그 방에 접근할 수 있는 사람만 열람합니다. 통합 검색에 `결정`을 입력하면 결정 기록과 확정 회의록을 볼 수 있습니다.

**회계 → 예산**에서 학기별 배정액, 집행액, 결의 중 금액과 잔액을 확인할 수 있습니다. [예산 편성·변경 안내](docs/budgets.md)에 기획부장과 두 결재자가 함께 시험하는 순서를 정리했습니다.

**회계 → 지출 결의**에서 부서별 [지출 결의서](docs/expenses.md)를 작성합니다. 품목별 금액을 자동으로 계산하며, 공동 승인이 끝나면 승인된 금액만큼 예산이 예약됩니다. [작성 화면](docs/screenshots/expense-items.png) · [결재 화면](docs/screenshots/expense-review.png) · [승인 후 잔액](docs/screenshots/expense-hold.png)

제출 후 응답이 오지 않으면 같은 창에서 **다시 시도**를 누르세요. 창을 닫았다면 새로 작성하기 전에 [지출 결의 목록에서 제출 여부](docs/expenses.md#제출-후-응답이-오지-않을-때)를 먼저 확인하세요.

승인된 결의서에서 **정산하기**를 선택해 [영수증 등록과 정산](docs/receipts.md)을 진행합니다. 종이 원본이나 출력물에 증빙 번호를 적어 총무부에 전달합니다. 다른 총무부장이 **회계 → 증빙함**에서 실물을 확인한 뒤 장부에 반영합니다. [정산 화면](docs/screenshots/receipt-settle.png) · [원본 대조 화면](docs/screenshots/receipt-review.png)

학생회에서 처음 장부를 열 때는 **회계 → 장부 → 장부 개시**에서 기초 잔액을 입력하고 공동 결재를 요청합니다. 이전 거래가 있으면 엑셀 첫 시트를 함께 가져올 수 있습니다. [개시 방법](docs/opening.md)과 [연습용 가상 장부](docs/examples/previous-ledger.xlsx)를 참고하세요.

**회계 → 장부**에서 [모든 부서의 확정 전표](docs/screenshots/ledger-table.png)를 조회합니다. 전표를 열면 분개와 승인 기록을 확인할 수 있습니다. [장부 사용 안내](docs/ledger-screen.md)에 총무부장의 정정 방법, 전체 장부 무결성 검사, CSV·엑셀 저장 절차를 정리했습니다.

**회계 → 통장 대조**에서 [월별 결과](docs/screenshots/bank-public.png)를 봅니다. 총무부장은 은행별 열을 지정하고 [통장 거래와 예금 전표](docs/screenshots/bank-compare.png)를 대조합니다. [사용 안내](docs/bank.md)와 [연습용 CSV](docs/examples/bank-statement.csv)를 준비했습니다.

**회계 → 마감·결산**에서 [점검표](docs/screenshots/closing-desk.png)를 확인하고 마감을 요청합니다. 공동 승인하면 해당 월이 잠기고 보존용 ZIP이 생성됩니다. [결산서 출력과 인수인계](docs/closing.md)에서 PDF·엑셀과 공개용 요약의 차이를 확인하세요.

소스에서 실행하려면 프로젝트 폴더에서 아래 명령을 사용합니다.

```powershell
rustup target add wasm32-unknown-unknown
cargo xtask desktop
```

## 서류 작성과 결재함

로그인한 뒤 **결재 → 서류 작성**에서 기획서, 공문, 기타 일반 서류를 제출합니다. 온라인에서는 변경된 초안을 5초마다 서버에 저장합니다. [결재함 사용 안내](docs/desktop-reviews.md)에서 작성, 검토 의견, 승인과 반려, 수정본 비교를 확인하세요.

연결이 끊기면 같은 로그인과 임기에서 [최근 자료를 열람하고 기기 초안을 작성](docs/offline.md)할 수 있습니다. **로그아웃·임기 변경·앱 종료 전에** 다시 연결해 **결재 → 기기 초안 → 서버에 초안 저장**을 누르세요.

왼쪽 아래 **종 아이콘**을 누르면 [결재 알림 목록](docs/screenshots/notifications.png)이 열립니다. 결재할 서류는 담당자에게, 최종 통과와 반려 결과는 작성자에게 전달됩니다. 72시간 동안 결정하지 않은 담당자는 재알림을 받습니다. [서버 설정과 동작](docs/notifications.md)에서 확인할 수 있습니다.

**체험 모드 → 왼쪽 아래 계정 → 알림 미리보기**에서 [알림 캐릭터와 유리 카드](docs/notifier.md)를 볼 수 있습니다. 로그인하면 **내 설정**에서 알림 종류, 방해 금지 시간, 캐릭터 표시와 동작 줄이기를 정합니다.

이 PC에서 다음 명령으로 기획부장과 학회장단의 가상 계정을 한 번에 준비할 수 있습니다. 계정을 바꿀 때는 앱을 닫지 말고 로그아웃하세요. 창을 닫으면 이번 시험 자료가 삭제됩니다.

```powershell
.\scripts\try-seed.ps1 -ReviewWalkthrough
```

[작성 화면](docs/screenshots/review-compose.png) · [결재함](docs/screenshots/review-inbox.png) · [검토 화면](docs/screenshots/review-detail.png) · [최종 통과](docs/screenshots/review-passed.png)

## 설정 변경 공동 결재

관리자는 **현황 → 설정 및 변경 요청**에서 로그인 실패 한도, 잠금 시간과 세션 만료 기간을 제안할 수 있습니다. 학회장과 부학회장이 각각 결재함에서 승인하면 적용됩니다. [변경 요청과 승인 과정](docs/settings.md) · [적용 결과](docs/screenshots/setting-small.png)

```powershell
.\scripts\try-seed.ps1 -SettingsWalkthrough
```

## 전자결재 규칙 시험

프로젝트 폴더에서 아래 명령으로 체육대회 계획안의 제출, 승인, 반려, 수정과 재승인을 확인할 수 있습니다. 두 번째 제출본은 승인 0건에서 출발합니다. 실행 마지막에 두 버전의 본문과 첫 반려 사유가 표시됩니다.

```powershell
cargo run --quiet --locked -p core-approval --example joint_approval
```

[결재자별 권한과 실행 안내](docs/approval.md)에 검토 기준을 정리했습니다. 예제는 메모리에서 실행됩니다. 로그인한 데스크톱 앱은 [서류·대행 API](docs/approval-api.md)를 통해 제출본과 결재 이력, 검토 의견을 PostgreSQL에 저장합니다.

[결재 대행 예제](docs/delegation.md)에서는 학회장이 7일간 응답하지 않은 상황을 재현합니다. 대행 지정에 필요한 동의 수, 대행자의 장부 기록 제한, 학회장 복귀 후 권한 변화를 확인할 수 있습니다.

```powershell
cargo run --quiet --locked -p core-approval --example delegation
```

## 회계 장부 예제

[장부 예제와 검증 결과](docs/ledger.md)에서 회비 수입, 결의 승인, 증빙 확인, 실제 지출, 다음 달 정정과 봉인본 대조를 확인할 수 있습니다. 가상 자료로 실행하며 별도 서버와 DB가 필요 없습니다.

```powershell
cargo run --quiet --locked -p core-accounting --example ledger
```

## 첫 화면 설계안

[화면 시안 열기](docs/design/index.html) · [화면 흐름과 권한표](docs/design/README.md) · [서버와 데이터 설계](docs/design/server.md)

`docs/design/index.html`을 브라우저로 열면 현황에서 시작합니다. 오른쪽 위 이름을 눌러 다섯 가지 예시 계정으로 전환할 수 있습니다. 기획부장으로 홍보부 공식 기록을 읽어 보거나, 학회장과 부학회장이 같은 지출 결의서를 검토하는 과정을 확인할 수 있습니다. 예시 자료는 새로 고침하면 초기화됩니다.

브라우저 시안은 독립된 예시입니다. Rust 서버에서 [초대·가입·로그인·2단계 인증](docs/auth.md)과 [임기별 권한 검사](docs/access.md)를 시험할 수 있습니다. 기획부장이 다른 부서의 공식 기록을 읽을 때도 해당 방의 대화와 일반 파일은 차단됩니다.

## 시험 계정으로 로그인

[지출 결재와 영수증 촬영 시험](docs/seed.md#지출-결재와-영수증-촬영-시험)을 선택하면 가상 지출 두 건과 인쇄할 모의 영수증을 준비할 수 있습니다. 지출 한 건은 공동 결재를 기다리고, 다른 한 건에는 바로 증빙을 등록할 수 있습니다.

Android에서는 [USB 시험 안내](docs/seed.md#android에서-usb로-시험하기)에 따라 Windows PC의 임시 서버에 로그인할 수 있습니다. 휴대전화에 별도로 설치되는 **학생회 업무실 [USB]**는 시험용 계정만 사용합니다. FCM 푸시는 [실기기 시험](docs/android-push.md#실제-기기-통과-검사)에서 확인합니다.

이 PC의 프로젝트 폴더에서 PowerShell로 아래 명령을 실행하면 임시 DB와 서버, Windows 앱이 함께 열립니다. PowerShell에 표시된 기획부장 계정으로 로그인하세요. 앱 창을 닫으면 이번 시험 자료가 삭제됩니다.

```powershell
.\scripts\try-seed.ps1
```

[시험 계정 10명 실행 안내](docs/seed.md)에서 직책을 바꿔 실행하는 법과 `cargo run -p server -- seed`로 개발용 DB에 자료를 보관하는 법을 확인할 수 있습니다.

[초대부터 로그아웃까지](docs/auth.md)에 빈 개발용 DB에서 관리자·학회장·부학회장 초대를 만들고 로그인하는 PowerShell 예제를 정리했습니다. 일반 초대는 관리자가 신청하며 학회장과 부학회장이 모두 승인해야 사용할 수 있습니다.

## 서버 실행

프로젝트 폴더의 PowerShell에서 실행합니다. 개발 환경에서는 DB 없이도 서버가 시작됩니다.

```powershell
cargo run --locked -p server
```

브라우저에서 [서버 상태](http://127.0.0.1:3000/api/v1/health)와 [DB 준비 상태](http://127.0.0.1:3000/api/v1/ready)를 열거나 다른 PowerShell 창에서 아래 명령으로 응답 헤더와 본문을 확인합니다. 서버를 멈추려면 실행한 창에서 Ctrl+C를 누릅니다.

```powershell
curl.exe -i http://127.0.0.1:3000/api/v1/health
curl.exe -i http://127.0.0.1:3000/api/v1/ready
```

| 경로 | 결과 |
|---|---|
| `GET /api/v1/health` | 서버가 응답하면 200과 `{"status":"ok"}` |
| `GET /api/v1/ready` | DB에서 조회한 마이그레이션 이력이 실행 파일과 일치하면 200과 `{"status":"ready"}`. DB 미설정·접속 실패·2초 초과·이력 불일치 시 503과 `SERVICE_UNAVAILABLE` |

DB 설정이 없다면 503이 예상된 결과입니다. [개발용 DB 절차](#개발용-데이터베이스)에 따라 연결 주소를 설정하고 마이그레이션을 적용한 뒤 같은 창에서 서버를 실행합니다. 이미 올바른 주소로 실행 중이라면 마이그레이션 적용 후 다시 조회하면 됩니다. 서버는 DB를 자동으로 변경하지 않습니다.

서버는 시작할 때 다음 환경 변수를 읽습니다. `.env.example`은 참고용이며 서버가 자동으로 불러오지 않습니다.

| 변수 | 기본값과 용도 |
|---|---|
| `COUNCIL_ENV` | 기본값 `development`. `production`에서는 DB 주소, TOTP 암호화 키와 [장부 권한을 제한한 서버 계정](docs/journal-db.md)이 필요합니다. |
| `COUNCIL_BIND` | 기본값 `127.0.0.1:3000`. 포트를 바꿀 때는 실행 전 `$env:COUNCIL_BIND = '127.0.0.1:3001'`처럼 설정 |
| `DATABASE_URL` | PostgreSQL 연결 주소. 접속 정보가 포함되므로 버전 관리에 넣지 않습니다. |
| `COUNCIL_FILE_BACKEND`, `COUNCIL_FILE_DIR` | [파일 저장소 설정](docs/files.md)에서 로컬 폴더 또는 S3와 사용자 조직별 용량 한도를 지정합니다. |
| `COUNCIL_TOTP_KEY` | 인증 앱 비밀키를 암호화할 32바이트 키를 소문자 16진수 64자리로 지정합니다. 개발 환경에서 생략하면 상태 확인은 가능하고 인증 API는 503을 반환합니다. |

운영 전 `cargo run --locked -p server --bin server -- check-db`로 포트를 열지 않고 장부 권한과 마이그레이션 이력을 검사할 수 있습니다. 테이블 소유자 계정은 운영 서버용으로 쓸 수 없습니다. 개발용 서버는 기존 방식으로 실행할 수 있습니다.

요청 기록은 표준 오류에 JSON으로 출력됩니다. 응답의 `X-Request-Id`로 같은 요청을 찾을 수 있습니다. 로그에는 요청 방식, 경로 형식, 상태 코드, 처리 시간(마이크로초)을 남깁니다. 등록되지 않은 경로는 `unmatched`로 표시하고 원본 주소, 쿼리, 헤더, 본문은 기록하지 않습니다.

## 작업 시작

이 디렉터리를 VS Code에서 프로젝트 폴더로 엽니다. Rust stable, rustfmt, clippy, Git이 필요합니다.

```powershell
.\scripts\check.ps1
```

Windows용 스크립트는 PowerShell에서 Git 파일 목록을 만든 뒤 `cargo xtask check`를 실행합니다. Rust에서 Git을 직접 찾을 수 있는 환경에서는 `cargo xtask check`만 실행해도 됩니다. 포맷 → Clippy → 빌드 → 테스트 → 비밀값 검사 순으로 수행하며 하나라도 실패하면 종료합니다. 개별 명령은 다음과 같습니다.

```text
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --workspace --locked
cargo test --workspace --locked
cargo xtask secrets
```

PowerShell 스크립트 실행이 제한된 환경에서 Rust가 Git을 찾지 못하면 아래와 같이 파일 목록을 먼저 전달합니다. 스크립트 실행 정책을 바꿀 필요가 없습니다.

```powershell
New-Item -ItemType Directory -Path target -Force | Out-Null
$files = @(git -c core.quotePath=false ls-files --cached --others --exclude-standard -- .)
if ($LASTEXITCODE -ne 0) { throw 'Git file enumeration failed' }
$env:COUNCIL_GIT_FILE_LIST = Join-Path (Get-Location) 'target/git-files.txt'
[System.IO.File]::WriteAllLines($env:COUNCIL_GIT_FILE_LIST, [string[]]$files, (New-Object System.Text.UTF8Encoding($false)))
cargo xtask check
Remove-Item Env:\COUNCIL_GIT_FILE_LIST
```

파일을 추가하거나 삭제할 때마다 목록을 다시 만듭니다. 스크립트 실행이 허용된 환경에서는 `scripts/check.ps1`에도 같은 처리가 있습니다.

Windows에서는 Microsoft C++ Build Tools의 **C++를 사용한 데스크톱 개발** 구성 요소와 Windows SDK가 필요합니다. 설치 후 새 터미널에서 다시 검사합니다. [Microsoft 설치 안내](https://learn.microsoft.com/en-us/windows/dev-environment/rust/setup), [Tauri 필수 구성](https://v2.tauri.app/start/prerequisites/).

## 자체 AI와 클라우드 AI

[데스크톱 자체 AI 설정](docs/local-ai.md)에서 Ollama 설치 안내와 모델 받기, 중단, 연결 시험 방법을 확인하세요. Windows에서 Gemma 4 E4B와 E2B로 [7종 작업을 평가](docs/decisions/local-model.md)했습니다. 체험 모드의 **AI → 이 PC의 모델 설정**에서 고정 예시로 응답을 시험할 수 있습니다.

alpha.3에서 **AI 도우미** 또는 `Ctrl + /`를 누르면 현재 방의 대화와 공개 문서, 파일을 참고해 질문할 수 있습니다. **AI** 메뉴에서는 별도 방을 선택하거나 방 자료 없이 질문합니다. [화면 예시와 사용 방법](docs/ai-panel.md)을 확인하세요. 호환되는 서버와 AI 설정이 필요합니다.

5-5 개발판의 [서류 사전 점검](docs/ai-review.md)에서는 제출 기준과 AI 의견을 따로 보여 줍니다. 기획서·공문·기타 서류와 지출 결의서는 규칙 검사를 통과하면 AI를 사용하지 않고도 제출할 수 있습니다.

5-6 개발판에서 예산 항목이나 장부 전표를 선택한 뒤 **AI 도우미**로 설명을 요청하면 [금액을 회계 원본과 대조](docs/ai-amounts.md)합니다. 일치하는 금액을 누르면 최신 원본을 확인할 수 있습니다.

5-7 개발판에서는 진행자가 [회의록 초안](docs/ai-guidance.md)을 검토해 빈칸을 채우고 할 일을 골라 추가할 수 있습니다. **규율 → 규정 해석 묻기**에서 질문하면 답변과 함께 근거 조항 원문이 표시됩니다.

5-8 개발판의 [규율 찾기](docs/ai-rule-finder.md)는 **규율** 화면과 **AI 도우미**에서 사용할 수 있습니다. “외부 보고는 몇 명이 해야 하지?”처럼 질문하면 이 PC에서 관련 조항을 찾아 한 줄 요약과 원문을 보여 줍니다. 모델을 사용할 수 없어도 원문 검색은 가능합니다.

[클라우드 AI 서버 설정과 API](docs/cloud-ai.md)에 제공자별 환경 변수, 공동 결재, 개인정보 가림과 월 한도를 정리했습니다. 서버와 학생회 운영 설정에서 모두 허용해야 외부 호출이 가능합니다. 기본값은 꺼짐입니다.

프로젝트 루트에서 `cargo run --locked -p ai --example stream`을 실행하면 회의 준비 안내가 순서대로 출력됩니다. [AI 공통 모듈과 사용량 기록](docs/ai.md)을 확인하기 위한 고정 예제입니다. 실제 AI 서비스나 학생회 자료를 사용하지 않습니다.

## 구조

| 경로 | 책임 / 현재 상태 |
|---|---|
| [`crates/core-types`](crates/core-types/src/lib.rs) | 원 단위 금액, UUID v7 식별자, 직책과 상태, [권한 규칙](crates/core-types/src/access.rs), API 오류 |
| [`crates/core-approval`](crates/core-approval/src/lib.rs) | 서류 제출과 버전 보존, 공동 결재, 반려·재제출, 담당 부서 교정, 결재 대행 |
| [`crates/core-accounting`](crates/core-accounting/src/lib.rs) | [장부 기장·정정·해시 검사](docs/ledger.md), [회계 규칙과 테스트](docs/accounting-tests.md), 예산·결재·증빙·마감 조건과 보존 자료 대조 |
| [`crates/db`](crates/db/migrations) | PostgreSQL 18 스키마, SQLx 마이그레이션, 조직·임기·직책·세션·감사 기록, 방과 공식 기록, [장부 저장과 검증](docs/journal-db.md) |
| [`crates/server`](crates/server/src/lib.rs) | Axum 서버, 환경 설정, 상태 확인, [인증 API](crates/server/src/auth/mod.rs), [업무 API](crates/server/src/auth/workspace/mod.rs), 공용 오류 응답과 요청 로그 |
| [`crates/ai`](crates/ai/src/lib.rs) | [작업 분담과 응답 스트리밍](docs/ai.md), [실행 예제](crates/ai/examples/stream.rs), [사용량 기록](crates/db/src/ai_usage.rs) |
| `crates/client-core` | 통신·동기화·캐시 / 빈 crate |
| [`ui-app`](ui-app/src) | Rust/Wasm 화면 동작, 체험 모드, 임기별 방 목록과 공식 기록 조회, 화면 요소 ID 검사 |
| [`ui`](ui/app) | HTML·CSS·SVG 화면 자산 |
| [`apps/desktop`](apps/desktop/README.md) | Tauri 2 창과 시험 서버 인증 |
| [`apps/mobile`](apps/mobile/README.md) | Android 개발판의 홈·결재·대화·일정·더보기 화면, 영수증 촬영과 증빙 등록, [FCM 알림과 기기 인증](docs/android-push.md), APK 빌드와 자체 AI 제외 검사 |
| `xtask` | Wasm 생성, 데스크톱 빌드와 실행, 개발 검사 |
| `docs` | 화면 시안·권한표·서버 설계·자료 수집·결정 기록 |

의존성 버전은 `Cargo.lock`에 기록합니다. 현재 개발 버전은 `0.0.0`입니다.

공용 타입만 확인하려면 다음 명령을 사용합니다. WebAssembly 빌드에는 `wasm32-unknown-unknown` 대상이 필요합니다.

```text
cargo test -p core-types --locked
cargo build -p core-types --target wasm32-unknown-unknown --locked
```

회계 규칙은 `cargo test --locked -p core-accounting`으로 검사합니다. [기획서 항목별 검증 결과와 실행 방법](docs/accounting-tests.md)에 무작위 거래 검사와 PostgreSQL 시험 범위를 정리했습니다.

## 개발용 데이터베이스

일반 `cargo xtask check`는 DB 없이 실행됩니다. [DB 테스트](crates/db/tests/foundation.rs) 16개([장부 검사](crates/db/tests/cases/journal.rs) 6개와 [AI 사용량 검사](crates/db/tests/cases/ai_usage.rs) 4개 포함), [서버 준비 상태 검사](crates/server/tests/http.rs) 1개와 [서버 통합 테스트](crates/server/tests/auth.rs) 87개는 PostgreSQL 18과 스키마 생성 권한이 있는 **개발 전용 DB**를 사용합니다. 아래 `--test auth` 명령은 인증·권한·[클라우드 AI](crates/server/tests/cases/ai.rs)·[방 대화](crates/server/tests/cases/chat.rs)·[회의와 표결](crates/server/tests/cases/meetings.rs)·[정기 회의와 주간 점검](crates/server/tests/cases/regular.rs)·[공동 과제·보고·결정](crates/server/tests/cases/council.rs)·[규율 제정·개정](crates/server/tests/cases/rules.rs)·[일정](crates/server/tests/cases/calendar.rs)·[현황과 설정](crates/server/tests/cases/hub.rs)·[업무 분담](crates/server/tests/cases/work.rs)·[방 파일](crates/server/tests/cases/files.rs)·시험 자료·결재·알림·설정과 예산부터 장부 개시와 마감·결산까지의 회계 흐름과 [동시 재전송](crates/server/tests/cases/idempotency.rs)을 함께 검사합니다. 각 테스트는 별도 스키마에서 실행하고 성공 후 해당 스키마를 정리합니다. 마이그레이션 명령은 대상 DB 자체를 변경합니다.

Docker Compose를 쓸 때는 아래 PowerShell 명령으로 시작합니다. 개발용 비밀번호로 URL에 그대로 넣을 수 있는 임의의 긴 영문·숫자 조합을 사용하고, 같은 볼륨을 다시 열 때 같은 값을 입력합니다. 포트 기본값은 55432입니다.

```powershell
$pw = Read-Host '개발용 DB 비밀번호' -AsSecureString
$env:COUNCIL_DB_PASSWORD = [System.Net.NetworkCredential]::new('', $pw).Password
$env:COUNCIL_DB_PORT = '55432'
docker compose up -d --wait db
if ($LASTEXITCODE -ne 0) { throw 'PostgreSQL startup failed' }
$env:DATABASE_URL = "postgresql://council_dev:$($env:COUNCIL_DB_PASSWORD)@127.0.0.1:$($env:COUNCIL_DB_PORT)/council_dev"
```

이미 PostgreSQL 18이 있으면 위 단계를 건너뛰고 현재 PowerShell 세션의 `DATABASE_URL`을 별도의 개발용 DB 연결 주소로 설정합니다. 마이그레이션 프로그램은 환경 변수에서 주소를 읽습니다. 이 PC에서는 [Windows 배포본](https://www.postgresql.org/download/windows/)을 사용해 영문 경로에 임시 클러스터를 만들고 검증했습니다.

```powershell
cargo run --locked -p db --bin migrate
if ($LASTEXITCODE -ne 0) { throw 'Migration failed' }
$env:TEST_DATABASE_URL = $env:DATABASE_URL
cargo test --locked -p db --test foundation -- --ignored
cargo test --locked -p server --test http -- --ignored
cargo test --locked -p server --test auth -- --ignored --test-threads=2
```

Compose로 시작했다면 같은 창에서 `docker compose down`으로 종료합니다. 데이터 볼륨은 유지됩니다. 작업이 끝나면 해당 PowerShell 창을 닫아 임시 환경 변수를 정리합니다. [설계 결정과 검증 범위](docs/decisions/0003-local-foundation.md)에 해시 사슬과 운영 전 남은 작업을 기록했습니다.

## GitHub 연결

[공개 저장소](https://github.com/kimyubin33/council-hub)에서 소스를, [Releases](https://github.com/kimyubin33/council-hub/releases)에서 실행 파일을 받을 수 있습니다. GitHub의 **Code → Download ZIP**은 빌드용 소스입니다.

[자동 검사](https://github.com/kimyubin33/council-hub/actions/workflows/ci.yml)는 Windows·macOS·Linux에서 실행됩니다. Windows x64에서 Rust와 Node.js, Wasm 대상을 준비하고 `.\scripts\package-windows.ps1`을 실행하면 `target/windows-preview/<버전>`에 설치 파일과 ZIP, SHA-256 목록이 생성됩니다. [패키징 워크플로](.github/workflows/release.yml)와 [업데이트 배포 절차](docs/updates.md)에서 서명 및 설치 검사를 확인하세요.

`.env.example`에는 비밀값 없는 자리만 둡니다. 실제 `.env`, 키 파일, 원본 개인정보 자료는 Git에 포함하지 않습니다. `cargo xtask secrets`는 Git이 추적하거나 추가할 수 있는 현재 프로젝트 파일에서 일부 일반적인 비밀값 형식을 검사합니다. Git 이력 전체나 모든 비밀값 형식을 탐지하는 도구는 아닙니다.

## 다음 작업

[개발 현황](docs/STATUS.md)에서 로컬 검증 결과와 원격 저장소 준비 상황을 확인할 수 있습니다. 학교 양식·규율·구성원 정보는 [자료 수집 목록](docs/regulations/README.md)에 관리합니다.
