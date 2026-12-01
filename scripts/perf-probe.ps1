# Measures the Phase-1 budgets on a RELEASE build:
#   cold start (process start -> first paint reported by the UI via `app_ready`)  < 400 ms
#   idle RAM (app + its WebView2 child processes, 30 s after launch, 1 workspace)  < 120 MB
# Usage: pwsh scripts/perf-probe.ps1 [-Exe target/release/researchos.exe] [-Workspace <folder>] [-Runs 5]
param(
  [string]$Exe = "target/release/researchos.exe",
  [string]$Workspace = "",
  [int]$Runs = 5,
  [int]$IdleSeconds = 30
)
$ErrorActionPreference = "Stop"
$Exe = (Resolve-Path $Exe).Path
$tmp = Join-Path ([IO.Path]::GetTempPath()) ("ros-perf-" + [Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force $tmp | Out-Null
$isolated = @{ RESEARCHOS_APP_DATA_DIR = Join-Path $tmp "app-data" }
$argList = @("--test-harness"); if ($Workspace) { $argList += "`"$((Resolve-Path $Workspace).Path)`"" }

function Get-Tree([int]$rootPid) {
  $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId
  $ids = [System.Collections.Generic.List[int]]::new(); $ids.Add($rootPid)
  for ($i = 0; $i -lt $ids.Count; $i++) {
    $all | Where-Object { $_.ParentProcessId -eq $ids[$i] } | ForEach-Object { $ids.Add([int]$_.ProcessId) }
  }
  $ids
}

# 1. Cold start: the app exits right after the UI reports first paint.
$env:RESEARCHOS_EXIT_AFTER_READY = "1"
$times = @()
for ($r = 1; $r -le $Runs; $r++) {
  $err = Join-Path $tmp "start-$r.txt"
  $p = if ($argList) { Start-Process $Exe -ArgumentList $argList -Environment $isolated -WindowStyle Hidden -PassThru -RedirectStandardError $err }
       else { Start-Process $Exe -Environment $isolated -WindowStyle Hidden -PassThru -RedirectStandardError $err }
  if (-not $p.WaitForExit(20000)) { $p.Kill(); throw "run $r did not report first paint within 20 s" }
  $line = Select-String -Path $err -Pattern 'first paint reported after ([\d.]+) ms' | Select-Object -Last 1
  if (-not $line) { throw "run ${r}: no first-paint line in $err" }
  $times += [double]$line.Matches[0].Groups[1].Value
}
Remove-Item Env:RESEARCHOS_EXIT_AFTER_READY
$sorted = $times | Sort-Object
"cold start ms: runs=[{0}] median={1:N1} max={2:N1}" -f (($times | ForEach-Object { "{0:N1}" -f $_ }) -join ", "), $sorted[[int][math]::Floor($sorted.Count / 2)], $sorted[-1]

# 2. Idle RAM.
$p = if ($argList) { Start-Process $Exe -ArgumentList $argList -Environment $isolated -WindowStyle Hidden -PassThru } else { Start-Process $Exe -Environment $isolated -WindowStyle Hidden -PassThru }
Start-Sleep -Seconds $IdleSeconds
$procs = Get-Tree $p.Id | ForEach-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue }
$ws = ($procs | Measure-Object WorkingSet64 -Sum).Sum / 1MB
$priv = ($procs | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB
"idle RAM after ${IdleSeconds}s: processes={0} workingSet={1:N1} MB private={2:N1} MB" -f $procs.Count, $ws, $priv
$procs | Sort-Object WorkingSet64 -Descending | ForEach-Object { "  {0,-22} {1,8:N1} MB ws {2,8:N1} MB private" -f $_.ProcessName, ($_.WorkingSet64 / 1MB), ($_.PrivateMemorySize64 / 1MB) }
Stop-Process -Id $p.Id -Force
