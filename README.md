# MVT Music Station v4.0.7 — Native Rust + GPUI

**100% Native Rust + GPUI** tanpa Chromium/WebView2. Cepat, ringan RAM, dan hemat CPU/GPU.

## Fitur Utama (Terbaru v4.0.7)
- **Adaptive OLED Bento & Spatial Now Playing UI:** Desain kartu Bento melayang dengan **Dark Mode (OLED `#000000`)** dan **Light Mode (Classic Tinted Glass)** yang tersimpan otomatis di SQLite.
- **Titlebar & Floating Topbar Seamless:** Window titlebar transparan menyatu penuh dengan kanvas utama, topbar melayang di atas area scroll tanpa strip pemotong.
- **Logo & Ikon Baru:** Logo penuh `MVT MUSIC STATION` ditempatkan di header sidebar (search bar bergeser rapi ke kiri), serta ikon aplikasi memakai emblem M/T/V play dari logo resmi.
- **32 Tema Dinamis:** Pilihan tema gradasi & warna solid lengkap dengan visualizer spektrum 60 FPS.
- **Marquee Ticker Satu Arah & Smooth Scroll:** Judul panjang di Hero Banner maupun panel Spatial Now Playing berjalan mulus satu arah tanpa putus/patah (statis bila muat atau di Lite Mode), serta scrolling utama memakai *critically damped spring* berbasis `dt`.
- **Synced Lyrics Tebal & Timbul:** Lirik tersinkron interaktif (klik baris untuk seek) dengan highlight gradient, border neon, dan kontras tinggi.
- **Manajemen Playlist Lengkap:** Tambah, **Ubah Nama (Rename)**, dan hapus playlist maupun lagu di dalamnya langsung dari UI (`backend/db.rs`).
- **Indikator Loading & Performa Audio Cepat:** Badge `MEMUAT AUDIO...` / `LOADING...` saat mengunduh lagu, `yt-dlp` caching aktif + `--concurrent-fragments 4`, dan transcode `ffmpeg` multi-thread (`-threads 0`).
- **Sync Akun YouTube Music & Spotify:** Cookies-first `yt-dlp`, riwayat, lagu disukai, dan playlist lokal SQLite, plus toggle **Normal / Lite** 1 klik dan dukungan Bahasa **ID / EN**.
- **Paste URL Langsung:** Tempel URL lagu / playlist YouTube atau Spotify langsung di kotak pencarian (`Ctrl+V` → `Enter`).

## CARA INSTALASI

### Cara 1 (Paling Cepat — Login Langsung)
- Unduh `MVT-Music-Station-4.0.7-Setup.exe` terbaru di **Releases**, jalankan installer, lalu **Login YouTube Music** pada menu **Settings / Pengaturan**.

### Cara 2 (Import `cookies.txt`)
1. Download `MVT-Music-Station-4.0.7-Setup.exe` terbaru di **Releases** (atau build sendiri dengan `.\build-setup.bat`).
2. Jalankan setup `.exe`-nya.
3. Pasang ekstensi browser: [Get cookies.txt LOCALLY](https://chromewebstore.google.com/detail/get-cookiestxt-locally/cclelndahbckbenkjhflpdbgdldlbecc?pli=1).
4. Buka YouTube Music.
5. Setelah di beranda, klik ekstensinya dan export cookies ke folder mana pun (*export as*); jika sudah, langsung tutup tab YouTube Music.
6. Buka aplikasinya dan masuk ke **Settings / Pengaturan**.
7. Arahkan path file cookies ke lokasi `cookies.txt` tadi (bisa klik kanan → **Copy as path**, contoh: `D:\MVT Music Station\cookies.txt`).
8. *(Opsional)* Masukkan API key YouTube / Spotify.

## Build dari Source (Windows)
```powershell
cd "D:\MVT Music Station Rust"
.\build-setup.bat
```
Output installer akan dibuat di `MVT-Music-Station-4.0.7-Setup.exe`.

## Catatan
API YouTube Data memiliki kuota harian terbatas (10.000 unit; 1× search = 100 unit). Mode cookies tidak memakan kuota API.
