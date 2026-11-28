# Jenzo Download Manager (JDM) — Multi-Trial Reproducible Benchmark Laboratory (Windows)
# Usage:
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts/bench-lab/run-bench.ps1 [-Trials 5] [-Quick] [-CompareDist] [-Internet] [-OutDir ..\build\bench-lab]
#
# Measures repeated trials (N >= 5 by default) against `jenzo-testserver` (deterministic payloads,
# SHA-256 verified on every run) comparing `jenzo-get` (`release` and optionally `dist` profile)
# alongside `curl.exe` and `aria2c` (if installed on PATH). Outputs raw CSV, raw JSON, and a
# statistical Markdown summary (`min`, `p50`, `mean`, `p95`, `max`, peak working-set RAM, SHA-256 pass rate).

param(
    [int]$Trials = 5,
    [switch]$Quick,
    [switch]$CompareDist,
    [switch]$Internet,
    [string]$OutDir = "",
    [string[]]$Scenarios = @("A", "B", "C", "D")
)

$ErrorActionPreference = "Stop"
$sourceRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$jdmRoot = Split-Path -Parent $sourceRoot
if (-not $OutDir) {
    $OutDir = Join-Path $jdmRoot "build\bench-lab"
}
New-Item -ItemType Directory -Force $OutDir | Out-Null

$targetDir = if ($env:CARGO_TARGET_DIR) {
    $env:CARGO_TARGET_DIR
} elseif (Test-Path (Join-Path $jdmRoot "build\target")) {
    Join-Path $jdmRoot "build\target"
} else {
    Join-Path $sourceRoot "target"
}

function Get-Percentile([double[]]$Sorted, [double]$Pct) {
    if ($Sorted.Count -eq 0) { return 0.0 }
    if ($Sorted.Count -eq 1) { return $Sorted[0] }
    $rank = ($Pct / 100.0) * ($Sorted.Count - 1)
    $lo = [int][Math]::Floor($rank)
    $hi = [int][Math]::Ceiling($rank)
    if ($lo -eq $hi) { return $Sorted[$lo] }
    return $Sorted[$lo] + ($Sorted[$hi] - $Sorted[$lo]) * ($rank - $lo)
}

function Invoke-TimedProcess {
    param(
        [string]$FilePath,
        [string[]]$ArgumentList
    )
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $FilePath
    $psi.Arguments = ($ArgumentList | ForEach-Object {
        if ($_ -match '[\s"]') { '"' + ($_ -replace '"', '\"') + '"' } else { $_ }
    }) -join ' '
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.CreateNoWindow = $true

    $proc = New-Object System.Diagnostics.Process
    $proc.StartInfo = $psi
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    [void]$proc.Start()
    $outTask = $proc.StandardOutput.ReadToEndAsync()
    $errTask = $proc.StandardError.ReadToEndAsync()

    [long]$peakWs = 0
    while (-not $proc.HasExited) {
        try {
            $proc.Refresh()
            if ($proc.PeakWorkingSet64 -gt $peakWs) { $peakWs = $proc.PeakWorkingSet64 }
        } catch {}
        Start-Sleep -Milliseconds 40
    }
    $proc.WaitForExit()
    $sw.Stop()
    try {
        if ($proc.PeakWorkingSet64 -gt $peakWs) { $peakWs = $proc.PeakWorkingSet64 }
    } catch {}
    $stdout = $outTask.Result
    $stderr = $errTask.Result
    $exitCode = $proc.ExitCode
    $proc.Dispose()

    return [PSCustomObject]@{
        ExitCode   = $exitCode
        ElapsedSec = $sw.Elapsed.TotalSeconds
        PeakRamMiB = [Math]::Round($peakWs / 1MB, 2)
        StdOut     = $stdout
        StdErr     = $stderr
    }
}

