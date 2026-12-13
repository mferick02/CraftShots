# End-to-end test of CraftShots with the real program.
#
# Sets up made-up launchers in a temporary folder, starts the app pointing at
# them and checks that it gathers the screenshots, that it collects new ones,
# that it detects a running "Minecraft", that it imports without duplicates the
# screenshots kept by hand in another folder and that it remembers what it did.
# It does not touch your real launchers, settings or Windows startup entry.
#
# Usage:  powershell -File tools\e2e-test.ps1 [-Exe path\craftshots.exe]
# Needs Java in the PATH for the process detection part. That part only runs if
# no other CraftShots is open, because it imitates running games that the real
# app would see as well.

param(
    [string]$Exe = (Join-Path $PSScriptRoot "..\target\debug\craftshots.exe"),
    [string]$Dir = (Join-Path $env:TEMP "craftshots-e2e")
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$Exe = (Resolve-Path $Exe).Path
$script:failures = 0

function Check($condition, $text) {
    if ($condition) { "OK     $text" } else { "FAILED $text"; $script:failures++ }
}

function Wait-Until([scriptblock]$condition, [double]$seconds) {
    $deadline = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $deadline) {
        if (& $condition) { return $true }
        Start-Sleep -Milliseconds 200
    }
    return $false
}

# Writes a real PNG of a single colour; with -Old it is dated ten minutes ago.
function New-Screenshot([string]$path, [int]$hue, [switch]$Old) {
    New-Item -ItemType Directory -Force (Split-Path $path) | Out-Null
    $bitmap = New-Object System.Drawing.Bitmap 96, 54
    $canvas = [System.Drawing.Graphics]::FromImage($bitmap)
    $canvas.Clear([System.Drawing.Color]::FromArgb(40, $hue, 255 - $hue))
    $canvas.Dispose()
    $bitmap.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $bitmap.Dispose()
    if ($Old) { (Get-Item $path).LastWriteTime = (Get-Date).AddMinutes(-10) }
}

function Get-Gathered { @(Get-ChildItem -LiteralPath $destination -File -ErrorAction SilentlyContinue | ForEach-Object Name | Sort-Object) }

function Start-App([string[]]$arguments) {
    $before = @{ APPDATA = $env:APPDATA; LOCALAPPDATA = $env:LOCALAPPDATA; USERPROFILE = $env:USERPROFILE }
    try {
        $env:APPDATA = "$Dir\Roaming"; $env:LOCALAPPDATA = "$Dir\Local"; $env:USERPROFILE = "$Dir\home"
        # The Windows registry cannot be redirected to a folder: the test app must not touch it.
        $env:CRAFTSHOTS_NO_AUTOSTART = '1'
        if ($arguments) { Start-Process -FilePath $Exe -ArgumentList $arguments -PassThru -WindowStyle Hidden }
        else { Start-Process -FilePath $Exe -PassThru -WindowStyle Hidden }
    } finally {
        $env:APPDATA = $before.APPDATA; $env:LOCALAPPDATA = $before.LOCALAPPDATA; $env:USERPROFILE = $before.USERPROFILE
        Remove-Item Env:\CRAFTSHOTS_NO_AUTOSTART -ErrorAction SilentlyContinue
    }
}

# Waits until the background process has no window open.
function Wait-NoWindow {
    $name = Split-Path $Exe -Leaf
    Wait-Until { -not (Get-CimInstance Win32_Process -Filter "ParentProcessId=$($app.Id) AND Name='$name'") } 15
}

function Stop-Tree($process) {
    if ($process -and -not $process.HasExited) { & taskkill /PID $process.Id /T /F 2>$null | Out-Null }
}

# The test app would also see a real Minecraft and gather its screenshots
# in the temporary folder (copying them, without touching the originals).
$playing = Get-CimInstance Win32_Process -Filter "Name='javaw.exe' OR Name='java.exe'" |
    Where-Object { $_.CommandLine -match '--gameDir|net\.minecraft|natives|prismlauncher|multimc' }
