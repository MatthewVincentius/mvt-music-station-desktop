Cara bikin file MVT-Music-Station-3.0.0-Setup.exe (Native Rust + GPUI, ala Discord):

1. Ekstrak seluruh isi zip ini ke dalam folder:
   D:\MVT Music Station Rust\
   (sehingga folder "installer" dan file "build-setup.bat" sejajar dengan Cargo.toml)

2. Jalankan "build-setup.bat" (double-click atau lewat Command Prompt).
   Script otomatis:
   - Build mvt-music-station.exe (release)
   - Bungkus exe + folder assets\ + bin\ menjadi installer\payload.zip
   - Compile installer native GPUI (installer\Cargo.toml)
   - Menghasilkan: MVT-Music-Station-3.0.0-Setup.exe

3. Saat MVT-Music-Station-3.0.0-Setup.exe dijalankan:
   - Muncul splash installer gelap ala Discord (tanpa wizard Next-Next dan tanpa UAC Admin)
   - Mengekstrak ke %LOCALAPPDATA%\MVTMusicStation\app-3.0.0\
   - Membuat shortcut Desktop & Start Menu otomatis
   - Mendaftarkan uninstaller di Windows Installed Apps
   - Langsung membuka MVT Music Station setelah selesai!
