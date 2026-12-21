# Windows / PowerShell 5.1+. Run in a separate PowerShell process.
[CmdletBinding()]
param(
    [ValidateSet('aarch64','x86_64')][string]$Architecture = 'aarch64',
    [string]$NativeTarget = (Join-Path $env:LOCALAPPDATA 'CouncilHub\android-target')
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath "$PSScriptRoot\..\..").ProviderPath
$rustTarget = "$Architecture-linux-android"
$abi = if ($Architecture -eq 'aarch64') { 'arm64-v8a' } else { 'x86_64' }

function Confirm-CommandResult([string]$Step) {
    if ($LASTEXITCODE -ne 0) { throw "$Step failed ($LASTEXITCODE)" }
}

if (!$env:ANDROID_HOME) { $env:ANDROID_HOME = $env:ANDROID_SDK_ROOT }
if (!$env:NDK_HOME) { $env:NDK_HOME = $env:ANDROID_NDK_HOME }
if (!$env:JAVA_HOME) { $env:JAVA_HOME = "$env:ProgramFiles\Android\Android Studio\jbr" }
foreach ($file in "$env:JAVA_HOME\bin\javac.exe","$env:ANDROID_HOME\platform-tools\adb.exe","$env:NDK_HOME\source.properties") {
    if (!(Test-Path -LiteralPath $file -PathType Leaf)) { throw "Missing Android prerequisite: $file" }
}
$NativeTarget = [IO.Path]::GetFullPath($NativeTarget)
if ($NativeTarget -match '[^\x00-\x7f]') { throw 'Use an ASCII-only directory for -NativeTarget (Windows NDK linker).' }
$env:Path = "$env:JAVA_HOME\bin;$env:ANDROID_HOME\platform-tools;$env:Path"
if (!$env:CARGO_BUILD_JOBS) { $env:CARGO_BUILD_JOBS = '4' }
if ($env:COUNCIL_ANDROID_SERVER_URL -or $env:COUNCIL_ANDROID_ORG_ID) {
    $address = $env:COUNCIL_ANDROID_SERVER_URL -as [uri]
    $org = $env:COUNCIL_ANDROID_ORG_ID -as [guid]
    if (!$address -or !$address.IsAbsoluteUri -or $address.Scheme -ne 'https' -or
        !$address.Host -or $address.UserInfo -or $address.Query -or $address.Fragment -or
        $address.AbsolutePath -ne '/' -or !$org -or $org -eq [guid]::Empty) {
        throw 'Use only a public HTTPS origin and the organization UUID, or leave both unset.'
    }
}
$cli = 'node_modules/@tauri-apps/cli/tauri.js'
$project = "$PSScriptRoot\src-tauri\gen\android"
$tools = Get-ChildItem -LiteralPath "$env:ANDROID_HOME\build-tools" -Directory |
    Where-Object { $_.Name -match '^\d+\.\d+\.\d+$' } |
    Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1
if (!$tools) { throw 'Install Android SDK build tools.' }
$tools = $tools.FullName

# Keep the frontend and desktop targets independent of the Android linker.
Set-Location -LiteralPath $root
cargo run --locked -p xtask -- ui --mobile
Confirm-CommandResult 'Mobile Wasm'
Set-Location -LiteralPath $PSScriptRoot
$env:CARGO_TARGET_DIR = $NativeTarget

$graph = cargo tree --manifest-path src-tauri/Cargo.toml --locked --all-features --target $rustTarget -e normal,build --prefix none --format '{p} [{f}]'
Confirm-CommandResult 'Android feature graph'
if (!($graph -match '^council-mobile v') -or !($graph -match '^ai v') -or
    ($graph -match '^((ai|council-mobile) v.*\[[^]]*(ollama|local-ai)|desktop-visibility v|tauri-plugin-updater v)')) {
    throw 'Unexpected Android dependencies. Check local AI and desktop-only crates.'
}
$wasm = [Text.Encoding]::UTF8.GetString([IO.File]::ReadAllBytes("$PSScriptRoot\dist\ui_app_bg.wasm"))
if ($wasm -match '(?i)ollama|gemma4:|la-expand|notifier_wait|notifier_sync|window_action') {
    throw 'A desktop-only module was found in the mobile Wasm build.'
}
Write-Host 'Verified Android dependencies and mobile Wasm.'

