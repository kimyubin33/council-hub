# Used by scripts/try-seed.ps1. Keep trial app data and the ordinary APK separate.
function New-CouncilUsbTrial([string]$Serial) {
    if ($Serial -notmatch '^[a-zA-Z0-9_.:-]+\z') { throw 'Choose one Android test device with -Serial.' }
    $sdk = if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { $env:ANDROID_SDK_ROOT }
    $adb = Join-Path $sdk 'platform-tools\adb.exe'
    if ((& $adb -s $Serial get-state) -ne 'device' -or $LASTEXITCODE) { throw 'Check the USB connection and device authorization.' }
    $abis = & $adb -s $Serial shell getprop ro.product.cpu.abilist
    if ($LASTEXITCODE -or ($abis -split ',') -notcontains 'arm64-v8a') { throw 'This walkthrough needs ARM64 app support.' }
    $openssl = (Get-Command openssl.exe -ErrorAction SilentlyContinue).Source
    if (!$openssl) {
        $gitRoot = Split-Path -Parent (Split-Path -Parent (Get-Command git.exe).Source)
        $openssl = Join-Path $gitRoot 'usr\bin\openssl.exe'
    }
    if (!(Test-Path -LiteralPath $openssl -PathType Leaf)) { throw 'Install OpenSSL 3 or Git for Windows.' }
    return @{
        Adb=$adb; Serial=$Serial; OpenSsl=$openssl; Node=(Get-Command node.exe).Source
        Relay=$null; Tunnel=$null; Running=$false
    }
}

function Connect-CouncilUsbTrial($Trial, [string]$Directory, [int]$ApiPort, [string]$Organization) {
    $public = Join-Path $Directory 'endpoint.json'
    $argsList = @(('"'+ "$PSScriptRoot\trial-server.mjs" + '"'), "$ApiPort", ('"' + $Trial.OpenSsl + '"'), "$PID")
    $Trial.Relay = Start-Process -FilePath $Trial.Node -ArgumentList $argsList -WorkingDirectory $Directory -WindowStyle Hidden -PassThru -RedirectStandardOutput $public -RedirectStandardError (Join-Path $Directory 'tls.log')
    for ($i = 0; $i -lt 200; $i++) {
        if ($Trial.Relay.HasExited) { throw 'Cannot start local HTTPS. Check OpenSSL and the seed server.' }
        $line = Get-Content -LiteralPath $public -First 1
        if ($line -and $line.EndsWith('}')) { break }
        Start-Sleep -Milliseconds 100
    }
    if ($i -eq 200) { throw 'Local HTTPS timed out.' }
    $endpoint = $line | ConvertFrom-Json
    $port = [int]$endpoint.port
    if ($port -lt 1024 -or $port -gt 65535) { throw 'Invalid loopback port.' }
    $env:COUNCIL_ANDROID_SERVER_URL = "https://127.0.0.1:$port"
    $env:COUNCIL_ANDROID_ORG_ID = $Organization
    $env:COUNCIL_ANDROID_TRIAL_CERT = $endpoint.cert
    powershell.exe -NoProfile -NonInteractive -File "$PSScriptRoot\build-android.ps1" -UsbTrial
    if ($LASTEXITCODE -or $Trial.Relay.HasExited) { throw 'USB trial build failed or server stopped.' }
    $apk = [IO.Path]::GetFullPath("$PSScriptRoot\..\..\target\android\council-hub-trial-arm64-v8a-debug.apk")
    $adb = $Trial.Adb
    $id = $Trial.Serial
    & $adb -s $id reverse --no-rebind "tcp:$port" "tcp:$port" | Out-Null
    if ($LASTEXITCODE) { throw 'Cannot reserve the USB connection. Retry with a new server.' }
    $Trial.Tunnel = "tcp:$port"
    $output = & $adb -s $id install -r $apk
    if ($LASTEXITCODE -or $output -notcontains 'Success') { throw 'Could not install the USB trial package.' }
    & $adb -s $id shell am start -W -n org.council.workroom.trial/org.council.workroom.MainActivity | Out-Null
    if ($LASTEXITCODE) { throw 'Could not launch the USB trial.' }
    $Trial.Running = $true
}

function Stop-CouncilUsbTrial($Trial) {
    if (!$Trial) { return }
    if ($Trial.Relay -and !$Trial.Relay.HasExited) {
        Stop-Process -InputObject $Trial.Relay -ErrorAction SilentlyContinue
        [void]$Trial.Relay.WaitForExit(5000)
    }
    if ($Trial.Tunnel) {
        $adb = $Trial.Adb
        $id = $Trial.Serial
        $port = $Trial.Tunnel
        if ($Trial.Running) { & $adb -s $id shell am force-stop org.council.workroom.trial | Out-Null }
        $active = & $adb -s $id reverse --list
        if ($active -match "\s$port\s+$port\s*$") { & $adb -s $id reverse --remove $port | Out-Null }
    }
}
