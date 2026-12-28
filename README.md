# NEXUS Desktop

Lingkungan desktop untuk Android dengan tampilan bergaya CarPlay: dok di kiri, kartu jam, musik, dan
kondisi ponsel, serta ikon besar. Setiap aplikasi Android terbuka di jendelanya sendiri yang bisa
digeser, diubah ukurannya, dikecilkan, diperbesar, dan ditutup, beberapa sekaligus. Antarmukanya
Kotlin dan Compose, mesin filenya Rust. Di Mac, NEXUS tampil sebagai layar kedua dengan resolusi
sendiri, sementara layar ponsel tetap bebas dipakai.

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

### Terbuka sendiri saat ponsel dicolok

Sekali saja:

```sh
./companion/nexus-mac auto
```

Sesudah itu, colok ponsel dan buka kuncinya; desktop terbuka sendiri, juga setelah Mac atau ponsel
dimulai ulang. Desktop yang Anda tutup tetap tertutup sampai kabel dicolok lagi, atau sampai Anda
membuka aplikasi **NEXUS Desktop** di folder Applications milik akun Anda. Pilihan seperti `--light`
boleh ditambahkan di belakang `auto`. Jalankan perintah ini lagi setelah skripnya diperbarui.
`nexus-mac auto off` menghapus semuanya; catatannya ada di `~/Library/Logs/nexus-mac.log`.

USB debugging harus tetap menyala dan Mac ini diizinkan dengan pilihan **Selalu izinkan**. Android bisa
mencabut izin itu setelah beberapa hari tidak dipakai; Opsi pengembang punya sakelar untuk mencegahnya.

| Perintah | Guna |
| --- | --- |
| `nexus-mac` | Desktop layar penuh, 2560×1600, dengan jendela aplikasi |
| `nexus-mac --light` | 1920×1200, jika gambar tersendat |
| `nexus-mac --window` | Dalam jendela Mac biasa |
| `nexus-mac --wifi` | Lewat Wi-Fi; kabel hanya perlu sampai gambar muncul |
| `nexus-mac --size 3840x2160/320` | Ukuran lain, misalnya untuk monitor |
| `nexus-mac auto`, `nexus-mac auto off` | Terbuka sendiri saat ponsel dicolok, atau tidak lagi |
| `nexus-mac windows` | Hanya menyalakan jendela aplikasi, untuk NEXUS di layar ponsel |
| `nexus-mac check` | Periksa apa yang sudah siap |

Tanpa folder proyek ini:

```sh
scrcpy --new-display=2560x1600/320 --start-app=dev.nexus.desktop --mouse-bind=++++ -f
```

Cara ini tidak menyalakan jendela aplikasi; aplikasi lain lalu menutupi seluruh desktop.

### Jendela aplikasi

Android tidak mengizinkan APK biasa membingkai aplikasi lain. Karena itu `nexus-mac` menyalakan
proses pembantu lewat adb, dengan hak yang sama seperti scrcpy. Proses ini memberi setiap aplikasi
layar virtual sendiri yang gambarnya tampil di jendela NEXUS. Ia hanya menerima perintah dari NEXUS,
dan berhenti sendiri 30 menit setelah NEXUS ditutup.

Tarik tepi atau sudut jendela untuk bentuk apa pun: potret, melebar, atau sepenuh layar. Jendela yang
menempel di sisi layar juga bisa ditarik tepinya. Di Android 17, aplikasi yang dikunci potret atau
menolak diubah ukurannya tetap mengisi jendela. Ini hanya berlaku di jendela NEXUS; di layar ponsel
aplikasinya tidak berubah. Ukuran terakhir tiap aplikasi diingat.

Setelah ponsel dimulai ulang atau NEXUS diperbarui, jalankan `nexus-mac` lagi. Dengan mode root, NEXUS
menyalakannya sendiri tanpa Mac.

Jika gambar muncul tetapi mouse tidak bereaksi, cari sakelar pemantauan izin atau keamanan USB
debugging di Opsi pengembang, lalu ubah. Namanya berbeda di tiap ROM.

## Pintasan

Command dipakai scrcpy (Command+F layar penuh, Command+C/X/V papan klip). Option bertindak sebagai Alt.

| Tombol | Aksi |
| --- | --- |
| Ctrl+Esc, Option+Space | Semua aplikasi dan pencarian |
| Ctrl+Tab | Ganti jendela |
| Ctrl+Alt+←/→/↑/↓ | Tempel kiri, tempel kanan, perbesar, pulihkan atau kecilkan |
| Ctrl+Alt+D, Ctrl+Alt+E | Tampilkan desktop, buka File |
| F11, Alt+F4 | Layar penuh, tutup jendela |
| Di File | Ctrl+C/X/V/A, F2, Enter, Ctrl+Backspace hapus, Ctrl+F saring, Ctrl+T tab baru |

