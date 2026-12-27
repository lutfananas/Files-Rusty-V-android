# NEXUS Desktop

Lingkungan desktop untuk Android: wallpaper, taskbar, menu Mulai, jendela yang bisa digeser dan
ditempel, serta pengelola file. Antarmukanya Kotlin dan Compose, mesin filenya Rust. Di Mac, NEXUS
tampil sebagai layar kedua dengan resolusi sendiri, sementara layar ponsel tetap bebas dipakai.

![NEXUS di layar kedua 1920×1200, Android 17](docs/desktop.jpg)

Sasaran utama: ColorOS 17 / Android 17 dengan MacBook Air M2. Minimum Android 11, 64-bit.
Aplikasi tersedia dalam bahasa Indonesia dan Inggris. Root tidak wajib.

## Memakai di Mac

1. Di ponsel, buka **Tentang ponsel** dan ketuk nomor versi tujuh kali. Lalu nyalakan
   **USB debugging** di **Opsi pengembang**.
2. Di Mac, sekali saja:

   ```sh
   brew install scrcpy
   brew install --cask android-platform-tools
   ```

3. Sambungkan ponsel dengan kabel data, izinkan Mac di ponsel, lalu dari folder proyek ini:

   ```sh
   ./companion/nexus-mac install ~/Downloads/nexus.apk
   ./companion/nexus-mac permissions
   ./companion/nexus-mac
   ```

`permissions` memberi akses file, kecerahan, dan notifikasi. Izin yang sama bisa diberikan lewat
Pengaturan di NEXUS.

| Perintah | Guna |
| --- | --- |
| `nexus-mac` | Desktop layar penuh, 2560×1600 |
| `nexus-mac --light` | 1920×1200, jika gambar tersendat |
| `nexus-mac --window` | Dalam jendela Mac biasa |
| `nexus-mac --wifi` | Pindah ke Wi-Fi; kabel hanya perlu sampai gambar muncul |
| `nexus-mac --size 3840x2160/320` | Ukuran lain, misalnya untuk monitor |
| `nexus-mac --floating` | Android 17: minta aplikasi lain dibuka dalam jendela |
| `nexus-mac check` | Periksa apa yang sudah siap |

Tanpa folder proyek ini:

```sh
scrcpy --new-display=2560x1600/320 --start-app=dev.nexus.desktop --mouse-bind=++++ -f
```

Jika gambar muncul tetapi mouse tidak bereaksi, cari sakelar pemantauan izin atau keamanan USB
debugging di Opsi pengembang, lalu ubah. Namanya berbeda di tiap ROM.

## Pintasan

Command dipakai scrcpy (Command+F layar penuh, Command+C/X/V papan klip). Option bertindak sebagai Alt.

| Tombol | Aksi |
| --- | --- |
| Ctrl+Esc, Option+Space | Menu Mulai |
| Ctrl+Tab | Ganti jendela |
| Ctrl+Alt+←/→/↑/↓ | Tempel kiri, tempel kanan, perbesar, pulihkan atau kecilkan |
| Ctrl+Alt+D, Ctrl+Alt+E | Tampilkan desktop, buka File |
| F11, Alt+F4 | Layar penuh, tutup jendela |
| Di File | Ctrl+C/X/V/A, F2, Enter, Ctrl+Backspace hapus, Ctrl+F saring, Ctrl+T tab baru |

macOS memakai Ctrl+panah untuk Mission Control. Jika Ctrl+Option+panah tidak sampai ke NEXUS, seret
jendela ke tepi layar.

## Yang didukung

| Kemampuan | Status |
| --- | --- |
| Jendela NEXUS: geser, ubah ukuran, tempel, perbesar, layar penuh, dipulihkan setelah restart | Ya |
| File: tab, dua panel, salin, pindah, ganti nama, hapus, seret, cari, pratinjau, ZIP | Ya |
| USB OTG | Lewat izin folder Android (SAF); belum diuji dengan perangkat fisik |
| Pusat aplikasi, notifikasi, kalender, panel cepat, monitor sistem, editor teks, penampil gambar dan PDF | Ya |
| Menjadi aplikasi beranda | Ya |
| Aplikasi Android lain di layar Mac | Ya, layar penuh. Tombol Kembali membawa ke NEXUS |
| Aplikasi Android lain dalam jendela mengambang | Hanya jika ROM mendukungnya; jika tidak, layar penuh |
| Menyalakan Wi-Fi dan Bluetooth langsung, beban CPU, paksa berhenti | Hanya mode root; tanpa root membuka panel sistem |
| Membingkai atau mengubah ukuran paksa aplikasi lain dari dalam NEXUS | Tidak. Android tidak mengizinkannya untuk APK biasa |
| Mac sebagai layar Miracast | Tidak. macOS tidak bisa menerimanya |
| Memutar aplikasi berpelindung (DRM, sebagian bank) di layar Mac | Tidak. Android mengosongkan gambarnya |
| Arsip selain ZIP | Tidak |

