# Android 개발판

Tauri 2로 만든 **학생회 업무실**의 6-4 개발판입니다. ARM64 디버그 APK를 생성하고 앱 서명, 실행 화면과 자체 AI 제외 여부를 확인합니다. 결재 승인 시 기기 인증과 [FCM 푸시 연결](../../docs/android-push.md)을 지원합니다. 기본 개발판에는 학생회 서버와 Firebase 프로젝트 정보가 포함되지 않습니다.

[로그인](../../docs/screenshots/android-login.png) · [홈](../../docs/screenshots/android-home.png) · [결재](../../docs/screenshots/android-review.png) · [방 목록](../../docs/screenshots/android-rooms.png) · [대화](../../docs/screenshots/android-chat.png) · [일정](../../docs/screenshots/android-calendar.png) · [더보기](../../docs/screenshots/android-more.png)

## 휴대전화에서 둘러보기

로그인 화면에서 **체험 모드로 둘러보기**를 누르면 가상 계정으로 아래 화면을 확인할 수 있습니다. 실제 계정에서는 서버에서 허용한 메뉴와 방만 표시됩니다.

| 하단 탭 | 사용 방법 |
| --- | --- |
| 홈 | 결재 대기 건과 일정, 예산 등의 카드를 위아래로 스크롤합니다. 카드 제목 옆의 화살표로 해당 메뉴를 엽니다. |
| 결재 | 결재함에서 서류를 열고 본문과 결재 현황을 확인합니다. 내 차례인 서류는 화면 아래에서 반려 사유를 입력할 수 있습니다. 체험 자료는 읽기 전용입니다. 승인은 확인창과 Android 본인 확인을 거칩니다. |
| 대화 | 참여 중인 방을 골라 대화나 파일을 엽니다. 왼쪽 위 화살표로 방 목록에 돌아갑니다. 읽기 전용 방에는 메시지 입력창이 없습니다. |
| 일정 | 일정이 있는 날은 날짜 아래에 점이 표시됩니다. 날짜를 누르면 그날의 목록이 나오고 오른쪽 아래 **＋**로 새 일정을 추가합니다. 체험 모드의 오늘은 2026년 12월 19일로 고정되며, 추가한 일정은 체험 종료 시 사라집니다. |
| 더보기 | 방별 파일, 할 일, 예산 현황, 공식 기록, 규율, AI 도우미, 알림과 계정 설정을 엽니다. 증빙 등록 권한이 있는 계정과 체험 모드에는 영수증 촬영 메뉴도 보입니다. | 체험 모드에서 **기기 인증 연습**을 누르면 실제 결재 없이 잠금 확인을 시험할 수 있습니다.

다른 부서의 서류·장부·회의록·보고는 **더보기 → 공식 기록**에서 찾습니다. 공식 기록을 볼 수 있어도 방의 대화·일반 파일 열람이나 작성 권한이 추가되지는 않습니다.

## 푸시 알림과 승인

실제 계정에서 **더보기 → 설정 → 내 설정 · 기기 → 이 기기에 푸시 알림 연결**을 누릅니다. Android 설정과 서버 설정이 모두 필요합니다. [기기 인증, 알림 설정, 서버 구성 및 실제 기기 검사](../../docs/android-push.md)를 참고하세요.

## 영수증 촬영과 등록