if ($playing) { "NOTE   a Minecraft is open: close the game to run this test"; exit 2 }

# ── Setup ──────────────────────────────────────────────────────────
if (Test-Path $Dir) { Remove-Item -Recurse -Force $Dir }
foreach ($d in 'Roaming', 'Local', 'home') { New-Item -ItemType Directory -Force "$Dir\$d" | Out-Null }
$destination = "$Dir\All screenshots"
$config = "$Dir\Roaming\CraftShots"

$prism = "$Dir\Roaming\PrismLauncher\instances\Fabric 26.2"
New-Item -ItemType Directory -Force "$prism\minecraft" | Out-Null
Set-Content "$prism\instance.cfg" "name=Fabric 26.2"
Set-Content "$prism\minecraft\options.txt" "version:4671`nfov:0.0"
New-Screenshot "$prism\minecraft\screenshots\2026-01-01_10.00.00.png" 10 -Old
New-Screenshot "$prism\minecraft\screenshots\2026-01-02_10.00.00.png" 20 -Old
New-Screenshot "$prism\minecraft\screenshots\2026-01-03_10.00.00.png" 30 -Old
$modrinth = "$Dir\Roaming\ModrinthApp\profiles\Farm"
New-Screenshot "$modrinth\screenshots\2026-01-01_10.00.00.png" 200 -Old   # same name, another image
New-Screenshot "$modrinth\screenshots\2026-02-01_10.00.00.png" 210 -Old

$setup = @{ type = 'set_up'; destination = $destination; autostart = $false; find_players = $false } | ConvertTo-Json -Compress
[IO.File]::WriteAllText("$Dir\requests.jsonl", $setup, (New-Object System.Text.UTF8Encoding($false)))
$env:CRAFTSHOTS_SCREENSHOT = "$Dir\window.png"
$env:CRAFTSHOTS_TEST_REQUESTS = "$Dir\requests.jsonl"

