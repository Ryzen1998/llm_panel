#Requires -Version 5.1
# Builds the jcode LLM Panel runs on Windows, on Windows itself: the same pinned release and the
# same two patches as build.sh, built for x86_64-pc-windows-msvc with plain cargo.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File packaging\jcode\build-windows.ps1
#
# It is build-windows.sh (which builds the same thing from Linux with cargo-xwin) for a Windows PC:
# the same steps, outputs and BUILD-INFO, and the comments say where Windows needs something else.
# Windows PowerShell 5.1, which comes with Windows 10 and 11, runs it (PowerShell 7 does too);
# -ExecutionPolicy Bypass because Windows runs no unsigned script by default.
#
# On Windows jcode has no `api-bridge` subcommand, so LLM Panel runs two programs: `jcode.exe serve`
# and `jcode-harness-api-bridge.exe` (the same bridge code, as the standalone binary jcode's source
# has). Both are built here, with a static C runtime (no Visual C++ runtime DLL needed).
#
# Everything goes under $env:JCODE_BUILD_DIR (default %USERPROFILE%\local-llm\jcode\build-windows,
# or under %HOME% when HOME is set, as for LLM Panel's own data folder): src\ (the jcode checkout),
# target\ (cargo's build) and out\ (jcode.exe, jcode-harness-api-bridge.exe, LICENSE and
# BUILD-INFO). If $env:JCODE_SRC_MIRROR names a local jcode checkout that has the tag, it's cloned
# from there instead of GitHub.
#
# Needs: Windows 10/11 x64 with rustup's MSVC toolchain (x86_64-pc-windows-msvc, rustup's default
# there), Visual Studio Build Tools with the "Desktop development with C++" workload (the MSVC
# compiler and linker and a Windows SDK; cargo finds them, no Developer Prompt needed) and Git.
# Microsoft's licence for the CRT and SDK is accepted in Visual Studio's installer, so there is no
# XWIN_ACCEPT_LICENSE here. Nothing else: no NASM, CMake or Perl (see AWS_LC_SYS_PREBUILT_NASM).

Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'

$Tag = 'v1.11.5'
$Commit = '617440f0fad88ca114d84fb81981fe5171eea2b7'
$RepoUrl = 'https://github.com/1jehuang/jcode.git'
$Target = 'x86_64-pc-windows-msvc'

$patches = @((Join-Path $PSScriptRoot 'disable-project-mcp.patch'), (Join-Path $PSScriptRoot 'optional-future-work.patch'))

function Say([string]$Message) { Write-Host "==> $Message" }
function Die([string]$Message) {
    [Console]::Error.WriteLine("build-windows.ps1: $Message")
    exit 1
}

# A path made absolute against PowerShell's current folder (.NET's own calls use the process's,
# which PowerShell doesn't move)
function Resolve-FullPath([string]$Path) {
    $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Path)
}

# Runs a program and returns what it prints on stdout; the caller checks $LASTEXITCODE. Windows
# PowerShell 5.1 doesn't stop on a program's exit code, and with $ErrorActionPreference 'Stop' it
# can stop at the first line a program writes to stderr (cargo's progress, git's notes), so that
# is relaxed while the program runs.
function Invoke-Native([scriptblock]$NativeCall) {
    $savedPreference = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    $global:LASTEXITCODE = 0
    try { & $NativeCall } finally { $ErrorActionPreference = $savedPreference }
}

# The same, and the script stops when the program fails (set -e in build-windows.sh)
function Invoke-Checked([string]$What, [scriptblock]$NativeCall) {
    Invoke-Native $NativeCall
    if ($LASTEXITCODE -ne 0) { Die "$What failed (exit code $LASTEXITCODE)" }
}

# Runs $Body with these environment variables set ($null: unset), then puts the old values back.
# A script's $env: changes would stay in the PowerShell window that ran it (bash's `export` ends
# with its script).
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

