# Run after package-windows.ps1. Never pass the key on the command line.
[CmdletBinding()]
param([switch] $UseLocalKey)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$config = Get-Content -Raw -Encoding UTF8 -LiteralPath (Join-Path $root 'apps\desktop\src-tauri\tauri.conf.json') | ConvertFrom-Json
$version = $config.version
if ($version -notmatch '^\d+\.\d+\.\d+(-[a-z0-9.]+)?$') { throw 'Unexpected version.' }
if ($env:GITHUB_REF_TYPE -eq 'tag' -and $env:GITHUB_REF_NAME -cne "v$version") {
    throw 'Release tag and app version differ.'
}
$out = Join-Path $root "target\windows-preview\$version"
$cli = Join-Path $root 'target\packaging-tools\node_modules\@tauri-apps\cli\tauri.js'
$base = "Council-Hub-$version-windows-x64"
$name = "$base-setup.exe"
$installer = Join-Path $out $name
$zip = Join-Path $out "$base.zip"
foreach ($path in @($cli, $installer, $zip)) {
    if (!(Test-Path -LiteralPath $path -PathType Leaf)) { throw 'Run package-windows.ps1 first.' }
}
$checks = Get-Content -LiteralPath (Join-Path $out 'SHA256SUMS.txt')
foreach ($path in @($installer, $zip)) {
    $digest = (Get-FileHash -LiteralPath $path).Hash.ToLowerInvariant()
    if ($checks -cnotcontains "$digest  $([IO.Path]::GetFileName($path))") {
        throw 'Package changed since the build. Refusing to sign.'
    }
}
if ((Get-Item -LiteralPath $installer).VersionInfo.ProductVersion -cne $version) {
    throw 'Installer version mismatch.'
}
if (!$version.Contains('-') -or $env:COUNCIL_WINDOWS_CERT_THUMBPRINT) {
    $signature = Get-AuthenticodeSignature -LiteralPath $installer
    if ($signature.Status -ne 'Valid' -or !$signature.TimeStamperCertificate -or
        $signature.SignerCertificate.Thumbprint -ne $env:COUNCIL_WINDOWS_CERT_THUMBPRINT) {
        throw 'Windows publisher verification failed. Refusing to sign.'
    }
}
$previousCI = $env:CI
$key = $null
try {
    if ($UseLocalKey) {
        if ($env:CI) { throw 'Local keys cannot be used in CI.' }
        $vault = Join-Path $env:LOCALAPPDATA 'CouncilHub\signing\windows-updater.key.dpapi'
        $key = ConvertTo-SecureString -String ([IO.File]::ReadAllText($vault))
        $env:TAURI_SIGNING_PRIVATE_KEY = [System.Net.NetworkCredential]::new('tauri', $key).Password
    }
    if ([string]::IsNullOrWhiteSpace($env:TAURI_SIGNING_PRIVATE_KEY)) { throw 'Missing updater signing key.' }
    $env:TAURI_SIGNING_PRIVATE_KEY = $env:TAURI_SIGNING_PRIVATE_KEY.Trim()
    $env:CI = 'true'
    $null = & node $cli signer sign --app-version $version $installer
    if ($LASTEXITCODE -ne 0) { throw 'Update signing failed.' }
} finally {
    Remove-Item Env:TAURI_SIGNING_PRIVATE_KEY -ErrorAction SilentlyContinue
    if ($key) { $key.Dispose() }
    $env:CI = $previousCI
}
$signature = [IO.File]::ReadAllText("$installer.sig").Trim()
if (!$signature) { throw 'Empty signature.' }
$metadata = [ordered]@{
    version = $version
    pub_date = [DateTime]::UtcNow.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'")
    platforms = @{
        'windows-x86_64' = @{
            url = "https://github.com/kimyubin33/council-hub/releases/download/v$version/$name"
            signature = $signature
        }
    }
}
$json = Join-Path $out 'latest.json'
[IO.File]::WriteAllText($json, ($metadata | ConvertTo-Json -Depth 6), [Text.UTF8Encoding]::new($false))
$hashes = foreach ($file in @($installer, $zip, "$installer.sig", $json)) {
    $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $file).Hash.ToLowerInvariant()
    "$hash  $([IO.Path]::GetFileName($file))"
}
[IO.File]::WriteAllText((Join-Path $out 'SHA256SUMS.txt'), ($hashes -join "`n") + "`n", [Text.Encoding]::ASCII)
$hashes
