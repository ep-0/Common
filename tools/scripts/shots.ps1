# Pictures of the sample app (made-up data, no model, no window on screen), for looking at a change.
#   cargo build -p cb-ui-screens --example prototype
#   tools\scripts\shots.ps1 -Look light -Text 1.3 -Screens "essay","book+"      ("+" shows a screen in use)
# The other variables it understands (CB_BAR, CB_SIZE, CB_DO ...) are listed in docs\PROJECT.md. Pictures: target\shots.
param([string]$Look = "dark", [string]$Text = "1.0", [string[]]$Screens = @("essay", "book", "dialogue", "settings"))
$root = Split-Path (Split-Path $PSScriptRoot)
$exe = "$root\target\debug\examples\prototype.exe"; $out = "$root\target\shots"
if (-not (Test-Path $exe)) { "Missing: $exe (build it first, see the top of this file)"; exit 1 }
New-Item -ItemType Directory -Force $out | Out-Null
try {
$env:CB_LOOK = $Look; $env:CB_TEXT = $Text
foreach ($s in $Screens) {
  $f = "$out\$($s.Replace('+', '-used'))-$Look-$Text.png"; if (Test-Path $f) { Remove-Item $f }
  $env:CB_SCREEN = $s; $env:CB_SHOT = $f
  $p = Start-Process -FilePath $exe -PassThru -WindowStyle Hidden
  if (-not $p.WaitForExit(20000)) { Stop-Process -Id $p.Id -Force -Confirm:$false; "  $s did not end by itself: closed by its id" }
  "$f $(Test-Path $f)"
}
} finally { foreach ($v in 'CB_LOOK', 'CB_TEXT', 'CB_SCREEN', 'CB_SHOT') { Remove-Item "Env:$v" -ErrorAction SilentlyContinue } }
