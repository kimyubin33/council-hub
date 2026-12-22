# Android 알림과 기기 인증

## 사용 방법

- **더보기 → 설정 → 내 설정 · 기기 → 이 기기에 푸시 알림 연결**을 누릅니다. 휴대전화에서 알림 권한을 허용합니다. 이미 허용한 기기는 로그인 후 자동으로 연결을 시도합니다. 권한을 거부했다면 Android 설정에서 학생회 업무실의 알림을 켠 다음 다시 연결합니다.
- 종류별 모바일 체크 상자와 한국 시간 기준 방해 금지 시간을 바꾼 뒤 **설정 저장**을 누릅니다. 결재 요청·재알림과 대행 시작·종료는 필수입니다. Android 알림을 차단했거나 Google Play 서비스가 없으면 앱 안의 종 아이콘을 이용합니다.
- 푸시를 누르면 앱이 열립니다. 로그인 상태와 종 아이콘을 확인합니다. 푸시 자체는 서류의 읽음이나 승인을 처리하지 않습니다.
- **결재 → 내 차례인 서류 → 승인**에서 내용을 다시 확인합니다. 마지막 확인을 누르면 Android 11 이상에서는 강한 생체 인증 또는 기기 잠금, Android 8~10에서는 기기 잠금으로 본인을 확인합니다. 인증을 취소하거나 잠금이 없으면 승인 요청을 보내지 않습니다. 다시 시도할 때도 본인 확인이 필요합니다. 반려 사유 입력과 예산 초과 검사는 기존과 같습니다.
- **체험 모드 → 더보기 → 기기 인증 연습**은 휴대전화의 인증 창만 시험합니다. 실제 결재 권한이나 서명은 생기지 않습니다.

[잠금 미설정](screenshots/android-unlock-required.png) · [인증 취소](screenshots/android-unlock-cancel.png) · [인증 성공](screenshots/android-unlock-verified.png)

기기 인증은 앱이 승인 요청을 보내기 직전에 수행합니다. 서버는 로그인 세션·임기·결재 대상·회차·권한을 별도로 확인합니다. 서버가 휴대전화의 생체 인증 자체를 원격으로 증명받는 구조는 아닙니다. 지문, 얼굴 자료와 잠금 번호는 Android가 처리합니다.

## 운영 설정

같은 Firebase 프로젝트의 Android 앱과 서버를 사용합니다. 기존 서버 설정과 [Android 빌드 안내](../apps/mobile/README.md)를 먼저 확인하세요.

