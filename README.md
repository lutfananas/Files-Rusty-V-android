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
- Yang dibaca dari proses game hanya daftar thread dan waktu CPU-nya di `/proc`.
- Pencatat FPS milik Android (timestats di SurfaceFlinger) dinyalakan selama merekam, lalu dimatikan lagi.

Laporan memuat rincian sistem dan modul root. Repositori ini publik, jadi jangan simpan laporan di sini.

## Isi

| Berkas | Guna |
| --- | --- |
| `app/src/main/assets/probe.sh` | Membaca kondisi HP |
| `rust/` | Perekam game: FPS, batas CPU dan GPU, beban, RAM, suhu, daya, dan thread tersibuk tiap 2 detik |
| `Recording.kt` | Menyimpulkan penyebab FPS turun dari rekaman |

Perekamnya satu proses Rust tanpa pustaka tambahan. File kernel dibuka sekali lalu dibaca ulang, dan
SurfaceFlinger ditanya langsung lewat binder, jadi tidak ada proses baru selama game berjalan. Jika binder tidak
bisa dipakai, ia kembali memakai `dumpsys`; baris pertama rekaman (`via=`) menunjukkan jalur yang dipakai.
Ia berprioritas rendah dan berjalan di inti kecil jika ROM mengizinkan.

Beban GPU dibaca dari `/sys/kernel/ged/hal/gpu_utilization`, dan batas clock-nya beserta pembatasnya dari
`/proc/gpufreqv2`. Keduanya khas MediaTek; di HP lain bagian itu dikosongkan.

Perekam sudah dijalankan di emulator Android 17 (API 37). Di sana binder, FPS, dan berhenti otomatis berfungsi.
Pembacaan GPU MediaTek hanya diuji dengan salinan format filenya.

## Membangun

Perlu Android SDK, NDK 28.2.13676358, dan Rust dengan dua target Android:

```sh
rustup target add aarch64-linux-android x86_64-linux-android
(cd rust && cargo test)
./gradlew testDebugUnitTest assembleRelease
```
