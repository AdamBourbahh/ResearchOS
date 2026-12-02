# Real-app E2E: builds nothing; uses target/release/all-in-one.exe (build with `pnpm tauri build --no-bundle`).
# Usage: pwsh scripts/e2e/run.ps1   -> prints PASS/FAIL lines and the artifacts folder
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$tmp = Join-Path $env:TEMP ("ros-e2e-" + [Guid]::NewGuid().ToString("N"))
$ws = Join-Path $tmp "kb-ws"; $shots = Join-Path $tmp "shots"
New-Item -ItemType Directory -Force $tmp, $shots | Out-Null
& "$PSScriptRoot/make-kb.ps1" -ws $ws | Out-Null
$isolated = @{
  RESEARCHOS_APP_DATA_DIR = Join-Path $tmp "app-data"
  WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=9333"
}
$p = Start-Process (Join-Path $root "target/release/all-in-one.exe") -ArgumentList @("--test-harness", "`"$ws`"") -Environment $isolated -WindowStyle Hidden -PassThru
try {
  Start-Sleep 4
  node "$PSScriptRoot/phase2.mjs" $shots $ws
  if ($LASTEXITCODE -ne 0) { throw "Editor E2E failed. Artifacts: $tmp" }
} finally {
  Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
  $p.WaitForExit()
}
"Artifacts: $tmp"