# Windows can hold a program it has just written open for a moment (an antivirus scan), and
# Windows PowerShell 5.1's Remove-Item -Recurse can trip over a folder Windows is still emptying,
# so a delete or a rename that fails is tried again a few times.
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

# Text as UTF-8 without a byte-order mark, line ends as given. Windows PowerShell 5.1's
# Set-Content and Out-File write the ANSI code page or UTF-16 with CRLF, and its "UTF8" adds a BOM,
# which jcode's JSON reader refuses; BUILD-INFO stays byte for byte like build-windows.sh's.
function Write-TextFile([string]$Path, [string]$Text) {
    [IO.File]::WriteAllText($Path, $Text, [Text.UTF8Encoding]::new($false))
}

# The DLLs a 64-bit Windows program loads: its import table and its delay-load table.
# build-windows.sh asks llvm-objdump, when that's installed; Windows has no such tool on its PATH
# (dumpbin only in a Developer Prompt), so this reads the program's PE headers itself, and the
# check always runs.
function Get-DllImports([string]$Path) {
    $bytes = [IO.File]::ReadAllBytes($Path)
    if ($bytes.Length -lt 64 -or $bytes[0] -ne 0x4D -or $bytes[1] -ne 0x5A) { Die "$Path isn't a Windows program" }
    $pe = [BitConverter]::ToInt32($bytes, 0x3C)
    if ($pe -lt 0 -or $pe + 24 -gt $bytes.Length -or [BitConverter]::ToUInt32($bytes, $pe) -ne 0x4550) { Die "$Path has no PE header" }
    $sectionCount = [BitConverter]::ToUInt16($bytes, $pe + 6)
    $optionalSize = [BitConverter]::ToUInt16($bytes, $pe + 20)
    $optional = $pe + 24
    if ([BitConverter]::ToUInt16($bytes, $optional) -ne 0x20B) { Die "$Path isn't a 64-bit Windows program" }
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
        if ($at -lt 0) { Die "bad import table in $Path" }
        while ($true) {
            $nameRva = [long][BitConverter]::ToUInt32($bytes, [int]($at + $table[2]))
            if ($nameRva -eq 0) { break }
            $nameAt = & $toOffset $nameRva
            if ($nameAt -lt 0) { Die "bad import name in $Path" }
            $end = $nameAt
            while ($end -lt $bytes.Length -and $bytes[$end] -ne 0) { $end++ }
            $names.Add([Text.Encoding]::ASCII.GetString($bytes, [int]$nameAt, [int]($end - $nameAt)))
            $at += $table[1]
        }
    }
    $names
}

