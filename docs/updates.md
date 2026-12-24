# Windows 자동 업데이트

## 배포 경로

현재 공유 주소는 [학생회 업무실 다운로드 페이지](https://kimyubin33.github.io/council-hub/)입니다. [페이지 소스](../download/index.html)의 버전·파일 주소·해시를 함께 수정해 main에 반영하면 [배포 작업](../.github/workflows/download.yml)이 지정한 공개 파일만 GitHub Pages에 올립니다. 새 버전으로 교체하기 전에는 실제 설치·로그인 시험과 다운로드 파일 검사를 먼저 마칩니다.

### Microsoft Store 준비 상태

[개발자 계정 등록과 신원 확인](https://learn.microsoft.com/ko-kr/windows/apps/publish/prepare-developer-account)이 필요합니다. [MSIX 배포](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options) 경로는 심사를 통과하면 Microsoft가 무료로 패키지에 서명합니다. 기존 EXE를 그대로 제출하려면 게시자가 별도 인증서로 서명해야 합니다. 현재는 스토어에 등록하지 않았습니다.

Windows SDK가 설치된 PC에서 [무설치 ZIP](https://github.com/kimyubin33/council-hub/releases/download/v0.1.0-alpha.3/Council-Hub-0.1.0-alpha.3-windows-x64.zip)을 받은 후 저장소 루트에서 아래 명령으로 패키지 형식을 시험할 수 있습니다.

```powershell
.\scripts\package-store.ps1 -Preview -Archive "$HOME\Downloads\Council-Hub-0.1.0-alpha.3-windows-x64.zip"
```

[패키지 스크립트](../scripts/package-store.ps1)는 alpha.3 ZIP의 SHA-256을 확인하고 [MakeAppx](https://learn.microsoft.com/en-us/windows/msix/package/create-app-package-with-makeappx-tool)로 패키지를 만들고 다시 풀어 실행 파일과 아이콘을 대조합니다. `target\store` 아래 결과는 **서명하지 않은 내부 검사 자료**입니다. `LocalPreview` 식별자와 임시 패키지 버전은 제출하거나 설치용으로 공유하지 마세요.

실제 제출 전에는 다음 사항을 확인합니다.

1. 배포 책임자가 Microsoft에서 본인 또는 조직 확인을 마치고 앱 이름을 예약합니다. Partner Center의 앱 ID와 표시 이름을 확인합니다.
2. `-Preview` 대신 `-PackageName`, `-Publisher`, `-PublisherDisplayName`, `-PackageVersion`에 해당 앱의 값과 네 자리 패키지 버전을 지정합니다. 다른 공개판을 패키지로 만들 때는 스크립트의 버전과 검증한 ZIP 해시를 함께 갱신합니다.
3. [데스크톱 패키지 매니페스트](https://learn.microsoft.com/en-us/windows/msix/desktop/desktop-to-uwp-manual-conversion)의 `runFullTrust` 사용 사유와 개인정보 처리방침, 심사용 체험 절차를 준비합니다. 테스트 기기에서 스토어 설치·실행·로그인·제거와 스토어 업데이트를 확인합니다. GitHub 설치형의 자동 업데이트가 동시에 작동하지 않는지 확인합니다.
4. 심사를 통과하고 스토어 링크에서 직접 설치할 수 있을 때 다운로드 페이지에 링크를 추가합니다.

## 설치 전 파일 확인

[공식 시험판 alpha.3](https://github.com/kimyubin33/council-hub/releases/tag/v0.1.0-alpha.3)은 누구나 받을 수 있습니다. 이 버전은 Windows 게시자 인증서가 없어 [SmartScreen 경고](https://learn.microsoft.com/windows/apps/package-and-deploy/smartscreen-reputation)가 나올 수 있습니다. 보안 기능을 끄지 마세요. 경고가 표시되거나 파일이 다르면 실행을 중단하고 배포 담당자에게 확인하세요.

1. 파일을 Windows 보안으로 검사합니다. 다운로드한 폴더에서 PowerShell을 열고 아래 명령을 실행합니다.
2. 설치 파일의 SHA-256이 아래 값과 일치하는지 확인합니다. 대소문자는 무관합니다. ZIP은 릴리스에 첨부한 `SHA256SUMS.txt`의 ZIP 항목과 대조합니다.
3. 해시가 일치하면 배포한 파일과 내용이 같습니다. 해시만으로 게시자의 신원이나 프로그램의 안전성을 보장할 수는 없습니다. 앱의 업데이트 서명은 설치 후 앱이 새 버전을 검증할 때 사용합니다.

```powershell
Get-FileHash -Algorithm SHA256 -LiteralPath .\Council-Hub-0.1.0-alpha.3-windows-x64-setup.exe
```

```text
ff671fd26fd57f59a3c31f49b15e0b1e3fdd14208d0fa5bfab0735508295d328
```

## 설치한 사람

1. 처음 설치하거나 이전 시험판에서 옮길 때는 작업을 저장하고 창을 모두 닫은 뒤 [alpha.3 Windows x64 설치 파일](https://github.com/kimyubin33/council-hub/releases/download/v0.1.0-alpha.3/Council-Hub-0.1.0-alpha.3-windows-x64-setup.exe)을 한 번 실행하세요. 기존 설치 경로를 유지하세요.
2. 앱을 열면 GitHub에서 새 정식 버전을 확인합니다. 앱이 켜져 있으면 6시간마다 다시 확인합니다. 업무 서버에 로그인할 필요는 없습니다.
3. **도움말**에서 현재 버전과 다운로드 상태를 볼 수 있습니다. **새 버전 확인**을 누르면 바로 확인합니다. 서명 검증이 끝나면 설치할 버전이 표시됩니다.
4. 작업을 저장하고 창을 모두 닫은 후 앱을 다시 실행하세요. 준비된 설치 파일과 버전의 서명을 재검증하고 설치한 뒤 앱이 다시 열립니다. 설치 진행 창이 잠시 나타날 수 있습니다.

새로운 정식 버전이 없거나 인터넷이 연결되지 않으면 현재 앱을 계속 쓸 수 있습니다. 다운로드가 끊겼거나 파일이 손상되면 해당 파일을 설치하지 않습니다. 다음 확인 때 다시 시도합니다. 이미 준비된 업데이트는 인터넷 없이도 검증할 수 있습니다.

시험판은 [Releases](https://github.com/kimyubin33/council-hub/releases)에서 직접 받습니다. 설치한 시험판보다 높은 정식 버전이 공개되면 해당 정식 버전으로 자동 업데이트됩니다. 무설치 ZIP은 새 ZIP을 직접 받아 별도 폴더에 풀어 사용하세요. 개발 빌드와 무설치 실행 파일에는 자동 설치가 적용되지 않습니다.

## 배포 담당자

정식판은 Windows 코드 서명이 필수입니다. 서명용 Windows 환경에 신뢰받는 코드 서명 인증서를 준비하고 현재 사용자의 인증서 저장소에서 해당 인증서의 지문을 `COUNCIL_WINDOWS_CERT_THUMBPRINT`로 지정합니다. 이 값은 서명할 때도 유지하세요. 패키징 도구는 실행 파일과 설치 파일의 게시자 서명, 인증서 지문과 타임스탬프를 확인합니다. 현재 GitHub 작업에는 Windows 인증서가 구성되지 않아 시험판만 만들 수 있습니다. 정식 태그는 서명 환경을 연동하고 실제 설치와 업그레이드를 확인한 후에 올리세요.

[기획서 17.2](../PLAN.md)에 따라 [GitHub의 최신 정식 릴리스](https://docs.github.com/en/rest/releases/releases#get-the-latest-release)에 첨부된 `latest.json`을 사용합니다. Windows x64 설치본의 [Tauri 업데이트 설정](../apps/desktop/src-tauri/tauri.conf.json)에는 검증용 공개키가 들어 있습니다. [업데이트 서명](https://v2.tauri.app/plugin/updater/)은 설치할 파일과 버전을 검증합니다. 현재 Windows 게시자 인증서가 없어 Windows에서 설치 경고가 표시될 수 있습니다.

1. `apps/desktop/src-tauri`의 `Cargo.toml`과 `tauri.conf.json`에서 버전을 함께 올리고 Cargo.lock을 갱신합니다. 정식 버전은 `0.1.0`, 시험판은 `0.1.0-alpha.3` 같은 형식을 씁니다.
2. 변경을 main에 반영하고 검사를 확인합니다. 같은 커밋에 버전 앞에 v를 붙인 태그를 만들어 올립니다. 예를 들어 정식 0.1.0을 배포할 때는 `git tag v0.1.0` 후 `git push origin v0.1.0`을 실행합니다. 공개한 버전은 재사용하지 않습니다.
3. [Windows 배포 작업](../.github/workflows/release.yml)이 설치 파일과 ZIP을 만들고, 태그와 버전을 대조합니다. [서명 단계](../scripts/sign-update.ps1)에서만 GitHub Actions 비밀값 `TAURI_SIGNING_PRIVATE_KEY`를 사용합니다. 앱의 공개키로 실제 파일을 검증한 후 배포 초안을 만듭니다. 브랜치에서 수동 실행하면 서명 없이 검토용 파일만 만듭니다.
4. 초안에 설치 EXE, ZIP, EXE.sig, latest.json, SHA256SUMS.txt가 있는지 확인합니다. 격리된 시험 PC에서 설치와 실행을 점검하고 변경 내역을 작성합니다. 시험판은 **Pre-release**로 공개합니다. 정식 버전은 **Latest**로 공개합니다. 기존 릴리스에 첨부한 파일은 덮어쓰지 않습니다.
5. 정식 공개 후 [업데이트 정보](https://github.com/kimyubin33/council-hub/releases/latest/download/latest.json)가 해당 버전을 가리키는지 확인합니다. 첫 정식 공개 전에는 이 주소에서 404가 정상입니다. 이전 설치본으로 다운로드, 재실행, 버전 변경을 확인합니다.

업데이트 개인키를 잃으면 기존 설치본에 새 키로 서명한 업데이트를 전달할 수 없습니다. 담당자는 복구 가능한 암호화 백업을 별도로 관리하고, 개인키와 백업 파일을 저장소나 배포 자산에 올리지 마세요. GitHub Actions의 비밀값은 빌드 로그에 출력하지 마세요.

## Windows에서 배포 파일 검증

프로젝트 루트에서 PowerShell을 실행합니다. 첫 검사는 버전별 폴더의 서명 완료된 파일을, 둘째 검사는 공개된 설치 파일을 GitHub에서 직접 내려받아 검증합니다. 두 검사 모두 설치 프로그램은 실행하지 않습니다.

```powershell
$version = (Get-Content -Raw -Encoding UTF8 apps/desktop/src-tauri/tauri.conf.json | ConvertFrom-Json).version
$env:COUNCIL_UPDATE_DIR = (Resolve-Path "target/windows-preview/$version").Path
$env:CARGO_TARGET_DIR = Join-Path (Get-Location) 'target/desktop'
cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked updates::tests::verify_packaged_update -- --ignored
cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked updates::tests::verify_published_download -- --ignored
```

패키징한 Windows PC에서 `.\scripts\test-windows.ps1`로 ZIP을 풀어 실행하고 로그인 화면, 체험 홈, 도움말 버전과 종료를 확인합니다. 기존 설치가 없는 시험 환경에서만 `-Install`을 붙이세요. 현재 사용자에게 임시로 설치하고 실행 파일 대조, 업데이트 단추, 종료와 제거를 확인합니다. 일반 제거 후에는 최근 설치 경로와 빈 업데이트 잠금 파일이 남을 수 있습니다.

[시험 서버 사전 준비](seed.md)를 마친 뒤 `.\scripts\try-seed.ps1 -TestWindowsLogin`으로 배포용 실행 파일에서 임시 기획부장 계정의 로그인, 업무 화면 진입과 로그아웃을 검사합니다. 임시 비밀번호는 화면이나 로그에 출력하지 않습니다.