if (!(Test-Path -LiteralPath $cli) -or
    (Get-Content -LiteralPath node_modules/@tauri-apps/cli/package.json -Raw | ConvertFrom-Json).version -ne
    (Get-Content -LiteralPath package.json -Raw | ConvertFrom-Json).devDependencies.'@tauri-apps/cli') {
    npm.cmd ci --ignore-scripts --no-audit --no-fund
    Confirm-CommandResult 'Tauri CLI'
}
node $cli android init --ci --skip-targets-install
Confirm-CommandResult 'Android project generation'
$manifest = Join-Path $project 'app\src\main\AndroidManifest.xml'
$xml = [IO.File]::ReadAllText($manifest)
if (!$xml.Contains('android.permission.CAMERA')) {
    $camera = @'
    <uses-permission android:name="android.permission.CAMERA" />
    <uses-feature android:name="android.hardware.camera" android:required="false" />
    <uses-feature android:name="android.hardware.camera.autofocus" android:required="false" />
'@
    $xml = $xml.Replace('<application', $camera.TrimStart() + "`n    <application")
    [IO.File]::WriteAllText($manifest, $xml, [Text.UTF8Encoding]::new($false))
}
Copy-Item -LiteralPath "$PSScriptRoot\MainActivity.kt" -Destination "$project\app\src\main\java\org\council\workroom\MainActivity.kt"
# The Android app uses only public client identifiers. No service-account key is copied.
$source = Join-Path $project 'app\src\main\java\org\council\workroom'
Copy-Item -LiteralPath "$PSScriptRoot\DevicePlugin.kt" -Destination $source
$gradle = Join-Path $project 'app\build.gradle.kts'
$build = [IO.File]::ReadAllText($gradle)
if (!$build.Contains('androidx.biometric:biometric:')) {
    $deps = @'
dependencies {
    implementation("androidx.biometric:biometric:1.1.0")
    implementation("com.google.firebase:firebase-messaging:25.1.3")
'@
    $build = $build.Replace('dependencies {', $deps)
    [IO.File]::WriteAllText($gradle, $build, [Text.UTF8Encoding]::new($false))
}
$xml = [IO.File]::ReadAllText($manifest)
if (!$xml.Contains('.CouncilMessaging')) {
    $permissions = @'
    <uses-permission android:name="android.permission.POST_NOTIFICATIONS" />
    <uses-permission android:name="android.permission.USE_BIOMETRIC" />
'@
    $service = @'
        <meta-data android:name="firebase_messaging_auto_init_enabled" android:value="false" />
        <meta-data android:name="firebase_analytics_collection_enabled" android:value="false" />
        <service android:name=".CouncilMessaging" android:exported="false">
            <intent-filter><action android:name="com.google.firebase.MESSAGING_EVENT" /></intent-filter>
        </service>
'@
    $xml = $xml.Replace('<application', $permissions.TrimStart() + [Environment]::NewLine + '    <application')
    $xml = $xml.Replace('</application>', $service.TrimStart() + [Environment]::NewLine + '    </application>')
    [IO.File]::WriteAllText($manifest, $xml, [Text.UTF8Encoding]::new($false))
}
# Rewrite even for a demo build so a previous Firebase project cannot leak into it.
$values = '<resources/>'
if ($env:COUNCIL_ANDROID_FIREBASE_JSON) {
    if (!$env:COUNCIL_ANDROID_SERVER_URL) { throw 'Set the Android server and organization before Firebase.' }
    $cfg = Get-Content -LiteralPath $env:COUNCIL_ANDROID_FIREBASE_JSON -Raw -Encoding UTF8 | ConvertFrom-Json
    $apps = @($cfg.client | Where-Object { $_.client_info.android_client_info.package_name -ceq 'org.council.workroom' })
    if ($apps.Count -ne 1) { throw 'Expected exactly one org.council.workroom Firebase client.' }
    $fields = [ordered]@{
        google_app_id = $apps[0].client_info.mobilesdk_app_id
        google_api_key = @($apps[0].api_key)[0].current_key
        gcm_defaultSenderId = $cfg.project_info.project_number
        project_id = $cfg.project_info.project_id
    }
    $values = '<resources>'
    foreach ($pair in $fields.GetEnumerator()) {
        if ($pair.Value -cnotmatch '^[a-zA-Z0-9:_-]{1,200}$') { throw 'Missing or invalid Firebase client field.' }
        $values += '<string translatable="false" name="' + $pair.Key + '">' + $pair.Value + '</string>'
    }
    $values += '</resources>'
}
[IO.File]::WriteAllText("$project\app\src\main\res\values\council_firebase.xml", $values, [Text.UTF8Encoding]::new($false))
$icons = "$root\target\mobile-icons"
node $cli icon ../desktop/src-tauri/icons/icon.png --output $icons
Confirm-CommandResult 'Launcher icons'
foreach ($dir in Get-ChildItem -LiteralPath "$icons\android" -Directory) {
    $dest = "$project\app\src\main\res\$($dir.Name)"
    [IO.Directory]::CreateDirectory($dest) | Out-Null
    foreach ($asset in Get-ChildItem -LiteralPath $dir.FullName -File) {
        Copy-Item -LiteralPath $asset.FullName -Destination $dest
    }
}
$env:GRADLE_OPTS = "$env:GRADLE_OPTS -Dorg.gradle.workers.max=4 -Dorg.gradle.configuration-cache=false -Dorg.gradle.project.android.overridePathCheck=true"
node $cli android build --ci --debug --target $Architecture --apk
Confirm-CommandResult 'Tauri Android debug build'

$apk = "$project\app\build\outputs\apk\universal\debug\app-universal-debug.apk"
if (!(Test-Path -LiteralPath $apk -PathType Leaf)) { throw 'Debug APK missing' }
& "$tools\apksigner.bat" verify --verbose $apk
Confirm-CommandResult 'APK signature'
# Windows aapt cannot open an absolute path containing Korean characters.
Push-Location -LiteralPath (Split-Path -Parent $apk)
try {
    $info = & "$tools\aapt.exe" dump badging (Split-Path -Leaf $apk)
    Confirm-CommandResult 'APK manifest'
} finally { Pop-Location }
if (!($info -match "^package: name='org.council.workroom'") -or
    !($info -match "^launchable-activity: name='org.council.workroom.MainActivity'") -or
    !($info -match "^uses-permission: name='android.permission.CAMERA'") -or
    !($info -match "^uses-permission: name='android.permission.USE_BIOMETRIC'") -or
    !($info -match "^uses-permission: name='android.permission.POST_NOTIFICATIONS'") -or
    ($info -match "^uses-permission: name='android.permission.RECORD_AUDIO'")) {
    throw 'Unexpected APK manifest'
}
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::OpenRead($apk)
try {
    $libs = @($zip.Entries | Where-Object { $_.FullName -match '^lib/[^/]+/libcouncil_mobile\.so$' })
    if ($libs.Count -ne 1 -or $libs[0].FullName -ne "lib/$abi/libcouncil_mobile.so") {
        throw "Expected only $abi in this APK."
    }
    $reader = [IO.StreamReader]::new($libs[0].Open(),[Text.Encoding]::ASCII)
    try {
        if ($reader.ReadToEnd() -match 'gemma4:e[24]b|127\.0\.0\.1:11434|notifier_wait|notifier_display') {
            throw 'Desktop-only code found in the packaged native library.'
        }
    } finally { $reader.Dispose() }
} finally { $zip.Dispose() }
$out = "$root\target\android"
[IO.Directory]::CreateDirectory($out) | Out-Null
$file = Join-Path $out "council-hub-$abi-debug.apk"
Copy-Item -LiteralPath $apk -Destination $file
Get-FileHash -Algorithm SHA256 -LiteralPath $file | Format-List
