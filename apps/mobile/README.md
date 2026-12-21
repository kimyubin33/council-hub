# Android 개발판

Tauri 2로 만든 **학생회 업무실**의 6-1 개발판입니다. ARM64 디버그 APK를 생성하고 앱 서명, 실행 화면과 자체 AI 제외 여부를 확인합니다. 정식 배포와 푸시, 기기 인증, 영수증 촬영은 후속 단계입니다.

[Android 에뮬레이터의 로그인 화면](../../docs/screenshots/android-login.png)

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

서버 설정이 없는 APK에서는 **체험 모드로 둘러보기**를 선택하세요. 시험 서버에 연결할 때만 빌드 전에 환경 변수 `COUNCIL_ANDROID_SERVER_URL`과 `COUNCIL_ANDROID_ORG_ID`를 함께 설정합니다. 경로·사용자 정보·질의 문자열이 없는 HTTPS 주소와 학생회 UUID만 사용합니다. 두 값은 APK에 포함되므로 토큰이나 비밀번호 등 비밀값을 넣지 마세요.

[공통 세션 코드](../desktop/src-tauri/src/session/mod.rs)는 기존 로그인 및 임기별 권한 검사를 사용합니다. 기기 인증을 연결하기 전에는 Android에서 결재 승인을 전송하지 않습니다. 장부 정정, 통장 대조, 마감과 관리 변경도 데스크톱에서 처리합니다. 모바일 전용 하단 탭과 업무 화면 배치는 6-2 범위입니다.

## 자체 AI 제외 확인

- [모바일 Cargo 설정](src-tauri/Cargo.toml)은 데스크톱과 별도로 관리합니다. `local-ai` 기능과 로컬 모델 관리 명령은 등록하지 않습니다. 빌드할 때 모든 모바일 기능을 켠 의존성 목록에 `ai/ollama`나 데스크톱 업데이트 모듈이 들어오면 중단합니다.
- `cargo xtask ui --mobile`은 모바일 전용 화면을 `apps/mobile/dist`에 만듭니다. PC 모델 설치 패널과 별도 알림 창을 제외합니다. 서버에 저장한 PC용 환경설정은 유지됩니다. 규율 원문 검색은 모델 없이 사용할 수 있습니다.
- 패키징 전에 화면 파일을, 패키징 후에는 APK 안의 네이티브 라이브러리를 검사합니다. 클라우드 기능은 사용자가 별도로 요청하고 서버에서 허용해야 작동합니다.
