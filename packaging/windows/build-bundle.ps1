#Requires -Version 5.1
# Builds LLM Panel's Windows zip on Windows itself: llm-panel-windows-x64.zip (Windows 10/11 x64,
# NVIDIA RTX 50-series).
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File packaging\windows\build-bundle.ps1
#
# It is build-bundle.sh (which cross-builds the same zip from Linux with cargo-xwin) for a Windows
# PC. It builds llm-panel.exe and llm-panel-viewer.exe (the artifact viewer) with plain cargo
# (MSVC, a static C runtime, so no Visual C++ runtime is needed), with the SHA-256 of LLM Panel's
# build of jcode for Windows compiled in, and packs them with that build (made by
# packaging\jcode\build-windows.ps1, or build-windows.sh): LLM Panel installs only the jcode it was
# built with. The viewer uses the WebView2 runtime that comes with Windows 10/11; nothing of it is
# packed. The checks and the zip are build-bundle.sh's, and the comments say where Windows needs
# something else. Windows PowerShell 5.1, which comes with Windows 10 and 11, runs it (PowerShell 7
# does too); -ExecutionPolicy Bypass because Windows runs no unsigned script by default.
#
# Needs: rustup's MSVC toolchain and Visual Studio Build Tools with the "Desktop development with
# C++" workload, as for build-windows.ps1 (Microsoft's licence for the CRT and SDK is accepted in
# Visual Studio's installer, so there is no XWIN_ACCEPT_LICENSE here).
# $env:LLM_PANEL_BUNDLE_OUT picks the zip (default: target\windows-bundle\llm-panel-windows-x64.zip
# in the repo; never the Linux bundle). $env:JCODE_BUILD_DIR picks jcode's build folder (default
# %USERPROFILE%\local-llm\jcode\build-windows, as for build-windows.ps1). $env:LLM_PANEL_EXE packs
# an llm-panel.exe built already instead (it must have the same jcode sums compiled in; checked),
# and $env:LLM_PANEL_VIEWER_EXE an llm-panel-viewer.exe (both or neither).

Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'

function Die([string]$Message) {
    [Console]::Error.WriteLine($Message)
    exit 1
}

# A path made absolute against PowerShell's current folder (.NET's own calls use the process's,
# which PowerShell doesn't move)
function Resolve-FullPath([string]$Path) {
    $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Path)
}

# Runs a program and returns what it prints on stdout; the caller checks $LASTEXITCODE. Windows
# PowerShell 5.1 doesn't stop on a program's exit code, and with $ErrorActionPreference 'Stop' it
# can stop at the first line a program writes to stderr (cargo's progress), so that is relaxed
# while the program runs.
function Invoke-Native([scriptblock]$NativeCall) {
    $savedPreference = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    $global:LASTEXITCODE = 0
    try { & $NativeCall } finally { $ErrorActionPreference = $savedPreference }
}

# The same, and the script stops when the program fails (set -e in build-bundle.sh)
function Invoke-Checked([string]$What, [scriptblock]$NativeCall) {
    Invoke-Native $NativeCall
    if ($LASTEXITCODE -ne 0) { Die "$What failed (exit code $LASTEXITCODE)." }
}

# Runs $Body with these environment variables set ($null: unset), then puts the old values back.
# A script's $env: changes would stay in the PowerShell window that ran it (`env ...` in
# build-bundle.sh sets them for the one command).
function Use-Env([hashtable]$Vars, [scriptblock]$Body) {
    $savedVars = @{}
    foreach ($varName in @($Vars.Keys)) {
        $savedVars[$varName] = [Environment]::GetEnvironmentVariable($varName, 'Process')
        [Environment]::SetEnvironmentVariable($varName, $Vars[$varName], 'Process')
    }
    try { & $Body } finally {
        foreach ($varName in @($savedVars.Keys)) {
            [Environment]::SetEnvironmentVariable($varName, $savedVars[$varName], 'Process')
        }
    }
}

# Windows can hold a file it has just written open for a moment (an antivirus scan), so a delete
# or a rename that fails is tried again a few times.
function Invoke-Retry([scriptblock]$Action) {
    $attempt = 0
    while ($true) {
        $attempt++
        try { & $Action; return }
        catch {
            if ($attempt -ge 5) { throw }
            Start-Sleep -Seconds 2
        }
    }
}

