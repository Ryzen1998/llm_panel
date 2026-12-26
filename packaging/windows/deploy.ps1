# Puts the two programs and everything they load into one folder: Qt's libraries, plugins and QML
# modules, WebEngine's process and resources, and the C++ runtime. That folder is what is installed.
param([Parameter(Mandatory)][string]$Out, [string]$From = 'target/release')
$ErrorActionPreference = 'Stop'
if (Test-Path $Out) { Remove-Item -Recurse -Force $Out }
New-Item -ItemType Directory -Force -Path $Out | Out-Null
Copy-Item "$From/locallm.exe", "$From/locallm-app.exe" $Out
Copy-Item LICENSE $Out
windeployqt --release --qmldir qt/qml --no-translations --no-opengl-sw --no-compiler-runtime "$Out/locallm-app.exe"
if ($LASTEXITCODE -ne 0) { throw "windeployqt: $LASTEXITCODE" }
# the C++ runtime beside the programs, as Microsoft allows: nobody has to install it, or be an administrator
$vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -property installationPath
$crt = Get-ChildItem "$vs\VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT" -Directory | Where-Object FullName -NotMatch 'onecore|debug' | Sort-Object FullName | Select-Object -Last 1
if (-not $crt) { throw 'the C++ runtime was not found' }
Copy-Item "$crt\*.dll" $Out
foreach ($f in 'Qt6Core.dll', 'Qt6WebEngineCore.dll', 'QtWebEngineProcess.exe', 'platforms/qwindows.dll', 'vcruntime140.dll', 'msvcp140.dll') {
    if (-not (Test-Path "$Out/$f")) { throw "missing in the folder: $f" }
}
# what setup copies when LocalLM is started from this folder (setup.rs, install_programs)
$root = (Resolve-Path $Out).Path
$files = Get-ChildItem -Recurse -File $root | ForEach-Object { $_.FullName.Substring($root.Length + 1).Replace('\', '/') }
[IO.File]::WriteAllLines("$root\files.txt", [string[]]$files)
'{0:N0} MB in {1} files' -f ((Get-ChildItem -Recurse -File $Out | Measure-Object Length -Sum).Sum / 1MB), (Get-ChildItem -Recurse -File $Out).Count
