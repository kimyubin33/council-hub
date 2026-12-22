# Run without Android SDK, network, Firebase credentials or a test phone.
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\android-config.ps1"
. "$PSScriptRoot\android-readiness.ps1"

function Assert-Same($Actual, $Expected) {
    if ($Actual -cne $Expected -or $Actual -is [array]) {
        throw "Expected '$Expected', got '$Actual' at line $($MyInvocation.ScriptLineNumber)."
    }
}
function Assert-Invalid([scriptblock]$Action) {
    try { & $Action | Out-Null } catch { return }
    throw "Configuration accepted at line $($MyInvocation.ScriptLineNumber)."
}

$url = 'https://test.invalid'
$org = '00000000-0000-7000-8000-000000000001'
$demo = Get-CouncilAndroidConfig '' '' ''
Assert-Same $demo.Mode 'demo'
Assert-Same (Get-CouncilServerState $demo) 'not_configured'
Assert-Same (Test-CouncilReadyResponse 200 '{"status":"ready"}') $true
Assert-Same (Test-CouncilReadyResponse 503 '{"status":"ready"}') $false
Assert-Same (Test-CouncilReadyResponse 200 '{"status":"waiting"}') $false
Assert-Same (Test-CouncilReadyResponse 200 '{"status":["ready"]}') $false
Assert-Same (Test-CouncilReadyResponse 200 '<html>login</html>') $false
$server = Get-CouncilAndroidConfig $url $org ''
Assert-Same $server.Mode 'server'
$local = 'https://127.0.0.1:51234'
$cert = 'A' * 512
$trial = Get-CouncilAndroidConfig $local $org '' $cert
Assert-Same $trial.Mode 'trial'
Assert-Same ($trial.Fingerprint -eq (Get-CouncilAndroidConfig $local $org '' ('B' * 512)).Fingerprint) $false
Assert-Invalid { Get-CouncilAndroidConfig $url $org '' $cert }
Assert-Invalid { Get-CouncilAndroidConfig $local $org 'firebase.json' $cert }
Assert-Invalid { Get-CouncilAndroidConfig 'https://127.0.0.1:443' $org '' $cert }
Assert-Invalid { Get-CouncilAndroidConfig 'https://127.0.0.1.example.org:1234' $org '' $cert }
Assert-Invalid { Get-CouncilAndroidConfig $local $org '' 'not a certificate' }
Assert-Invalid { Get-CouncilAndroidConfig $url '' '' }
Assert-Invalid { Get-CouncilAndroidConfig $url ($org.Replace('-7000','-4000')) '' }
Assert-Invalid { Get-CouncilAndroidConfig $url ($org.Replace('-8000','-c000')) '' }
foreach ($invalid in 'http://test.invalid','https://user@test.invalid',"$url/path","$url?q=1","$url#fragment") {
    Assert-Invalid { Get-CouncilAndroidConfig $invalid $org '' }
}

$json = [IO.Path]::GetTempFileName()
$apk = [IO.Path]::GetTempFileName()
try {
    $client = @'
{"project_info":{"project_number":"100009","project_id":"test-council"},
"client":[{"client_info":{"mobilesdk_app_id":"1:100009:android:deadbeef",
"android_client_info":{"package_name":"org.council.workroom"}},"api_key":[{"current_key":"mock-client-key"}]}]}
'@
    foreach ($bad in '{"type":"service_account"}', 'broken', $client.Replace('org.council','other'),
                    $client.Replace(':100009:',':123:'), $client.Replace('mock-client-key','')) {
        [IO.File]::WriteAllText($json, $bad)
        Assert-Invalid { Get-CouncilAndroidConfig $url $org $json }
    }
    [IO.File]::WriteAllText($json, $client)
    $firebase = Get-CouncilAndroidConfig $url $org $json
    Assert-Same $firebase.Mode 'firebase'
    Assert-Same (Get-CouncilBuildState $apk $firebase) 'unknown'
    Write-CouncilBuildRecord $apk $demo
    Assert-Same (Get-CouncilBuildState $apk $demo) 'demo'
    Assert-Same (Get-CouncilBuildState $apk $firebase) 'stale'
    Write-CouncilBuildRecord $apk $firebase
    Assert-Same (Get-CouncilBuildState $apk $firebase) 'firebase'
    $other = Get-CouncilAndroidConfig $url ($org.Replace('0001','0002')) $json
    Assert-Same (Get-CouncilBuildState $apk $other) 'stale'
    $record = [IO.File]::ReadAllText("$apk.build.json")
    Assert-Same ($record.Contains($url) -or $record.Contains($org) -or $record.Contains('mock-client-key')) $false
    [IO.File]::WriteAllText($apk,'changed')
    Assert-Same (Get-CouncilBuildState $apk $firebase) 'changed'
} finally {
    [IO.File]::Delete($json)
    [IO.File]::Delete($apk)
    [IO.File]::Delete("$apk.build.json")
}
Assert-Same (Get-CouncilBuildState $apk $demo) 'missing'

