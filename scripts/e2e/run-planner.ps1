# Real-app E2E for the planner + filing phase (Phase 8). Uses target/release/all-in-one.exe
# (build with `pnpm tauri build --no-bundle`). Usage: pwsh scripts/e2e/run-planner.ps1
$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$tmp = Join-Path $env:TEMP ("ros-planner-e2e-" + [Guid]::NewGuid().ToString("N"))
$wsA = Join-Path $tmp "workspace-a"
$wsB = Join-Path $tmp "workspace-b"
$inbox = Join-Path $tmp "inbox"
$external = Join-Path $tmp "external"
$shots = Join-Path $tmp "shots"
foreach ($dir in @(
    (Join-Path $wsA ".researchos"), (Join-Path $wsA "docs"), (Join-Path $wsA "data"), (Join-Path $wsA "archive"), (Join-Path $wsA "planner/tasks"),
    (Join-Path $wsB ".researchos"), (Join-Path $wsB "planner/tasks"), $external, $shots)) {
  New-Item -ItemType Directory -Force $dir | Out-Null
}
$today = Get-Date
$todayIso = $today.ToString("yyyy-MM-dd")
$weekday = [int]$today.DayOfWeek
if ($weekday -eq 0) { $weekday = 7 }

# Workspace A: files for the file manager plus one task due today.
[IO.File]::WriteAllText((Join-Path $wsA ".researchos/workspace.toml"), "version = 1`nname = `"Planner A`"`nkind = `"research`"`n")
[IO.File]::WriteAllText((Join-Path $wsA "docs/report.txt"), "Quarterly report`n")
[IO.File]::WriteAllText((Join-Path $wsA "docs/old.txt"), "Old notes`n")
[IO.File]::WriteAllText((Join-Path $wsA "data/table.csv"), "id,value`n1,0.5`n2,0.7`n")
[IO.File]::WriteAllText((Join-Path $wsA "archive/keep.txt"), "Kept`n")
[IO.File]::WriteAllText((Join-Path $wsA "planner/tasks/a-homework.md"), "---`ntype: task`ntitle: `"A homework`"`nstatus: open`nkind: task`npriority: normal`ndue: $todayIso`n---`n`nWorkspace A task.`n")

# Workspace B: its own task due today and a class today, so Today has data from two workspaces.
[IO.File]::WriteAllText((Join-Path $wsB ".researchos/workspace.toml"), "version = 1`nname = `"Planner B`"`nkind = `"course`"`n")
[IO.File]::WriteAllText((Join-Path $wsB "planner/tasks/b-homework.md"), "---`ntype: task`ntitle: `"B homework`"`nstatus: open`nkind: task`npriority: normal`ndue: $todayIso`n---`n`nWorkspace B task.`n")
[IO.File]::WriteAllText((Join-Path $wsB "planner/schedule.yaml"), "blocks:`n- id: bclass1`n  kind: class`n  title: B class`n  day: $weekday`n  start: '08:00'`n  end: '09:00'`n")

# Source of the file captured into the Inbox (OS drag-drop cannot be synthesized).
[IO.File]::WriteAllText((Join-Path $external "dropped-capture.txt"), "Captured from outside`n")

Write-Output "Artifacts: $tmp"
$isolated = @{
  RESEARCHOS_APP_DATA_DIR = Join-Path $tmp "app-data"
  RESEARCHOS_INBOX_DIR = $inbox
  WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=9333"
}
$app = Start-Process (Join-Path $repo "target/release/all-in-one.exe") -ArgumentList @('--test-harness', ('"' + $wsA + '"')) -Environment $isolated -WindowStyle Hidden -PassThru
try {
  node "$PSScriptRoot/phase8.mjs" $wsA $wsB $tmp (Join-Path $PSScriptRoot "fixtures/lockedin-backup.json")
  if ($LASTEXITCODE -ne 0) { throw "Planner E2E failed. Artifacts: $tmp" }
} finally {
  Stop-Process -Id $app.Id -Force -ErrorAction SilentlyContinue
  $app.WaitForExit()
}
