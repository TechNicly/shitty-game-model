# Blocks commits that change protected files, unless a human marks the commit as reviewed.
if ($env:GM_HUMAN_COMMIT -eq '1') { exit 0 }
cargo run -q -p lockcheck
if ($LASTEXITCODE -ne 0) {
    Write-Host ''
    Write-Host 'Protected files changed. If you reviewed the change, lock it as a human commit:' -ForegroundColor Red
    Write-Host '  $env:GM_HUMAN_COMMIT=1; cargo run -p lockcheck -- --update; git commit -am "lock"; Remove-Item Env:GM_HUMAN_COMMIT'
    exit 1
}
exit 0