$hash = 'A' * 64
$rows = @('usb1 device')
$package = '/data/app/~~xyz==/org.council.workroom-123==/base.apk'
$answers = @{
    'getprop ro.kernel.qemu'='0'
    'getprop ro.boot.qemu'='0'
    'getprop ro.build.version.sdk'='26'
    'getprop ro.product.cpu.abilist'='arm64-v8a,armeabi-v7a'
    'pm has-feature android.hardware.camera.any'='true'
    'pm list packages -e com.google.android.gms'='package:com.google.android.gms'
    'pm path org.council.workroom'="package:$package"
    "toybox sha256sum $package"="$hash  $package"
}
$mockAdb = {
    if ($args[0] -eq 'devices') { return $rows }
    if (($args[0..2] -join ' ') -ne '-s usb1 shell') { throw 'Wrong device' }
    $cmd = $args[3..($args.Count-1)] -join ' '
    if (!$answers.ContainsKey($cmd)) { throw 'Unexpected ADB command' }
    return $answers[$cmd]
}
function Get-TestState {
    $result = Get-CouncilDeviceState -Adb $mockAdb -ApkHash $hash
    $result.client = $result.apk = 'firebase'
    $result.server = 'ready'
    return $result
}
$ok = Get-TestState
Assert-Same (Test-CouncilAndroidReadiness $ok) $true
foreach ($key in @($ok.Keys)) {
    $previous = $ok[$key]
    $ok[$key] = 'pending'
    Assert-Same (Test-CouncilAndroidReadiness $ok) $false
    $ok[$key] = $previous
}
$rows = @()
Assert-Same (Get-TestState).device 'missing'
$rows = @('emulator-5554 device')
Assert-Same (Get-TestState).device 'emulator'
$rows = @('usb1 unauthorized')
Assert-Same (Get-TestState).device 'not_authorized'
$rows = @('usb1 device','usb2 device')
Assert-Same (Get-TestState).device 'select_one'
Assert-Same (Get-CouncilDeviceState -Adb $mockAdb -Serial usb1 -ApkHash $hash).installed 'matches'
$rows = @('usb1 device','emulator-5554 device')
Assert-Same (Get-CouncilDeviceState -Adb $mockAdb -ApkHash ('B' * 64)).installed 'different'
$answers["toybox sha256sum $package"] = ''
Assert-Same (Get-TestState).installed 'unknown'
$answers['pm path org.council.workroom'] = 'package:/data/app/invalid path/base.apk'
Assert-Same (Get-TestState).installed 'unknown'
$answers['pm path org.council.workroom'] = ''
$answers['pm list packages -e com.google.android.gms'] = 'package:com.google.android.gms.other'
$answers['pm has-feature android.hardware.camera.any'] = 'false'
$answers['getprop ro.build.version.sdk'] = '25'
$answers['getprop ro.product.cpu.abilist'] = 'x86'
$blocked = Get-TestState
Assert-Same $blocked.installed 'missing'
Assert-Same $blocked.play_services 'missing'
Assert-Same $blocked.camera 'missing'
Assert-Same $blocked.android 'unsupported'
Assert-Same $blocked.arm64 'unsupported'
$answers['getprop ro.boot.qemu'] = '1'
Assert-Same (Get-TestState).device 'emulator'
Assert-Same (Get-CouncilDeviceState -Adb { throw 'Offline' }).device 'adb_error'
Write-Host 'Android configuration, build record and device checks passed.'
