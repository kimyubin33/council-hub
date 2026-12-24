# Build an unsigned Store candidate from the verified Windows x64 release.
# Never signs, registers, installs or submits anything.
[CmdletBinding(DefaultParameterSetName='Preview')]
param(
    [Parameter(Mandatory)] [string] $Archive,
    [Parameter(ParameterSetName='Preview',Mandatory)] [switch] $Preview,
    [Parameter(ParameterSetName='Store',Mandatory)] [ValidatePattern('^[a-zA-Z0-9.-]{3,50}$')] [string] $PackageName,
    [Parameter(ParameterSetName='Store',Mandatory)] [ValidatePattern('^CN=.+')] [string] $Publisher,
    [Parameter(ParameterSetName='Store',Mandatory)] [ValidateNotNullOrEmpty()] [string] $PublisherDisplayName,
    [Parameter(ParameterSetName='Store',Mandatory)] [version] $PackageVersion
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$config = Get-Content -LiteralPath (Join-Path $root 'apps\desktop\src-tauri\tauri.conf.json') -Raw -Encoding UTF8 | ConvertFrom-Json
$archiveHash = '70BBEA0AB8FA61D2B1E3916E4BC830022CF36A025CA43407A6B9F41C2627EDE3'
if ($config.version -ne '0.1.0-alpha.3') { throw 'Review and pin the next release before packaging.' }
$archiveFile = (Resolve-Path -LiteralPath $Archive).Path
if ((Get-FileHash -LiteralPath $archiveFile -Algorithm SHA256).Hash -ne $archiveHash) {
    throw 'Expected the published 0.1.0-alpha.3 x64 portable ZIP.'
}
if ($PSCmdlet.ParameterSetName -eq 'Preview') {
    $PackageName = 'CouncilHub.LocalPreview'
    $Publisher = 'CN=CouncilHubLocalPreview'
    $PublisherDisplayName = 'Local preview only'
    $PackageVersion = [version]'0.1.3.0'
}
if ($PackageVersion.Revision -ne 0 -or $PackageVersion.Major -gt 65535 -or
    $PackageVersion.Minor -gt 65535 -or $PackageVersion.Build -gt 65535) { throw 'Specify a four-part Store version ending in .0.' }

$sdk = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Windows Kits\10\bin'
$tool = Get-ChildItem -Path (Join-Path $sdk '*\x64\makeappx.exe') -File |
    Sort-Object { [version]$_.Directory.Parent.Name } -Descending | Select-Object -First 1
if (!$tool) { throw 'Install Windows SDK with MakeAppx first.' }
$work = Join-Path $root ('target\store\' + [guid]::NewGuid().ToString('N'))
$inputDir = Join-Path $work 'contents'
$assets = Join-Path $inputDir 'Assets'
New-Item -ItemType Directory -Path $assets | Out-Null
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [System.IO.Compression.ZipFile]::OpenRead($archiveFile)
$exe = Join-Path $inputDir 'council-desktop.exe'
try {
    if ($zip.Entries.Count -ne 1 -or $zip.Entries[0].FullName -cne 'council-desktop.exe') { throw 'Unexpected ZIP layout.' }
    [System.IO.Compression.ZipFileExtensions]::ExtractToFile($zip.Entries[0], $exe)
} finally { $zip.Dispose() }

# Compile the three tile sizes from the same application icon.
Add-Type -AssemblyName System.Drawing
$icon = [Drawing.Image]::FromFile((Join-Path $root 'apps\desktop\src-tauri\icons\icon.png'))
try {
    foreach ($size in 44,50,150) {
        $tile = [Drawing.Bitmap]::new($icon, $size, $size)
        try { $tile.Save((Join-Path $assets "Icon$size.png"), [Drawing.Imaging.ImageFormat]::Png) }
        finally { $tile.Dispose() }
    }
} finally { $icon.Dispose() }

$title = [Security.SecurityElement]::Escape($config.productName)
$owner = [Security.SecurityElement]::Escape($Publisher)
$display = [Security.SecurityElement]::Escape($PublisherDisplayName)
$manifest = @"
<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10"
 xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10"
 xmlns:uap10="http://schemas.microsoft.com/appx/manifest/uap/windows10/10"
 xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities"
 IgnorableNamespaces="uap uap10 rescap">
 <Identity Name="$PackageName" Publisher="$owner" Version="$PackageVersion" ProcessorArchitecture="x64"/>
 <Properties>
  <DisplayName>$title</DisplayName>
  <PublisherDisplayName>$display</PublisherDisplayName>
  <Logo>Assets\Icon50.png</Logo>
 </Properties>
 <Resources><Resource Language="ko-KR"/></Resources>
 <Dependencies>
  <TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.19041.0" MaxVersionTested="10.0.26100.0"/>
 </Dependencies>
 <Applications>
  <Application Id="CouncilHub" Executable="council-desktop.exe" uap10:RuntimeBehavior="packagedClassicApp" uap10:TrustLevel="mediumIL">
   <uap:VisualElements DisplayName="$title" Description="$title" BackgroundColor="transparent"
    Square150x150Logo="Assets\Icon150.png" Square44x44Logo="Assets\Icon44.png"/>
  </Application>
 </Applications>
 <Capabilities><rescap:Capability Name="runFullTrust"/></Capabilities>
</Package>
"@
[IO.File]::WriteAllText((Join-Path $inputDir 'AppxManifest.xml'), $manifest, [Text.UTF8Encoding]::new($false))
$out = Join-Path $work "$PackageName-$PackageVersion-x64.msix"
& $tool.FullName pack /d $inputDir /p $out
if ($LASTEXITCODE) {throw 'MSIX packaging failed.'}
$check = Join-Path $work 'unpacked'
& $tool.FullName unpack /p $out /d $check
if ($LASTEXITCODE) {throw 'MSIX unpack failed.'}
foreach ($file in 'council-desktop.exe','Assets\Icon44.png','Assets\Icon50.png','Assets\Icon150.png') {
    if ((Get-FileHash -LiteralPath (Join-Path $inputDir $file)).Hash -ne
        (Get-FileHash -LiteralPath (Join-Path $check $file)).Hash) {throw "Payload mismatch: $file"}
}
Write-Host "Verified unsigned $($PSCmdlet.ParameterSetName) package. Not for direct installation: $out"