Write-Host "=== Building jenzo-testserver & jenzo-get (profile: release) ==="
Push-Location $sourceRoot
try {
    & cargo build --release -p jenzo-testserver --bin jenzo-testserver
    if ($LASTEXITCODE -ne 0) { throw "cargo testserver release build failed" }
    & cargo build --release -p jenzo-engine --example jenzo-get
    if ($LASTEXITCODE -ne 0) { throw "cargo jenzo-get release build failed" }
    if ($CompareDist) {
        Write-Host "=== Building jenzo-get (profile: dist, Thin-LTO) ==="
        & cargo build --profile dist -p jenzo-engine --example jenzo-get
        if ($LASTEXITCODE -ne 0) { throw "cargo dist build failed" }
    }
} finally {
    Pop-Location
}

$serverExe = Join-Path $targetDir "release\jenzo-testserver.exe"
$jenzoRelExe = Join-Path $targetDir "release\examples\jenzo-get.exe"
$jenzoDistExe = Join-Path $targetDir "dist\examples\jenzo-get.exe"
$curlExe = (Get-Command curl.exe -ErrorAction SilentlyContinue).Source
$aria2Exe = (Get-Command aria2c -ErrorAction SilentlyContinue).Source

if (-not (Test-Path $serverExe)) { throw "Missing $serverExe" }
if (-not (Test-Path $jenzoRelExe)) { throw "Missing $jenzoRelExe" }

$tmpBase = Join-Path ([System.IO.Path]::GetTempPath()) ("jenzo-bench-" + [Guid]::NewGuid().ToString("N").Substring(0, 8))
New-Item -ItemType Directory -Force $tmpBase | Out-Null

$script:srvProc = $null
$script:port = 19100

function Stop-TestServer {
    if ($null -ne $script:srvProc -and -not $script:srvProc.HasExited) {
        try { $script:srvProc.Kill(); [void]$script:srvProc.WaitForExit(3000) } catch {}
    }
    $script:srvProc = $null
}

function Start-TestServer([string[]]$ExtraArgs) {
    Stop-TestServer
    $script:port++
    $allArgs = @("--port", "$($script:port)") + $ExtraArgs
    $script:srvProc = Start-Process -FilePath $serverExe -ArgumentList $allArgs -NoNewWindow -PassThru
    for ($i = 0; $i -lt 50; $i++) {
        try {
            $r = Invoke-WebRequest -Uri "http://127.0.0.1:$($script:port)/status/200" -UseBasicParsing -TimeoutSec 2
            if ($r.StatusCode -eq 200) { return }
        } catch {}
        Start-Sleep -Milliseconds 100
    }
    throw "jenzo-testserver failed to start on port $($script:port)"
}

function Get-ReferenceSha256([string]$Url) {
    $refFile = Join-Path $tmpBase "ref.bin"
    Remove-Item -Force -ErrorAction SilentlyContinue $refFile
    if ($curlExe) {
        & $curlExe -sS -L -o $refFile $Url
        if ($LASTEXITCODE -ne 0) { throw "curl reference download failed for $Url" }
    } else {
        $r = Invoke-TimedProcess -FilePath $jenzoRelExe -ArgumentList @($Url, "-c", "8", "-o", $tmpBase, "--json")
        if ($r.ExitCode -ne 0) { throw "reference download failed" }
        $parsed = $r.StdOut | ConvertFrom-Json
        Move-Item -Force $parsed.path $refFile
    }
    $hash = (Get-FileHash -Algorithm SHA256 -Path $refFile).Hash.ToLowerInvariant()
    Remove-Item -Force -ErrorAction SilentlyContinue $refFile
    return $hash
}

$records = New-Object System.Collections.Generic.List[object]

