MVT Music Station Desktop | Build dari source

Windows x64
1. Siapkan Rust stable MSVC, Visual Studio Build Tools dengan C++, Windows SDK, dan PowerShell.
2. Dari root repositori, letakkan yt-dlp.exe dan ffmpeg.exe di folder bin.
   https://github.com/yt-dlp/yt-dlp/releases
   https://ffmpeg.org/download.html
3. Jalankan cargo test --locked untuk tes unit.
4. Jalankan .\build-setup.bat dari root repositori.

Hasil build
  target\release\mvt-music-station.exe
  MVT-Music-Station-<versi>-Setup.exe

Installer menyertakan assets dan bin. Untuk membangun aplikasi tanpa installer,
jalankan cargo build --release --locked. Pastikan FFmpeg dan yt-dlp tersedia
saat menjalankan aplikasi.

Linux x86_64
Lihat .github/workflows/build-linux.yml untuk daftar dependensi Ubuntu,
langkah pengemasan AppImage, dan pembuatan arsip tar.gz.

Publikasi
Simpan catatan rilis di docs/releases/<versi>.md dengan versi yang sesuai
dengan Cargo.toml. Periksa versi installer dan nama paket di build-setup.bat.
