[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$Root,

    [Parameter(Mandatory = $true)]
    [ValidateSet("x64", "arm64")]
    [string]$Architecture
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$resolvedRoot = (Resolve-Path -LiteralPath $Root -ErrorAction Stop).Path
if (-not (Test-Path -LiteralPath $resolvedRoot -PathType Container)) {
    throw "PE verification root is not a directory: $resolvedRoot"
}

$expectedMachine = if ($Architecture -eq "arm64") {
    [uint16]0xAA64
}
else {
    [uint16]0x8664
}

$binaries = @(
    Get-ChildItem -LiteralPath $resolvedRoot -Recurse -File |
        Where-Object { $_.Extension -in ".exe", ".dll" }
)
if ($binaries.Count -eq 0) {
    throw "No PE binaries were found below $resolvedRoot."
}

# Check the actual staged import tables, including plugins and delay loads.
# The installer validates the Agent before first launch, and the uninstaller
# can run from a directory containing only its own executable.
$vswhere = Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer\vswhere.exe"
$hostArch = if ($env:PROCESSOR_ARCHITECTURE -eq "ARM64") { "arm64" } else { "x64" }
$tools = & $vswhere -latest -products * -find "VC\Tools\MSVC\**\bin\Host$hostArch\$hostArch\dumpbin.exe"
$dumpbin = $tools | Select-Object -First 1
if ($LASTEXITCODE -ne 0 -or [string]::IsNullOrWhiteSpace($dumpbin)) {
    throw "Visual Studio dumpbin.exe is required to verify Windows dependencies."
}

foreach ($binary in $binaries) {
    $stream = [System.IO.File]::Open(
        $binary.FullName,
        [System.IO.FileMode]::Open,
        [System.IO.FileAccess]::Read,
        [System.IO.FileShare]::Read
    )
    $reader = [System.IO.BinaryReader]::new($stream)
    try {
        if ($reader.ReadUInt16() -ne 0x5A4D) {
            throw "Not a DOS/PE binary: $($binary.FullName)"
        }
        $stream.Position = 0x3C
        $peOffset = $reader.ReadUInt32()
        if ($peOffset -gt $stream.Length - 6) {
            throw "Invalid PE header offset in $($binary.FullName)."
        }
        $stream.Position = $peOffset
        if ($reader.ReadUInt32() -ne 0x00004550) {
            throw "Invalid PE signature in $($binary.FullName)."
        }
        $actualMachine = $reader.ReadUInt16()
        if ($actualMachine -ne $expectedMachine) {
            throw ("PE architecture mismatch for {0}: expected 0x{1:X4}, got 0x{2:X4}." -f `
                    $binary.FullName, $expectedMachine, $actualMachine)
        }
    }
    finally {
        $reader.Dispose()
        $stream.Dispose()
    }

    $imports = & $dumpbin /nologo /dependents $binary.FullName
    if ($LASTEXITCODE -ne 0) {
        throw "Could not read PE dependencies for $($binary.FullName)."
    }
    $externalCrt = $imports -match '^\s*(?:vcruntime|msvcp|msvcr|concrt|vcomp|vcamp|vccorlib)14\d\w*\.dll\s*$'
    if ($externalCrt) {
        throw "External Visual C++ runtime required by $($binary.Name): $($externalCrt -join ', ')"
    }
}

Write-Output "PE_ARCHITECTURE_OK=$Architecture/$($binaries.Count)"
Write-Output "PE_SELF_CONTAINED_CRT_OK=$($binaries.Count)"
