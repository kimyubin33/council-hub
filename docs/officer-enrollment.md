# 학회장·부학회장 첫 등록

2026년 12월 24일 · Windows 개발판 · [Google 로그인 준비](google-login.md) · [전체 설계](design/google-join.md)

학회장과 부학회장은 **각자 본인 계정으로 임기마다 한 번** 직책을 등록한다. 서로의 코드나 다른 사람의 승인을 기다릴 필요가 없다. 다음 로그인부터는 Google 계정과 인증 앱의 6자리 번호만 사용한다. [공개판 alpha.3](https://kimyubin33.github.io/council-hub/)에는 이 기능이 없다.

## 임원이 할 일

1. **Google 계정으로 로그인**을 누르고 담당자에게 미리 알린 계정을 선택한다.
2. 화면의 임기와 직책을 확인한다. 잘못 표시되면 입력을 중단하고 발급 담당자에게 알린다.
3. 개인별 16자리 코드를 입력하고 정보 사용에 동의한다. 같은 이메일로 쓰던 학생회 계정이 Google과 아직 연결되지 않았다면 기존 **학생회 업무실 비밀번호**도 입력한다. Google 비밀번호는 Google 화면에서만 사용한다.
4. 인증 앱을 기존에 등록했다면 해당 앱의 번호를 입력한다. 처음 사용하는 경우 인증 앱에서 설정 키 직접 입력을 선택하고 화면에 표시된 키를 등록한다. 인증 앱의 6자리 번호를 입력하고 **직책 활성화 및 로그인**을 누른다.

![가상 학회장 계정의 첫 등록 화면](screenshots/officer-registration.png)

| 상황 | 처리 방법 |
|---|---|
| 코드를 확인하기 전 화면이 닫힘 | 동일한 Google 계정으로 로그인하고 유효한 코드를 다시 입력한다. |
| 코드는 확인했고 인증 앱 확인 전 중단됨 | 10분 이내에 같은 Google 계정으로 재개한다. 새 인증 앱 등록 중이었다면 가장 최근 화면의 설정 키를 사용한다. 이미 사용하던 인증 앱의 키는 유지된다. |
| 입력 실패가 5회 누적됨 | 해당 계정과 요청 출처의 등록 시도가 15분간 제한된다. 등록 시간이 지났다면 재발급을 요청한다. |
| 코드가 만료됐거나 등록을 끝내지 못함 | 담당자가 본인과 직책을 다시 확인하고 새 코드를 발급한다. 이전 코드와 미완료 등록은 즉시 무효가 된다. |
| 등록을 마친 뒤 기기나 인증 앱 분실 | 최초 코드를 재사용할 수 없다. 운영 담당자에게 본인 확인과 복구를 요청한다. 복구 자동화는 개발 범위에 포함되지 않았다. |

## 발급 담당자의 시험 절차

직책 코드는 서버의 관리 명령으로만 발급한다. 웹 화면이나 앱 안에서 임원이 본인 코드를 발급할 수 없다. 담당자는 발급 전 명단과 본인을 확인하고, 각 코드와 수신자를 대조한 후 **개별 전달**한다. 화면 공유, 콘솔 기록, 단체 채팅과 저장소에 코드·설정 키를 남기지 않는다.

### 1. 빈 개발 DB에서 시험 조직 준비

[인증 환경](auth.md)의 `DATABASE_URL`과 `COUNCIL_TOTP_KEY`를 준비하고 [데스크톱 OAuth 클라이언트](google-login.md) 설정을 서버에 적용한다. 아래 명령은 기존 조직이 없는 개발 DB에서만 실행한다. 임원이 이미 있는 조직은 이 초기화를 생략하고 확인한 조직과 임기 ID를 아래 발급 명령에 사용한다.

```powershell
$OutputEncoding = [System.Text.UTF8Encoding]::new($false)
[Console]::OutputEncoding = $OutputEncoding
$env:COUNCIL_ENV = 'development'
cargo build --locked -p db -p server
if ($LASTEXITCODE) { throw 'Build failed' }
& .\target\debug\migrate.exe
if ($LASTEXITCODE) { throw 'Migration failed' }
$trial = (& .\target\debug\server.exe officer-trial | Out-String) | ConvertFrom-Json
if ($LASTEXITCODE -or !$trial.term_id) { throw 'Trial setup failed' }
```

`officer-trial`은 시험 조직과 임기·부서·방을 준비한다. 사용자를 미리 만들지 않는다. 기존 `bootstrap-dev`의 초대와 혼용하지 않는다. 같은 자리나 주소에 유효한 초대가 있으면 발급을 거부한다.

### 2. 한 사람씩 코드 발급

아래 예시는 학회장용이다. 부학회장은 `role`을 `VICE_PRESIDENT`로 바꾸고 **다른 이메일과 이름**을 입력한다. 한 명의 전달을 마친 후 다음 사람의 코드를 발급한다.

```powershell
$registration = @{
    org_id = $trial.org_id
    term_id = $trial.term_id
    role = 'PRESIDENT'
    name = Read-Host '등록할 임원 이름'
    email = Read-Host '본인의 Google 이메일'
}
$registration | ConvertTo-Json -Compress | & .\target\debug\server.exe issue-officer
```

- 명령은 코드와 만료 시각을 한 번 출력한다. 코드는 최대 24시간 유효하며 임기가 먼저 끝나면 즉시 만료된다. 코드 확인 뒤 인증 앱 등록에는 최대 10분이 주어진다.
- Gmail과 Google Workspace의 [Google이 소유를 확인하는 주소](https://developers.google.com/identity/gsi/web/guides/verify-google-id-token)를 사용한다. 외부 이메일은 별도 본인 확인을 거쳐 확인한 Google `sub` 값을 `google_subject`로 지정하거나 기존 계정에 연결된 식별자가 있어야 한다. 신청자가 임의로 보낸 식별자나 이메일만으로 등록하지 않는다.
- 재발급 시 동일한 임기·직책·이메일·지정 계정을 유지하고 `$registration.reissue = $true`를 추가해 발급 명령을 다시 실행한다. 직책별로 15분 동안 최초 발급을 포함해 최대 5회 가능하다. 활성화된 직책을 이 명령으로 교체할 수 없다.
- 같은 조직의 두 임원을 동시에 같은 사람에게 지정하거나, 회수된 소속을 되살리거나, 임기 중 기존 사용자의 다른 직책을 덮어쓸 수 없다.

### 3. 접속 확인

서버를 실행하고 Windows 개발판에 `COUNCIL_SERVER_URL`과 `COUNCIL_ORG_ID`를 지정한다. 임기 ID는 서버가 등록 정보에서 결정한다. 발급한 두 계정을 각각 시험한다. 실제 운영 명단과 Google 계정 정보는 공개 저장소에 넣지 않는다.

## 검증 범위

[등록 처리](../crates/server/src/auth/officers.rs)는 Google 로그인 뒤 받은 짧은 등록용 토큰만 받는다. 토큰은 Windows 네이티브 계층에 보관한다. 코드를 한 번 사용하면 등록용 토큰을 교체한다. 재로그인도 이전 등록용 토큰을 무효화한다. 이미 확인한 코드의 등록 기한을 늘리지 않는다. 서버는 요청 출처를 직접 연결된 IP 기준으로 구분하므로 프록시나 공동 네트워크에서는 제한을 공유할 수 있다.

최종 인증 성공 시 사용자·Google 연결·소속·업무 세션과 감사 기록을 함께 반영한다. 기존 사용자 번호와 과거 기록은 유지한다. 이전 기기의 세션을 회수하고 현재 임기에 활성화된 임원은 비밀번호 로그인으로 돌아갈 수 없다. 신규 계정은 비밀번호를 생성하지 않는다.

[임시 DB 자동 검사](../crates/server/src/auth/google/tests/database/officers.rs)는 모의 Google 인증으로 진행한다. 폐기할 수 있는 PostgreSQL 18 DB의 `TEST_DATABASE_URL`을 설정한 후 다음 명령을 실행한다.

```powershell
cargo test --locked -p server --lib auth::google -- --include-ignored
```

실제 Google 동의 화면과 기기 확인, 다음 임기의 공동 인수인계 절차, 복구 절차, 개인정보 보관 기준 확정은 운영 전 별도로 진행한다.
