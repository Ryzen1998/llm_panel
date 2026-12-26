# The installer and the zip, from deploy.ps1's folder. Needs Inno Setup 6. Neither is signed.
param([string]$From = 'target/LocalLM', [string]$To = 'target/package')
$ErrorActionPreference = 'Stop'
$version = (Select-String -Path cli/Cargo.toml -Pattern '^version = "([^"]+)"').Matches[0].Groups[1].Value
New-Item -ItemType Directory -Force -Path $To | Out-Null
$From = (Resolve-Path $From).Path; $To = (Resolve-Path $To).Path
$iscc = Get-ChildItem "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe" -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $iscc) { throw 'Inno Setup 6 was not found (jrsoftware.org)' }
& $iscc /Qp "/DVersion=$version" "/DFrom=$From" "/DTo=$To" packaging/windows/locallm.iss
if ($LASTEXITCODE -ne 0) { throw "Inno Setup: $LASTEXITCODE" }
$zip = "$To\LocalLM-$version-windows-x64.zip"
Remove-Item -Force -ErrorAction SilentlyContinue $zip
Compress-Archive -Path $From -DestinationPath $zip
Get-ChildItem $To | ForEach-Object { '{0}  {1:N0} MB  {2}' -f $_.Name, ($_.Length / 1MB), (Get-FileHash $_).Hash.ToLower() }
