# Fetches the study references from GitHub into references/ (git-ignored).
# Sparse, shallow clones: only the folders worth reading, not whole repos.
# Read these for ideas. Never copy GPL code (Quake III) into the game.
Set-Location (Split-Path $PSScriptRoot -Parent)
New-Item -ItemType Directory -Force references | Out-Null

$refs = @(
    @{ Name = 'bevy';    Url = 'https://github.com/bevyengine/bevy';            Paths = @('crates/bevy_ecs') },
    @{ Name = 'godot';   Url = 'https://github.com/godotengine/godot';          Paths = @('servers', 'core/templates') },
    @{ Name = 'quake3';  Url = 'https://github.com/id-Software/Quake-III-Arena'; Paths = @('code/qcommon', 'code/server', 'code/client') },
    @{ Name = 'rapier';  Url = 'https://github.com/dimforge/rapier';            Paths = @('src/geometry', 'src/dynamics') },
    @{ Name = 'egui';    Url = 'https://github.com/emilk/egui';                 Paths = @('examples') }
)

foreach ($r in $refs) {
    $dir = Join-Path references $r.Name
    if (Test-Path $dir) { Write-Host "skip $($r.Name) (already there)"; continue }
    Write-Host "fetching $($r.Name)" -ForegroundColor Cyan
    git clone --depth 1 --filter=blob:none --sparse $r.Url $dir
    if ($LASTEXITCODE -ne 0) { Write-Host "failed: $($r.Name)" -ForegroundColor Red; continue }
    git -C $dir sparse-checkout set @($r.Paths)
}
Write-Host 'done. see docs\REFERENCES.md for what to read in each.' -ForegroundColor Green
