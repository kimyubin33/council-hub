# Local Windows walkthrough. Never connect to a database supplied by the caller.
[CmdletBinding()]
param(
    [ValidateSet('planning1','planning2','pr1','pr2','sports1','sports2','finance1','finance2','president','vice')]
    [string] $Account = 'planning1',
    [switch] $ReviewWalkthrough,
    [switch] $SettingsWalkthrough,
    [switch] $ExpenseWalkthrough,
    [switch] $TestWindowsLogin,
    [switch] $Android,
    [string] $Serial,
    [string] $PostgresRoot = (Join-Path (Split-Path -Parent $PSScriptRoot) 'target\pgsql')
)

$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT' -or $env:COUNCIL_ENV -eq 'production') {
    throw 'Windows 개발 환경에서만 실행할 수 있습니다.'
}
$project = Split-Path -Parent $PSScriptRoot
if ($ExpenseWalkthrough -and $SettingsWalkthrough) {
    throw '지출 시험과 관리자 설정 시험은 각각 별도 실행하세요.'
}
$serverExe = Join-Path $project 'target\debug\server.exe'
$migrateExe = Join-Path $project 'target\debug\migrate.exe'
$desktopExe = Join-Path $project 'target\desktop\debug\council-desktop.exe'
if ($TestWindowsLogin) {
    if ($Android -or $ReviewWalkthrough -or $SettingsWalkthrough -or $ExpenseWalkthrough -or $Account -ne 'planning1') {
        throw 'Use -TestWindowsLogin alone with the default trial account.'
    }
    $desktopExe = Join-Path $project 'target\desktop\release\council-desktop.exe'
}
$required = @($serverExe, $migrateExe)
$trial = $null
if ($Android) {
    . "$project\apps\mobile\local-trial.ps1"
    $trial = New-CouncilUsbTrial $Serial
} elseif ($Serial) {
    throw '기기 번호를 지정하려면 -Android 옵션을 사용하세요.'
} else {
    $required += $desktopExe
}
foreach ($exe in $required) {
    if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) {
        if ($Android) { throw '먼저 cargo build --locked -p server -p db 명령으로 시험 서버를 빌드하세요.' }
        throw '먼저 cargo build --locked -p server -p db 및 cargo xtask desktop --build-only 명령을 실행하세요.'
    }
}
$pg = (Resolve-Path -LiteralPath $PostgresRoot).Path
if ((& (Join-Path $pg 'bin\initdb.exe') --version) -notmatch 'PostgreSQL\) 18\.') {
    throw 'PostgreSQL 18이 필요합니다. -PostgresRoot 옵션으로 설치 폴더를 지정하세요.'
}

function New-CouncilTestSecret {
    $bytes = New-Object byte[] 32
    $rng = [Security.Cryptography.RandomNumberGenerator]::Create()
    try { $rng.GetBytes($bytes) } finally { $rng.Dispose() }
    return [BitConverter]::ToString($bytes).Replace('-', '').ToLowerInvariant()
}

function Get-CouncilTestPort {
    $listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
    $listener.Start()
    try { return $listener.LocalEndpoint.Port } finally { $listener.Stop() }
}

