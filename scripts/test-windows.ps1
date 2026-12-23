# Run only on Windows. Install mode is for a fresh per-user test installation.
[CmdletBinding()]
param([switch] $Install, [string] $PackageDir)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$config = Get-Content -Encoding UTF8 -Raw -LiteralPath (Join-Path $root 'apps\desktop\src-tauri\tauri.conf.json') | ConvertFrom-Json
$version = $config.version
$product = $config.productName
if (!$PackageDir) { $PackageDir = Join-Path $root "target\windows-preview\$version" }
$name = "Council-Hub-$version-windows-x64"
$setup = Join-Path $PackageDir "$name-setup.exe"
$archive = Join-Path $PackageDir "$name.zip"
$binary = Join-Path $root 'target\desktop\release\council-desktop.exe'
$expected = (Get-FileHash -LiteralPath $binary).Hash
$hashes = Get-Content -LiteralPath (Join-Path $PackageDir 'SHA256SUMS.txt')
foreach ($path in @($setup, $archive)) {
    $hash = (Get-FileHash -LiteralPath $path).Hash.ToLowerInvariant()
    if ($hashes -cnotcontains "$hash  $([IO.Path]::GetFileName($path))") { throw "Wrong digest for $path" }
}
if ((Get-Item -LiteralPath $setup).VersionInfo.ProductVersion -cne $version) { throw 'Unexpected installer version.' }
$trial = Join-Path $root ('target\windows-test-' + [guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $trial
. (Join-Path $PSScriptRoot 'windows-controls.ps1')

function Test-AppLaunch([string] $exe, [string] $mode) {
    if ((Get-FileHash -LiteralPath $exe).Hash -ne $expected -or
        (Get-Item -LiteralPath $exe).VersionInfo.ProductVersion -cne $version) {
        throw "Wrong binary in $mode."
    }
    $env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $trial $mode
    $app = Start-Process -FilePath $exe -WorkingDirectory $trial -WindowStyle Hidden -PassThru
    try {
        $null = Wait-AppControl $app 'email'
        $null = Wait-AppControl $app 'password'
        $demo = Wait-AppControl $app 'demo'
        $demo.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
        $null = Wait-AppControl $app 'account'
        $null = Wait-AppControl $app 'content'
        $help = Wait-AppControl $app 'help'
        $help.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
        $null = Wait-AppControl $app 'dialog-title'
        if ($mode -eq 'installed') { $null = Wait-AppControl $app 'update-check' }
        $doc = Wait-AppControl $app 'RootWebArea'
        $text = $doc.GetCurrentPattern([Windows.Automation.TextPattern]::Pattern).DocumentRange.GetText(1000)
        if (!$text.Contains($version)) { throw "Missing version in the $mode help dialog." }
        if (!$app.CloseMainWindow() -or !$app.WaitForExit(10000) -or $app.ExitCode -ne 0) {
            throw "Failed to close $mode normally."
        }
        Write-Output "PASS $mode $version - matched build, login, demo home and clean exit."
    } finally {
        if (!$app.HasExited) { $app.Kill(); $null = $app.WaitForExit(10000) }
        $app.Dispose()
    }
}

function Invoke-Setup([string] $file, [string] $arguments) {
    $proc = Start-Process -FilePath $file -ArgumentList $arguments -WindowStyle Hidden -PassThru -Wait
    if ($proc.ExitCode -ne 0) { throw "Installer returned $($proc.ExitCode)." }
}

$save = @{}
foreach ($key in @('COUNCIL_SERVER_URL','COUNCIL_ORG_ID','WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS','WEBVIEW2_USER_DATA_FOLDER')) {
    $save[$key] = [Environment]::GetEnvironmentVariable($key)
}
try {
    $env:COUNCIL_SERVER_URL = $null
    $env:COUNCIL_ORG_ID = $null
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--force-renderer-accessibility'
    $portable = Join-Path $trial 'unpacked'
    Expand-Archive -LiteralPath $archive -DestinationPath $portable
    if (@(Get-ChildItem -Force -LiteralPath $portable).Count -ne 1) { throw 'Unexpected ZIP contents.' }
    Test-AppLaunch (Join-Path $portable 'council-desktop.exe') 'portable'
    if (!$Install) { return }

    $registry = "Software\Microsoft\Windows\CurrentVersion\Uninstall\$product"
    $pref = "HKCU:\Software\Council Hub\$product"
    $local = Join-Path $env:LOCALAPPDATA $config.identifier
    $runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
    $checks = @("HKCU:\$registry", "HKLM:\$registry", "$env:LOCALAPPDATA\$product",
        "$([Environment]::GetFolderPath('DesktopDirectory'))\$product.lnk",
        "$([Environment]::GetFolderPath('Programs'))\$product.lnk")
    foreach ($path in $checks) {
        if (Test-Path -LiteralPath $path) { throw 'Existing installation or update data. Use a clean Windows profile.' }
    }
    # NSIS retains its last path and the updater leaves two empty locks after
    # uninstall. Permit a rerun only for this project's previous smoke test.
    if (Test-Path -LiteralPath $pref) {
        $last = (Get-Item -LiteralPath $pref).GetValue('')
        $prefix = [regex]::Escape((Join-Path $root 'target\windows-test-'))
        if (!$last -or $last -notmatch "^$prefix[0-9a-f]{32}\\app$" -or (Test-Path -LiteralPath $last)) {
            throw 'Existing installation preferences. Use a clean Windows profile.'
        }
    }
    if (Test-Path -LiteralPath "$local\updates") {
        $cache = Get-Item -LiteralPath "$local\updates"
        if ($cache.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Unexpected update folder.' }
        foreach ($file in Get-ChildItem -LiteralPath $cache.FullName -Force) {
            if ($file.Name -notin @('session.lock', 'windows.lock') -or $file.Length -ne 0 -or
                $file.Attributes -band [IO.FileAttributes]::ReparsePoint) {
                throw 'Existing update data. Use a clean Windows profile.'
            }
        }
    }
    if ((Get-Process -Name council-desktop -ErrorAction SilentlyContinue) -or
        (Get-ItemProperty -LiteralPath $runKey -Name $product -ErrorAction SilentlyContinue)) {
        throw 'Existing application detected.'
    }
    $dir = Join-Path $trial 'app'
    $remove = Join-Path $dir 'uninstall.exe'
    try {
        Invoke-Setup $setup "/S /NS /D=$dir"
        $entry = Get-ItemProperty -LiteralPath "HKCU:\$registry"
        if ($entry.InstallLocation.Trim('"') -ne $dir -or $entry.DisplayVersion -cne $version) {
            throw 'Incorrect per-user registration.'
        }
        Test-AppLaunch (Join-Path $dir 'council-desktop.exe') 'installed'
    } finally {
        if (Test-Path -LiteralPath $remove -PathType Leaf) {
            # Do not pass /DELETEAPPDATA. A developer profile may hold existing data.
            Invoke-Setup $remove '/S'
        }
    }
    if ((Test-Path -LiteralPath "HKCU:\$registry") -or (Test-Path -LiteralPath "$dir\council-desktop.exe")) {
        throw 'Uninstall did not complete.'
    }
    Write-Output 'PASS current-user NSIS installation, update control and uninstall.'
} finally {
    foreach ($key in $save.Keys) { [Environment]::SetEnvironmentVariable($key, $save[$key]) }
    Write-Output "Test workspace: $trial"
}
