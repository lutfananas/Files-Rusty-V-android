# Game Bridge

APK untuk HP Android yang sudah di-root. Ia membaca kondisi sistem dan merekam sesi game, supaya
pengaturan yang dipilih nanti berdasarkan angka dari HP itu sendiri. Versi ini **hanya membaca**.

Sasaran: POCO X8 Pro dengan ColorOS 17 / Android 17. Minimum Android 13.

## Memakai

1. Pasang APK, buka, ketuk **Baca HP**, lalu izinkan akses root. Laporannya masuk ke folder Download.
2. Pilih game, ketuk **Rekam dan buka game**, main sekitar 15 menit tanpa mengisi daya, lalu kembali.
   Rekaman berhenti sendiri setelah waktunya habis atau game ditutup sekitar setengah menit.
3. Kesimpulannya muncul di **Hasil**. **Bagikan rekaman** menyertakan data mentahnya.

## Privasi dan keamanan

- Tidak punya izin internet. Laporan hanya keluar lewat menu berbagi.
- File, foto, pesan, dan akun tidak dibaca. Daftar aplikasi, IMEI, dan nomor seri tidak masuk laporan; nama game yang direkam masuk.
- Tidak menyuntik game dan tidak membaca memorinya. Game yang menolak HP ber-root tetap bisa menolak.
- Pencatat FPS milik Android (`dumpsys SurfaceFlinger --timestats`) dinyalakan selama merekam, lalu dimatikan lagi.

Laporan memuat rincian sistem dan modul root. Repositori ini publik, jadi jangan simpan laporan di sini.

## Isi

| Berkas | Guna |
| --- | --- |
| `app/src/main/assets/probe.sh` | Membaca kondisi HP |
| `app/src/main/assets/record.sh` | Mencatat FPS, clock, beban, dan suhu tiap 5 detik |
| `Recording.kt` | Mengurai rekaman dan menyimpulkan penyebab FPS turun |

Lokasi beban GPU MediaTek (`/sys/kernel/ged`, `/proc/gpufreqv2`) belum dipastikan ada di HP ini. Jika tidak
ada, bagian itu dikosongkan dan kesimpulan tidak memakainya.

## Membangun

```sh
./gradlew testDebugUnitTest assembleRelease
```

Tes perekam memakai `mksh`, shell yang dipakai Android; tanpa itu tesnya dilewati.
