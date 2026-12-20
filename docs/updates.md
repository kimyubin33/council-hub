# Windows 자동 업데이트

## 설치한 사람

1. 처음 설치하거나 alpha.1을 쓰고 있다면 학생회 업무실 창을 모두 닫고 [alpha.2 Windows x64 설치 파일](https://github.com/kimyubin33/council-hub/releases/download/v0.1.0-alpha.2/Council-Hub-0.1.0-alpha.2-windows-x64-setup.exe)을 한 번 실행하세요. 기존 설치 경로를 유지하세요.
2. 앱을 열면 GitHub에서 새 정식 버전을 확인합니다. 앱이 켜져 있으면 6시간마다 다시 확인합니다. 업무 서버에 로그인할 필요는 없습니다.
3. **도움말**에서 현재 버전과 다운로드 상태를 볼 수 있습니다. **새 버전 확인**을 누르면 바로 확인합니다. 서명 검증이 끝나면 설치할 버전이 표시됩니다.
4. 작업을 저장하고 창을 모두 닫은 후 앱을 다시 실행하세요. 준비된 설치 파일과 버전의 서명을 재검증하고 설치한 뒤 앱이 다시 열립니다. 설치 진행 창이 잠시 나타날 수 있습니다.

새로운 정식 버전이 없거나 인터넷이 연결되지 않으면 현재 앱을 계속 쓸 수 있습니다. 다운로드가 끊겼거나 파일이 손상되면 해당 파일을 설치하지 않습니다. 다음 확인 때 다시 시도합니다. 이미 준비된 업데이트는 인터넷 없이도 검증할 수 있습니다.

시험판은 [Releases](https://github.com/kimyubin33/council-hub/releases)에서 직접 받습니다. 설치한 시험판보다 높은 정식 버전이 공개되면 해당 정식 버전으로 자동 업데이트됩니다. 무설치 ZIP은 새 ZIP을 직접 받아 별도 폴더에 풀어 사용하세요. 개발 빌드와 무설치 실행 파일에는 자동 설치가 적용되지 않습니다.

## 배포 담당자

[기획서 17.2](../PLAN.md)에 따라 [GitHub의 최신 정식 릴리스](https://docs.github.com/en/rest/releases/releases#get-the-latest-release)에 첨부된 `latest.json`을 사용합니다. Windows x64 설치본의 [Tauri 업데이트 설정](../apps/desktop/src-tauri/tauri.conf.json)에는 검증용 공개키가 들어 있습니다. [업데이트 서명](https://v2.tauri.app/plugin/updater/)은 설치할 파일과 버전을 검증합니다. 현재 Windows 게시자 인증서가 없어 Windows에서 설치 경고가 표시될 수 있습니다.

1. `apps/desktop/src-tauri`의 `Cargo.toml`과 `tauri.conf.json`에서 버전을 함께 올리고 Cargo.lock을 갱신합니다. 정식 버전은 `0.1.0`, 시험판은 `0.1.0-alpha.3` 같은 형식을 씁니다.
2. 변경을 main에 반영하고 검사를 확인합니다. 같은 커밋에 버전 앞에 v를 붙인 태그를 만들어 올립니다. 예를 들어 정식 0.1.0을 배포할 때는 `git tag v0.1.0` 후 `git push origin v0.1.0`을 실행합니다. 공개한 버전은 재사용하지 않습니다.
3. [Windows 배포 작업](../.github/workflows/release.yml)이 설치 파일과 ZIP을 만들고, 태그와 버전을 대조합니다. [서명 단계](../scripts/sign-update.ps1)에서만 GitHub Actions 비밀값 `TAURI_SIGNING_PRIVATE_KEY`를 사용합니다. 앱의 공개키로 실제 파일을 검증한 후 배포 초안을 만듭니다. 브랜치에서 수동 실행하면 서명 없이 검토용 파일만 만듭니다.
4. 초안에 설치 EXE, ZIP, EXE.sig, latest.json, SHA256SUMS.txt가 있는지 확인합니다. 격리된 시험 PC에서 설치와 실행을 점검하고 변경 내역을 작성합니다. 시험판은 **Pre-release**로 공개합니다. 정식 버전은 **Latest**로 공개합니다. 기존 릴리스에 첨부한 파일은 덮어쓰지 않습니다.
5. 정식 공개 후 [업데이트 정보](https://github.com/kimyubin33/council-hub/releases/latest/download/latest.json)가 해당 버전을 가리키는지 확인합니다. 첫 정식 공개 전에는 이 주소에서 404가 정상입니다. 이전 설치본으로 다운로드, 재실행, 버전 변경을 확인합니다.

업데이트 개인키를 잃으면 기존 설치본에 새 키로 서명한 업데이트를 전달할 수 없습니다. 담당자는 복구 가능한 암호화 백업을 별도로 관리하고, 개인키와 백업 파일을 저장소나 배포 자산에 올리지 마세요. GitHub Actions의 비밀값은 빌드 로그에 출력하지 마세요.

## Windows에서 배포 파일 검증

프로젝트 루트에서 PowerShell을 실행합니다. 첫 검사는 `target/windows-preview`에 서명 완료된 파일이 필요합니다. 둘째 검사는 현재 소스 버전으로 공개된 파일을 GitHub에서 직접 내려받아 검증합니다. 두 검사 모두 설치 프로그램은 실행하지 않습니다.

```powershell
$env:COUNCIL_UPDATE_DIR = (Resolve-Path 'target/windows-preview').Path
$env:CARGO_TARGET_DIR = Join-Path (Get-Location) 'target/desktop'
cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked updates::tests::verify_packaged_update -- --ignored
cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked updates::tests::verify_published_download -- --ignored
```