function Run-Trial {
    param(
        [string]$ScenarioId,
        [string]$ScenarioLabel,
        [string]$ToolName,
        [int]$TrialNum,
        [string]$Url,
        [long]$SizeBytes,
        [string]$WantSha256
    )
    $runDir = Join-Path $tmpBase ("run-" + [Guid]::NewGuid().ToString("N").Substring(0, 8))
    New-Item -ItemType Directory -Force $runDir | Out-Null
    try {
        $res = switch ($ToolName) {
            "curl" {
                Invoke-TimedProcess -FilePath $curlExe -ArgumentList @("-sS", "-L", "-o", (Join-Path $runDir "out.bin"), $Url)
            }
            "aria2c-16" {
                Invoke-TimedProcess -FilePath $aria2Exe -ArgumentList @("-q", "-x16", "-s16", "-k1M", "--file-allocation=none", "--allow-overwrite=true", "-d", $runDir, "-o", "out.bin", $Url)
            }
            "aria2c-8" {
                Invoke-TimedProcess -FilePath $aria2Exe -ArgumentList @("-q", "-x8", "-s8", "-k1M", "--file-allocation=none", "--allow-overwrite=true", "-d", $runDir, "-o", "out.bin", $Url)
            }
            "jenzo-release-16" {
                Invoke-TimedProcess -FilePath $jenzoRelExe -ArgumentList @($Url, "-c", "16", "-o", $runDir, "--json")
            }
            "jenzo-release-8" {
                Invoke-TimedProcess -FilePath $jenzoRelExe -ArgumentList @($Url, "-c", "8", "-o", $runDir, "--json")
            }
            "jenzo-dist-16" {
                Invoke-TimedProcess -FilePath $jenzoDistExe -ArgumentList @($Url, "-c", "16", "-o", $runDir, "--json")
            }
            "jenzo-dist-8" {
                Invoke-TimedProcess -FilePath $jenzoDistExe -ArgumentList @($Url, "-c", "8", "-o", $runDir, "--json")
            }
            default { throw "Unknown tool $ToolName" }
        }
        $file = Get-ChildItem -Path $runDir -File | Where-Object { $_.Name -notlike "*.jenzopart" -and $_.Name -notlike "*.aria2" } | Select-Object -First 1
        $gotHash = if ($file) { (Get-FileHash -Algorithm SHA256 -Path $file.FullName).Hash.ToLowerInvariant() } else { "" }
        $verified = ($res.ExitCode -eq 0) -and ($gotHash -eq $WantSha256)
        $mibPerSec = if ($res.ElapsedSec -gt 0) { [Math]::Round(($SizeBytes / 1MB) / $res.ElapsedSec, 2) } else { 0.0 }
        $rec = [PSCustomObject]@{
            ScenarioId    = $ScenarioId
            ScenarioLabel = $ScenarioLabel
            Tool          = $ToolName
            Trial         = $TrialNum
            SizeBytes     = $SizeBytes
            ElapsedSec    = [Math]::Round($res.ElapsedSec, 4)
            ThroughputMiB = $mibPerSec
            PeakRamMiB    = $res.PeakRamMiB
            ExitCode      = $res.ExitCode
            Verified      = $verified
        }
        $records.Add($rec)
        $mark = if ($verified) { "OK" } else { "FAIL(rc=$($res.ExitCode))" }
        Write-Host ("  [{0}] {1,-16} trial {2}/{3}: {4,6:N2}s  {5,8:N2} MiB/s  RAM {6,5:N1} MiB  {7}" -f $ScenarioId, $ToolName, $TrialNum, $Trials, $rec.ElapsedSec, $rec.ThroughputMiB, $rec.PeakRamMiB, $mark)
    } finally {
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $runDir
    }
}