**Menghapus bersifat permanen**, tidak ada tempat sampah. NEXUS selalu bertanya dulu.

### Mode root

Pilihan di Pengaturan, bawaan mati. Mode ini memakai `su` untuk hal-hal di tabel, memberi semua izin
sekaligus, dan bisa menyalakan setelan jendela mengambang milik Android (perlu restart). LSPosed tidak
dipakai: tidak ada fitur yang membutuhkannya, dan hook yang salah bisa membuat ponsel bootloop.

## Membangun sendiri

Perlu JDK 21, Android SDK 36, NDK 28.2.13676358, dan Rust dengan dua target:

```sh
rustup target add aarch64-linux-android x86_64-linux-android
./gradlew :app:assembleRelease
```

Buka foldernya di Android Studio atau isi `sdk.dir` di `local.properties`. Hasilnya ada di
`app/build/outputs/apk/release/app-release.apk`.

APK rilis ditandatangani dengan kunci debug komputer yang membangunnya. Android menolak pembaruan
dari kunci lain, jadi APK dari komputer berbeda perlu pemasangan ulang. Pakai kunci sendiri sebelum
membagikannya.

```sh
./gradlew :app:testDebugUnitTest :core:windowing:test :core:engine:testDebugUnitTest :app:lintDebug
(cd rust && cargo test --workspace)
./companion/test.sh
```

| Folder | Isi |
| --- | --- |
| `app` | Antarmuka, repositori data, tujuh aplikasi bawaan |
| `core/windowing` | Logika jendela, Kotlin murni |
| `core/engine` | Jembatan JNI dan build Rust |
| `rust` | Mesin file: daftar, salin, cari, arsip, pratinjau, info sistem |
| `companion` | Skrip untuk Mac |

## Laporan pengujian

**Belum diuji di ponsel sungguhan maupun di Mac.** Semua di bawah ini dijalankan pada 27 Desember 2026
di Linux, dengan emulator Android 17 (API 37, x86_64) dan APK rilis.

| Pengujian | Hasil |
| --- | --- |
| Pemasangan, mesin Rust, layar kedua 1920×1200 sungguhan | Lulus |
| Buka, tempel, seret jendela; seret file ke folder; Enter, Ctrl+C, Ctrl+V | Lulus |
| Klik kiri seperti yang dikirim scrcpy (sebagai sentuhan): pilih, klik ganda, Ctrl+klik, seret | Lulus dengan peristiwa tiruan |
| Aplikasi Jam dari Pusat Aplikasi, lalu Kembali ke NEXUS; layar ponsel tidak terganggu | Lulus |
| Tata letak jendela setelah pemasangan ulang | Lulus |
| `nexus-mac check`, `install`, `permissions` lewat adb asli | Lulus |
| `nexus-mac` dengan pengganti adb dan scrcpy | 18 dari 18 |
| scrcpy 5.2: layar virtual dibuat dan NEXUS berjalan di sana | Lulus, dengan perintah buka manual |
| scrcpy 5.2: gambar, mouse, dan keyboard | **Tidak bisa diuji**; encoder emulator tidak menghasilkan gambar |
| Tes Rust, tes Kotlin, lint | 31 dan 30 lulus; lint 0 error |
| Mode root | Hanya dengan `su` pengganti |
| Jendela mengambang | Tidak didukung emulator; peralihan ke layar penuh lulus |
| Kelancaran, panas, dan baterai | Belum diukur |

Pada emulator yang lambat, scrcpy menyerah membuka aplikasi sebelum layar virtualnya siap. Jika layar
Mac tetap hitam, buka NEXUS sendiri: jalankan `adb shell dumpsys display | grep mDisplayId`, lalu
`adb shell am start --display NOMOR -n dev.nexus.desktop/.DesktopActivity`.

## Lisensi pihak ketiga

IBM Plex (SIL OFL 1.1) dan Phosphor Icons (MIT); teksnya ada di `licenses`.
