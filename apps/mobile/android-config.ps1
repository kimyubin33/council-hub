# Shared by the build and the device check. Do not dump the client configuration.
function Get-CouncilAndroidConfig {
    param(
        [string]$Server = $env:COUNCIL_ANDROID_SERVER_URL,
        [string]$Organization = $env:COUNCIL_ANDROID_ORG_ID,
        [string]$FirebaseFile = $env:COUNCIL_ANDROID_FIREBASE_JSON,
        [string]$TrialCertificate = ''
    )
    $mode = 'demo'
    $origin = ''
    $values = '<resources/>'
    if ($Server -or $Organization -or $FirebaseFile) {
        $url = $Server -as [uri]
        if (!$url -or !$url.IsAbsoluteUri -or $url.Scheme -ne 'https' -or !$url.Host -or
            $url.UserInfo -or $url.Query -or $url.Fragment -or $url.AbsolutePath -ne '/' -or
            $Server -notmatch '^https://[^/\\?#@\s]+/?$') {
            throw 'Set COUNCIL_ANDROID_SERVER_URL to the HTTPS origin without a path or credentials.'
        }
        # core-types::OrgId accepts only the RFC variant of UUIDv7.
        if ($Organization -notmatch '^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}\z') {
            throw 'Set COUNCIL_ANDROID_ORG_ID to the organization UUIDv7 from the test server.'
        }
        $mode = 'server'
        $origin = $url.GetLeftPart([UriPartial]::Authority)
    }
    if ($TrialCertificate) {
        if ($FirebaseFile -or $mode -ne 'server' -or $Server -cnotmatch '^https://127\.0\.0\.1:[0-9]{4,5}\z' -or
            $url.Port -lt 1024 -or $TrialCertificate -cnotmatch '^[A-Za-z0-9+/]{100,4096}={0,2}\z') {
            throw 'A USB trial requires the temporary local HTTPS server and no Firebase configuration.'
        }
        $mode = 'trial'
    }
    if ($FirebaseFile) {
        try {
            $cfg = Get-Content -LiteralPath $FirebaseFile -Raw -Encoding UTF8 -ErrorAction Stop | ConvertFrom-Json -ErrorAction Stop
        } catch { throw 'Cannot read COUNCIL_ANDROID_FIREBASE_JSON as a Firebase Android configuration.' }
        if ($cfg.private_key -or $cfg.type -eq 'service_account') {
            throw 'Never use a service account on Android. Select the Android google-services.json file.'
        }
        $apps = @($cfg.client | Where-Object { $_.client_info.android_client_info.package_name -ceq 'org.council.workroom' })
        if ($apps.Count -ne 1) { throw 'Expected one org.council.workroom Firebase Android client.' }
        $fields = [ordered]@{
            google_app_id = $apps[0].client_info.mobilesdk_app_id
            google_api_key = @($apps[0].api_key)[0].current_key
            gcm_defaultSenderId = $cfg.project_info.project_number
            project_id = $cfg.project_info.project_id
        }
        if ($fields.gcm_defaultSenderId -notmatch '^[0-9]+\z' -or
            $fields.google_app_id -cnotmatch ('^1:' + $fields.gcm_defaultSenderId + ':android:[0-9a-fA-F]+\z')) {
            throw 'Firebase Android app ID and sender project number do not match.'
        }
        $values = '<resources>'
        foreach ($pair in $fields.GetEnumerator()) {
            if (!$pair.Value -or $pair.Value -cnotmatch '^[a-zA-Z0-9:_-]{1,200}\z') {
                throw 'Missing or invalid Firebase Android client field.'
            }
            $values += '<string translatable="false" name="' + $pair.Key + '">' + $pair.Value + '</string>'
        }
        $values += '</resources>'
        $mode = 'firebase'
    }
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        $source = [Text.Encoding]::UTF8.GetBytes($origin + '|' + $Organization.ToLowerInvariant() + '|' + $values + $TrialCertificate)
        $fingerprint = [BitConverter]::ToString($sha.ComputeHash($source)).Replace('-','')
    } finally { $sha.Dispose() }
    [pscustomobject]@{ Mode=$mode; Origin=$origin; Resources=$values; Fingerprint=$fingerprint }
}

function Write-CouncilBuildRecord {
    param([string]$Apk, $Config)
    # The sidecar is local. It contains neither URLs nor Firebase identifiers.
    $record = [ordered]@{
        sha256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $Apk).Hash
        configuration = $Config.Fingerprint
        mode = $Config.Mode
    }
    [IO.File]::WriteAllText("$Apk.build.json", ($record | ConvertTo-Json), [Text.UTF8Encoding]::new($false))
}

function Get-CouncilBuildState {
    param([string]$Apk, $Config)
    if (!(Test-Path -LiteralPath $Apk -PathType Leaf)) { return 'missing' }
    try {
        $record = Get-Content -LiteralPath "$Apk.build.json" -Raw -Encoding UTF8 -ErrorAction Stop | ConvertFrom-Json -ErrorAction Stop
        if ($record.sha256 -ne (Get-FileHash -Algorithm SHA256 -LiteralPath $Apk -ErrorAction Stop).Hash) { return 'changed' }
    } catch { return 'unknown' }
    if (!$Config -or $record.configuration -ne $Config.Fingerprint -or $record.mode -ne $Config.Mode) { return 'stale' }
    return $record.mode
}
