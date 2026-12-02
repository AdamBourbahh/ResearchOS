param([int]$Rows = 1000000)
$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$tmp = Join-Path $env:TEMP ("ros-lab-e2e-" + [Guid]::NewGuid().ToString("N"))
$ws = Join-Path $tmp "workspace"
$shots = Join-Path $tmp "shots"
New-Item -ItemType Directory -Force $shots | Out-Null
$env:Path = "$env:USERPROFILE\.cargo\bin;" + $env:Path
cargo run --release -p core-lab --example lab_fixture -- $ws $Rows
if ($LASTEXITCODE -ne 0) { throw "fixture generation failed" }
$isolated = @{
  RESEARCHOS_APP_DATA_DIR = Join-Path $tmp "app-data"
  WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=9333"
}
$app = Start-Process (Join-Path $repo "target/release/all-in-one.exe") -ArgumentList @("--test-harness", "`"$ws`"") -Environment $isolated -WindowStyle Hidden -PassThru
try {
  Start-Sleep -Seconds 4
  node "$PSScriptRoot/phase3.mjs" $shots $ws $Rows
  if ($LASTEXITCODE -ne 0) { throw "Lab E2E failed; artifacts: $tmp" }
} finally {
  Stop-Process -Id $app.Id -Force -ErrorAction SilentlyContinue
}
"Artifacts: $tmp"