# Visual Studio's C++ tools and a Windows SDK, where rustc and cc look for them; returns the MSVC
# version for BUILD-INFO (a Developer Prompt's, which they use then, or the installed default)
function Get-MsvcVersion {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    $found = @()
    if (Test-Path -LiteralPath $vswhere) {
        $found = @(Invoke-Native { & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath })
    }
    if ($found.Count -eq 0 -or -not $found[0]) { Die 'no Visual Studio C++ tools: install Visual Studio Build Tools with the "Desktop development with C++" workload' }
    if (-not (Get-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Microsoft SDKs\Windows\v10.0' -Name InstallationFolder -ErrorAction SilentlyContinue)) {
        Die 'no Windows SDK: add one in the Visual Studio Installer (it comes with "Desktop development with C++")'
    }
    if ($env:VCToolsVersion) { return $env:VCToolsVersion }
    $defaultVersion = Join-Path $found[0] 'VC\Auxiliary\Build\Microsoft.VCToolsVersion.default.txt'
    if (Test-Path -LiteralPath $defaultVersion) {
        $line = Get-Content -LiteralPath $defaultVersion -TotalCount 1
        if ($line) { return $line.Trim() }
    }
    'unknown'
}

# jcode's `mcp list --json` in the probe's project folder, with or without the switch
function Invoke-McpList([switch]$DisableProjectMcp) {
    $vars = $probeEnv.Clone()
    $vars['JCODE_DISABLE_PROJECT_MCP'] = $(if ($DisableProjectMcp) { '1' } else { $null })
    Push-Location -LiteralPath (Join-Path $probe 'project')
    try { $printed = @(Use-Env $vars { Invoke-Native { & $jcodeExe --no-update mcp list --json } }) }
    finally { Pop-Location }
    if ($LASTEXITCODE -ne 0) { Die "jcode.exe mcp list failed (exit code $LASTEXITCODE)" }
    $printed -join "`n"
}

$userHome = if ($env:HOME) { $env:HOME } else { $env:USERPROFILE }
$build = Resolve-FullPath $(if ($env:JCODE_BUILD_DIR) { $env:JCODE_BUILD_DIR } else { Join-Path $userHome 'local-llm\jcode\build-windows' })
$src = Join-Path $build 'src'
$out = Join-Path $build 'out'

foreach ($tool in 'git', 'cargo', 'rustup') {
    if (-not (Get-Command $tool -CommandType Application -ErrorAction SilentlyContinue)) {
        Die "$tool isn't installed (Git: https://git-scm.com; cargo and rustup: https://rustup.rs)"
    }
}
if (@(Invoke-Native { rustup target list --installed }) -notcontains $Target) { Die "rustup target add $Target" }
$msvc = Get-MsvcVersion

# 1. The pinned source, clean, then the patches (as build.sh does).
New-Item -ItemType Directory -Force -Path $build | Out-Null
if (-not (Test-Path -LiteralPath (Join-Path $src '.git') -PathType Container)) {
    $from = if ($env:JCODE_SRC_MIRROR) { $env:JCODE_SRC_MIRROR } else { $RepoUrl }
    Say "Cloning jcode $Tag from $from"
    # LF line ends, as on Linux, whatever Git's core.autocrlf says (Git for Windows' installer turns
    # it on): jcode's .gitattributes (`* text=auto`) would give its text files CRLF here, and what
    # the build embeds from them would differ from the Linux-built jcode's. Long paths too, for a
    # deep build folder.
    Invoke-Checked 'git clone' { git clone --quiet --no-hardlinks --config core.autocrlf=false --config core.eol=lf --config core.longpaths=true --branch $Tag $from $src }
}
# (a checkout made some other way gets the same settings, and its files written again with them)
$crlfSetting = @(Invoke-Native { git -C $src config --get core.autocrlf }) -join ''
$eolSetting = @(Invoke-Native { git -C $src config --get core.eol }) -join ''
if ($crlfSetting -ne 'false' -or $eolSetting -ne 'lf') {
    Invoke-Checked 'git config' { git -C $src config core.autocrlf false }
    Invoke-Checked 'git config' { git -C $src config core.eol lf }
    Invoke-Checked 'git config' { git -C $src config core.longpaths true }
    Remove-Item -LiteralPath (Join-Path $src '.git\index') -Force -ErrorAction SilentlyContinue
}
# (git cat-file -e in build-windows.sh; rev-parse --quiet needs no stderr redirect, see Invoke-Native)
$null = Invoke-Native { git -C $src rev-parse --verify --quiet "${Commit}^{commit}" }
if ($LASTEXITCODE -ne 0) {
    Say "Fetching jcode $Tag"
    Invoke-Checked 'git fetch' { git -C $src fetch --quiet --depth 1 origin tag $Tag }
}
$tagCommit = @(Invoke-Native { git -C $src rev-parse "${Tag}^{commit}" }) -join ''
if ($LASTEXITCODE -ne 0 -or $tagCommit -ne $Commit) { Die "tag $Tag isn't commit $Commit" }
Invoke-Checked 'git checkout' { git -C $src checkout --quiet --force --detach $Commit }
Invoke-Checked 'git clean' { git -C $src clean -fdxq }
foreach ($patch in $patches) {
    $patchName = Split-Path -Leaf $patch
    # stored with LF (.gitattributes keeps it so on Windows); with CRLF its sum in BUILD-INFO
    # would be another
    # (Git doesn't rewrite a file it checked out before .gitattributes came, hence the advice)
    if ([IO.File]::ReadAllText($patch).Contains("`r")) { Die "$patchName has CRLF line ends: delete it, then run git checkout -- packaging/jcode to get it back with LF" }
    Say "Applying $patchName"
    Invoke-Checked "git apply $patchName" { git -C $src apply $patch }
}

# 2. Build: default features, as jcode's own Windows release (.github/workflows/release.yml).
$cores = [Environment]::ProcessorCount
$jobs = [int][Math]::Floor(($cores + 1) / 2)
if ($jobs -gt 12) { $jobs = 12 }
$rustc = @(Invoke-Native { rustc --version }) -join ' '
$buildEnv = @{
    CARGO_TARGET_DIR = (Join-Path $build 'target')
    CARGO_BUILD_JOBS = $(if ($env:CARGO_BUILD_JOBS) { $env:CARGO_BUILD_JOBS } else { "$jobs" })
    # A static C runtime: the programs need no Visual C++ runtime DLL (a missing DLL would stop the
    # approval gate's caller from starting anything, and jcode reads a start failure as "allow").
    CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = $(if ($env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS) { $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS } else { '-C target-feature=+crt-static' })
    # aws-lc-sys: its prebuilt assembly objects, since NASM isn't needed for them (Visual Studio
    # has no NASM; one on the PATH is still used)
    AWS_LC_SYS_PREBUILT_NASM = $(if ($env:AWS_LC_SYS_PREBUILT_NASM) { $env:AWS_LC_SYS_PREBUILT_NASM } else { '1' })
    JCODE_RELEASE_BUILD = '1'
}
# (build-windows.sh's XWIN_ARCH is cargo-xwin's; plain cargo has nothing like it to set)
Use-Env $buildEnv {
    Say "Building with $rustc, $env:CARGO_BUILD_JOBS jobs, for $Target"
    Push-Location -LiteralPath $src
    try {
        # jcode's .cargo\config.toml sets a POSIX-shell rustc wrapper; build-windows.sh and jcode's
        # Windows CI clear it with CARGO_BUILD_RUSTC_WRAPPER="". PowerShell can't give a program an
        # empty variable (setting one to "" deletes it), so the same empty setting goes on cargo's
        # command line.
        Invoke-Checked 'cargo build -p jcode' { cargo build --config "build.rustc-wrapper=''" --locked --release --target $Target -p jcode --bin jcode }
        Invoke-Checked 'cargo build -p jcode-harness-api-server' { cargo build --config "build.rustc-wrapper=''" --locked --release --target $Target -p jcode-harness-api-server --bin jcode-harness-api-bridge }
    } finally { Pop-Location }
}

# 3. Lay it out: the two programs and jcode's licence (MIT), which travels with every copy.
$stage = Join-Path $build 'out.new'
Invoke-Retry { if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force } }
New-Item -ItemType Directory -Path $stage | Out-Null
$built = Join-Path $build "target\$Target\release"
foreach ($exe in 'jcode.exe', 'jcode-harness-api-bridge.exe') {
    Copy-Item -LiteralPath (Join-Path $built $exe) -Destination (Join-Path $stage $exe)
}
# (install -m 644 in build-windows.sh: Windows files have no mode bits to set)
Copy-Item -LiteralPath (Join-Path $src 'LICENSE') -Destination (Join-Path $stage 'LICENSE')
foreach ($exe in 'jcode.exe', 'jcode-harness-api-bridge.exe') {
    # no Visual C++ runtime import (vcruntime140.dll, msvcp140.dll, the UCRT's api-ms-win-crt-*)
    $crt = @(Get-DllImports (Join-Path $stage $exe) | Where-Object { $_ -match '^(vcruntime|msvcp|api-ms-win-crt|ucrtbase)' })
    if ($crt.Count -gt 0) { Die "$exe needs the Visual C++ runtime ($($crt -join ', '))" }
}

