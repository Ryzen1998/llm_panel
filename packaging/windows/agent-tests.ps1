# The coding agent on Windows: LocalLM's own setup gets dsh and its Node.js (from npm's registry and
# nodejs.org, as a user's computer would), then tests/dsh_engine.rs runs against that dsh with scripted
# models on this computer. There's no network jail here as on Linux: dsh's own requests to anywhere but
# this computer go to a dead proxy.
param([string]$Locallm = 'target/release/locallm.exe', [string]$Out = 'target/dsh-engine-test', [string]$Log = 'target/logs/agent.txt', [string[]]$Only = @())
$ErrorActionPreference = 'Stop'
if (-not $env:GITHUB_ACTIONS) { throw 'only on the build machine: it changes the hosts file' }
$repo = (Resolve-Path "$PSScriptRoot/../..").Path
New-Item -ItemType Directory -Force -Path $Out, (Split-Path $Log) | Out-Null
$Out = (Resolve-Path $Out).Path
$fresh = "$Out\home"
New-Item -ItemType Directory -Force -Path $fresh, "$Out\run" | Out-Null

# (a user's folder is theirs alone; one made on the build machine's D: may be written by everyone, and
# LocalLM rightly takes no Always-allow rules from there)
icacls $Out /inheritance:r /grant "${env:USERNAME}:(OI)(CI)F" "*S-1-5-18:(OI)(CI)F" "*S-1-5-32-544:(OI)(CI)F" | Out-Null

# 1. setup, on a computer without a Node.js that will do (nothing but Windows is on the PATH)
$path = $env:PATH
$kept = @{ HOME = $env:HOME; USERPROFILE = $env:USERPROFILE }
$env:HOME = $fresh; $env:USERPROFILE = $fresh; $env:XDG_RUNTIME_DIR = "$Out\run"
$env:PATH = "$env:SystemRoot\System32;$env:SystemRoot;$env:SystemRoot\System32\WindowsPowerShell\v1.0"
$ErrorActionPreference = 'Continue'
# (LocalLM as it comes: two programs side by side. The window isn't built here, so a copy stands in for it)
$me = "$Out\unpacked"
New-Item -ItemType Directory -Force -Path $me | Out-Null
Copy-Item $Locallm "$me\locallm.exe"; Copy-Item $Locallm "$me\locallm-app.exe"
& "$me\locallm.exe" setup --model none --yes 2>&1 | ForEach-Object { "$_" } | Tee-Object "$(Split-Path $Log)/agent-setup.txt"
"setup ended with $LASTEXITCODE"
$env:PATH = $path; $env:HOME = $kept.HOME; $env:USERPROFILE = $kept.USERPROFILE
$dsh = "$fresh\local-llm\dsh\node_modules\@deepseek-ai\dsh\lib\bin.js"
if (-not (Test-Path $dsh)) { "the agent isn't there"; exit 1 }
& "$fresh\local-llm\node\node.exe" $dsh --version

# 2. the test program, built as the account
$exe = cargo test --release --locked -p locallm --test dsh_engine --no-run --message-format=json 2>"$Out\build.err" |
  ForEach-Object { $_ | ConvertFrom-Json } | Where-Object { $_.reason -eq 'compiler-artifact' -and $_.target.name -eq 'dsh_engine' -and $_.executable } | ForEach-Object executable
if (-not $exe) { "the tests weren't built"; Get-Content "$Out\build.err" -Tail 20; exit 1 }

# 3. the scripted models and the tests
# (made-up names: one of the public internet, one of a home network. Nothing is asked at either address.)
Add-Content "$env:SystemRoot\System32\drivers\etc\hosts" "`r`n93.184.0.1 public.garden.example`r`n10.66.0.1 router.example`r`n"
$env:FAKE_HOME = $fresh
$python = (Get-Command python).Source
$fakes = @(@('fake_llm', 18080, 'llm'), @('fake_vendors', 18081, 'vendors'), @('fake_search', 18082, 'search')) | ForEach-Object {
  Start-Process -PassThru -WindowStyle Hidden $python -ArgumentList '-I', "`"$repo\tests\dsh\$($_[0]).py`"", $_[1], "`"$Out\$($_[2]).jsonl`"" -RedirectStandardOutput "$Out\$($_[0]).out" -RedirectStandardError "$Out\$($_[0]).err"
}
try {
  Start-Sleep 2
  $env:HOME = $fresh; $env:USERPROFILE = $fresh
  $env:LLM_PANEL_DSH_ENGINE_TEST = '1'
  $env:LLM_PANEL_DSH_PROGRAM = $dsh
  $env:LLM_PANEL_DSH_TEST_PROXY = 'http://127.0.0.1:9'
  $env:LLM_PANEL_DSH_LLM_LOG = "$Out\llm.jsonl"
  $env:LLM_PANEL_DSH_VENDOR_LOG = "$Out\vendors.jsonl"
  $env:LLM_PANEL_DSH_SEARCH_LOG = "$Out\search.jsonl"
  $env:LLM_PANEL_STOP_ROUNDS = '2'
  Push-Location $repo
  & $exe --test-threads=1 --nocapture @Only 2>&1 | ForEach-Object { "$_" } | Tee-Object $Log
  $code = $LASTEXITCODE
  Pop-Location
} finally {
  $env:HOME = $kept.HOME; $env:USERPROFILE = $kept.USERPROFILE
  $fakes | ForEach-Object { Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue }
}
''
'== failed =='
Select-String -Path $Log -Pattern '^test .* FAILED$', '\.\.\. FAILED', '^test result: ' | ForEach-Object { $_.Line }
exit $code
