# 시험 계정 10명으로 방과 공식 기록 확인하기

## Windows에서 한 번 실행하기

저장소 루트에서 PowerShell로 실행합니다. 새 시험 DB를 만들고 서버와 앱을 차례로 실행합니다. 기존 DB 주소와 비밀번호는 사용하지 않습니다.

```powershell
.\scripts\try-seed.ps1
```

1. PowerShell에 표시된 **이메일**과 **임시 비밀번호**를 앱 로그인 화면에 입력합니다. 기본 계정은 기획부장 1입니다. 화면 공유 중에는 자격 증명을 노출하지 마세요.
2. **현황**에서 전체 광장과 기획부를 확인합니다. 기획부의 **대화**와 **파일** 탭을 차례로 눌러 보세요.
3. **공식 기록**에서 **서류**를 선택하고 ‘체육대회’를 검색합니다. 홍보부의 ‘체육대회 홍보 계획안’을 읽을 수 있습니다. 기획부장에게는 홍보부로 들어가는 버튼이 보이지 않습니다.
4. 앱에서 로그아웃한 뒤 창을 닫습니다. PowerShell에 정리 완료 문구가 뜰 때까지 기다리세요. 앱 창을 닫으면 서버와 임시 DB가 종료되고 이번 자료가 삭제됩니다. 다음 실행에서는 새 비밀번호가 만들어집니다.

같은 서류를 세 계정으로 검토하려면 `.\scripts\try-seed.ps1 -ReviewWalkthrough`를 사용합니다. 기획부장 1, 학회장, 부학회장의 임시 로그인 정보가 표시됩니다. 앱을 닫으면 이 DB가 사라지므로 계정 단추로 로그아웃하고 다음 계정으로 전환하세요. [결재함 사용 안내](desktop-reviews.md)에서 제출부터 수정본 통과까지 따라 할 수 있습니다.

[설정 변경 공동 결재](settings.md)를 시험하려면 `.\scripts\try-seed.ps1 -SettingsWalkthrough`를 사용합니다. 이때만 `seed-settings` 명령이 기존 10명에 별도 관리자를 추가합니다. 관리자·학회장·부학회장의 시험 계정 정보가 표시됩니다.

한 직책만 시험하려면 실행할 때 계정을 선택하세요.

```powershell
.\scripts\try-seed.ps1 -Account president
```

| 계정 선택값 | 직책 | 보이는 방 수 | 2단계 인증 |
|---|---|---:|---|
| `president`, `vice` | 학회장, 부학회장 | 7 | 필요 |
| `finance1`, `finance2` | 총무부장 | 4 | 필요 |
| `planning1`, `planning2` | 기획부장 | 2 | 없음 |
| `pr1`, `pr2` | 홍보부장 | 2 | 없음 |
| `sports1`, `sports2` | 체육부장 | 2 | 없음 |

2단계 인증이 필요한 계정은 PowerShell에 표시된 시험용 키를 인증 앱에 **시간 기반**으로 등록합니다. 로그인할 때 6자리 번호를 입력하세요. 같은 번호는 한 번만 사용할 수 있습니다. 시험 종료 후 인증 앱의 시험용 항목도 지울 수 있습니다.

