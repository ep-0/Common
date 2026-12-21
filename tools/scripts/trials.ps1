# The trials on two real books (the #[ignore] tests that need a file). The books are not in git: put any EPUB of Plato's
# Dialogues (Standard Ebooks) and the Internet Archive scan of Taylor's "Aristotle on his predecessors" (1907) in
# testdata\real-books under the names below. Logs: target\logs\real-*.log.
$root = Split-Path (Split-Path $PSScriptRoot)
$books = "$root\testdata\real-books"
$env:CB_REAL_EPUB = "$books\plato-dialogues.epub"
$env:CB_REAL_SCAN = "$books\taylor-metaphysics-1907.pdf"
$env:CB_REAL_OUT = "$root\target\real-out"   # the picture-only copy one trial makes and another reads
$env:CB_REAL_PAGES = "0,12,40,120,200"
foreach ($b in $env:CB_REAL_EPUB, $env:CB_REAL_SCAN) { if (-not (Test-Path $b)) { "Missing: $b"; exit 1 } }
New-Item -ItemType Directory -Force $env:CB_REAL_OUT | Out-Null
$rest = "-- --ignored --nocapture --test-threads=1"; $bad = 0
foreach ($t in @(@("cb-epub", "real_book"), @("cb-pdf", "real_scan"), @("cb-ocr", "real_scan"), @("cb-ui-screens", "real_scan"), @("cb-ui-screens", "real_epub"))) {
  "== $($t[0]) $($t[1])"; & "$PSScriptRoot\cargo.ps1" "test -p $($t[0]) --test $($t[1]) $rest" -Log "real-$($t[0])-$($t[1])"
  if ($LASTEXITCODE -eq 3) { "Stopped: this trial and the ones after it were not run."; exit 3 }
  if ($LASTEXITCODE -ne 0) { $bad++ }
}
if ($bad) { "$bad of 5 trials failed"; exit 1 } else { "all 5 trials passed" }
