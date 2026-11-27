<#
.SYNOPSIS
  Reproducible speed, memory (Peak RSS), and CPU benchmark runner for Jenzo Download Manager (JDM).
.DESCRIPTION
  Wraps scripts/bench-lab/run-bench.ps1 to execute deterministic multi-trial benchmarks
  against jenzo-testserver (localhost A-D) and optional public mirrors (E), comparing
  jenzo-engine against curl and aria2c with bit-for-bit SHA-256 verification.
.EXAMPLE
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts/benchmark.ps1 -Trials 5 -Quick -CompareDist
#>
[CmdletBinding()]
param(
    [int]$Trials = 5,
    [switch]$Quick,
    [switch]$CompareDist,
    [switch]$Internet,
    [string]$Aria2c = ""
)

$ErrorActionPreference = "Stop"
$labScript = Join-Path $PSScriptRoot "bench-lab\run-bench.ps1"
if (-not (Test-Path $labScript)) {
    throw "Benchmark lab script not found at $labScript"
}

$forward = @{
    Trials = $Trials
}
if ($Quick) { $forward["Quick"] = $true }
if ($CompareDist) { $forward["CompareDist"] = $true }
if ($Internet) { $forward["Internet"] = $true }
if ($Aria2c) { $forward["Aria2c"] = $Aria2c }

& $labScript @forward
