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
