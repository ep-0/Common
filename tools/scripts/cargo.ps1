# Runs one cargo command the way this PC needs it, and prints only what matters.
#   tools\scripts\cargo.ps1 "test --workspace --no-fail-fast"
#   tools\scripts\cargo.ps1 "check --workspace --all-targets"
#   tools\scripts\cargo.ps1 "xtask check-dag"
#   tools\scripts\cargo.ps1 "test -p cb-pdf --test real_scan -- --ignored --nocapture" -Log real-scan
# It refuses while a game (cs2) runs, builds at low priority with few jobs (more run Windows out of memory), and keeps the
# whole output in target\logs\<Log>.log.
param([Parameter(Mandatory)][string]$What, [string]$Log = "cargo", [int]$Jobs = 5)
if (Get-Process cs2 -ErrorAction SilentlyContinue) { "A game is running: nothing was built."; exit 3 }
$root = Split-Path (Split-Path $PSScriptRoot); Set-Location $root
(Get-Process -Id $PID).PriorityClass = 'BelowNormal'
$file = "$root\target\logs\$Log.log"; New-Item -ItemType Directory -Force (Split-Path $file) | Out-Null
if ($What -match '^xtask (.+)$') { $What = "run -p xtask -- $($Matches[1])" }   # else xtask would get the options below
$command, $rest = $What -split " -- ", 2
if ($command -match '^(build|check|test|run|clippy|bench|doc)\b') { if ($command -notmatch " -j ") { $command += " -j $Jobs" }; $command += " --locked" }
$line = "cargo $command"; if ($rest) { $line = "$line -- $rest" }
Invoke-Expression $line *> $file; $code = $LASTEXITCODE; "exit $code   ($file)"
$text = Get-Content $file; $shown = 0
for ($i = 0; $i -lt $text.Count -and $shown -lt 24; $i++) {
  if ($text[$i] -match '^(error|warning)' -and $text[$i] -notmatch 'could not compile|build failed|generated|no-such-subcommand-xtask') {
    $shown++; $text[$i..([Math]::Min($i + 13, $text.Count - 1))] | Where-Object { $_ -notmatch '^\s*$' }; '---'
  }
}
$passed = 0; $failed = 0; $ignored = 0
foreach ($m in (Select-String -Path $file -Pattern "^test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored")) {
  $g = $m.Matches[0].Groups; $passed += [int]$g[1].Value; $failed += [int]$g[2].Value; $ignored += [int]$g[3].Value
}
if ($command -match '^run') { Get-Content $file -Tail 3 }
if ($command -match '^test') { "passed $passed, failed $failed, ignored $ignored" }
Select-String -Path $file -CaseSensitive -Pattern "^test .*FAILED|panicked at" | Select-Object -First 40 | ForEach-Object { $_.Line }
exit $code
