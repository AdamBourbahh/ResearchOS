$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$tmp = Join-Path $env:TEMP ("ros-literature-e2e-" + [Guid]::NewGuid().ToString("N"))
$ws = Join-Path $tmp "workspace"
$shots = Join-Path $tmp "shots"
$other = Join-Path $tmp "other-workspace"
New-Item -ItemType Directory -Force $shots | Out-Null
node "$PSScriptRoot/phase4-fixture.mjs" $ws
if ($LASTEXITCODE -ne 0) { throw "Fixture failed" }
Write-Output "Artifacts: $tmp"
$isolated = @{
  RESEARCHOS_APP_DATA_DIR = Join-Path $tmp "app-data"
  WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=9333"
}
foreach ($stage in @("first", "reopen")) {
  $app = Start-Process (Join-Path $repo "target/release/researchos.exe") -ArgumentList @('--test-harness', ('"' + $ws + '"')) -Environment $isolated -WindowStyle Hidden -PassThru
  try {
    node "$PSScriptRoot/phase4.mjs" $ws $shots $stage $other
    if ($LASTEXITCODE -ne 0) { throw "Literature E2E failed ($stage). Artifacts: $tmp" }
  } finally {
    Stop-Process -Id $app.Id -Force -ErrorAction SilentlyContinue
    $app.WaitForExit()
  }
}
