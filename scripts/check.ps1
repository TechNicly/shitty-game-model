# Runs every check. Use after each Gemini prompt:  .\scripts\check.ps1
Set-Location (Split-Path $PSScriptRoot -Parent)

function Invoke-Step([string]$Name, [scriptblock]$Command) {
    Write-Host "==> $Name" -ForegroundColor Cyan
    & $Command
    if ($LASTEXITCODE -ne 0) {
        Write-Host "FAILED: $Name" -ForegroundColor Red
        exit 1
    }
}

Invoke-Step 'format'    { cargo fmt --all -- --check }
Invoke-Step 'clippy'    { cargo clippy --workspace --all-targets -- -D warnings }
Invoke-Step 'tests'     { cargo test --workspace }
Invoke-Step 'lockcheck' { cargo run -q -p lockcheck }
Write-Host 'all checks passed' -ForegroundColor Green
