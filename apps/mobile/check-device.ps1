# Windows PowerShell 5.1+. No device or server changes.
[CmdletBinding()]
param([string]$Serial)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\android-config.ps1"
. "$PSScriptRoot\android-readiness.ps1"

$directory = [IO.Path]::GetFullPath("$PSScriptRoot\..\..\target\android")
$apk = Join-Path $directory 'council-hub-arm64-v8a-debug.apk'
$report = Join-Path $directory 'device-check.md'
$config = $null
try { $config = Get-CouncilAndroidConfig }
catch { Write-Host '빌드 설정을 확인하세요. 세부 조건은 docs/android-push.md에 있습니다.' }

$checks = [ordered]@{
    client = if ($config) { $config.Mode } else { 'invalid' }
    server = Get-CouncilServerState -Config $config
    apk = Get-CouncilBuildState -Apk $apk -Config $config
}
$hash = if (Test-Path -LiteralPath $apk -PathType Leaf) { (Get-FileHash -LiteralPath $apk -Algorithm SHA256).Hash }
$sdk = if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { $env:ANDROID_SDK_ROOT }
$adbPath = if ($sdk) { Join-Path $sdk 'platform-tools\adb.exe' } else { (Get-Command adb.exe -ErrorAction SilentlyContinue).Source }
$runAdb = {
    $ErrorActionPreference = 'Continue'
    & $adbPath @args 2>$null
    # pm path and pm has-feature may report absence with status 1.
    if ($LASTEXITCODE -ne 0 -and !($LASTEXITCODE -eq 1 -and $args[4] -in 'path','has-feature')) {
        throw 'ADB command failed.'
    }
}
if (!$adbPath -or !(Test-Path -LiteralPath $adbPath -PathType Leaf)) {
    $device = Get-CouncilDeviceState -Adb {}
    $device.device = 'adb_missing'
} else {
    $device = Get-CouncilDeviceState -Adb $runAdb -Serial $Serial -ApkHash $hash
}
foreach ($key in $device.Keys) { $checks[$key] = $device[$key] }
$ready = Test-CouncilAndroidReadiness $checks
$title = if ($ready) { '수동 시험 준비됨' } else { '준비 필요' }

# Only fixed labels enter the report. Keep server addresses, serial numbers,
# account identifiers, configuration contents and raw errors out of the file.
$labels = [ordered]@{
    client='앱 설정'; server='PC에서 시험 서버 연결'; apk='로컬 ARM64 APK'; device='Android 실기기'
    android='Android 8 이상'; arm64='ARM64 지원'; camera='카메라'; play_services='Google Play 서비스'
    installed='설치된 APK 대조'
}
$notes = @{
    demo='체험용입니다. 시험 서버와 Firebase를 설정한 뒤 다시 빌드하세요.'
    server='알림 설정이 없습니다. Android용 Firebase 파일을 지정하고 다시 빌드하세요.'
    firebase='Firebase 앱 설정 확인'
    invalid='HTTPS 주소, 학생회 UUID v7과 Firebase 앱 파일을 확인하세요.'
    not_configured='유효한 시험 서버 설정이 필요합니다.'
    unreachable='시험 서버 주소와 네트워크, 인증서를 확인하세요.'
    not_ready='서버 준비 응답과 DB 연결을 확인하세요.'
    ready='준비 응답 확인'
    stale='현재 설정으로 APK를 다시 빌드하세요.'
    changed='빌드 후 APK가 달라졌습니다. 다시 빌드하세요.'
    adb_missing='Android SDK Platform Tools와 ANDROID_HOME을 확인하세요.'
    adb_error='ADB 실행에 실패했습니다. 연결과 USB 디버깅을 확인하세요.'
    emulator='에뮬레이터입니다. 실제 휴대전화를 연결하세요.'
    not_authorized='휴대전화 잠금을 풀고 USB 디버깅을 허용한 뒤 다시 연결하세요.'
    select_one='여러 기기가 연결돼 있습니다. -Serial 옵션으로 한 대를 지정하세요.'
    connected='연결 확인'
    ok='확인'
    unsupported='조건에 맞는 Android 기기가 필요합니다.'
    different='설치 파일이 다릅니다. 시험용 APK를 다시 설치하세요.'
    matches='로컬 파일과 SHA-256 일치'
    pending='실기기 연결 후 확인'
}
$missing = @{
    apk='ARM64 APK를 빌드하세요.'
    device='USB 디버깅을 켠 시험용 휴대전화를 연결하세요.'
    camera='카메라가 있는 휴대전화가 필요합니다.'
    play_services='Google Play 서비스 설치 및 사용 여부를 확인하세요.'
    installed='설정을 확인한 뒤 시험용 APK를 설치하세요.'
}
$lines = @(
    '# Android 실기기 사전 점검'
    ''
    "**$title** · $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss zzz')"
    ''
    '| 검사 항목 | 결과와 다음 조치 |'
    '| --- | --- |'
    foreach ($key in $labels.Keys) {
        $state = $checks[$key]
        $note = if ($state -eq 'missing') { $missing[$key] }
                elseif ($state -eq 'unknown' -and $key -eq 'apk') { '빌드 기록을 읽을 수 없습니다. 다시 빌드하세요.' }
                elseif ($state -eq 'unknown') { '설치된 APK의 해시를 대조할 수 없습니다.' }
                else { $notes[$state] }
        "| $($labels[$key]) | $note |"
    }
    ''
    '## 실기기에서 직접 확인할 항목'
    ''
    '사전 점검만으로는 푸시 수신과 실제 결재를 확인할 수 없습니다. 시험용 계정과 가상 자료를 사용하세요.'
    ''
    '- [ ] 화면 잠금을 설정한 뒤 결재자로 로그인하고 푸시 알림을 연결한다.'
    '- [ ] 앱을 백그라운드로 보낸 뒤 다른 계정으로 지출 결재를 올려 알림을 받는다.'
    '- [ ] 알림을 눌러 앱을 열고 결재 화면에서 기기 인증을 취소한 뒤 미결 상태를 확인한다.'
    '- [ ] 다시 인증해 승인하고 공동 결재까지 마친 뒤 지출자 계정에서 결과를 확인한다.'
    '- [ ] 지출자가 시험 영수증을 촬영해 등록하고 증빙 번호와 원본을 대조한다.'
    '- [ ] 로그아웃한 기기에 이전 계정의 새 알림이 오지 않는지 확인한다.'
    ''
    '재실행 시 이 파일은 갱신됩니다. 시험 결과를 기록할 때는 복사본을 사용하세요.'
)
[void][IO.Directory]::CreateDirectory($directory)
[IO.File]::WriteAllLines($report, [string[]]$lines, [Text.UTF8Encoding]::new($true))
$lines | ForEach-Object { Write-Host $_ }
Write-Host '저장 위치  target/android/device-check.md'
if (!$ready) { exit 2 }
exit 0