# sha256sum's lower-case hex (Get-FileHash gives upper case)
function Get-Sha256([string]$Path) {
    (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

# The DLLs a 64-bit Windows program loads: its import table and its delay-load table.
# build-bundle.sh asks llvm-objdump, when that's installed; Windows has no such tool on its PATH
# (dumpbin only in a Developer Prompt), so this reads the program's PE headers itself, and the
# checks always run.
function Get-DllImports([string]$Path) {
    $bytes = [IO.File]::ReadAllBytes($Path)
    if ($bytes.Length -lt 64 -or $bytes[0] -ne 0x4D -or $bytes[1] -ne 0x5A) { Die "$Path isn't a Windows program." }
    $pe = [BitConverter]::ToInt32($bytes, 0x3C)
    if ($pe -lt 0 -or $pe + 24 -gt $bytes.Length -or [BitConverter]::ToUInt32($bytes, $pe) -ne 0x4550) { Die "$Path has no PE header." }
    $sectionCount = [BitConverter]::ToUInt16($bytes, $pe + 6)
    $optionalSize = [BitConverter]::ToUInt16($bytes, $pe + 20)
    $optional = $pe + 24
    if ([BitConverter]::ToUInt16($bytes, $optional) -ne 0x20B) { Die "$Path isn't a 64-bit Windows program." }
    $directoryCount = [BitConverter]::ToUInt32($bytes, $optional + 108)
    $sections = @(for ($i = 0; $i -lt $sectionCount; $i++) {
        $at = $optional + $optionalSize + 40 * $i
        @{
            Va = [long][BitConverter]::ToUInt32($bytes, $at + 12)
            Size = [long][Math]::Max([BitConverter]::ToUInt32($bytes, $at + 8), [BitConverter]::ToUInt32($bytes, $at + 16))
            Raw = [long][BitConverter]::ToUInt32($bytes, $at + 20)
        }
    })
    # an RVA's place in the file, or -1
    $toOffset = {
        param([long]$Rva)
        foreach ($section in $sections) {
            if ($Rva -ge $section.Va -and $Rva -lt $section.Va + $section.Size) { return $Rva - $section.Va + $section.Raw }
        }
        -1
    }
    $names = New-Object 'System.Collections.Generic.List[string]'
    # (data directory, descriptor size, where the DLL name's RVA is in a descriptor): imports
    # (directory 1, 20 bytes, at 12) and delay-load imports (directory 13, 32 bytes, at 4)
    foreach ($table in @(@(1, 20, 12), @(13, 32, 4))) {
        if ($table[0] -ge $directoryCount) { continue }
        $tableRva = [long][BitConverter]::ToUInt32($bytes, $optional + 112 + 8 * $table[0])
        if ($tableRva -eq 0) { continue }
        $at = & $toOffset $tableRva
        if ($at -lt 0) { Die "Bad import table in $Path." }
        while ($true) {
            $nameRva = [long][BitConverter]::ToUInt32($bytes, [int]($at + $table[2]))
            if ($nameRva -eq 0) { break }
            $nameAt = & $toOffset $nameRva
            if ($nameAt -lt 0) { Die "Bad import name in $Path." }
            $end = $nameAt
            while ($end -lt $bytes.Length -and $bytes[$end] -ne 0) { $end++ }
            $names.Add([Text.Encoding]::ASCII.GetString($bytes, [int]$nameAt, [int]($end - $nameAt)))
            $at += $table[1]
        }
    }
    $names
}

# Visual Studio's C++ tools and a Windows SDK, where rustc and cc look for them (no Developer
# Prompt needed)
function Assert-MsvcTools {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    $found = @()
    if (Test-Path -LiteralPath $vswhere) {
        $found = @(Invoke-Native { & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath })
    }
    if ($found.Count -eq 0 -or -not $found[0]) { Die 'No Visual Studio C++ tools: install Visual Studio Build Tools with the "Desktop development with C++" workload.' }
    if (-not (Get-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Microsoft SDKs\Windows\v10.0' -Name InstallationFolder -ErrorAction SilentlyContinue)) {
        Die 'No Windows SDK: add one in the Visual Studio Installer (it comes with "Desktop development with C++").'
    }
}

# One file into the zip, deflated, with its own time (as bsdtar keeps it)
function Add-ZipFile($Zip, [string]$EntryName, [string]$Path) {
    $entry = $Zip.CreateEntry($EntryName, [IO.Compression.CompressionLevel]::Optimal)
    $entry.LastWriteTime = [DateTimeOffset][IO.File]::GetLastWriteTime($Path)
    $to = $entry.Open()
    try {
        $from = [IO.File]::OpenRead($Path)
        try { $from.CopyTo($to) } finally { $from.Dispose() }
    } finally { $to.Dispose() }
}

# Bytes into the zip as one file, deflated
function Add-ZipBytes($Zip, [string]$EntryName, [byte[]]$Bytes) {
    $entry = $Zip.CreateEntry($EntryName, [IO.Compression.CompressionLevel]::Optimal)
    $to = $entry.Open()
    try { $to.Write($Bytes, 0, $Bytes.Length) } finally { $to.Dispose() }
}

$Repo = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\..'))
$userHome = if ($env:HOME) { $env:HOME } else { $env:USERPROFILE }
$jcodeOut = Join-Path (Resolve-FullPath $(if ($env:JCODE_BUILD_DIR) { $env:JCODE_BUILD_DIR } else { Join-Path $userHome 'local-llm\jcode\build-windows' })) 'out'
$zipOut = if ($env:LLM_PANEL_BUNDLE_OUT) { Resolve-FullPath $env:LLM_PANEL_BUNDLE_OUT } else { Join-Path $Repo 'target\windows-bundle\llm-panel-windows-x64.zip' }
$Target = 'x86_64-pc-windows-msvc'
$Name = 'llm-panel-windows-x64'

# LLM Panel's build of jcode: whole, and matching the sums in its BUILD-INFO
foreach ($file in 'jcode.exe', 'jcode-harness-api-bridge.exe', 'BUILD-INFO', 'LICENSE') {
    $jcodeFile = Join-Path $jcodeOut $file
    if (-not (Test-Path -LiteralPath $jcodeFile -PathType Leaf)) { Die "No ${jcodeFile}: build jcode for Windows first (packaging\jcode\build-windows.ps1)." }
}
$buildInfo = Join-Path $jcodeOut 'BUILD-INFO'
# the two sum lines, as sha256sum writes them; lines end in LF, so one that ends in CR doesn't
# count, as with build-bundle.sh's grep
$sums = @([IO.File]::ReadAllText($buildInfo) -split "`n" | Where-Object { $_ -cmatch '^[0-9a-f]{64}  (jcode\.exe|jcode-harness-api-bridge\.exe)$' })
$sumOf = @{}
foreach ($line in $sums) { $sumOf[$line.Substring(66)] = $line.Substring(0, 64) }
if ($sums.Count -ne 2 -or $sumOf.Count -ne 2) { Die "$buildInfo doesn't list the sums of both jcode files." }
foreach ($file in @($sumOf.Keys)) {
    if ((Get-Sha256 (Join-Path $jcodeOut $file)) -cne $sumOf[$file]) { Die "jcode in $jcodeOut doesn't match its BUILD-INFO." }
}
# in the order the panel reads them: the program, then the bridge
$pinned = '{0},{1}' -f $sumOf['jcode.exe'], $sumOf['jcode-harness-api-bridge.exe']

if ($env:LLM_PANEL_EXE -or $env:LLM_PANEL_VIEWER_EXE) {
    if (-not ($env:LLM_PANEL_EXE -and $env:LLM_PANEL_VIEWER_EXE)) { Die 'Set both LLM_PANEL_EXE and LLM_PANEL_VIEWER_EXE, or neither.' }
    $exe = Resolve-FullPath $env:LLM_PANEL_EXE
    $viewer = Resolve-FullPath $env:LLM_PANEL_VIEWER_EXE
} else {
    foreach ($tool in 'cargo', 'rustup') {
        if (-not (Get-Command $tool -CommandType Application -ErrorAction SilentlyContinue)) { Die "$tool isn't installed (https://rustup.rs)." }
    }
    if (@(Invoke-Native { rustup target list --installed }) -notcontains $Target) { Die "rustup target add $Target" }
    Assert-MsvcTools
    Write-Host "Building llm-panel.exe and llm-panel-viewer.exe for $Target..."
    $buildEnv = @{
        # the repo's own target folder, where the exes are looked for below, whatever a
        # CARGO_TARGET_DIR or build.target-dir elsewhere says
        CARGO_TARGET_DIR = (Join-Path $Repo 'target')
        # LNK4099: Microsoft's CRT objects come without their debug info; nothing is missing
        CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = '-C target-feature=+crt-static -C link-arg=/ignore:4099'
        LLM_PANEL_JCODE_SHA256 = $pinned
        # aws-lc-sys (ureq's TLS) assembles with NASM, which Visual Studio doesn't have: this lets
        # it use the assembled objects it ships (a NASM on the PATH is still used), as
        # build-windows.sh and build-windows.ps1 do for jcode
        AWS_LC_SYS_PREBUILT_NASM = $(if ($env:AWS_LC_SYS_PREBUILT_NASM) { $env:AWS_LC_SYS_PREBUILT_NASM } else { '1' })
    }
    # (build-bundle.sh's XWIN_ARCH is cargo-xwin's; plain cargo has nothing like it to set)
    Use-Env $buildEnv {
        Push-Location -LiteralPath $Repo
        try {
            # build-bundle.sh's CARGO_BUILD_RUSTC_WRAPPER="" (no rustc wrapper from any cargo
            # config) goes on cargo's command line: PowerShell can't give a program an empty
            # variable (setting one to "" deletes it)
            Invoke-Checked 'cargo build' { cargo build --config "build.rustc-wrapper=''" --release --target $Target -p llm-panel -p llm-panel-viewer }
        } finally { Pop-Location }
    }
    $exe = Join-Path $Repo "target\$Target\release\llm-panel.exe"
    $viewer = Join-Path $Repo "target\$Target\release\llm-panel-viewer.exe"
}
if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) { Die "No $exe." }
if (-not (Test-Path -LiteralPath $viewer -PathType Leaf)) { Die "No $viewer." }
# the sums are in the program as text, so its bytes hold them (grep -aF in build-bundle.sh)
if ([Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($exe)).IndexOf($pinned, [StringComparison]::Ordinal) -lt 0) {
    Die "$exe wasn't built with this jcode's sums (LLM_PANEL_JCODE_SHA256=$pinned)."
}
foreach ($program in $exe, $viewer) {
    # no Visual C++ runtime import (vcruntime140.dll, msvcp140.dll, the UCRT's api-ms-win-crt-*)
    if (@(Get-DllImports $program | Where-Object { $_ -match '^(vcruntime|msvcp|api-ms-win-crt|ucrtbase)' }).Count -gt 0) {
        Die "$program needs the Visual C++ runtime: build it with -C target-feature=+crt-static."
    }
}
# WebView2's loader is linked in (webview2-com-sys): no WebView2Loader.dll to ship
if (@(Get-DllImports $viewer | Where-Object { $_ -match '^WebView2Loader' }).Count -gt 0) {
    Die "$viewer needs WebView2Loader.dll; it should be linked in statically."
}

# The zip, as build-bundle.sh's bsdtar makes it: the folder llm-panel-windows-x64\ with the two
# programs, README.txt and jcode\, deflated, in the same order. Each file goes in under a name with
# forward slashes, as zip wants (Windows PowerShell 5.1's Compress-Archive writes backslashes,
# which unzip tools elsewhere take for part of a file's name), so nothing is staged first; and
# Windows files have no Unix modes for the zip to carry (install -m 755/644 in build-bundle.sh).
Add-Type -AssemblyName System.IO.Compression
# Notepad-friendly line ends: CRLF, whatever line ends the checkout has
$readme = [IO.File]::ReadAllText((Join-Path $Repo 'packaging\windows\README.txt'))
$readmeBytes = [Text.UTF8Encoding]::new($false).GetBytes((($readme -replace "`r`n", "`n") -replace "`n", "`r`n"))
New-Item -ItemType Directory -Force -Path (Split-Path -Parent $zipOut) | Out-Null
$part = "$zipOut.part"
Invoke-Retry { if (Test-Path -LiteralPath $part) { Remove-Item -LiteralPath $part -Force } }
$stream = [IO.File]::Open($part, [IO.FileMode]::CreateNew)
try {
    $zip = [IO.Compression.ZipArchive]::new($stream, [IO.Compression.ZipArchiveMode]::Create)
    try {
        $null = $zip.CreateEntry("$Name/")
        $null = $zip.CreateEntry("$Name/jcode/")
        Add-ZipFile $zip "$Name/llm-panel.exe" $exe
        Add-ZipFile $zip "$Name/llm-panel-viewer.exe" $viewer
        Add-ZipBytes $zip "$Name/README.txt" $readmeBytes
        foreach ($file in 'jcode.exe', 'jcode-harness-api-bridge.exe', 'BUILD-INFO', 'LICENSE') {
            Add-ZipFile $zip "$Name/jcode/$file" (Join-Path $jcodeOut $file)
        }
    } finally { $zip.Dispose() }
} finally { $stream.Dispose() }
Invoke-Retry { Move-Item -LiteralPath $part -Destination $zipOut -Force }
Write-Host ('{0}  {1:N1} MB' -f $zipOut, ((Get-Item -LiteralPath $zipOut).Length / 1MB))
exit 0
