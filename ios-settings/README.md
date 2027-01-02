# Pengaturan gaya iOS

Modul LSPosed yang mengubah tampilan Pengaturan ColorOS 17 (`com.android.settings` 17.0.0)
menjadi bergaya iOS: latar gradasi, kartu tembus pandang, ikon kotak berwarna, dan panah tipis.
Fungsi, urutan menu, dan APK Pengaturan asli tidak diubah.

Halaman di dalam menu ikut berubah selama halaman itu turunan `SettingsBaseFragment`, misalnya Layar, Suara, Sistem, dan Tentang.
Yang tetap tampilan bawaan: Wi-Fi, Bluetooth, jaringan seluler, dan baterai (app terpisah), daftar aplikasi, panel geser, mode sederhana, dan penyiapan awal.

## Pasang

1. Pasang APK, lalu buka LSPosed > Modul > aktifkan **Pengaturan gaya iOS**. Cakupannya hanya Pengaturan (`com.android.settings`).
2. Paksa berhenti Pengaturan, lalu buka lagi.

Untuk kembali ke tampilan asli, matikan modul dan paksa berhenti Pengaturan.
Jika ada bagian yang tidak cocok dengan ROM, bagian itu dilewati dan dicatat di log LSPosed dengan awalan `iOS Settings:`.

## Bangun

    ANDROID_HOME=/path/ke/sdk gradle :app:assembleRelease

APK ditandatangani dengan debug key komputer yang membangunnya. Jika dibangun di komputer lain, hapus versi lama sebelum memasang.

## Isi

- `Hooks.java`: titik sambung ke Pengaturan
- `RowStyler.java`: tampilan satu baris menu di halaman utama
- `Pages.java`: memilih halaman dalam yang ikut berubah dan memasang latarnya
- `InnerRowStyler.java`: tampilan satu baris di halaman dalam
- `Palette.java`, `WallpaperDrawable.java`: warna dan latar
- `Icons.java`: dibuat oleh `tools/gen_icons.py` dari Material Symbols (Google, Apache License 2.0)
