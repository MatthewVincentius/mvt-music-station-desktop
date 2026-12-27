# MVT Music Station v3.0.0 — Native Rust + GPUI

Versi **100% Native Rust + GPUI** tanpa Chromium/WebView2 sama sekali.

## Fitur Utama
- **UI GPU Native (`gpui 0.3.0` + `gpui_platform 0.3.0`)**: Win32 + DirectX + DirectWrite, RAM sangat ringan, ~0% CPU/GPU saat diam.
- **Audio Native Rust (`rodio 0.20` + `symphonia`)**: memutar M4A/AAC (`itag=140`) secara atomik lewat `yt-dlp.exe` tanpa suara statis/race condition.
- **Sync Akun YouTube Music**: otomatis membaca `D:\Sound Bridge\cookies.txt` & memakai database SQLite yang sama dengan versi Tauri (`%APPDATA%\com.soundbridge.music.v2\soundbridge.sqlite`) sehingga playlist, lagu disukai, dan riwayat tetap terbawa.
- **Perilaku sesuai permintaan**:
  - Toggle **Normal / Lite** 1 klik.
  - Logo transparan **MVT Music Station** di Beranda + Hero Banner yang judul & cover-nya bisa diklik ke halaman **Now Playing**.
  - Klik lagu dari hasil **Cari Musik** hanya memutar **1 lagu**, lalu otomatis mengacak lagu serupa dari Radio Mix saat selesai.
  - Mendukung tempel URL lagu / playlist YouTube langsung di kotak pencarian (`Ctrl+V` → `Enter`).
  - Header sidebar bersih: hanya ikon + **MVT Music** (tanpa `Station · 48 kHz`).

## Cara Menjalankan / Build di Windows
Pastikan Rust stable terbaru (`rustup update stable`) dan Visual Studio MSVC Build Tools + Windows SDK sudah terpasang:

```powershell
cd "D:\MVT Music Station Rust"
cargo run --release
```

Binary hasil kompilasi akan berada di:
`D:\MVT Music Station Rust\target\release\MVT Music Station.exe`
