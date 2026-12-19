# Downloads the local language model into models\ (git-ignored). Run once.
# The game works without it (the keyword model reads descriptions instead).
#
#   default : Qwen2.5 1.5B Instruct, Q4_K_M  (about 1,066 MB + 7 MB tokenizer)
#   -Small  : Qwen2.5 0.5B Instruct, Q4_K_M  (about 469 MB + 7 MB tokenizer; faster, misreads more)
#
# Source: the official Qwen repositories on huggingface.co. License: Apache-2.0.
param([switch]$Small)

Set-Location (Split-Path $PSScriptRoot -Parent)
New-Item -ItemType Directory -Force models | Out-Null
$ProgressPreference = 'SilentlyContinue'

if ($Small) {
    $size = '0.5B'; $file = 'qwen2.5-0.5b-instruct-q4_k_m.gguf'
} else {
    $size = '1.5B'; $file = 'qwen2.5-1.5b-instruct-q4_k_m.gguf'
}
$downloads = @(
    @{ Url = "https://huggingface.co/Qwen/Qwen2.5-$size-Instruct-GGUF/resolve/main/$file"; Out = "models\$file" },
    @{ Url = "https://huggingface.co/Qwen/Qwen2.5-$size-Instruct/resolve/main/tokenizer.json"; Out = 'models\tokenizer.json' }
)

# Only one model at a time: the engine uses the first .gguf it finds.
Get-ChildItem models -Filter *.gguf | Where-Object Name -ne $file | ForEach-Object {
    Write-Host "note: $($_.Name) is also in models\; remove it if you want $file to be used" -ForegroundColor Yellow
}

foreach ($d in $downloads) {
    if (Test-Path $d.Out) { Write-Host "already have $($d.Out)"; continue }
    Write-Host "downloading $($d.Out) ..." -ForegroundColor Cyan
    Invoke-WebRequest -Uri $d.Url -OutFile "$($d.Out).part" -UseBasicParsing
    if ($?) { Move-Item "$($d.Out).part" $d.Out -Force } else { Write-Host "failed: $($d.Url)" -ForegroundColor Red; exit 1 }
}
Get-ChildItem models | ForEach-Object { "{0,-40} {1,8:N1} MB" -f $_.Name, ($_.Length / 1MB) }
Write-Host 'done. start the game and the world panel will say "read by: local model".' -ForegroundColor Green
