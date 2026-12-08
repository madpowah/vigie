Set-Location $PSScriptRoot
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Host "Cargo introuvable. Installe Rust : winget install --id Rustlang.Rustup" -ForegroundColor Yellow
    exit 1
}
cargo run --release
