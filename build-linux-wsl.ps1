# Build MVT Music Station v3.10.4 untuk Linux langsung dari Windows via WSL2
# Output: MVT-Music-Station-3.10.4-x86_64.AppImage (atau AppDir + install.sh jika appimagetool belum ada)
$ErrorActionPreference = "Stop"

$projectWin = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $projectWin

# Cek apakah WSL tersedia
if (-not (Get-Command wsl -ErrorAction SilentlyContinue)) {
    Write-Host "ERROR: WSL2 belum terpasang. Jalankan dulu di PowerShell (Admin):" -ForegroundColor Red
    Write-Host "  wsl --install" -ForegroundColor Yellow
    exit 1
}

# Konversi path Windows (D:\MVT Music Station Rust) ke path WSL (/mnt/d/MVT Music Station Rust)
$wslPath = (wsl wslpath -a "$projectWin").Trim()
if ([string]::IsNullOrWhiteSpace($wslPath)) {
    Write-Host "ERROR: Gagal mengonversi path proyek ke WSL." -ForegroundColor Red
    exit 1
}

Write-Host "[1/2] Menyiapkan build Linux di WSL: $wslPath" -ForegroundColor Cyan
wsl bash -lc "cd '$wslPath' && sed -i 's/\r$//' build-linux.sh linux/mvt-music-station.desktop linux/PKGBUILD && chmod +x build-linux.sh && ./build-linux.sh"

Write-Host "[2/2] Selesai! Cek hasil build di: $projectWin" -ForegroundColor Green
