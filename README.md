<img src="assets/mvt-logo.png" width="240" alt="MVT Music Station">

# MVT Music Station Desktop

Pemutar musik untuk Windows dan Linux dengan koleksi offline, antrean putar, dan lirik tersinkronisasi. Cari lagu atau tempel tautan YouTube, susun playlist, lalu ikuti lirik dalam tulisan asli atau huruf Latin.

[Unduh aplikasi](https://github.com/MatthewVincentius/mvt-music-station-desktop/releases/latest) &middot; [Perubahan di 4.1.4](docs/releases/4.1.4.md) &middot; [Panduan build](README-SETUP.txt)

## Instalasi

| Platform | Paket | Cara memasang |
| --- | --- | --- |
| Windows x64 | [Installer 4.1.4](https://github.com/MatthewVincentius/mvt-music-station-desktop/releases/download/v4.1.4/MVT-Music-Station-4.1.4-Setup.exe) | **Direkomendasikan.** Jalankan installer; FFmpeg dan yt-dlp sudah disertakan. |
| Linux x86_64 | [Paket Linux dalam riwayat rilis](https://github.com/MatthewVincentius/mvt-music-station-desktop/releases) | Paket Linux belum diperbarui untuk 4.1.4. Gunakan paket dari riwayat rilis yang sesuai distribusi Anda. |

Paket Linux ditujukan untuk x86_64 dengan glibc 2.39 atau lebih baru dan driver Vulkan. Jalankan perintah di folder unduhan. Pastikan FFmpeg dan yt-dlp tersedia untuk pemutaran daring. Pemilih lokasi unduhan memerlukan Zenity. Pada desktop yang mendukung StatusNotifierItem, tutup jendela untuk melanjutkan musik dari tray. Tanpa dukungan tray, menutup jendela akan mengakhiri aplikasi.

Di Windows, installer menggunakan lokasi instalasi sebelumnya saat memperbarui aplikasi. Untuk instalasi baru, folder awal adalah `D:\MVTMusicStation` jika drive D tersedia.

**Pembaruan Windows 4.1.4:** perbandingan waktu vokal Jepang/Korea mempertimbangkan tulisan asli dan romanisasi tanpa mengganti teks lirik. Kontrol Sync dan penyesuaian waktu tetap tersedia pada lirik tersimpan yang sudah memiliki waktu valid, termasuk baris kosong. Penanda jeda instrumental dipertahankan. Koreksi waktu hanya diterapkan jika bukti vokal cukup; romaji kontekstual, pemutaran asli, dan batas RAM sementara 300 MiB untuk AI Sync satu lagu tetap dipertahankan.

[Unduh checksum SHA-256 installer](https://github.com/MatthewVincentius/mvt-music-station-desktop/releases/download/v4.1.4/SHA256SUMS.txt).

## Mendengarkan musik

- **Pencarian** &mdash; Masukkan judul, nama artis, atau tautan playlist. Hubungkan akun YouTube Music melalui Pengaturan untuk mengakses rekomendasi akun.
- **Koleksi** &mdash; Simpan lagu favorit, susun playlist, atau buka riwayat untuk menemukan lagu yang pernah diputar.
- **Offline** &mdash; Pilih **Download** pada lagu yang boleh Anda simpan. Setelah unduhan selesai, buka **Offline** untuk memutar atau menghapus salinan lokal.

### Lokasi unduhan

Buka **Pengaturan -> Unduhan -> Ubah** untuk memilih folder tujuan. Pilihan ini berlaku untuk unduhan berikutnya. Lagu yang sudah disimpan tetap diputar dari lokasi semula. Aktifkan **Tanyakan lokasi penyimpanan setiap kali mengunduh** untuk memilih folder dan nama file per lagu tanpa mengubah folder utama.

## Mengikuti dan menyunting lirik

Buka **Now Playing** dan pilih **Show** pada panel lirik. Klik baris yang memiliki penanda waktu untuk berpindah ke bagian lagu tersebut.

Untuk memperbaiki pelafalan, pilih tampilan Latin, buka **Edit**, lalu simpan perubahan. Koreksi pelafalan pada baris yang tetap cocok mempertahankan waktu dan tulisan asli. Lirik baru atau urutan baris yang berbeda tidak mewarisi waktu secara paksa. Jika lirik memiliki waktu valid, **Sync on/off** dan penyesuaian ±0,5 detik tetap tersedia meskipun ada baris kosong. Pilih **AI Sync** jika perlu mencocokkan ulang waktu teks yang tersedia dengan rekaman.

AI Sync menyesuaikan waktu teks lirik yang sudah tersedia berdasarkan audio lagu yang sedang dipilih. Batas gabungan working set aplikasi dan proses AI adalah 300 MiB hanya saat satu operasi AI Sync berlangsung; batas normal untuk pekerjaan lain tetap 148 MiB. Sinkronisasi berhenti jika RAM sistem yang tersedia terlalu rendah. Analisis vokal berjalan di perangkat Windows x64. Penggunaan pertama memerlukan internet untuk mengunduh komponen Whisper. Pencarian lirik dan referensi waktu juga menggunakan layanan daring. Hasil bergantung pada rekaman dan kesesuaian teks, terutama pada versi live. Pilih **Hide** untuk menghentikan analisis dan menyembunyikan panel.

## Preferensi

Di **Pengaturan**, pilih bahasa Indonesia atau Inggris, tema, perangkat audio, dan kecepatan gulir. Nilai **100%** adalah jarak gulir standar. Pilih **50%** untuk gerakan lebih pendek atau **200%** untuk menelusuri daftar panjang.

Di Windows, menutup jendela menyimpan aplikasi di tray agar pemutaran berlanjut. Buka kembali melalui pintasan yang sama atau ikon tray. Aktifkan **Start with Windows** jika ingin aplikasi terbuka saat masuk ke Windows.

## Bantuan

Jika konten akun tidak dimuat, periksa koneksi dan masuk kembali melalui Pengaturan. Saat [melaporkan masalah](https://github.com/MatthewVincentius/mvt-music-station-desktop/issues), sertakan versi aplikasi, sistem operasi, dan langkah untuk mengulangi masalah. Jangan lampirkan cookie, token, atau data profil akun.
