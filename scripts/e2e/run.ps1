# Real-app E2E: builds nothing; uses target/release/researchos.exe (build with `pnpm tauri build --no-bundle`).
# Usage: pwsh scripts/e2e/run.ps1   -> prints PASS/FAIL lines, screenshots in $env:TEMP\ros-e2e\shots
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$tmp = Join-Path $env:TEMP "ros-e2e"; $ws = Join-Path $tmp "kb-ws"; $shots = Join-Path $tmp "shots"
New-Item -ItemType Directory -Force $tmp, $shots | Out-Null
& "$PSScriptRoot/make-kb.ps1" -ws $ws | Out-Null
Get-Process researchos -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep 1
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=9333"
$p = Start-Process (Join-Path $root "target/release/researchos.exe") -ArgumentList "`"$ws`"" -PassThru
Remove-Item Env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
try { Start-Sleep 4; node "$PSScriptRoot/phase2.mjs" $shots $ws } finally { Stop-Process -Id $p.Id -Force }