Pintasan ini juga berlaku saat aplikasi lain sedang aktif; tombol selebihnya diteruskan ke aplikasi itu.
Tombol panah di kiri judul jendela adalah tombol Kembali milik Android.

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
| Aplikasi Android lain dalam jendela: geser, ubah ukuran, tempel, kecilkan, perbesar, layar penuh, tutup, beberapa sekaligus | Ya, jika proses pembantu dinyalakan oleh `nexus-mac` atau mode root |
| Aplikasi yang dikunci potret atau lanskap mengisi jendela berbentuk lain | Ya di Android 17. Versi lama yang belum punya pengaturan ini menampilkan bilah hitam. Aplikasi yang tidak dirancang untuk itu bisa tampak melar atau longgar |
| Aplikasi Android lain tanpa proses pembantu | Layar penuh, setelah bertanya. Command+B membawa kembali ke NEXUS |
| Dua jendela dari aplikasi yang sama | Tidak dijamin. Banyak aplikasi hanya mau berjalan sekali; jendelanya lalu pindah |
| Jendela aplikasi lain dibuka lagi setelah NEXUS dimulai ulang | Tidak |
| Kendali musik di desktop | Ya, dengan akses notifikasi |
| Menyalakan Wi-Fi dan Bluetooth langsung, beban CPU | Hanya mode root; tanpa root membuka panel sistem |
| Mac sebagai layar Miracast | Tidak. macOS tidak bisa menerimanya |
| Memutar aplikasi berpelindung (DRM, sebagian bank) di layar Mac | Tidak. Android mengosongkan gambarnya |
| Arsip selain ZIP | Tidak |

**Menghapus bersifat permanen**, tidak ada tempat sampah. NEXUS selalu bertanya dulu.

### Mode root

Pilihan di Pengaturan, bawaan mati. Mode ini memakai `su` untuk hal-hal di tabel, memberi semua izin
sekaligus, dan menyalakan proses pembantu untuk jendela aplikasi. LSPosed tidak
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

**Belum diuji di ponsel sungguhan maupun di Mac.** Semua di bawah ini dijalankan pada 27 dan 28 Desember 2026
di Linux, dengan emulator Android 17 (API 37, x86_64) dan APK rilis.

| Pengujian | Hasil |
| --- | --- |
| Pemasangan, mesin Rust, layar kedua 1920×1200 sungguhan | Lulus |
| Proses pembantu dari `nexus-mac windows` lewat adb tanpa root: berjalan sebagai pengguna `shell`, diterima NEXUS, yang lama ditolak setelah pembaruan | Lulus |
| Aplikasi asli dalam jendela (Jam, Kalender, Kontak, Penelusuran): klik, ketik, dialog izin | Lulus |
| Geser, ubah ukuran dari sudut, kecilkan, perbesar, F11, tombol tutup, Alt+F4 | Lulus |
| Dua aplikasi asli sekaligus, berdampingan | Lulus |
| Aplikasi uji yang dikunci potret, yang menolak diubah ukurannya, dan yang dikunci lanskap: mengisi jendela tanpa bilah hitam | Lulus |
| Tepi, sudut, dan judul jendela berhenti tepat di titik lepas mouse, juga dari jendela yang menempel | Lulus, selisih paling besar 2 piksel |
| Aplikasi yang mogok: jendelanya tertutup sendiri, desktop tetap jalan | Lulus |
| Roda mouse, gulir dengan tarikan, dan tombol Kembali di aplikasi lain | Lulus (daftar kota di Jam) |
| Klik kiri seperti yang dikirim scrcpy (sebagai sentuhan): pilih, klik ganda, Ctrl+klik, seret | Lulus dengan peristiwa tiruan |
| `nexus-mac` dengan pengganti adb, scrcpy, dan launchctl, juga dengan bash 3.2.57 seperti di macOS | 47 dari 47 |
| `nexus-mac auto`: ponsel dimulai ulang, desktop dan jendela aplikasi menyala sendiri | Lulus dengan adb asli dan pengganti scrcpy |
| `nexus-mac auto` di macOS sungguhan, dan menunggu layar kunci dibuka | Belum diuji; perintah untuk macOS hanya diperiksa bentuknya |
| scrcpy 5.2: layar virtual dibuat dan NEXUS berjalan di sana | Lulus pada versi sebelumnya, dengan perintah buka manual |
| scrcpy 5.2: gambar, mouse, dan keyboard | **Tidak bisa diuji**; encoder emulator tidak menghasilkan gambar |
| Tes Rust, tes Kotlin, lint | 31, 41, dan 0 error |
| Mode root, termasuk menyalakan proses pembantu lewat `su` | Hanya dengan `su` pengganti |
| Kendali musik dengan pemutar sungguhan | Belum diuji |
| Kelancaran, panas, dan baterai | Belum diukur |

Pada emulator yang lambat, scrcpy menyerah membuka aplikasi sebelum layar virtualnya siap. Jika layar
Mac tetap hitam, buka NEXUS sendiri: jalankan `adb shell dumpsys display | grep mDisplayId`, lalu
`adb shell am start --display NOMOR -n dev.nexus.desktop/.DesktopActivity`.

## Lisensi pihak ketiga

Inter dan IBM Plex Mono (SIL OFL 1.1) serta Phosphor Icons (MIT); teksnya ada di `licenses`.
