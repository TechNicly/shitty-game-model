# One-time setup for shitty game model. From the repo folder:
#   powershell -ExecutionPolicy Bypass -File scripts\setup.ps1
# Add -WithGemini to also install Node.js and the Gemini CLI for the plan's prompts.
# Add -WithModel to also download the local language model (about 1.07 GB).
param([switch]$WithGemini, [switch]$WithModel, [switch]$SkipInstall)

Set-Location (Split-Path $PSScriptRoot -Parent)

function Test-Tool([string]$Name) { [bool](Get-Command $Name -ErrorAction SilentlyContinue) }
function Update-SessionPath {
    $env:Path = "$env:USERPROFILE\.cargo\bin;" +
        [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' +
        [Environment]::GetEnvironmentVariable('Path', 'User')
}
function Install-Package([string]$Id, [string]$Extra = '') {
    Write-Host "installing $Id" -ForegroundColor Cyan
    $wingetArgs = @('install', '--id', $Id, '-e', '--accept-source-agreements', '--accept-package-agreements')
    if ($Extra) { $wingetArgs += @('--override', $Extra) }
    winget @wingetArgs
}

if (-not $SkipInstall) {
    $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
    $hasCpp = (Test-Path $vswhere) -and
        (& $vswhere -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath)
    if (-not $hasCpp) {
        Install-Package 'Microsoft.VisualStudio.2022.BuildTools' '--add Microsoft.VisualStudio.Workload.VCTools --includeRecommended --passive --wait'
    }
    if (-not (Test-Tool git))   { Install-Package 'Git.Git' }
    if (-not (Test-Tool cargo)) { Install-Package 'Rustlang.Rustup' }
    if ($WithGemini -and -not (Test-Tool npm)) { Install-Package 'OpenJS.NodeJS.LTS' }
    Update-SessionPath
    if ($WithGemini -and -not (Test-Tool gemini)) { npm install -g @google/gemini-cli }
}
Update-SessionPath

# Windows linkers fail on paths over 260 characters. Warn early if the repo sits too deep.
if ((Get-Location).Path.Length -gt 120) {
    Write-Host 'warning: this folder path is long; builds may fail with LNK1104.' -ForegroundColor Yellow
    Write-Host '         move the repo somewhere short like C:\dev\shitty-game-model, or set CARGO_TARGET_DIR.' -ForegroundColor Yellow
}

Write-Host '==> building and testing (first build takes a few minutes)' -ForegroundColor Cyan
cargo test --workspace
if ($LASTEXITCODE -ne 0) { Write-Host 'build or tests failed, see above' -ForegroundColor Red; exit 1 }

if ($WithModel) { powershell -NoProfile -ExecutionPolicy Bypass -File scripts\get-model.ps1 }

if (-not (Test-Path .git)) { git init -b main | Out-Null }
git config core.hooksPath scripts/hooks

Write-Host ''
Write-Host 'ready. next:' -ForegroundColor Green
Write-Host '  cargo run -p gm_app          # play the starter'
Write-Host '  .\scripts\check.ps1          # run every check'
Write-Host '  .\scripts\get-model.ps1     # optional: the local language model (about 1 GB)'
Write-Host '  see docs\NEXT.md for the first Gemini prompts'
