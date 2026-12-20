$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$previousList = $env:COUNCIL_GIT_FILE_LIST
Push-Location -LiteralPath $projectRoot
try {
    New-Item -ItemType Directory -Path 'target' -Force | Out-Null
    $fileNames = @(git -c core.quotePath=false ls-files --cached --others --exclude-standard -- .)
    if ($LASTEXITCODE -ne 0) { throw 'Git file enumeration failed' }
    $listPath = Join-Path $projectRoot 'target/git-files.txt'
    [System.IO.File]::WriteAllLines($listPath, [string[]]$fileNames, (New-Object System.Text.UTF8Encoding($false)))
    $env:COUNCIL_GIT_FILE_LIST = $listPath
    cargo xtask check
    if ($LASTEXITCODE -ne 0) { throw 'Workspace checks failed' }
}
finally {
    $env:COUNCIL_GIT_FILE_LIST = $previousList
    Pop-Location
}