1. [Firebase Android 앱 등록](https://firebase.google.com/docs/android/setup)에 따라 패키지 `org.council.workroom`을 등록한 뒤 Android용 `google-services.json`을 저장소 밖에 둡니다. 이 파일은 앱용 공개 식별자를 제공하며 앱에 포함됩니다. Android API 키는 앱 패키지와 실제 서명 인증서에 맞게 제한하세요.
2. 서버에서 [FCM HTTP v1](https://firebase.google.com/docs/cloud-messaging/send/v1-api)을 활성화하고 메시지 발송 권한이 있는 서비스 계정을 준비합니다. 서비스 계정 JSON은 서버 프로세스만 읽을 수 있는 비공개 경로에 둡니다. 서버 환경 변수 `COUNCIL_FCM_CREDENTIALS`에는 파일 경로만 지정합니다. 서비스 계정 파일을 앱에 넣거나 GitHub에 올리지 마세요.
3. [DB 적용 절차](../README.md#개발용-데이터베이스)에 따라 [0027 마이그레이션](../crates/db/migrations/0027_push_devices.sql)을 적용하고 [실행 계정 권한](../scripts/grant-journal.sql)을 갱신한 뒤 서버를 다시 시작합니다. 서비스 계정 경로가 없으면 푸시 발송과 기기 등록을 비활성화하고 기존 앱 알림은 유지합니다.
4. 빌드 PC에서 학생회 서버의 HTTPS 주소와 조직 UUID v7을 지정하고 아래처럼 Android 설정 파일을 연결합니다. 서버 키가 들어 있는 파일을 선택하지 마세요.

```powershell
$env:COUNCIL_ANDROID_SERVER_URL = 'https://council.example.org'
$env:COUNCIL_ANDROID_ORG_ID = '00000000-0000-7000-8000-000000000001'
$env:COUNCIL_ANDROID_FIREBASE_JSON = 'C:\CouncilBuild\google-services.json'
powershell.exe -NoProfile -File .\apps\mobile\build-android.ps1
```

예시 주소와 UUID는 실제 시험 서버 값으로 바꿉니다. 세 변수를 지정하지 않으면 체험용 APK를 생성합니다. 이때 이전 빌드의 Firebase 설정도 초기화됩니다.

## 발송과 개인정보

[서버](../crates/server/src/auth/workspace/push.rs)는 약 30초마다 유효한 세션과 임기에 대해 아직 확인하지 않은 결재·결과·마감, 권한이 있는 방의 멘션, 일정 알림과 업무 알림을 모읍니다. 방해 금지 중에는 발송을 보류하고 종료 후 여전히 남아 있는 건을 묶어 알립니다. 수신 확인을 위해 세션 사용 시간을 연장하지 않습니다. 연결이 끊긴 기기에는 FCM에서 최대 5분까지 전달을 시도하도록 설정했습니다.

- 기기 토큰은 네이티브 코드와 인증된 서버에서 다룹니다. 한 토큰은 한 세션에만 연결됩니다. 기기 토큰 변경은 다음 로그인, 수동 연결, 앱 실행 중의 정기 확인 때 반영됩니다.
- [FCM 발송 코드](../crates/server/src/auth/workspace/push/fcm.rs)는 수신 기기 토큰과 임의의 연결 식별자를 사용합니다. 알림 데이터에 서류명·금액·대화 본문·이름·세션 토큰을 넣지 않습니다. [Android 수신 코드](../apps/mobile/DevicePlugin.kt)는 저장된 식별자와 일치할 때만 안내를 표시합니다. 로그아웃과 임기 전환 때 이전 연결을 지웁니다.
- FCM이 요청을 수락하면 현재 묶음을 기록합니다. 일시 오류는 2분 후부터 재시도하고, 등록 해제를 확인하면 토큰을 삭제합니다. 전송 수락만으로 휴대전화 수신을 확정할 수는 없습니다.
- [Android의 알림 권한](https://developer.android.com/develop/ui/views/notifications/notification-permission)과 [기기 인증 지원 범위](https://developer.android.com/identity/sign-in/biometric-auth)를 참고하세요.

## 실기기 사전 점검

공개 시험 서버와 Firebase가 준비되기 전에는 [USB 시험 서버](seed.md#android에서-usb로-시험하기)로 로그인과 결재를 연습할 수 있습니다. 이 방식은 FCM을 사용하지 않으며 아래의 실기기 통과 검사에는 포함되지 않습니다.

시험용 휴대전화에서 USB 디버깅을 켜고 신뢰하는 빌드 PC에 연결한 뒤 휴대전화에 표시되는 연결 요청을 확인하세요. 위의 세 환경 변수를 설정해 빌드한 PowerShell에서 프로젝트 루트를 기준으로 실행합니다.

```powershell
powershell.exe -NoProfile -File .\apps\mobile\check-device.ps1
```

[점검 도구](../apps/mobile/check-device.ps1)는 설치나 권한 변경, 로그인, 알림 발송을 하지 않습니다. 여러 기기를 연결했다면 아래 명령에서 시험용 기기를 선택하세요. 일련번호는 PC에서만 사용하세요.

```powershell
$sdk = if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { $env:ANDROID_SDK_ROOT }
$adb = Join-Path $sdk 'platform-tools\adb.exe'
& $adb devices
$serial = Read-Host '시험용 기기의 일련번호'
powershell.exe -NoProfile -File .\apps\mobile\check-device.ps1 -Serial $serial
```

| 항목 | 확인할 내용 |
| --- | --- |
| 앱 설정 | HTTPS 서버 주소와 학생회 UUID v7을 지정합니다. Android 설정 파일의 패키지와 Firebase 앱 ID의 프로젝트 번호가 일치해야 합니다. 서버 서비스 계정 파일은 사용할 수 없습니다. |
| 시험 서버 | PC에서 `GET /api/v1/ready`가 HTTP 200과 `{"status":"ready"}`를 반환하는지 확인합니다. 휴대전화에서의 접속과 서버의 FCM 발송 권한은 수동 시험에서 확인합니다. |
| APK | 빌드 시 APK 옆에 `.build.json` 파일로 모드, 설정 해시와 파일 해시만 저장합니다. 기록이 없거나 설정을 바꿨으면 다시 빌드합니다. |
| 실기기 | Android 8 이상, ARM64, 카메라와 사용 가능한 Google Play 서비스 패키지를 확인합니다. 에뮬레이터는 실기기 검사에서 제외합니다. |
| 설치본 | 기기에 설치된 기본 APK의 SHA-256을 로컬 ARM64 APK와 비교합니다. 기기가 해시 읽기를 차단한 경우에도 일치로 처리하지 않습니다. |

설치본만 없거나 다르다면 **시험용 기기와 시험용 Firebase 빌드**를 다시 확인한 뒤 아래 명령으로 설치하고 재점검합니다. 기존 앱이 다른 서명으로 설치되어 있다면 설치가 실패할 수 있습니다. 데이터가 있는 앱을 임의로 삭제하지 마세요.

```powershell
& $adb -s $serial install -r .\target\android\council-hub-arm64-v8a-debug.apk
powershell.exe -NoProfile -File .\apps\mobile\check-device.ps1 -Serial $serial
```

종료 코드 `2`는 준비할 항목이 남았음을, `0`은 수동 시험을 시작할 수 있음을 뜻합니다. `target/android/device-check.md`에는 시각, 항목별 조치와 직접 확인할 목록만 기록됩니다. 점검할 때마다 파일이 갱신되므로 기록은 별도 복사본에 남기세요.

### 로컬에서 다시 검증하기

첫 번째 명령은 휴대전화와 네트워크 없이 모의 응답으로 점검 도구를 검사합니다. 두 번째 명령은 [테스트 전용 PostgreSQL](../README.md#개발용-데이터베이스)에 연결되는 `TEST_DATABASE_URL`을 지정한 경우에만 실행하세요. [서버 통합 테스트](../crates/server/tests/cases/android.rs)는 HTTP 라우터와 임시 DB에서 로그인, 알림 수신자, 공동 결재, 지출 예약액, 증빙 중복 방지와 원본 조회 권한을 확인합니다. 푸시 발송에는 모의 발송기를, 촬영 파일에는 시험용 PNG를 씁니다.

```powershell
powershell.exe -NoProfile -NonInteractive -File .\apps\mobile\test-device.ps1
cargo test --locked -p server --test auth approval::expenses::android:: -- --ignored
```

## 실제 기기 통과 검사

시험용 학생회와 가상 자료를 사용합니다. Google Play 서비스가 있는 실제 Android 기기에서 로그인하고 알림을 연결합니다. 다른 시험 계정으로 결재를 올리고 앱이 백그라운드에 있는 동안 알림 수신을 확인합니다. 앱을 열고 승인을 한 번 취소한 뒤 미결 상태가 유지되는지 확인합니다. 다시 인증해 승인하고 다른 계정에서 최신 상태를 확인합니다. 지출자 계정으로 [영수증 촬영과 등록](../apps/mobile/README.md#영수증-촬영과-등록)을 마친 후 증빙 번호와 원본을 대조합니다. 로그아웃 뒤 이전 계정의 알림이 표시되지 않는지도 확인합니다.