# Generate our own directory, restore caller settings, and stop only our own processes.
$previous = @{}
foreach ($name in @('DATABASE_URL','TEST_DATABASE_URL','PGPASSWORD','COUNCIL_DB_PASSWORD','COUNCIL_TOTP_KEY',
                    'COUNCIL_BIND','COUNCIL_ENV','COUNCIL_ORG_ID','COUNCIL_SERVER_URL',
                    'COUNCIL_FILE_BACKEND','COUNCIL_FILE_DIR','COUNCIL_CLOUD_AI_ENABLED','COUNCIL_FCM_CREDENTIALS',
                    'COUNCIL_ANDROID_SERVER_URL','COUNCIL_ANDROID_ORG_ID','COUNCIL_ANDROID_FIREBASE_JSON',
                    'COUNCIL_ANDROID_TRIAL_CERT')) {
    $previous[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
}
$tempParent = (Resolve-Path -LiteralPath ([IO.Path]::GetTempPath())).Path
$leaf = 'council-try-' + [Guid]::NewGuid().ToString('N')
$work = Join-Path $tempParent $leaf
$server = $null
$postgres = $null
$encoding = [Console]::OutputEncoding
New-Item -ItemType Directory -Path $work | Out-Null
Push-Location -LiteralPath $work
try {
    [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
    foreach ($name in $previous.Keys) { [Environment]::SetEnvironmentVariable($name, $null, 'Process') }
    Write-Host '이 창을 열어 두세요. 임시 시험 계정 10개와 방 7개를 준비하고 있습니다.'
    # Windows locks a running executable. Keep this trial on the same server
    # build even if Cargo replaces target\debug\server.exe during the walkthrough.
    $trialServer = Join-Path $work 'server.exe'
    Copy-Item -LiteralPath $serverExe -Destination $trialServer
    # initdb on Windows may pass a non-ASCII share path to UTF-8 PostgreSQL in the system code page.
    if ($pg -match '[^\x00-\x7F]') {
        $copy = Join-Path $work 'pgsql'
        New-Item -ItemType Directory -Path $copy | Out-Null
        foreach ($part in @('bin','lib','share')) {
            Copy-Item -LiteralPath (Join-Path $pg $part) -Destination $copy -Recurse
        }
        $pg = $copy
    }
    $bin = Join-Path $pg 'bin'
    $pw = New-CouncilTestSecret
    $pwFile = Join-Path $work 'pw'
    [IO.File]::WriteAllText($pwFile, $pw)
    & (Join-Path $bin 'initdb.exe') -D data -U council_test --pwfile=pw -A scram-sha-256 --locale=C -E UTF8 --no-sync | Out-Null
    if ($LASTEXITCODE -ne 0) { throw '임시 PostgreSQL 초기화에 실패했습니다.' }
    Remove-Item -LiteralPath $pwFile
    $port = Get-CouncilTestPort
    $postgres = Start-Process -FilePath (Join-Path $bin 'postgres.exe') -ArgumentList @('-D','data','-h','127.0.0.1','-p',$port) -WorkingDirectory $work -RedirectStandardError (Join-Path $work 'pg.log') -WindowStyle Hidden -PassThru
    $pidFile = Join-Path $work 'data\postmaster.pid'
    for ($i = 0; $i -lt 150; $i++) {
        if ($postgres.HasExited) { throw '임시 PostgreSQL이 중지됐습니다.' }
        if ((Test-Path -LiteralPath $pidFile) -and (Get-Content -LiteralPath $pidFile -Tail 1) -match '^ready') { break }
        Start-Sleep -Milliseconds 100
    }
    if ($i -eq 150) { throw '임시 PostgreSQL 시작 시간이 초과됐습니다.' }

    $env:COUNCIL_ENV = 'development'
    $env:DATABASE_URL = "postgresql://council_test:$pw@127.0.0.1:$port/postgres?sslmode=disable"
    & $migrateExe | Out-Null
    if ($LASTEXITCODE -ne 0) { throw '마이그레이션을 적용하지 못했습니다.' }
    $env:COUNCIL_TOTP_KEY = New-CouncilTestSecret
    $seedCommand = if ($SettingsWalkthrough) { 'seed-settings' }
                   elseif ($ExpenseWalkthrough) { 'seed-expenses' }
                   else { 'seed' }
    $json = & $trialServer $seedCommand
    if ($LASTEXITCODE -ne 0) { throw '시험 자료를 만들지 못했습니다.' }
    $seed = ($json -join [Environment]::NewLine) | ConvertFrom-Json
    $user = $seed.accounts | Where-Object email -eq "$Account@example.test"
    if (-not $user) { throw '시험 계정을 찾지 못했습니다.' }

    $env:COUNCIL_BIND = '127.0.0.1:0'
    $log = Join-Path $work 'server.log'
    $server = Start-Process -FilePath $trialServer -WorkingDirectory $work -RedirectStandardError $log -WindowStyle Hidden -PassThru
    $env:DATABASE_URL = $null
    $env:COUNCIL_TOTP_KEY = $null
    for ($i = 0; $i -lt 100; $i++) {
        if ($server.HasExited) { throw '시험 서버가 중지됐습니다.' }
        $line = Get-Content -LiteralPath $log -First 1 -Encoding UTF8
        if ($line -and $line.EndsWith('}')) { break }
        Start-Sleep -Milliseconds 100
    }
    if ($i -eq 100) { throw '시험 서버 시작 시간이 초과됐습니다.' }
    $bind = ($line | ConvertFrom-Json).fields.bind
    if ($bind -notmatch '^127\.0\.0\.1:\d+$') { throw '시험 서버 주소를 확인하지 못했습니다.' }
    $env:COUNCIL_SERVER_URL = "http://$bind"
    $env:COUNCIL_ORG_ID = $seed.org_id
    $ready = Invoke-RestMethod -Uri "http://$bind/api/v1/ready" -TimeoutSec 5
    if ($ready.status -ne 'ready') { throw '시험 서버가 준비되지 않았습니다.' }
    if ($Android) {
        Write-Host 'USB 시험용 앱을 빌드하고 선택한 기기에 설치합니다. 가상 자료만 사용하세요.'
        Connect-CouncilUsbTrial $trial $work ([int]($bind.Split(':')[1])) $seed.org_id
    }
    if ($TestWindowsLogin) {
        . (Join-Path $PSScriptRoot 'windows-controls.ps1')
        $profilePath = $env:WEBVIEW2_USER_DATA_FOLDER
        $arguments = $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
        $desktop = $null
        try {
            $env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $work 'webview'
            $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--force-renderer-accessibility'
            $desktop = Start-Process -FilePath $desktopExe -WorkingDirectory $project -WindowStyle Hidden -PassThru
            $inputPattern = [Windows.Automation.ValuePattern]::Pattern
            $click = [Windows.Automation.InvokePattern]::Pattern
            (Wait-AppControl $desktop 'email').GetCurrentPattern($inputPattern).SetValue($user.email)
            (Wait-AppControl $desktop 'password').GetCurrentPattern($inputPattern).SetValue($user.password)
            (Wait-AppControl $desktop 'submit').GetCurrentPattern($click).Invoke()
            $null = Wait-AppControl $desktop 'hb-profile'
            (Wait-AppControl $desktop 'account').GetCurrentPattern($click).Invoke()
            (Wait-AppControl $desktop 'logout').GetCurrentPattern($click).Invoke()
            $null = Wait-AppControl $desktop 'email'
            if (!$desktop.CloseMainWindow() -or !$desktop.WaitForExit(10000) -or $desktop.ExitCode -ne 0) {
                throw 'The release build did not close normally.'
            }
            Write-Host 'PASS Windows release login, live dashboard and logout using a disposable account.'
        } finally {
            if ($desktop -and !$desktop.HasExited) { $desktop.Kill(); $null = $desktop.WaitForExit(10000) }
            $env:WEBVIEW2_USER_DATA_FOLDER = $profilePath
            $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = $arguments
        }
        return
    }
    # Show only explicitly selected, disposable accounts from this new DB.
    $examples = @($user)
    if ($ReviewWalkthrough -or $SettingsWalkthrough -or $ExpenseWalkthrough) {
        $logins = @('president','vice')
        if ($ReviewWalkthrough -or $ExpenseWalkthrough) { $logins = @('planning1') + $logins }
        if ($SettingsWalkthrough) { $logins = @('admin') + $logins }
        $examples = foreach ($loginName in $logins) {
            $seed.accounts | Where-Object email -eq "$loginName@example.test"
        }
    }
    if ($ExpenseWalkthrough) {
        $day = $seed.samples.expenses.day
        if ($day -notmatch '^\d{4}-\d{2}-\d{2}\z') { throw '시험 날짜를 확인할 수 없습니다.' }
        $sheet = [IO.File]::ReadAllText("$PSScriptRoot\expense-receipt.html").Replace('{{DAY}}', $day)
        $receipt = Join-Path $project 'target\expense-receipt.html'
        [IO.File]::WriteAllText($receipt, $sheet, [Text.UTF8Encoding]::new($false))
        Write-Host "촬영 연습용 생수   승인 완료 · $day · TESTMART · 60,000원"
        Write-Host "촬영하거나 인쇄할 모의 영수증  $receipt"
        Write-Host '공동 결재용 수건   70,000원 · 학회장과 부학회장이 직접 승인합니다.'
        Write-Host '인증 번호는 한 번만 사용할 수 있습니다. 시험 자료 준비 직후라면 다음 번호로 로그인하세요.'
    }
    foreach ($example in $examples) {
        Write-Host "계정  $($example.name)"
        Write-Host "이메일  $($example.email)"
        Write-Host "임시 비밀번호  $($example.password)"
        if ($example.totp_required) {
            $secret = [regex]::Match($example.otpauth_url, '[?&]secret=([A-Z2-7]+)').Groups[1].Value
            Write-Host "인증 앱에 수동 등록할 시험용 키  $secret"
        }
    }
    if ($Android) {
        Write-Host '학생회 업무실 [USB]에서 시험하세요. 이 모드에서는 FCM 푸시를 발송하지 않습니다.'
        [void](Read-Host '로그아웃한 뒤 이 창에서 Enter를 누르면 시험 서버와 USB 연결을 정리합니다')
        return
    }
    Write-Host '앱 창을 닫으면 시험 자료와 서버를 정리합니다.'
    $desktop = Start-Process -FilePath $desktopExe -WorkingDirectory $project -PassThru
    $desktop.WaitForExit()
    if ($desktop.ExitCode -ne 0) { throw '앱이 정상적으로 종료되지 않았습니다.' }
}
finally {
    if ($trial) {
        try { Stop-CouncilUsbTrial $trial }
        catch { Write-Warning 'USB 연결 정리를 마치지 못했습니다. 기기를 분리하세요.' }
    }
    [Console]::OutputEncoding = $encoding
    foreach ($name in $previous.Keys) { [Environment]::SetEnvironmentVariable($name, $previous[$name], 'Process') }
    Pop-Location
    if ($server -and -not $server.HasExited) {
        Stop-Process -InputObject $server
        $server.WaitForExit()
    }
    if ($postgres -and -not $postgres.HasExited) {
        & (Join-Path $bin 'pg_ctl.exe') -D (Join-Path $work 'data') -m fast -w stop | Out-Null
        if (-not $postgres.WaitForExit(5000)) { throw "임시 DB가 실행 중이라 폴더를 보존했습니다. $work" }
    }
    $item = Get-Item -LiteralPath $work -Force
    if ($item.Parent.FullName -ne $tempParent.TrimEnd('\') -or $item.Name -ne $leaf -or
        $leaf -notmatch '^council-try-[0-9a-f]{32}$' -or (Resolve-Path -LiteralPath $work).Path -ne $work -or
        ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
        (Get-ChildItem -LiteralPath $work -Recurse -Force -Attributes ReparsePoint) -or
        (Test-Path -LiteralPath (Join-Path $work 'data\postmaster.pid'))) {
        throw "임시 경로를 확인할 수 없어 폴더를 보존했습니다. $work"
    }
    Remove-Item -LiteralPath $work -Recurse -ErrorAction Stop
    Write-Host '시험 환경을 정리했습니다.'
}
