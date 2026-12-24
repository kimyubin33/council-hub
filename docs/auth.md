# 초대부터 로그아웃까지

> 현재 [Windows 공개판](https://kimyubin33.github.io/council-hub/)의 인증 절차다. 개발 소스에서는 [기존 계정의 Google 로그인](google-login.md), [임원 첫 등록](officer-enrollment.md), [팀원 가입 신청과 심사](team-join.md)를 시험할 수 있다. 전체 절차는 [설계](design/google-join.md)와 [화면 시안](design/google-join.html)을 참고한다.

1-4에서 구현한 [인증 서버](../crates/server/src/auth/mod.rs)의 사용법이다. 지금은 로컬 시험용이다. [데스크톱 로그인](../apps/desktop/README.md)은 이 서버와 연결할 수 있다. 브라우저 시안은 독립적으로 동작한다. 실제 학생의 정보나 운영용 비밀번호를 입력하지 않는다.

## 개발용 계정으로 실행하기

이미 가입된 구성원 10명으로 시작하려면 [시험 자료 생성](seed.md)을 이용한다. 아래 절차는 초대와 가입을 연습하는 별도 경로다. 두 경로는 각각 빈 DB에서 시작한다.

1. [개발용 PostgreSQL](../README.md#개발용-데이터베이스)을 준비한다. 현재 PowerShell의 `DATABASE_URL`이 **조직이 하나도 없는 시험 DB**를 가리키는지 확인한다.
2. 프로젝트 폴더에서 아래 명령을 실행한다. 마이그레이션은 기존 1-3 스키마에도 적용할 수 있다. `bootstrap-dev`는 개발 환경에서 최초 한 번만 실행된다.

```powershell
$env:COUNCIL_ENV = 'development'
$env:COUNCIL_BIND = '127.0.0.1:3000'
cargo run --locked -p db --bin migrate
if ($LASTEXITCODE -ne 0) { throw 'Migration failed' }
if (-not $env:COUNCIL_TOTP_KEY) {
    $keyBytes = New-Object byte[] 32
    $rng = [Security.Cryptography.RandomNumberGenerator]::Create()
    $rng.GetBytes($keyBytes)
    $rng.Dispose()
    $env:COUNCIL_TOTP_KEY = [BitConverter]::ToString($keyBytes).Replace('-', '').ToLowerInvariant()
}
$seedJson = cargo run --quiet --locked -p server -- bootstrap-dev
if ($LASTEXITCODE -ne 0) { throw 'Development bootstrap failed' }
$seed = ($seedJson -join [Environment]::NewLine) | ConvertFrom-Json
$seed.invites | Format-Table role,email,totp_required
```

첫 실행은 시험 조직·임기·부서 4개와 관리자·학회장·부학회장 초대 3개만 만든다. 가입 전에는 사용자나 세션이 생성되지 않는다. 이미 조직이 있거나 `COUNCIL_ENV=production`이면 거절한다. 이 예외는 시험용 초기 구성에만 사용한다. 운영용 최초 관리자를 등록하는 절차는 별도로 정해야 한다.

`$seed`에는 한 번만 반환되는 초대 토큰이 있다. 화면 공유·로그·Git에 원문을 남기지 않는다. 위에서 만든 키는 현재 PowerShell 세션에만 있다. 기존 DB를 다시 사용할 때는 **처음 사용한 키**를 비밀 저장소에서 가져와야 한다. 키를 바꾸거나 잃으면 이전에 등록한 인증 앱의 비밀키를 해독할 수 없다.

3. 같은 PowerShell 창에서 아래 명령을 실행한다. Windows에서 서버 창이 별도로 열리고 서버는 현재 창의 환경 변수를 상속한다. 서버가 실행되는 동안 원래 창에서 예제를 계속 진행한다.

```powershell
cargo build --locked -p server
if ($LASTEXITCODE -ne 0) { throw 'Server build failed' }
$server = Start-Process -FilePath .\target\debug\server.exe -PassThru
$base = 'http://127.0.0.1:3000/api/v1'
Start-Sleep -Seconds 1
if ($server.HasExited) { throw 'Check server configuration or port 3000' }
$ready = Invoke-RestMethod -Uri "$base/ready" -ErrorAction Stop
if ($ready.status -ne 'ready') { throw 'Check migration status' }
```

4. 서버가 준비되면 시험 관리자 한 명을 가입시키고 로그인한다. 임의로 만든 시험용 비밀번호는 현재 창의 변수에만 둔다. 아래 동의 예시는 가상 계정용이다. 실제 가입 화면에는 동의문과 사용자의 직접 선택이 필요하다.

```powershell
function Invoke-CouncilTestPost($Path, $Payload, $Headers = @{}) {
    $body = [Text.Encoding]::UTF8.GetBytes(($Payload | ConvertTo-Json -Compress))
    Invoke-RestMethod -Uri "$base/$Path" -Method Post -Headers $Headers -ContentType 'application/json; charset=utf-8' -Body $body
}
$admin = $seed.invites | Where-Object role -eq 'ADMIN'
$testPassword = [Guid]::NewGuid().ToString('N')
$account = Invoke-CouncilTestPost "invites/$($admin.invite_id)/accept" @{
    token = $admin.token
    name = '시험 관리자'
    password = $testPassword
    privacy_consent = $true
}
$login = Invoke-CouncilTestPost 'auth/login' @{
    org_id = $account.org_id
    email = $admin.email
    password = $testPassword
    device_name = '시험 PC'
}
$headers = @{ Authorization = "Bearer $($login.token)" }
(Invoke-RestMethod "$base/sessions" -Headers $headers).sessions | Format-Table device_name,current,last_used_at
Invoke-CouncilTestPost 'auth/logout' @{} $headers | Format-List revoked
```

[임기별 권한과 방 목록](access.md#서버-사용법)도 확인하려면 마지막 로그아웃 명령을 실행하기 전에 시험한다. 시험을 마치면 서버 창에서 Ctrl+C를 눌러 종료한다.

## 인증 API

모든 경로 앞에 `/api/v1`을 붙인다. 요청과 응답은 JSON이며, 인증이 필요한 요청에는 `Authorization: Bearer <token>`을 보낸다. `org_id`는 초대에서 얻는다. 같은 이메일이 여러 조직에서 사용돼도 로그인 대상을 구분한다.

| 요청 | 보내는 값과 결과 |
|---|---|
| `POST /invites` | 해당 임기 관리자가 `term_id, email, role`과 필요 시 `department_id`를 보낸다. 부장·총무부장은 부서가 필수다. 응답의 초대 링크는 48시간 유효하다. |
| `GET /invites` | 관리자와 학회장단이 현 임기에서 처리 중인 초대의 이메일·역할·부서와 두 승인 상태를 확인한다. 토큰은 제외한다. |
| `POST /invites/{id}/approve` | 해당 임기의 학회장과 부학회장이 각자 호출한다. 둘 다 승인하면 `approved`가 참이다. 초대자가 자신의 요청을 승인할 수 없다. |
| `POST /invites/{id}/totp` | 초대받은 사람이 `token`을 보낸다. 반환된 `otpauth_url`은 인증 앱 등록용이며 다시 요청하면 이전 등록 정보가 교체된다. 외부 QR 생성 사이트로 전송하지 않는다. |
| `POST /invites/{id}/accept` | `token, name, password, privacy_consent`와 등록한 경우 문자열 `totp_code`를 보낸다. 이름은 1~80자, 비밀번호는 10자 이상·UTF-8 1,024바이트 이하다. 승인자·임기·초대 유효성을 확인하고 계정·소속·감사 기록과 초대 소비를 한 번에 저장한다. |
| `POST /auth/login` | `org_id, email, password, device_name`을 보낸다. 2단계 인증을 쓰면 5분짜리 `challenge`를 받는다. 새 요청은 기존 인증 대기를 교체한다. 다른 경우에는 바로 세션을 받는다. |
| `POST /auth/totp` | `challenge, code`를 보낸다. `code`는 앞의 0을 유지하는 6자리 문자열이다. 성공하면 세션을 받는다. |
| `GET /sessions` | 본인의 유효한 기기별 세션과 UTC 시각을 반환한다. `current`는 현재 세션, `new_login`은 현재 세션이 시작된 뒤 로그인한 다른 활성 세션을 뜻한다. 실시간 푸시는 이후 단계에서 연결한다. |
| `DELETE /sessions/{id}` | 본인의 해당 세션을 폐기한다. `DELETE /sessions`에 `session_id`를 담아도 된다. 다른 계정의 세션과 존재하지 않는 세션 모두 404로 응답한다. |
| `POST /auth/logout` | 현재 세션을 폐기한다. 폐기한 토큰으로 다시 요청하면 401을 반환한다. |

초대 링크 형식은 `council://invite/{id}#{token}`이다. 앱에서 링크를 열고 QR을 표시하는 기능은 화면 단계에서 연결한다. 현재 서버는 링크를 반환하고 메일을 직접 발송하지 않는다.

## 인증 기준과 검증

- 학회장·부학회장·총무부장은 TOTP가 필수다. 나머지는 가입 시 선택할 수 있다. 등록 후에는 직책과 관계없이 2단계 인증을 완료해야 세션이 발급된다. 가입에 사용한 번호는 다시 쓸 수 없으므로 첫 로그인 때는 다음 번호를 입력한다.
- [결재 대행](approval-api.md) 중에는 초대 승인과 가입을 통한 역할 부여를 차단한다. 부재자가 2단계 인증에 성공하면 진행 중인 본인 대행과 동의 절차가 종료된다. 시작 전 예약은 유지된다.
- [RFC 6238](https://www.rfc-editor.org/rfc/rfc6238.html#section-5.2)에 따라 인증번호는 30초 단위다. 앞뒤 한 구간까지 확인하고, 이미 사용한 구간과 더 오래된 구간을 거부한다. 비밀키는 서버 환경 변수에 둔 키로 AES-256-GCM 암호화하며 계정 ID에 묶는다.
- 기본 정책에서는 비밀번호와 2단계 인증 실패를 합쳐 5회가 되면 15분간 잠긴다. 비밀번호만 맞혀서는 실패 횟수가 지워지지 않는다. 잠김·미등록·인증 실패는 같은 401 응답을 사용한다. 서버는 [OWASP의 비밀번호 저장 지침](https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html)에 맞춰 Argon2id와 개별 무작위 솔트를 사용한다.
- 초대·로그인 대기·세션 토큰은 각각 무작위 32바이트로 만들고 DB에는 SHA-256 해시를 저장한다. 기본 만료 기간은 무활동 30일이다. 인증할 때마다 계정과 접근 가능한 임기의 소속을 확인한다. [세션 관리 참고 자료](https://cheatsheetseries.owasp.org/cheatsheets/Session_Management_Cheat_Sheet.html)
- 로그인 실패 한도, 잠금 시간과 세션 무활동 기간은 [설정 변경 공동 결재](settings.md)로 바꾼다. 학회장과 부학회장의 승인이 모두 필요하다. 만료 기간을 늘려도 이미 만료된 세션은 복구되지 않는다.
- 임기가 끝나도 소속이 회수되지 않은 구성원은 당시 허용된 범위에서 읽기만 가능하다. 관리자 단독 자격은 종료 시점에 만료된다. 초대 생성·공동 승인·수락에는 진행 중인 임기가 필요하다.
- 운영 전에는 HTTPS, 키 백업·교체, 계정 분실 복구, 초대 전달, 개인정보 동의문, 새 기기 실시간 알림을 별도로 준비한다.

[통합 테스트](../crates/server/tests/auth.rs)는 시험 DB에서 매번 새 스키마를 만든다. 실제 구성원이나 임기 데이터가 필요 없다.

```powershell
$env:TEST_DATABASE_URL = $env:DATABASE_URL
cargo test --locked -p server --test auth -- --ignored --test-threads=2
```
