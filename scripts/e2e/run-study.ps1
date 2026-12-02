$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$tmp = Join-Path $env:TEMP ("ros-study-e2e-" + [Guid]::NewGuid().ToString("N"))
$ws = Join-Path $tmp "workspace"
New-Item -ItemType Directory -Force (Join-Path $ws ".researchos"), (Join-Path $ws "notes"), (Join-Path $ws "courses/mechanics") | Out-Null
[IO.File]::WriteAllText((Join-Path $ws ".researchos/workspace.toml"), "version = 1`nname = `"Study fixture`"`nkind = `"research`"`n")
[IO.File]::WriteAllText((Join-Path $ws "notes/mechanics.md"), "# Mechanics review`n`n::recall [mass] What is inertial mass?`nResistance to acceleration.`n:::`n`n#derivation [law] Derive the law of motion`nThe derivation follows from Newton's second law.`n:::`n")
$concepts = @'
title: Mechanics course
concepts:
  - id: motion
    title: Law of motion
    note: notes/mechanics
    cards: [law]
    prerequisites: [mass]
  - id: mass
    title: Inertial mass
    note: notes/mechanics
    cards: [mass]
'@
for ($i = 1; $i -le 65; $i++) {
  $concepts += "`n  - {id: extra-$i, title: Extra concept $i}"
}
[IO.File]::WriteAllText((Join-Path $ws "courses/mechanics/concepts.yaml"), $concepts)
Write-Output "Artifacts: $tmp"
$isolated = @{
  RESEARCHOS_APP_DATA_DIR = Join-Path $tmp "app-data"
  WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=9333"
}
foreach ($stage in @("first", "reopen")) {
  $app = Start-Process (Join-Path $repo "target/release/all-in-one.exe") -ArgumentList @('--test-harness', ('"' + $ws + '"')) -Environment $isolated -WindowStyle Hidden -PassThru
  try {
    node "$PSScriptRoot/phase6.mjs" $ws $tmp $stage
    if ($LASTEXITCODE -ne 0) { throw "Study E2E failed ($stage). Artifacts: $tmp" }
  } finally {
    Stop-Process -Id $app.Id -Force -ErrorAction SilentlyContinue
    $app.WaitForExit()
  }
}
