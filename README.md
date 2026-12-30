<img src="assets/mvt-logo.png" width="240" alt="MVT Music Station">

# MVT Music Station Desktop

Pemutar musik untuk Windows dan Linux dengan koleksi offline, antrean putar, dan lirik tersinkronisasi. Cari lagu atau tempel tautan YouTube, susun playlist, lalu ikuti lirik dalam tulisan asli atau huruf Latin.

[Unduh aplikasi](https://github.com/MatthewVincentius/mvt-music-station-desktop/releases/latest) &middot; [Perubahan di 4.1.2](docs/releases/4.1.2.md) &middot; [Panduan build](README-SETUP.txt)

## Instalasi

| Platform | Paket | Cara memasang |
| --- | --- | --- |
| Windows x64 | [Installer 4.1.2](https://github.com/MatthewVincentius/mvt-music-station-desktop/releases/download/v4.1.2/MVT-Music-Station-4.1.2-Setup.exe) | Jalankan installer dan pilih folder tujuan. FFmpeg dan yt-dlp sudah disertakan. |
| Ubuntu 24.04 / Linux Mint 22.x | [.deb](https://github.com/MatthewVincentius/mvt-music-station-desktop/releases/download/v4.1.2/mvt-music-station_4.1.2-1_amd64.deb) | `sudo apt install ./mvt-music-station_4.1.2-1_amd64.deb` |
| Fedora / Nobara | [.rpm](https://github.com/MatthewVincentius/mvt-music-station-desktop/releases/download/v4.1.2/mvt-music-station-4.1.2-1.x86_64.rpm) | `sudo dnf install ./mvt-music-station-4.1.2-1.x86_64.rpm` |
| Arch Linux / CachyOS | [.pkg.tar.zst](https://github.com/MatthewVincentius/mvt-music-station-desktop/releases/download/v4.1.2/mvt-music-station-4.1.2-1-x86_64.pkg.tar.zst) | `sudo pacman -U ./mvt-music-station-4.1.2-1-x86_64.pkg.tar.zst` |
| Linux x86_64 | [AppImage atau tar.gz](https://github.com/MatthewVincentius/mvt-music-station-desktop/releases) | Pasang FFmpeg dan yt-dlp. Beri izin eksekusi pada AppImage atau ekstrak arsip lalu jalankan `./install.sh` dari folder hasil ekstraksi. |

Paket Linux ditujukan untuk x86_64 dengan glibc 2.39 atau lebih baru dan driver Vulkan. Jalankan perintah di folder unduhan. Pastikan FFmpeg dan yt-dlp tersedia untuk pemutaran daring. Pemilih lokasi unduhan memerlukan Zenity. Pada desktop yang mendukung StatusNotifierItem, tutup jendela untuk melanjutkan musik dari tray. Tanpa dukungan tray, menutup jendela akan mengakhiri aplikasi.

Di Windows, installer menggunakan lokasi instalasi sebelumnya saat memperbarui aplikasi. Untuk instalasi baru, folder awal adalah `D:\MVTMusicStation` jika drive D tersedia.

## Mendengarkan musik

- **Pencarian** &mdash; Masukkan judul, nama artis, atau tautan playlist. Hubungkan akun YouTube Music melalui Pengaturan untuk mengakses rekomendasi akun.
- **Koleksi** &mdash; Simpan lagu favorit, susun playlist, atau buka riwayat untuk menemukan lagu yang pernah diputar.
- **Offline** &mdash; Pilih **Download** pada lagu yang boleh Anda simpan. Setelah unduhan selesai, buka **Offline** untuk memutar atau menghapus salinan lokal.

### Lokasi unduhan

Buka **Pengaturan ? Unduhan ? Ubah** untuk memilih folder tujuan. Pilihan ini berlaku untuk unduhan berikutnya. Lagu yang sudah disimpan tetap diputar dari lokasi semula. Aktifkan **Tanyakan lokasi penyimpanan setiap kali mengunduh** untuk memilih folder dan nama file per lagu tanpa mengubah folder utama.

## Mengikuti dan menyunting lirik

Buka **Now Playing** dan pilih **Show** pada panel lirik. Klik baris yang memiliki penanda waktu untuk berpindah ke bagian lagu tersebut.

Untuk memperbaiki pelafalan, pilih tampilan Latin, buka **Edit**, lalu simpan perubahan. Koreksi seperti `ha` menjadi `wa` mempertahankan waktu baris dan tulisan asli. Jika Anda memasukkan lirik sendiri, pilih **AI Sync** untuk mencocokkannya dengan rekaman.

Analisis vokal berjalan di perangkat Windows x64. Penggunaan pertama memerlukan internet untuk mengunduh komponen Whisper. Pencarian lirik dan referensi waktu juga menggunakan layanan daring. Hasil bergantung pada rekaman dan kesesuaian teks, terutama pada versi live. Pilih **Hide** untuk menghentikan analisis dan menyembunyikan panel.

## Preferensi

Di **Pengaturan**, pilih bahasa Indonesia atau Inggris, tema, perangkat audio, dan kecepatan gulir. Nilai **100%** adalah jarak gulir standar. Pilih **50%** untuk gerakan lebih pendek atau **200%** untuk menelusuri daftar panjang.

Di Windows, menutup jendela menyimpan aplikasi di tray agar pemutaran berlanjut. Buka kembali melalui pintasan yang sama atau ikon tray. Aktifkan **Start with Windows** jika ingin aplikasi terbuka saat masuk ke Windows.

## Bantuan

Jika konten akun tidak dimuat, periksa koneksi dan masuk kembali melalui Pengaturan. Saat [melaporkan masalah](https://github.com/MatthewVincentius/mvt-music-station-desktop/issues), sertakan versi aplikasi, sistem operasi, dan langkah untuk mengulangi masalah. Jangan lampirkan cookie, token, atau data profil akun.
