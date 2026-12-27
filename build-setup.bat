@echo off
setlocal
cd /d "%~dp0"

echo [1/4] Building MVT Music Station v3.10.13 (release)...
cargo build --release
if errorlevel 1 (
    echo ERROR: Gagal build aplikasi utama.
    pause
    exit /b 1
)

echo [2/4] Packing payload.zip...
if exist "installer\stage" rmdir /s /q "installer\stage"
mkdir "installer\stage"
copy /y "target\release\mvt-music-station.exe" "installer\stage\mvt-music-station.exe" >nul
xcopy /e /i /q /y "assets" "installer\stage\assets" >nul
if exist "bin" xcopy /e /i /q /y "bin" "installer\stage\bin" >nul

if exist "installer\payload.zip" del /f /q "installer\payload.zip"
powershell -NoProfile -Command "Compress-Archive -Path 'installer\stage\*' -DestinationPath 'installer\payload.zip' -CompressionLevel Optimal"
if errorlevel 1 (
    echo ERROR: Gagal membuat installer\payload.zip.
    pause
    exit /b 1
)
rmdir /s /q "installer\stage"

echo [3/4] Building GPUI Setup Installer v3.10.13 (mvt-setup)...
cargo build --release --manifest-path "installer\Cargo.toml"
if errorlevel 1 (
    echo ERROR: Gagal build installer GPUI.
    pause
    exit /b 1
)

echo [4/4] Finishing...
copy /y "installer\target\release\mvt-setup.exe" "MVT-Music-Station-3.10.13-Setup.exe" >nul
echo.
echo SELESAI! File installer siap di:
echo   %cd%\MVT-Music-Station-3.10.13-Setup.exe
pause