[실행 스크립트](../scripts/try-seed.ps1)는 이 PC에 준비된 `target\pgsql`의 PostgreSQL 18과 빌드한 실행 파일을 사용합니다. 다른 Windows PC에서는 [빌드 준비](../apps/desktop/README.md#빌드) 후 아래 명령을 실행하세요. 설치 위치가 다르면 마지막 경로를 바꿉니다.

```powershell
cargo build --locked -p server -p db
cargo xtask desktop --build-only
.\scripts\try-seed.ps1 -PostgresRoot 'C:\Program Files\PostgreSQL\18'
```

스크립트는 루프백 주소와 임시 포트를 사용합니다. PostgreSQL 설치 경로에 한글이 있으면 프로그램에 필요한 `bin`, `lib`, `share`만 임시 폴더로 복사합니다. 정리 전에 PowerShell 자체를 강제 종료하면 프로세스나 임시 폴더가 남을 수 있습니다.

## Android에서 USB로 시험하기

Windows PC에서 임시 학생회와 시험 계정 10개를 만들고 선택한 Android 기기에 **학생회 업무실 [USB]**를 설치합니다. 공개 도메인과 Firebase 없이 로그인과 권한, 서류와 결재를 확인할 수 있습니다. 푸시 수신은 [Firebase를 사용하는 실기기 시험](android-push.md#실제-기기-통과-검사)에서 별도로 확인하세요.

1. PC에 [Android 빌드 환경](../apps/mobile/README.md#windows에서-빌드하기)과 PostgreSQL 18, Node.js 20 이상, OpenSSL 3을 준비합니다. Git for Windows에 포함된 OpenSSL도 사용할 수 있습니다.
2. ARM64 앱을 실행할 수 있는 시험 기기의 USB 디버깅을 허용하고, 신뢰하는 PC에 연결합니다. 에뮬레이터를 사용하는 경우 먼저 부팅하세요.
3. 프로젝트 루트에서 실행합니다. PostgreSQL이 `target\pgsql` 외의 위치에 있으면 마지막 명령에 `-PostgresRoot 'C:\Program Files\PostgreSQL\18'`을 붙입니다.

```powershell
rustup target add wasm32-unknown-unknown aarch64-linux-android
cargo build --locked -p server -p db
if ($LASTEXITCODE) { throw '서버 빌드 실패' }
$sdk = if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { $env:ANDROID_SDK_ROOT }
& "$sdk\platform-tools\adb.exe" devices
$serial = Read-Host '시험 기기의 일련번호'
powershell.exe -NoProfile -File .\scripts\try-seed.ps1 -Android -Serial $serial -ReviewWalkthrough
```

**시험하는 동안 PowerShell 창과 USB 연결을 유지하세요.** 기획부장 1의 임시 로그인 정보로 앱에 로그인합니다. 체험 모드로 들어가면 서버 자료를 볼 수 없습니다. 공식 기록에서 다른 부서의 계획안이 보이고 해당 부서의 대화에는 들어갈 수 없는지 확인합니다. 공동 결재는 로그아웃 후 학회장과 부학회장 계정으로 차례로 확인합니다. 2단계 인증은 위의 시험 계정 안내를 따르세요. 화면 공유나 로그에 임시 로그인 정보와 인증 키가 남지 않게 주의하세요.

기획부장 계정으로 에뮬레이터에서 확인한 화면입니다. **대화 → 공식 기록**을 열면 다른 부서의 기록도 읽을 수 있습니다.

| 참여 중인 대화방 | 모든 방의 공식 기록 | 홍보부 계획안 열람 |
| --- | --- | --- |
| ![전체 광장과 기획부가 표시된 대화방 목록](screenshots/android-usb-rooms.png) | ![체육부 보고와 기획부 회의록, 학생회 장부와 홍보부 서류](screenshots/android-usb-records.png) | ![홍보부의 체육대회 홍보 계획안 본문](screenshots/android-usb-pr.png) |

**시험을 마칠 때** 앱에서 **더보기 → 설정 → 로그아웃**을 누른 뒤 PowerShell에서 Enter를 누릅니다. 실행 중인 USB 시험 앱을 닫고 이 실행에서 만든 전달 경로, 서버와 임시 데이터베이스를 정리합니다. 시험 앱은 기기에 남습니다. 다시 시험할 때는 명령을 다시 실행해 새 서버용으로 설치하세요. 더 이상 쓰지 않을 때는 기기에서 **[USB]** 표시가 붙은 앱만 제거하고 USB 디버깅을 끄세요.

### 지출 결재와 영수증 촬영 시험

위의 Android 준비 절차를 마친 후 **새 시험을 시작할 때** 아래 명령을 사용합니다. `$serial`은 앞 단계에서 선택한 기기의 일련번호입니다. PC 앱만 사용하려면 `-Android -Serial $serial`을 빼세요.

```powershell
powershell.exe -NoProfile -File .\scripts\try-seed.ps1 -Android -Serial $serial -ExpenseWalkthrough
```

기획부장 1과 학회장, 부학회장 계정을 사용합니다. 임시 DB에 행사 준비물 예산 150,000원을 배정하고 두 건의 지출을 준비합니다. 초기 예약액은 60,000원, 남은 예산은 90,000원입니다.

| 서류 | 시험 시작 상태 | 확인할 항목 |
| --- | --- | --- |
| 촬영 연습용 생수 · 60,000원 | 두 결재자 승인 완료 | 기획부장 1의 촬영 후 지출 선택 목록에 보입니다. |
| 공동 결재용 수건 · 70,000원 | 두 결재자 모두 미결 | 두 사람이 승인하기 전에는 영수증을 등록할 수 없습니다. |

**촬영부터 확인하려면** PC에서 `target\expense-receipt.html`을 열어 화면에 띄우거나 인쇄하세요. 기획부장 1로 로그인한 뒤 **더보기 → 영수증 촬영**으로 들어갑니다. 모의 영수증을 촬영하고 네 모서리와 글씨를 확인한 뒤 **촬영 연습용 생수**를 선택합니다. 종이에 표시된 사용일, 상호 `TESTMART`와 금액 `60000`을 입력하고 원본 대조를 마친 뒤 등록하세요. 발급된 증빙 번호와 정산 내역을 확인합니다. 모의 영수증은 실제 회계 증빙으로 사용할 수 없습니다.

**공동 결재를 확인하려면** 화면 잠금이 설정된 기기에서 학회장과 부학회장으로 차례로 로그인합니다. 각 계정의 인증 앱 등록 키는 PowerShell에 표시됩니다. 시험 자료 준비 중 사용한 일회용 번호는 재사용할 수 없으므로 새 번호를 입력하세요. **결재 → 공동 결재용 수건**에서 먼저 기기 인증을 취소해 미결 상태를 확인합니다. 첫 번째 승인 후에는 예약액이 그대로이고, 두 번째 승인 후에는 예약액이 130,000원, 남은 예산이 20,000원이 됩니다. 기획부장 1로 돌아가 지출 상태를 확인합니다. 이 금액은 정산이나 추가 지출 없이 시험했을 때의 기준입니다.

이 옵션은 관리자 시험용 `-SettingsWalkthrough`와 함께 쓸 수 없습니다. [시험 자료 준비 코드](../crates/server/src/auth/development/expenses.rs)는 빈 개발 DB에 만든 시험 계정으로 서버의 로그인, 2단계 인증, 예산 및 지출 결재 절차를 실행한 뒤 준비용 세션을 종료합니다. 시험이 끝나면 서버와 임시 DB는 정리되며 모의 영수증 HTML은 다음 시험 때 갱신됩니다.

API 37 에뮬레이터에서 모의 영수증을 가상 카메라에 입력해 임시 서버로 전송한 화면입니다. 시험 번호는 실행 날짜에 따라 달라질 수 있습니다.

| 촬영 | 승인된 지출 선택 | 서버 발급 번호 | 정산 내역 대조 |
| --- | --- | --- | --- |
| ![모의 영수증과 네 모서리 확인](screenshots/android-trial-camera.png) | ![촬영 연습용 생수만 선택 가능](screenshots/android-trial-expense.png) | ![등록 후 증빙 번호 발급](screenshots/android-trial-receipt.png) | ![사용일·상호·금액과 증빙 번호 대조](screenshots/android-trial-settlement.png) |

### 연결과 저장 범위

- [실행 스크립트](../apps/mobile/local-trial.ps1)가 선택한 기기에만 `adb reverse --no-rebind`로 포트를 연결합니다. PC의 PostgreSQL, 서버와 [HTTPS 연결](../apps/mobile/trial-server.mjs)은 모두 `127.0.0.1`에서만 대기합니다. 기존 서버나 클라우드 파일 저장소, AI, FCM 설정은 사용하지 않습니다.
- 인증서는 실행마다 새로 만듭니다. 개인 키는 중계 프로세스의 메모리에서만 사용합니다. 시험 앱은 이 실행의 공개 인증서로 HTTPS와 실시간 알림 연결을 확인합니다. 휴대전화에 별도 인증서를 설치할 필요가 없습니다.
- 시험용 패키지는 `org.council.workroom.trial`이며 파일은 `target/android/council-hub-trial-arm64-v8a-debug.apk`입니다. 기존 `org.council.workroom`과 설치 공간이 다릅니다. 시험 서버가 끝나면 해당 APK로 다시 로그인할 수 없습니다. 시험용으로 만든 가상 자료만 사용하세요.

## 개발용 DB에 보관하기

작업 내용을 여러 번 열어 볼 때는 [개발용 PostgreSQL](../README.md#개발용-데이터베이스)을 준비합니다. `DATABASE_URL`이 **조직이 없는 별도의 시험 DB**를 가리키는지 확인합니다. 이 경로에서는 앱을 닫아도 자료가 유지됩니다.

```powershell
$env:COUNCIL_ENV = 'development'
cargo run --locked -p db --bin migrate
if ($LASTEXITCODE -ne 0) { throw 'Migration failed' }
if (-not $env:COUNCIL_TOTP_KEY) {
    $bytes = New-Object byte[] 32
    $rng = [Security.Cryptography.RandomNumberGenerator]::Create()
    try { $rng.GetBytes($bytes) } finally { $rng.Dispose() }
    $env:COUNCIL_TOTP_KEY = [BitConverter]::ToString($bytes).Replace('-', '').ToLowerInvariant()
}
$raw = cargo run --quiet --locked -p server -- seed
if ($LASTEXITCODE -ne 0) { throw 'Seed failed' }
$seed = ($raw -join [Environment]::NewLine) | ConvertFrom-Json
Remove-Variable raw
$seed.accounts | Format-Table name,email,role,totp_required
$seed.rooms | Format-Table name,kind
```

명령의 표준 출력에는 무작위 비밀번호와 2단계 인증 등록 주소가 포함됩니다. 위 예제는 출력을 변수에 받고 계정 목록에서 비밀값을 제외합니다. 나중에도 사용할 경우 시험용 암호화 키와 필요한 계정의 로그인 정보를 비밀 저장소에 보관하세요. 새 키로 기존 인증 정보를 복호화할 수 없습니다. 전체 JSON은 로그·문서·Git에 남기지 마세요.

아래 예제는 같은 창에서 기획부장 1의 로그인 정보를 확인하고, 시험 서버와 Windows 앱을 실행합니다. 앱 종료 시 서버도 중지합니다. 데이터베이스는 계속 유지됩니다.

```powershell
$person = $seed.accounts | Where-Object email -eq 'planning1@example.test'
$person | Select-Object email,password
$env:COUNCIL_BIND = '127.0.0.1:3000'
$env:COUNCIL_SERVER_URL = 'http://127.0.0.1:3000'
$env:COUNCIL_ORG_ID = $seed.org_id
$server = Start-Process -FilePath .\target\debug\server.exe -WindowStyle Hidden -PassThru
try {
    Start-Sleep -Seconds 1
    if ($server.HasExited) { throw 'Check server configuration and port 3000' }
    cargo xtask desktop
} finally {
    if (-not $server.HasExited) { Stop-Process -InputObject $server }
}
```

## 생성 범위와 검증

- [생성 코드](../crates/server/src/auth/development.rs)는 시험 조직과 임기 한 개, 부서 4개, 구성원 10명을 만듭니다. DB가 전체 광장·임원실·회계실과 부서 방 4개를 만듭니다. 관리자와 감사는 10명에 포함되지 않습니다.
- [체육대회 예시](../crates/server/src/auth/sample_rooms.sql)에는 방별 대화와 파일 이름 각 1개, 공식 서류·장부·회의록·보고 각 1개가 있습니다. 파일 원본이나 실제 회계 거래는 만들지 않습니다.
- `seed`는 개발용 가상 계정의 가입 상태를 직접 만듭니다. 실제 초대와 공동 승인 절차를 시험하려면 별도 빈 DB에서 [bootstrap-dev 절차](auth.md)를 사용합니다. 두 명령을 같은 DB에서 연속 실행할 수 없습니다.
- 이미 조직이 있으면 생성하지 않습니다. 실행 도중 오류가 나면 생성한 자료 전체가 취소됩니다. `--force`나 기존 DB 초기화 옵션은 없습니다.
- [자동 테스트](../crates/server/tests/cases/seed.rs)는 설정 누락과 운영 환경 차단, 동시 실행, 실패 시 취소, 열 계정의 로그인과 권한을 확인합니다. PostgreSQL 테스트에는 별도의 `TEST_DATABASE_URL`이 필요합니다.

```powershell
cargo test --locked -p server --test auth seed::
cargo test --locked -p server --test auth seed:: -- --ignored --test-threads=2
```