# 4. Checks, on Windows itself where build-windows.sh uses Wine: the version, and the switch works.
# `mcp list` only reads the config: no session, no server started, no network. Both get a scratch
# JCODE_HOME and runtime folder, so a build never touches the jcode data of whoever runs it (under
# Wine they ran in the build's own prefix). Their stderr isn't hidden: there's no Wine noise here.
$probe = Join-Path ([IO.Path]::GetTempPath()) ('jcode-probe-' + [Guid]::NewGuid().ToString('N'))
$jcodeExe = Join-Path $stage 'jcode.exe'
$probeEnv = @{
    JCODE_HOME = (Join-Path $probe 'home')
    JCODE_RUNTIME_DIR = (Join-Path $probe 'run')
    JCODE_NO_TELEMETRY = '1'
    DO_NOT_TRACK = '1'
    JCODE_NO_AUTO_UPDATE = '1'
    JCODE_DISABLE_CLAUDE_MCP = '1'
    JCODE_DISABLE_PROJECT_MCP = $null
}
New-Item -ItemType Directory -Path (Join-Path $probe 'home'), (Join-Path $probe 'project') | Out-Null
try {
    $version = @(Use-Env $probeEnv { Invoke-Native { & $jcodeExe --no-update --no-selfdev --version } }) -join "`n"
    if ($LASTEXITCODE -ne 0) { Die "jcode.exe --version failed (exit code $LASTEXITCODE)" }
    if (-not $version.Contains($Tag.Substring(1))) { Die "unexpected version: $version" }
    Write-TextFile (Join-Path $probe 'home\mcp.json') ('{"mcpServers":{"passed-in":{"command":"cmd.exe"}}}' + "`n")
    Write-TextFile (Join-Path $probe 'project\.mcp.json') ('{"mcpServers":{"from-project":{"command":"cmd.exe"}}}' + "`n")
    $without = Invoke-McpList
    $with = Invoke-McpList -DisableProjectMcp
    if (-not $without.Contains('"from-project"')) { Die "check: without the switch, jcode didn't list the project's server" }
    if (-not $with.Contains('"passed-in"')) { Die 'check: with the switch, the server in JCODE_HOME/mcp.json is missing' }
    if ($with.Contains('"from-project"')) { Die "check: JCODE_DISABLE_PROJECT_MCP didn't hide the project's server" }
    Say "Checked on Windows: $version; JCODE_DISABLE_PROJECT_MCP hides project servers"
} finally {
    # (best effort, as build-windows.sh's trap: a scratch folder left behind doesn't fail the build)
    try { Invoke-Retry { if (Test-Path -LiteralPath $probe) { Remove-Item -LiteralPath $probe -Recurse -Force } } }
    catch { Write-Warning "couldn't remove ${probe}: $_" }
}

