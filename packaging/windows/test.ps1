# Runs these packages' tests on a home of their own, all of them even when one fails, and says at the
# end which did. (HOME is where LocalLM keeps its data: never the account's own folder.)
param([Parameter(Mandatory)][string[]]$Packages, [Parameter(Mandatory)][string]$Log)
$ErrorActionPreference = 'Stop'
$base = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { $env:TEMP }
$scratch = Join-Path $base "locallm-test-$PID"
New-Item -ItemType Directory -Force -Path "$scratch\home", "$scratch\run", (Split-Path $Log) | Out-Null
# (cargo and rustup find their folders through the profile unless they're told)
if (-not $env:CARGO_HOME) { $env:CARGO_HOME = "$env:USERPROFILE\.cargo" }
if (-not $env:RUSTUP_HOME) { $env:RUSTUP_HOME = "$env:USERPROFILE\.rustup" }
$env:HOME = "$scratch\home"
$env:XDG_RUNTIME_DIR = "$scratch\run"
$names = $Packages | ForEach-Object { '-p'; $_ }
$ErrorActionPreference = 'Continue'
cargo test --release --locked --no-fail-fast @names 2>&1 | ForEach-Object { "$_" } | Tee-Object $Log
$code = $LASTEXITCODE
''
'== failed =='
Select-String -Path $Log -Pattern '^test .* FAILED$', '^test result: ', 'process didn.t exit successfully' | ForEach-Object { $_.Line }
exit $code