$app = $null; $javas = @()
$realApp = @(Get-Process -Name 'CraftShots*' -ErrorAction SilentlyContinue).Count -gt 0
try {
    # ── 1. First run: the window sets the folder and everything is gathered ──
    "`n== First run =="
    $app = Start-App @()
    Check (Wait-Until { Test-Path "$Dir\window.png" } 30) "the window opens, receives the state and sends the setup request"
    Check (Wait-Until { (Get-Gathered).Count -eq 5 } 10) "gathers the 5 screenshots that were there"
    $names = Get-Gathered
    Check ($names -contains '2026-01-01_10.00.00.png') "keeps the original name"
    Check (@($names | Where-Object { $_ -like '2026-01-01_10.00.00 (*).png' }).Count -eq 1) "two screenshots with the same name do not overwrite each other: $($names -join ', ')"
    Copy-Item "$Dir\window.png" "$Dir\window-first-run.png"

    # ── 2. New screenshot with the game open ──
    "`n== New screenshot =="
    $fresh = "$prism\minecraft\screenshots\2026-12-09_14.32.05.png"
    New-Screenshot "$Dir\tmp.png" 99
    $bytes = [IO.File]::ReadAllBytes("$Dir\tmp.png")
    [IO.File]::WriteAllBytes($fresh, $bytes[0..39])
    Start-Sleep -Milliseconds 1800
    Check (-not (Test-Path "$destination\2026-12-09_14.32.05.png")) "a half-written screenshot is not copied"
    [IO.File]::WriteAllBytes($fresh, $bytes)
    $t = [Diagnostics.Stopwatch]::StartNew()
    Check (Wait-Until { Test-Path "$destination\2026-12-09_14.32.05.png" } 8) ("the finished screenshot arrives on its own ({0:n1} s)" -f $t.Elapsed.TotalSeconds)
    Check ((Get-FileHash "$destination\2026-12-09_14.32.05.png").Hash -eq (Get-FileHash $fresh).Hash) "the copy is identical to the original"

    # ── 3. Detecting a running Minecraft, in folders no launcher knows about ──
    "`n== Detection with the game running =="
    $java = Get-Command java -ErrorAction SilentlyContinue
    if ($realApp) {
        # The made-up processes look like a real Minecraft: the installed app
        # would detect them too and copy their test screenshots.
        "NOTE   a real CraftShots is running: process detection is skipped (quit it from the tray to test it)"
    } elseif ($java) {
        New-Item -ItemType Directory -Force "$Dir\java" | Out-Null
        Set-Content "$Dir\java\Sleeper.java" 'public class Sleeper { public static void main(String[] a) throws Exception { Thread.sleep(45000); } }'
        $byCwd = "$Dir\Portable\game"; $byArg = "$Dir\Other drive\mc"; $byNatives = "$Dir\MultiMC\instances\pack"
        foreach ($d in $byCwd, $byArg, "$byNatives\.minecraft", "$byNatives\natives") { New-Item -ItemType Directory -Force $d | Out-Null }
        Set-Content "$byCwd\options.txt" "version:4671`nfov:0.0"
        Set-Content "$byNatives\.minecraft\options.txt" "version:4671`nfov:0.0"
        $javas += Start-Process java -ArgumentList "`"$Dir\java\Sleeper.java`"" -WorkingDirectory $byCwd -PassThru -WindowStyle Hidden
        $javas += Start-Process java -ArgumentList "`"$Dir\java\Sleeper.java`"", '--gameDir', "`"$byArg`"" -WorkingDirectory "$Dir\java" -PassThru -WindowStyle Hidden
        $javas += Start-Process java -ArgumentList "`"-Djava.library.path=$byNatives\natives`"", "`"$Dir\java\Sleeper.java`"" -WorkingDirectory "$Dir\java" -PassThru -WindowStyle Hidden
        $extras = { @((Get-Content -Raw "$config\settings.json" | ConvertFrom-Json).extra_sources) }
        Check (Wait-Until { (& $extras).Count -ge 3 } 25) "detects the three running instances"
        $folders = @((& $extras) | ForEach-Object { $_.folder })
        Check ($folders -contains "$byCwd\screenshots") "by the working directory"
        Check ($folders -contains "$byArg\screenshots") "by the --gameDir argument"
        Check ($folders -contains "$byNatives\.minecraft\screenshots") "by the natives folder (like Prism and MultiMC)"
        # The screenshots folder did not exist yet: the first screenshot creates it.
        New-Screenshot "$byCwd\screenshots\2026-12-09_15.00.00.png" 120
        Check (Wait-Until { Test-Path "$destination\2026-12-09_15.00.00.png" } 15) "collects the first screenshot of an instance just detected"
    } else {
        "NOTE   java is not in the PATH: process detection is skipped"
    }

    # ── 4. Opening the app a second time does not start another copy ──
    "`n== Opened twice =="
    Remove-Item "$Dir\window.png" -ErrorAction SilentlyContinue
    $second = Start-App @()
    Check ($second.WaitForExit(5000)) "the second copy exits on its own"
    Check (Wait-Until { Test-Path "$Dir\window.png" } 30) "and the first one shows its window again"

    # ── 5. Importing the screenshots kept by hand in another folder ──
    "`n== Importing hand-saved screenshots =="
    $hand = "$Dir\Desktop\hand copies"
    New-Item -ItemType Directory -Force "$hand\old" | Out-Null
    Copy-Item "$prism\minecraft\screenshots\2026-01-01_10.00.00.png" "$hand\2026-01-01_10.00.00.png"   # already there, same name
    Copy-Item "$prism\minecraft\screenshots\2026-01-03_10.00.00.png" "$hand\my base.png"               # already there, another name
    New-Screenshot "$hand\2025-05-05_12.00.00.png" 77                                                    # new
    New-Screenshot "$hand\old\2025-05-06_12.00.00.png" 78                                             # new, in a subfolder
    New-Screenshot "$hand\2026-02-01_10.00.00.png" 79                                                    # same name, another image
    $earlier = (Get-Gathered).Count
    $no_bom = New-Object System.Text.UTF8Encoding($false)

    Check (Wait-NoWindow) "the previous window is closed"
    [IO.File]::WriteAllText("$Dir\requests.jsonl", (@{ type = 'check'; path = $hand } | ConvertTo-Json -Compress), $no_bom)
    Remove-Item "$Dir\window.png" -ErrorAction SilentlyContinue
    (Start-App @()).WaitForExit(5000) | Out-Null
    Check (Wait-Until { Test-Path "$Dir\window.png" } 30) "the window asks to check the folder"
    Copy-Item "$Dir\window.png" "$Dir\window-check.png"
    Check ((Get-Gathered).Count -eq $earlier) "checking copies nothing"

    Check (Wait-NoWindow) "the window of the check is closed"
    [IO.File]::WriteAllText("$Dir\requests.jsonl", (@{ type = 'confirm_import' } | ConvertTo-Json -Compress), $no_bom)
    Remove-Item "$Dir\window.png" -ErrorAction SilentlyContinue
    (Start-App @()).WaitForExit(5000) | Out-Null
    Check (Wait-Until { (Get-Gathered).Count -eq $earlier + 3 } 15) "once confirmed, imports only the 3 that were missing (out of 5)"
    $names = Get-Gathered
    Check ($names -contains '2025-05-05_12.00.00.png' -and $names -contains '2025-05-06_12.00.00.png') "includes the one in the subfolder"
    Check ($names -contains '2026-02-01_10.00.00 (hand copies).png') "same name and another image: kept apart, nothing is overwritten"
    Check (-not ($names -contains 'my base.png')) "a copy with another name is not duplicated"
    Check (@(Get-ChildItem -LiteralPath $hand -Recurse -File).Count -eq 5) "the source folder stays as it was"
    Check (Wait-Until { Test-Path "$Dir\window.png" } 30) "the window shows the summary"
    Copy-Item "$Dir\window.png" "$Dir\window-import.png"
    [IO.File]::WriteAllText("$Dir\requests.jsonl", $setup, $no_bom)

    # ── 6. With the app closed ──
    "`n== App closed and opened again =="
    Start-Sleep -Seconds 3   # let it save the ledger
    Stop-Tree $app
    Check (Test-Path "$config\imported.json") "saves the ledger of what was gathered"
    Remove-Item "$destination\2026-01-02_10.00.00.png"
    New-Screenshot "$modrinth\screenshots\2026-12-09_16.00.00.png" 180 -Old
    Remove-Item Env:\CRAFTSHOTS_SCREENSHOT, Env:\CRAFTSHOTS_TEST_REQUESTS
    $app = Start-App @('--hidden')
    Check (Wait-Until { Test-Path "$destination\2026-12-09_16.00.00.png" } 12) "on return it collects what was taken while the app was closed"
    Start-Sleep -Seconds 2
    Check (-not (Test-Path "$destination\2026-01-02_10.00.00.png")) "a screenshot deleted from the library folder does not come back"
    Check (-not (Get-Process craftshots -ErrorAction SilentlyContinue | Where-Object { $_.Id -ne $app.Id -and $_.StartTime -gt (Get-Date).AddSeconds(-20) })) "with --hidden no window is opened"
} finally {
    Stop-Tree $app
    foreach ($j in $javas) { Stop-Tree $j }
    Remove-Item Env:\CRAFTSHOTS_SCREENSHOT, Env:\CRAFTSHOTS_TEST_REQUESTS -ErrorAction SilentlyContinue
}

"`n== Library folder =="
Get-Gathered | ForEach-Object { "  $_" }
"`n== App log =="
Get-Content "$config\activity.log" -Encoding UTF8 -ErrorAction SilentlyContinue | ForEach-Object { "  $_" }
"`nResult: " + $(if ($script:failures -eq 0) { "all good" } else { "$($script:failures) failures" })
exit $script:failures
