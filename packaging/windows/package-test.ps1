# Installs the package as a user would, starts it, puts it over itself, and uninstalls it, looking
# each time at what is there. Only for a machine that is thrown away: it writes into this account.
param([string]$Package = 'target/package', [string]$Log = 'target/logs/package.txt')
$ErrorActionPreference = 'Stop'
if (-not $env:GITHUB_ACTIONS) { throw 'only on the build machine' }
New-Item -ItemType Directory -Force (Split-Path $Log) | Out-Null
$setup = (Get-ChildItem "$Package/*-setup.exe").FullName
$data = "$env:USERPROFILE\local-llm"; $bin = "$data\bin"
$menu = "$([Environment]::GetFolderPath('Programs'))\LocalLM.lnk"
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$script:bad = 0
function Look($what, $ok) { $line = "$(if ($ok) { 'ok  ' } else { 'FAIL' }) $what"; if (-not $ok) { $script:bad++ }; $line | Tee-Object -Append $Log }
function Install($name) {
  $p = Start-Process -PassThru -Wait $setup -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/CURRENTUSER', "/LOG=$((Resolve-Path (Split-Path $Log)).Path)\$name.txt"
  Look "$name ends well ($($p.ExitCode))" ($p.ExitCode -eq 0)
}
function UserPath { (Get-ItemProperty HKCU:\Environment -ErrorAction SilentlyContinue).Path }
$pathBefore = UserPath
Remove-Item -ErrorAction SilentlyContinue $Log

Install 'install'
foreach ($f in 'locallm.exe', 'locallm-app.exe', 'Qt6Core.dll', 'QtWebEngineProcess.exe', 'files.txt', 'unins000.exe') { Look "$f is in bin" (Test-Path "$bin\$f") }
Look 'LocalLM is in the Start menu' (Test-Path $menu)
$v = (Get-Item "$bin\locallm-app.exe").VersionInfo
Look "the program says what it is: $($v.FileDescription) $($v.ProductVersion)" ($v.FileDescription -eq 'LocalLM')
$said = & cmd /d /c "`"$data\cmd\locallm.cmd`" --version"
Look "the command answers: $said" ("$said" -like 'locallm *')
Look 'terminals find it' ((UserPath) -like '*local-llm\cmd*')
Look 'nothing but bin and cmd is in the data folder' (-not (Get-ChildItem $data | Where-Object Name -NotIn 'bin', 'cmd'))

# started from the Start menu, nothing but Windows on the PATH
$env:QSG_RHI_PREFER_SOFTWARE_RENDERER = '1'
$path = $env:PATH; $env:PATH = "$env:SystemRoot\System32;$env:SystemRoot"
Start-Process $menu
$window = $null
for ($i = 0; $i -lt 60 -and -not $window; $i++) { Start-Sleep 1; $window = Get-Process locallm-app -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } }
$env:PATH = $path
Look "its window opens: $($window.MainWindowTitle)" ([bool]$window)
Start-Sleep 3
if ($window) {
  # started again while it's open: one window still, and it comes to the front over another program's
  Add-Type -Namespace Lp -Name Win -MemberDefinition '[DllImport("user32.dll")] public static extern System.IntPtr GetForegroundWindow();'
  $other = Start-Process -PassThru notepad
  Start-Sleep 3
  $before = [Lp.Win]::GetForegroundWindow()
  Start-Process $menu
  $front = $false
  for ($i = 0; $i -lt 20 -and -not $front; $i++) { Start-Sleep -Milliseconds 500; $front = [Lp.Win]::GetForegroundWindow() -eq $window.MainWindowHandle }
  Start-Sleep 2
  $n = @(Get-Process locallm-app -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 }).Count
  Look "started again, there is one window ($n)" ($n -eq 1)
  Look "and it is in front (before: $before, now: $([Lp.Win]::GetForegroundWindow()), LocalLM: $($window.MainWindowHandle))" ($front -and $before -ne $window.MainWindowHandle)
  Stop-Process -Id $other.Id -Force -ErrorAction SilentlyContinue
  $un = Start-Process -PassThru -Wait "$bin\unins000.exe" -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES'
  Look 'it is not uninstalled while it is open' (Test-Path "$bin\locallm-app.exe")
  [void]$window.CloseMainWindow()
  Look 'the window closes' ($window.WaitForExit(20000))
  Get-Process locallm-app -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$bin*" } | Stop-Process -Force
}

# something of the user's, and an old file of ours, before the upgrade
New-Item -ItemType Directory -Force "$data\chats", "$bin\qml" | Out-Null
Set-Content "$data\chats\mine.json" 'a chat'; Set-Content "$bin\qml\old.qml" 'old'
Install 'upgrade'
Look 'the version before left nothing' (-not (Test-Path "$bin\qml\old.qml"))
Look 'the chat is still there' ((Get-Content "$data\chats\mine.json") -eq 'a chat')
Look 'the PATH has it once' (([regex]::Matches((UserPath), 'local-llm\\cmd')).Count -eq 1)

& "$bin\locallm.exe" install-service 2>&1 | Out-Null
Look 'the daemon starts at login once asked for' ([bool](Get-ItemProperty $run -Name 'LocalLM daemon' -ErrorAction SilentlyContinue))
Start-Process -Wait "$bin\unins000.exe" -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES'
for ($i = 0; $i -lt 30 -and (Test-Path "$bin\unins000.exe"); $i++) { Start-Sleep 1 }
Look 'the programs are gone' (-not (Test-Path "$bin\locallm-app.exe") -and -not (Test-Path "$bin\Qt6Core.dll"))
Look "bin is empty or gone: $((Get-ChildItem $bin -ErrorAction SilentlyContinue).Name -join ', ')" (-not (Get-ChildItem $bin -ErrorAction SilentlyContinue))
Look 'the Start menu has it no more' (-not (Test-Path $menu))
Look 'nor the login' (-not (Get-ItemProperty $run -Name 'LocalLM daemon' -ErrorAction SilentlyContinue))
Look 'the PATH is as it was' ("$(UserPath)".TrimEnd(';') -eq "$pathBefore".TrimEnd(';'))
Look 'the chat is still there' ((Get-Content "$data\chats\mine.json") -eq 'a chat')

# from the zip: setup puts all of it into bin
Expand-Archive (Get-ChildItem "$Package/*.zip").FullName target/unzipped -Force
& target/unzipped/LocalLM/locallm.exe setup --model none --no-agent --yes 2>&1 | ForEach-Object { "$_" } | Tee-Object -Append $Log
Look 'setup from the zip installs the window with what it loads' ((Test-Path "$bin\Qt6Core.dll") -and (Test-Path "$bin\platforms\qwindows.dll") -and (Test-Path $menu))
exit $script:bad