try {
    $szA = if ($Quick) { 256L * 1MB } else { 1024L * 1MB }
    $szB = if ($Quick) { 512L * 1MB } else { 2048L * 1MB }
    $szC = if ($Quick) { 128L * 1MB } else { 256L * 1MB }
    $szD = if ($Quick) { 128L * 1MB } else { 256L * 1MB }

    if ($Scenarios -contains "A") {
        $label = "A · $([int]($szA / 1MB)) MiB localhost (4 MiB/s per-conn throttle)"
        Write-Host "`n=== $label ==="
        Start-TestServer @("--throttle", "4M")
        $url = "http://127.0.0.1:$($script:port)/file/a.bin?size=$szA&seed=101"
        $want = Get-ReferenceSha256 "http://127.0.0.1:$($script:port)/file/a.bin?size=$szA&seed=101&throttle=0"
        $tools = @("jenzo-release-16")
        if ($CompareDist) { $tools += "jenzo-dist-16" }
        if ($aria2Exe) { $tools += "aria2c-16" }
        if ($curlExe -and -not $Quick) { $tools += "curl" }
        for ($t = 1; $t -le $Trials; $t++) {
            foreach ($tool in $tools) { Run-Trial "A" $label $tool $t $url $szA $want }
        }
    }

    if ($Scenarios -contains "B") {
        $label = "B · $([int]($szB / 1MB)) MiB unthrottled localhost (disk & engine efficiency)"
        Write-Host "`n=== $label ==="
        Start-TestServer @()
        $url = "http://127.0.0.1:$($script:port)/file/b.bin?size=$szB&seed=202"
        $want = Get-ReferenceSha256 $url
        $tools = @("jenzo-release-8")
        if ($CompareDist) { $tools += "jenzo-dist-8" }
        if ($curlExe) { $tools += "curl" }
        if ($aria2Exe) { $tools += "aria2c-8" }
        for ($t = 1; $t -le $Trials; $t++) {
            foreach ($tool in $tools) { Run-Trial "B" $label $tool $t $url $szB $want }
        }
    }

    if ($Scenarios -contains "C") {
        $label = "C · $([int]($szC / 1MB)) MiB localhost (server max 4 conns, HTTP 503)"
        Write-Host "`n=== $label ==="
        Start-TestServer @("--throttle", "4M", "--max-conn", "4", "--limit-mode", "503")
        $url = "http://127.0.0.1:$($script:port)/file/c.bin?size=$szC&seed=303"
        $want = Get-ReferenceSha256 "http://127.0.0.1:$($script:port)/file/c.bin?size=$szC&seed=303&throttle=0"
        $tools = @("jenzo-release-16")
        if ($CompareDist) { $tools += "jenzo-dist-16" }
        if ($aria2Exe) { $tools += "aria2c-16" }
        for ($t = 1; $t -le $Trials; $t++) {
            foreach ($tool in $tools) { Run-Trial "C" $label $tool $t $url $szC $want }
        }
    }

    if ($Scenarios -contains "D") {
        $label = "D · $([int]($szD / 1MB)) MiB unstable localhost (2% chunk drop probability)"
        Write-Host "`n=== $label ==="
        Start-TestServer @("--throttle", "4M", "--drop-prob", "0.02")
        $url = "http://127.0.0.1:$($script:port)/file/d.bin?size=$szD&seed=404"
        $want = Get-ReferenceSha256 "http://127.0.0.1:$($script:port)/file/d.bin?size=$szD&seed=404&throttle=0&drop_prob=0"
        $tools = @("jenzo-release-16")
        if ($CompareDist) { $tools += "jenzo-dist-16" }
        if ($aria2Exe) { $tools += "aria2c-16" }
        for ($t = 1; $t -le $Trials; $t++) {
            foreach ($tool in $tools) { Run-Trial "D" $label $tool $t $url $szD $want }
        }
    }

    if ($Internet) {
        $label = "E · Real internet (Debian netinst ISO)"
        Write-Host "`n=== $label ==="
        $url = "https://cdimage.debian.org/debian-cd/current/amd64/iso-cd/debian-13.7.0-amd64-netinst.iso"
        $want = Get-ReferenceSha256 $url
        $hdrs = Invoke-WebRequest -Method Head -Uri $url -UseBasicParsing
        $szE = [long]$hdrs.Headers["Content-Length"]
        $tools = @("jenzo-release-16")
        if ($curlExe) { $tools += "curl" }
        if ($aria2Exe) { $tools += "aria2c-16" }
        for ($t = 1; $t -le [Math]::Min($Trials, 3); $t++) {
            foreach ($tool in $tools) { Run-Trial "E" $label $tool $t $url $szE $want }
        }
    }
} finally {
    Stop-TestServer
    Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $tmpBase
}

# Aggregate statistical summary per (ScenarioId, Tool)
$cpu = (Get-CimInstance Win32_Processor | Select-Object -First 1)
$os = (Get-CimInstance Win32_OperatingSystem)
$envMeta = [PSCustomObject]@{
    TimestampUtc = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
    Os           = "$($os.Caption) ($($os.Version))"
    Cpu          = "$($cpu.Name.Trim()) ($($cpu.NumberOfLogicalProcessors) logical CPUs)"
    RamGiB       = [Math]::Round($os.TotalVisibleMemorySize / 1MB, 1)
    Trials       = $Trials
    QuickMode    = [bool]$Quick
    CompareDist  = [bool]$CompareDist
}

