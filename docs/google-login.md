# Windows Google 로그인 시험 방법

2026년 12월 24일 · 개발 소스에서만 사용 가능

[공개 시험판 alpha.3](https://kimyubin33.github.io/council-hub/)은 [기존 로그인](auth.md)을 사용한다. 이 문서는 [가입 설계](design/google-join.md)의 첫 단계인 **기존 부장 계정 연결 및 로그인**을 다룬다. [학회장·부학회장의 개인별 첫 등록](officer-enrollment.md)은 별도 문서에서 안내한다. 팀원 신청과 두 임원 중 한 명의 승인, Android용 Google 로그인은 후속 단계다. 기존 초대와 업무 결재의 승인 기준은 변경하지 않았다.

## 연결하고 로그인하기

1. 아래의 시험 서버와 새로 빌드한 Windows 앱을 준비한다. 기존 부장 계정으로 로그인한다. 총무부장은 인증 앱의 6자리 번호도 입력한다.
2. 로그인 후 5분 안에 **내 계정 → 비밀번호 · 2단계 인증 → Google 계정 연결**을 누른다. 기본 브라우저에서 기존 계정과 이메일이 같은 시험용 Google 계정을 선택한다. 결과는 앱에서 확인한다. 이미 연결한 계정은 덮어쓰지 않는다.
3. 로그아웃한 다음 **Google 계정으로 로그인**을 선택한다. 2단계 인증이 설정된 경우 기존 인증 앱의 번호를 입력한다. 연결을 취소하려면 앱에서 취소를 누른다.
4. 다른 계정, 닫은 브라우저, 시간 초과, 잠긴 사용자로도 확인한다. 브라우저만 닫으면 앱에서 취소하거나 제한 시간이 끝날 때까지 기다려야 한다.

Google 로그인만으로 새 소속이 생기지 않는다. 처음 연결할 때는 기존 계정과 Google 계정의 소유를 모두 확인한다. 이후에는 조직과 Google의 고유 식별자(`sub`)로 계정을 찾는다. 동일한 이메일을 가진 다른 Google 계정이 기존 업무 기록을 이어받을 수 없다. 계정 교체·연결 해제는 아직 지원하지 않는다.

## 시험 서버 준비

1. [개발용 DB와 서버](auth.md)를 준비하고 `cargo run --locked -p db --bin migrate`로 [임원 등록 마이그레이션](../crates/db/migrations/0029_officer_enrollment.sql)을 포함한 최신 스키마를 적용한다. 운영 자료와 분리된 DB를 쓴다. 부장 계정의 실계정 시험에는 본인이 관리하는 시험용 Google 이메일로 가입을 마친 기존 부장 계정이 필요하다. 예제 자료의 `@example.test` 주소는 모의 인증 전용이다.
2. [Google의 데스크톱 OAuth 안내](https://developers.google.com/identity/protocols/oauth2/native-app)에 따라 별도 시험 프로젝트에서 동의 화면과 시험 사용자를 준비하고 클라이언트 유형 **데스크톱 앱**을 등록한다. 요청 범위는 `openid email`이다.
3. 서버 프로세스에 `COUNCIL_GOOGLE_DESKTOP_CLIENT_ID`를 설정한다. 해당 클라이언트에 발급된 `client_secret`이 있으면 `COUNCIL_GOOGLE_DESKTOP_CLIENT_SECRET`도 서버에만 설정한다. 다운로드한 설정 파일과 값은 앱·저장소·채팅에 넣지 않는다. 둘 다 생략하면 Google 로그인은 꺼진다. 설정을 바꾼 뒤 서버와 앱을 재시작한다.
4. [Windows 앱](../apps/desktop/README.md)에 `COUNCIL_SERVER_URL`과 `COUNCIL_ORG_ID`를 지정한다. 원격 시험 서버는 HTTPS를 사용한다. 앱 시작 때 `GET /api/v1/auth/google`에서 `enabled`가 참으로 확인되어야 버튼이 나타난다. 이 응답은 Google과의 실제 통신 성공을 보장하지 않는다.

## 인증 요청과 검증

- 앱이 기본 브라우저를 열고 임의의 로컬 포트에서 응답을 기다린다. `state`와 반환 주소를 검사하고, 취소 또는 160초 만료 시 수신을 중지한다. 앱 웹 화면은 Google 비밀번호나 인증 코드를 받지 않는다.
- `POST /api/v1/auth/google/start`로 발급받은 시도는 180초 동안 한 번만 쓸 수 있다. `/verify`로 인증 코드와 PKCE 증명을 보낸다. 연결은 별도 `/link/start`와 `/link/verify`에서 동일한 업무 세션으로만 진행한다. 요청은 서버 프로세스 메모리에 저장하므로 시험 중에는 한 인스턴스를 사용한다. 서버가 재시작되면 처음부터 다시 로그인한다.
- 서버가 Google에 코드를 교환하고 [ID 토큰](https://developers.google.com/identity/gsi/web/guides/verify-google-id-token)의 서명, 발급자, 대상 클라이언트, 만료, 일회용 값과 이메일 확인 여부를 검증한다. 원본 토큰은 저장하지 않는다. 계정 연결과 감사 기록을 한 트랜잭션에서 처리한다.
- 기존 잠금·정지·소속·2단계 인증 규칙을 그대로 적용한다. 학회장단은 임기별 직책을 활성화해야 Google로 업무실에 들어갈 수 있다. 관리자 계정은 이 경로를 사용하지 않는다.

## 실제 Google 정보 없이 검증하기

```powershell
cargo test --locked -p server --lib auth::google
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml session::google
# TEST_DATABASE_URL이 폐기 가능한 시험 DB를 가리킬 때만 실행한다.
cargo test --locked -p server --lib auth::google -- --ignored
```

테스트가 임시 키와 로컬 인증 서버를 만든다. DB 검사는 독립 스키마에서 연결 전 접근, 이메일 불일치, 다른 조직, 중복 연결, 만료된 세션, 로그인과 총무부장 추가 인증, 임원 제한, 잠금·정지 및 감사 기록을 확인한다. 실제 Google 동의 화면부터 Windows 앱 복귀까지의 검증은 별도로 필요하다.
