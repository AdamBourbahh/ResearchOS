$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$tmp = Join-Path $env:TEMP ("ros-agents-e2e-" + [Guid]::NewGuid().ToString("N"))
$ws = Join-Path $tmp "workspace"
$shots = Join-Path $tmp "shots"
New-Item -ItemType Directory -Force $shots | Out-Null
Write-Output "Artifacts: $tmp"
node "$PSScriptRoot/phase5.mjs" $repo $ws $shots
if ($LASTEXITCODE -ne 0) { throw "Agents E2E failed. Artifacts: $tmp" }
