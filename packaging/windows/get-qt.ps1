# Qt 6.12.1 for MSVC with WebEngine, from Qt's own package index into the folder -To: only the
# archives LocalLM needs, each with its SHA-256 written here (Qt publishes them beside the archives).
# (aqtinstall 3.3.0 doesn't know the layout Qt's index has since 6.11.)
param([Parameter(Mandatory)][string]$To)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$index = 'https://download.qt.io/online/qtsdkrepository/windows_x86'
$qt = 'desktop/qt6_6121/qt6_6121_msvc2022_64/qt.qt6.6121'
$built = 'Windows-Windows_11_24H2-MSVC2022-Windows-Windows_11_24H2-X86_64.7z'
$at = '6.12.1-0-202611180427'
$archives = @(
    @("$qt.win64_msvc2022_64/${at}qtbase-$built", '7e96dac9569f350c4e328be9f4a53ed18175ebfeec3e997cdd16832582ceb71e'),
    @("$qt.win64_msvc2022_64/${at}qtsvg-$built", 'a45551f4e5876ad1b2cd8d969967f78f5040f3c31cf9991892a3da130b8ee739'),
    @("$qt.win64_msvc2022_64/${at}qtdeclarative-$built", '00e0c3b59893fdb19379a50d695a795ba0264c5038c99b6f291f5b42752ebbe1'),
    @("$qt.win64_msvc2022_64/${at}qttools-$built", '38870d9905d612d6801d2b2e0d2a1e48dc84a641f0674ee7106df3a80f820215'),
    @("$qt.win64_msvc2022_64/${at}qttranslations-$built", '716a4c98a0a9db9f1ef043be44eac7a711e165f19e7b882625ba311617298a3e'),
    @("$qt.addons.qtpositioning.win64_msvc2022_64/${at}qtpositioning-$built", 'eb35554aded37863f12d15e382f591cefaee5e6d56fa6e377b9b90b9c87997fe'),
    @("$qt.addons.qtshadertools.win64_msvc2022_64/${at}qtshadertools-$built", '3786e83a79860aa5974384466d6245e4a14651b0f2bf8ceeef95f48f92e8df27'),
    @("$qt.addons.qtwebchannel.win64_msvc2022_64/${at}qtwebchannel-$built", '9c6f579a830adce714e60d888b93619cc1cc0ab5294b88dc9d5d4aa63c126355'),
    @("extensions/qtwebengine/6121/61401/msvc2022_64/extensions.qtwebengine.6121.61401.win64_msvc2022_64/6.12.1-0-202612090532qtwebengine-$built", '5bcfacaff28fad4475b15fbd03f34ec232ef94c140cb1517f99ffb6563dbcdd7')
)
if (Test-Path "$To/bin/qmake.exe") { Write-Host "Qt is in $To already"; exit 0 }
New-Item -ItemType Directory -Force $To | Out-Null
$file = Join-Path ([IO.Path]::GetTempPath()) "locallm-qt-$PID.7z"
foreach ($a in $archives) {
    $name = Split-Path -Leaf $a[0]
    foreach ($try in 1..4) {
        try { Invoke-WebRequest "$index/$($a[0])" -OutFile $file; break }
        catch { if ($try -eq 4) { throw }; Write-Host "${name}: $_; once more"; Start-Sleep (5 * $try) }
    }
    $sum = (Get-FileHash -Algorithm SHA256 $file).Hash.ToLower()
    if ($sum -ne $a[1]) { throw "$name isn't the file it should be (SHA-256 $sum)" }
    & 7z x -y "-o$To" $file | Out-Null
    if ($LASTEXITCODE) { throw "$name can't be unpacked" }
    Remove-Item $file
    Write-Host "$name"
}
# (Qt's index unpacks each archive into the version's folder, so bin is at the top; if one ever holds
# more folders around it, they are taken off, or shown)
if (-not (Test-Path "$To/bin/qmake.exe")) {
    $found = Get-ChildItem -Recurse -Filter qmake.exe $To | Select-Object -First 1
    if (-not $found) {
        Get-ChildItem -Recurse -Depth 3 -Directory $To | Select-Object -First 80 -ExpandProperty FullName | Write-Host
        throw "no qmake.exe in $To"
    }
    $inner = Split-Path (Split-Path $found.FullName)
    Write-Host "Qt was unpacked into $inner"
    Get-ChildItem $inner | Move-Item -Destination $To
}
# the programs find their folders from where they are
Set-Content -Encoding ascii "$To/bin/qt.conf" "[Paths]`nPrefix=.."
& "$To/bin/qmake.exe" -query QT_VERSION
exit $LASTEXITCODE
