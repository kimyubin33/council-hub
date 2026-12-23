# Build for Windows x64. Stable packages require a trusted Windows publisher.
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
function Assert-Publisher([string] $path) {
    $signature = Get-AuthenticodeSignature -LiteralPath $path
    if ($signature.Status -ne 'Valid' -or !$signature.TimeStamperCertificate -or
        $signature.SignerCertificate.Thumbprint -ne $publisher) {
        throw "Missing, untrusted, unexpected or untimestamped Windows signature on $path"
    }
}

$previousTarget = $env:CARGO_TARGET_DIR
$previousStrip = $env:CARGO_PROFILE_RELEASE_STRIP
$previousFlags = $env:CARGO_ENCODED_RUSTFLAGS
$previousPath = $env:Path
Push-Location -LiteralPath $root
try {
    # Tauri also starts cargo as a child process.
    $env:Path = "$(Split-Path -Parent (Get-Command cargo.exe).Source);$previousPath"
    $manifest = Get-Content -Encoding UTF8 -Raw -LiteralPath 'apps/desktop/src-tauri/tauri.conf.json' | ConvertFrom-Json
    $version = $manifest.version
    if ($version -notmatch '^\d+\.\d+\.\d+(-[a-z0-9.]+)?$') { throw 'Unexpected app version.' }
    if ($env:GITHUB_REF_TYPE -eq 'tag' -and $env:GITHUB_REF_NAME -ne "v$version") {
        throw 'Release tag and Tauri version differ.'
    }
    $publisher = $env:COUNCIL_WINDOWS_CERT_THUMBPRINT
    if ($publisher) {
        if ($publisher -notmatch '^[0-9a-fA-F]{40}$') { throw 'Invalid publisher thumbprint.' }
        $cert = Get-Item -LiteralPath "Cert:\CurrentUser\My\$publisher"
        if (!$cert.HasPrivateKey -or $cert.NotAfter -le (Get-Date)) {
            throw 'No usable Windows code signing key.'
        }
    } elseif (!$version.Contains('-')) {
        throw 'Stable packages require COUNCIL_WINDOWS_CERT_THUMBPRINT and Windows code signing.'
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
    # Tauri embeds the entire frontendDist tree. Reject stale or unrelated files.
    $assets = @('arm.svg','body.svg','boot.js','icon.png','index.html','ink.svg','landscape.svg',
        'notifier.css','notifier.html','ridges.svg','screen.css','ui_app.js','ui_app_bg.wasm')
    $files = Get-ChildItem -LiteralPath (Join-Path $root 'dist') -Force
    if ((Compare-Object $assets $files.Name -CaseSensitive) -or
        ($files | Where-Object { $_.PSIsContainer -or $_.Attributes -band [IO.FileAttributes]::ReparsePoint })) {
        throw 'Unexpected desktop assets. Review dist before packaging.'
    }
    if (!$PackageOnly) {
        cargo build --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --release
        Assert-ToolSucceeded 'Desktop app'
    }
    if (!(Test-Path -LiteralPath $binary -PathType Leaf)) { throw 'Missing release executable.' }
    if ((Get-Item -LiteralPath $binary).VersionInfo.ProductVersion -cne $version) {
        throw 'The desktop executable does not match the release version. Rebuild first.'
    }
    foreach ($file in @($binary, (Join-Path $root 'dist\ui_app_bg.wasm'))) {
        $bytes = [IO.File]::ReadAllBytes($file)
        $content = [Text.Encoding]::UTF8.GetString($bytes)
        if ($content.Contains($env:USERPROFILE) -or $content.Contains($root)) {
            throw 'Rebuild with path remapping before distribution.'
        }
    }
    $tools = Join-Path $root 'target\packaging-tools'
    $null = New-Item -ItemType Directory -Force -Path $tools
    Copy-Item -LiteralPath 'scripts/packaging-tools/package.json','scripts/packaging-tools/package-lock.json' -Destination $tools -Force
    npm.cmd ci --prefix $tools --no-audit --no-fund --ignore-scripts --registry=https://registry.npmjs.org
    Assert-ToolSucceeded 'Tauri CLI'
    $cli = Join-Path $root 'target\packaging-tools\node_modules\@tauri-apps\cli\tauri.js'
    Push-Location -LiteralPath 'apps/desktop/src-tauri'
    try {
        $options = @('--config', 'preview.conf.json')
        if ($publisher) {
            $override = Join-Path $tools 'publisher.json'
            $windows = @{
                certificateThumbprint = $publisher
                digestAlgorithm = 'sha256'
                timestampUrl = 'http://timestamp.digicert.com'
                tsp = $true
            }
            @{bundle = @{windows = $windows}} | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $override -Encoding Ascii
            $options += @('--config', $override)
        } else {
            Write-Warning 'Preview only. No Windows publisher certificate configured.'
            $options += '--no-sign'
        }
        node $cli bundle --ci --no-binary-patching @options --bundles nsis
        Assert-ToolSucceeded 'Windows installer'
    } finally {
        Pop-Location
    }

    $out = Join-Path $root "target\windows-preview\$version"
    $null = New-Item -Path $out -ItemType Directory -Force
    $base = "Council-Hub-$version-windows-x64"
    $installer = Join-Path $out "$base-setup.exe"
    $archive = Join-Path $out "$base.zip"
    $source = Join-Path $release "bundle\nsis\$($manifest.productName)_$($version)_x64-setup.exe"
    if ($publisher) {
        Assert-Publisher $binary
        Assert-Publisher $source
    }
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
    $env:Path = $previousPath
    Pop-Location
}