$summaryRows = New-Object System.Collections.Generic.List[object]
$groups = $records | Group-Object -Property ScenarioId, Tool
foreach ($g in $groups) {
    $items = @($g.Group)
    $okItems = @($items | Where-Object { $_.Verified })
    $speeds = @($okItems | ForEach-Object { [double]$_.ThroughputMiB } | Sort-Object)
    $times = @($okItems | ForEach-Object { [double]$_.ElapsedSec } | Sort-Object)
    $rams = @($okItems | ForEach-Object { [double]$_.PeakRamMiB } | Sort-Object)
    $meanSpeed = if ($speeds.Count -gt 0) { ($speeds | Measure-Object -Average).Average } else { 0.0 }
    $meanTime = if ($times.Count -gt 0) { ($times | Measure-Object -Average).Average } else { 0.0 }
    $p50Speed = Get-Percentile $speeds 50
    $p95Time = Get-Percentile $times 95
    $minSpeed = if ($speeds.Count -gt 0) { $speeds[0] } else { 0.0 }
    $maxSpeed = if ($speeds.Count -gt 0) { $speeds[$speeds.Count - 1] } else { 0.0 }
    $p95Ram = Get-Percentile $rams 95
    $summaryRows.Add([PSCustomObject]@{
        ScenarioId     = $items[0].ScenarioId
        ScenarioLabel  = $items[0].ScenarioLabel
        Tool           = $items[0].Tool
        TrialsPassed   = "$($okItems.Count)/$($items.Count)"
        MeanSec        = [Math]::Round($meanTime, 2)
        P95Sec         = [Math]::Round($p95Time, 2)
        MeanMiBps      = [Math]::Round($meanSpeed, 1)
        P50MiBps       = [Math]::Round($p50Speed, 1)
        MinMaxMiBps    = "$([Math]::Round($minSpeed, 1)) - $([Math]::Round($maxSpeed, 1))"
        PeakRamP95MiB  = [Math]::Round($p95Ram, 1)
    })
}

$csvPath = Join-Path $OutDir "results.csv"
$jsonPath = Join-Path $OutDir "results.json"
$mdPath = Join-Path $OutDir "summary.md"

$records | Export-Csv -NoTypeInformation -Encoding UTF8 -Path $csvPath
[PSCustomObject]@{
    Environment = $envMeta
    Summary     = $summaryRows
    Trials      = $records
} | ConvertTo-Json -Depth 5 | Set-Content -Encoding UTF8 -Path $jsonPath

$md = New-Object System.Text.StringBuilder
[void]$md.AppendLine("# Jenzo Download Manager — Benchmark Lab Results")
[void]$md.AppendLine("")
[void]$md.AppendLine("- **Timestamp (UTC):** $($envMeta.TimestampUtc)")
[void]$md.AppendLine("- **OS:** $($envMeta.Os)")
[void]$md.AppendLine("- **CPU:** $($envMeta.Cpu)")
[void]$md.AppendLine("- **RAM:** $($envMeta.RamGiB) GiB")
[void]$md.AppendLine("- **Trials per tool/scenario:** $Trials (SHA-256 verified on every run)")
[void]$md.AppendLine("")
[void]$md.AppendLine("| Scenario | Tool | Verified | Mean Time | p95 Time | p50 Speed | Mean Speed | Min–Max Speed | p95 Peak RAM |")
[void]$md.AppendLine("| :--- | :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |")
$bt = [char]96
foreach ($row in $summaryRows) {
    [void]$md.AppendLine("| $($row.ScenarioLabel) | $bt$($row.Tool)$bt | $($row.TrialsPassed) | $($row.MeanSec) s | $($row.P95Sec) s | **$($row.P50MiBps) MiB/s** | $($row.MeanMiBps) MiB/s | $($row.MinMaxMiBps) MiB/s | $($row.PeakRamP95MiB) MiB |")
}
$md.ToString() | Set-Content -Encoding UTF8 -Path $mdPath

Write-Host "`n=== Benchmark Lab Summary ($mdPath) ==="
Get-Content $mdPath
