# Non-interactive preflight. No install, permission changes, account login, or push.
function Test-CouncilReadyResponse {
    param([int]$Code, [string]$Json)
    if ($Code -ne 200 -or $Json.TrimStart() -notlike '{*') { return $false }
    try { $body = $Json | ConvertFrom-Json -ErrorAction Stop }
    catch { return $false }
    return ($body.status -is [string] -and $body.status -ceq 'ready')
}

function Get-CouncilServerState {
    param($Config)
    if (!$Config.Origin) { return 'not_configured' }
    Add-Type -AssemblyName System.Net.Http
    $handler = [Net.Http.HttpClientHandler]::new()
    $handler.AllowAutoRedirect = $false
    $handler.UseProxy = $false
    $client = [Net.Http.HttpClient]::new($handler)
    $client.Timeout = [TimeSpan]::FromSeconds(8)
    $client.MaxResponseContentBufferSize = 16384
    try {
        $response = $client.GetAsync($Config.Origin + '/api/v1/ready').GetAwaiter().GetResult()
        $body = $response.Content.ReadAsStringAsync().GetAwaiter().GetResult()
        if (Test-CouncilReadyResponse $response.StatusCode $body) { return 'ready' }
        return 'not_ready'
    } catch { return 'unreachable' }
    finally {
        if ($response) { $response.Dispose() }
        $client.Dispose()
    }
}

function Get-CouncilDeviceState {
    param([scriptblock]$Adb, [string]$Serial, [string]$ApkHash)
    $checks = [ordered]@{
        device='missing'; android='pending'; arm64='pending'; camera='pending'
        play_services='pending'; installed='pending'
    }
    try {
        $list = @(foreach ($row in (& $Adb devices)) {
            if ($row -match '^(\S+)\s+(device|unauthorized|offline|recovery|sideload)\s*$') {
                [pscustomobject]@{ id=$Matches[1]; state=$Matches[2] }
            }
        })
        if ($Serial) {
            $list = @($list | Where-Object { $_.id -ceq $Serial })
        } elseif ($list.Count -gt 1) {
            $list = @($list | Where-Object { $_.id -notlike 'emulator-*' })
        }
        if (!$list.Count) { return $checks }
        if ($list.Count -ne 1) { $checks.device='select_one'; return $checks }
        $id = $list[0].id
        if ($id -like 'emulator-*') { $checks.device='emulator'; return $checks }
        if ($list[0].state -ne 'device') { $checks.device='not_authorized'; return $checks }
        $qemu = & $Adb -s $id shell getprop ro.kernel.qemu
        $boot = & $Adb -s $id shell getprop ro.boot.qemu
        if ($qemu -eq '1' -or $boot -eq '1') { $checks.device='emulator'; return $checks }
        $checks.device='connected'
        $sdk = (& $Adb -s $id shell getprop ro.build.version.sdk) -as [int]
        $checks.android = if ($sdk -ge 26) { 'ok' } else { 'unsupported' }
        $abi = & $Adb -s $id shell getprop ro.product.cpu.abilist
        $checks.arm64 = if (($abi -split ',') -contains 'arm64-v8a') { 'ok' } else { 'unsupported' }
        $camera = & $Adb -s $id shell pm has-feature android.hardware.camera.any
        $checks.camera = if ($camera -eq 'true') { 'ok' } else { 'missing' }
        $gms = @(& $Adb -s $id shell pm list packages -e com.google.android.gms)
        $checks.play_services = if ($gms -contains 'package:com.google.android.gms') { 'ok' } else { 'missing' }
        $base = @(& $Adb -s $id shell pm path org.council.workroom | Where-Object { $_ -match '/base\.apk$' })
        if (!$base.Count) { $checks.installed='missing'; return $checks }
        # Never pass arbitrary text from the device back through adb shell.
        if ($base.Count -ne 1 -or $base[0] -cnotmatch '^package:(/data/app/[a-zA-Z0-9./_~=+-]+/base\.apk)$') {
            $checks.installed='unknown'
            return $checks
        }
        $path = $Matches[1]
        if (!$ApkHash) { $checks.installed='unknown'; return $checks }
        try { $hash = & $Adb -s $id shell toybox sha256sum $path }
        catch { $checks.installed='unknown'; return $checks }
        $checks.installed = if ($hash -isnot [string] -or $hash -notmatch '^([0-9a-fA-F]{64})\s') { 'unknown' }
                            elseif ($Matches[1] -eq $ApkHash) { 'matches' }
                            else { 'different' }
    } catch { $checks.device='adb_error' }
    return $checks
}

function Test-CouncilAndroidReadiness {
    param($State)
    return ($State.client -eq 'firebase' -and $State.server -eq 'ready' -and $State.apk -eq 'firebase' -and
        $State.device -eq 'connected' -and $State.android -eq 'ok' -and $State.arm64 -eq 'ok' -and
        $State.camera -eq 'ok' -and $State.play_services -eq 'ok' -and $State.installed -eq 'matches')
}