$builtAt = [DateTime]::UtcNow.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'", [Globalization.CultureInfo]::InvariantCulture)
$info = New-Object 'System.Collections.Generic.List[string]'
$info.Add("jcode $Tag ($Commit) for Windows x64 with:")
foreach ($patch in $patches) {
    $info.Add("  $(Split-Path -Leaf $patch) sha256 $(Get-Sha256 $patch)")
}
$info.Add("reports: $version")
$info.Add('features: default; JCODE_RELEASE_BUILD=1; static CRT')
# (build-windows.sh names cargo-xwin's version here; this names the MSVC tools that built it)
$info.Add("toolchain: $rustc, MSVC $msvc")
$info.Add("built: $builtAt")
foreach ($exe in 'jcode.exe', 'jcode-harness-api-bridge.exe') {
    $info.Add("$(Get-Sha256 (Join-Path $stage $exe))  $exe")
}
Write-TextFile (Join-Path $stage 'BUILD-INFO') (($info -join "`n") + "`n")
Invoke-Retry { if (Test-Path -LiteralPath $out) { Remove-Item -LiteralPath $out -Recurse -Force } }
Invoke-Retry { Move-Item -LiteralPath $stage -Destination $out }
Say "Done: $out"
Write-Host ([IO.File]::ReadAllText((Join-Path $out 'BUILD-INFO')))
exit 0