승인된 지출이 없는 경우 [지출 결재와 영수증 촬영 시험](../../docs/seed.md#지출-결재와-영수증-촬영-시험)에서 가상 계정과 인쇄용 모의 영수증을 준비할 수 있습니다. 이 시험은 별도 USB 앱과 임시 서버를 사용합니다.

[촬영 준비](../../docs/screenshots/android-capture.png) · [다시 촬영](../../docs/screenshots/android-retake.png) · [촬영 원본](../../docs/screenshots/android-original.png) · [자동 자르기](../../docs/screenshots/android-crop.png) · [지출 선택](../../docs/screenshots/android-expense.png) · [입력값 대조](../../docs/screenshots/android-check.png) · [모의 증빙 번호](../../docs/screenshots/android-evidence.png)

**더보기 → 영수증 촬영**을 엽니다. 체험 모드에서는 **예시 영수증으로 연습**을 누르면 카메라 없이도 잘라낸 사진과 촬영 원본을 비교하고, 가상 지출을 골라 모의 번호를 확인할 수 있습니다. 체험 중 직접 촬영한 사진도 서버로 보내지 않습니다.

1. **카메라 열기**를 누르고 카메라 사용을 허용합니다. 마이크나 사진 보관함 권한은 요청하지 않습니다. 촬영을 취소하거나 앱을 백그라운드로 보내면 카메라가 꺼집니다.
2. 어두운 바닥 위에 영수증 한 장을 놓고 점선 안에 네 모서리를 맞춥니다. **촬영**을 누르면 기기에서 밝은 종이의 경계와 글자 대비를 검사합니다. 배경이 밝거나 인쇄가 흐리면 조명이나 바닥을 바꿔 다시 찍으세요.
3. **촬영 원본 보기**로 주변에 개인정보가 찍히지 않았는지 확인합니다. 자동 자르기는 미리보기에만 적용합니다. 등록 파일은 촬영한 JPG·PNG 원본입니다. 기기가 사진 촬영 기능을 지원하지 않으면 전체 카메라 프레임을 PNG로 보존합니다.
4. **이 사진 사용**을 누르고 본인이 올려 승인된 지출을 선택합니다. 등록 권한과 정산 상태를 다시 확인합니다. 정산 화면의 **영수증 추가**에서 시작하면 그 지출로 바로 연결되며 기존 파일을 선택할 수도 있습니다.
5. 사용일·상호·금액을 직접 입력하고 사진과 대조합니다. 모서리, 선명도와 입력값을 모두 확인한 뒤 **촬영 원본 등록**을 누르세요. 응답을 받지 못했다면 **정산 내역 보기**에서 등록 여부를 먼저 확인합니다.
6. 서버가 발급한 증빙 번호를 종이 원본에 적고 총무부에 제출합니다. [원본 제출과 정산 절차](../../docs/receipts.md)를 따르세요.

현 임기의 부서가 지정된 부장·총무부장 계정에서 사용합니다. 정산을 처음 작성하거나 반려된 경우에만 추가할 수 있습니다. 촬영한 사진은 앱의 임시 메모리에만 두며, 등록 전에 창을 닫거나 다시 찍으면 이전 사진이 사라집니다.

## Windows에서 빌드하기

프로젝트 루트에서 Windows PowerShell로 실행하세요. 이 저장소의 한글 경로로 빌드를 검증했습니다.

1. Rust stable, MSVC 빌드 도구, Node.js와 npm을 준비합니다. Android Studio의 SDK Manager에서 Android SDK Platform 36과 37, Build Tools, Platform Tools, NDK를 설치합니다. 이 PC에서는 Android Studio 내장 JDK 25, Build Tools 36.0.0과 NDK 30.0.16248370을 사용했습니다.
2. `ANDROID_HOME`은 SDK 폴더, `NDK_HOME`은 버전 번호가 붙은 NDK 폴더로 지정합니다. 각각 `ANDROID_SDK_ROOT`, `ANDROID_NDK_HOME`도 인식합니다. `JAVA_HOME`을 지정하지 않으면 Android Studio 기본 경로의 `jbr` 폴더를 사용합니다.
3. 다음을 실행합니다. 첫 실행에는 Rust 패키지, Tauri CLI와 Gradle 도구를 받기 위한 인터넷 연결이 필요합니다.

```powershell
rustup target add wasm32-unknown-unknown aarch64-linux-android
powershell.exe -NoProfile -File .\apps\mobile\build-android.ps1
```

결과는 `target\android\council-hub-arm64-v8a-debug.apk`입니다. [빌드 스크립트](build-android.ps1)가 서명을 검증하고 SHA-256을 출력합니다. 앱 식별자는 `org.council.workroom`, 최소 API는 26입니다. 이 APK에는 개발용 서명이 적용됩니다. 실제 학생회 자료를 사용하지 마세요.

- Windows NDK 링커의 한글 경로 오류를 피하기 위해 Rust 컴파일 결과는 기본적으로 `%LOCALAPPDATA%\CouncilHub\android-target`에 저장합니다. 해당 경로에 한글이 있으면 `-NativeTarget D:\council-build`처럼 영문 경로를 지정하세요.
- ARM64 앱 실행을 지원하지 않는 x86_64 에뮬레이터에서는 먼저 `rustup target add x86_64-linux-android`를 실행하고 스크립트에 `-Architecture x86_64`를 추가합니다. 이번에 설치와 실행을 검증한 파일은 ARM64용입니다.
- `src-tauri/gen/android`는 빌드할 때 다시 생성됩니다. 상태 표시줄, 탐색 영역과 키보드의 여백은 [MainActivity.kt](MainActivity.kt)에서 처리합니다. 실행 아이콘은 기존 데스크톱 앱 아이콘에서 생성합니다.

## 실행과 서버 연결

서버 설정이 없는 APK에서는 **체험 모드로 둘러보기**를 선택하세요. 시험 서버에 연결할 때만 빌드 전에 환경 변수 `COUNCIL_ANDROID_SERVER_URL`과 `COUNCIL_ANDROID_ORG_ID`를 함께 설정합니다. 경로·사용자 정보·질의 문자열이 없는 HTTPS 주소와 학생회 UUID v7만 사용합니다. 두 값은 APK에 포함되므로 토큰이나 비밀번호 등 비밀값을 넣지 마세요.

[공통 세션 코드](../desktop/src-tauri/src/session/mod.rs)는 기존 로그인 및 임기별 권한 검사를 사용합니다. 장부 정정, 통장 대조, 마감과 관리 변경은 데스크톱에서 처리합니다.

모바일 UI 단위 테스트는 프로젝트 루트에서 `cargo test --locked -p ui-app --features mobile`로 실행합니다. [모바일 전용 스타일](../../ui/app/mobile.css)은 모바일 화면을 빌드할 때만 적용됩니다.

## 실기기 사전 점검

아직 시험 서버가 준비되지 않았다면 [USB로 임시 학생회에 로그인](../../docs/seed.md#android에서-usb로-시험하기)할 수 있습니다. 이때 설치되는 **학생회 업무실 [USB]**는 가상 계정 전용입니다. 아래의 실기기 점검은 일반 패키지에서 Firebase 수신까지 시험할 때 사용합니다.

프로젝트 루트에서 같은 빌드 설정으로 `powershell.exe -NoProfile -File .\apps\mobile\check-device.ps1`을 실행하세요. 휴대전화가 여러 대라면 `-Serial` 뒤에 시험 기기의 일련번호를 지정합니다. 결과는 `target/android/device-check.md`에 저장됩니다. 체험용 APK도 확인할 수 있지만 실제 알림과 결재 시험에는 Firebase를 설정한 시험용 APK가 필요합니다.

[시험용 APK 설치와 점검 결과 해석](../../docs/android-push.md#실기기-사전-점검) · [직접 확인할 항목](../../docs/android-push.md#실제-기기-통과-검사)

## 자체 AI 제외 확인

- [모바일 Cargo 설정](src-tauri/Cargo.toml)은 데스크톱과 별도로 관리합니다. `local-ai` 기능과 로컬 모델 관리 명령은 등록하지 않습니다. 빌드할 때 모든 모바일 기능을 켠 의존성 목록에 `ai/ollama`나 데스크톱 업데이트 모듈이 들어오면 중단합니다.
- `cargo xtask ui --mobile`은 모바일 전용 화면을 `apps/mobile/dist`에 만듭니다. PC 모델 설치 패널과 별도 알림 창을 제외합니다. 서버에 저장한 PC용 환경설정은 유지됩니다. 규율 원문 검색은 모델 없이 사용할 수 있습니다.
- 패키징 전에 화면 파일을, 패키징 후에는 APK 안의 네이티브 라이브러리를 검사합니다. 클라우드 기능은 사용자가 별도로 요청하고 서버에서 허용해야 작동합니다.
