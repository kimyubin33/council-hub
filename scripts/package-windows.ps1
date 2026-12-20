# Build the unsigned Windows x64 preview. No credentials or publishing step.
[CmdletBinding()]
param([switch] $PackageOnly)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if ($env:OS -ne 'Windows_NT' -or $env:PROCESSOR_ARCHITECTURE -ne 'AMD64') {
    throw 'Run this script on Windows x64.'
}
function Assert-ToolSucceeded([string] $step) {
    if ($LASTEXITCODE -ne 0) { throw "$step failed with exit code $LASTEXITCODE" }
}

$previousTarget = $env:CARGO_TARGET_DIR
$previousStrip = $env:CARGO_PROFILE_RELEASE_STRIP
$previousFlags = $env:CARGO_ENCODED_RUSTFLAGS
Push-Location -LiteralPath $root
try {
    $manifest = Get-Content -Encoding UTF8 -Raw -LiteralPath 'apps/desktop/src-tauri/tauri.conf.json' | ConvertFrom-Json
    $version = $manifest.version
    if ($version -notmatch '^\d+\.\d+\.\d+(-[a-z0-9.]+)?$') { throw 'Unexpected app version.' }
    if ($env:GITHUB_REF_TYPE -eq 'tag' -and $env:GITHUB_REF_NAME -ne "v$version") {
        throw 'Release tag and Tauri version differ.'
    }
    if (!$PackageOnly) {
        $env:CARGO_TARGET_DIR = Join-Path $root 'target'
        cargo build --locked -p xtask
        Assert-ToolSucceeded 'UI build tool'
        # Avoid embedding the build machine's user and project paths.
        $flags = @("--remap-path-prefix=$env:USERPROFILE=/user", "--remap-path-prefix=$root=/project")
        $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
        & .\target\debug\xtask.exe ui
        Assert-ToolSucceeded 'Frontend'
    }
    $env:CARGO_TARGET_DIR = Join-Path $root 'target\desktop'
    $env:CARGO_PROFILE_RELEASE_STRIP = 'symbols'
    $release = Join-Path $env:CARGO_TARGET_DIR 'release'
    $binary = Join-Path $release 'council-desktop.exe'
    if (!$PackageOnly) {
        cargo build --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --release
        Assert-ToolSucceeded 'Desktop app'
    }
    if (!(Test-Path -LiteralPath $binary -PathType Leaf)) { throw 'Missing release executable.' }
    foreach ($file in @($binary, (Join-Path $root 'dist\ui_app_bg.wasm'))) {
        $bytes = [IO.File]::ReadAllBytes($file)
        $content = [Text.Encoding]::UTF8.GetString($bytes)
        if ($content.Contains($env:USERPROFILE) -or $content.Contains($root)) {
            throw 'Rebuild with path remapping before distribution.'
        }
    }
    npm.cmd install --prefix target/packaging-tools --no-audit --no-fund --ignore-scripts --save-exact @tauri-apps/cli@2.13.1 --registry=https://registry.npmjs.org
    Assert-ToolSucceeded 'Tauri CLI'
    $cli = Join-Path $root 'target\packaging-tools\node_modules\@tauri-apps\cli\tauri.js'
    Push-Location -LiteralPath 'apps/desktop/src-tauri'
    try {
        node $cli bundle --ci --no-sign --no-binary-patching --config preview.conf.json --bundles nsis
        Assert-ToolSucceeded 'Windows installer'
    } finally {
        Pop-Location
    }

    $out = Join-Path $root 'target\windows-preview'
    $null = New-Item -Path $out -ItemType Directory -Force
    $base = "Council-Hub-$version-windows-x64"
    $installer = Join-Path $out "$base-setup.exe"
    $archive = Join-Path $out "$base.zip"
    $source = Join-Path $release "bundle\nsis\$($manifest.productName)_$($version)_x64-setup.exe"
    Copy-Item -LiteralPath $source -Destination $installer -Force
    Compress-Archive -LiteralPath $binary -DestinationPath $archive -Force
    $hashes = foreach ($path in @($installer, $archive)) {
        $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $path).Hash.ToLowerInvariant()
        "$hash  $([IO.Path]::GetFileName($path))"
    }
    Set-Content -LiteralPath (Join-Path $out 'SHA256SUMS.txt') -Value $hashes -Encoding Ascii
    $hashes
} finally {
    $env:CARGO_TARGET_DIR = $previousTarget
    $env:CARGO_PROFILE_RELEASE_STRIP = $previousStrip
    $env:CARGO_ENCODED_RUSTFLAGS = $previousFlags
    Pop-Location
}
