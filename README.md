# MVT Music Station v3.0.0 — Native Rust + GPUI

**100% Native Rust + GPUI** tanpa Chromium/WebView2.

## Fitur Utama
- **Bebas iklan dan tidak berbayar**
- **UI GPU Native (`gpui 0.3.0` + `gpui_platform 0.3.0`)**: Win32 + DirectX + DirectWrite, RAM sangat ringan, ~0% CPU/GPU saat diam.
- **Audio Native Rust (`rodio 0.20` + `symphonia`)**: memutar M4A/AAC (`itag=140`) secara atomik lewat `yt-dlp.exe` tanpa suara statis/race condition.
- **Berjalan pada frekuensi 2 Channel, 16 bit, 48000 Hz**
- **Sync Akun YouTube Music**: otomatis membaca cookies & memakai database SQLite sehingga playlist, lagu disukai, dan riwayat tetap terbawa.
- **Fitur Tambahan**:
  - Toggle **Normal / Lite** 1 klik untuk Reduce Performance
  - Mendukung tempel URL lagu / playlist YouTube dan Spotify langsung di kotak pencarian (`Ctrl+V` → `Enter`).

## CARA INSTALASI
**Cara 1**
1. Login Youtube Music pada menu Setting

**Cara 2**
1. Download .exe Latest di Releases
2. Setup .exe nya
3. Add extention browser: https://chromewebstore.google.com/detail/get-cookiestxt-locally/cclelndahbckbenkjhflpdbgdldlbecc?pli=1
4. Buka youtube music
5. Setelah di beranda, klik extension nya dan export cookies ke folder apapun (export as) jika sudah, langsung close tab/youtube music nya
6. Buka aplikasi nya dan masuk ke pengaturan
7. Arahkan path file cookies ke lokasi cookies yang tadi disimpan, bisa klik kanan langsung pada cookies nya lalu copy as path...contoh: (D:\Sound Bridge\cookies.txt)
8. (Optional) masukan API Youtube/Spotify

## NOTE
API Youtube/Spotify dibatasi hanya 10k token (1x search = 100 token)
