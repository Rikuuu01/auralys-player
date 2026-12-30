# Build Auralys untuk Android

Panduan ini menjelaskan cara build `auralys-player` (Tauri v2 + React + Rust) menjadi APK Android, baik di PC Windows ini maupun di GitHub Actions.

```
Kode (React + Rust)  →  tauri android build  →  APK  →  install ke HP Android (adb / file manager)
```

---

## Apa saja yang sudah disiapkan

| File | Fungsi |
|---|---|
| `src-tauri/gen/android/` | Project Android hasil `tauri android init` (di-commit supaya kustomisasi tersimpan) |
| `src-tauri/gen/android/app/src/main/java/com/kuri/music/MainActivity.kt` | Edge-to-edge dengan status bar & navigation bar transparan (ikon terang), plus padding native mengikuti status bar, notch/cutout, gesture bar, dan keyboard (WebView Android tidak mengekspos `env(safe-area-inset-*)` dengan andal) |
| `src-tauri/gen/android/app/src/main/res/values*/themes.xml` | Tema selalu gelap (`Theme.Material3.Dark.NoActionBar`), latar `#0F0E13` agar tidak ada kilatan putih saat app dibuka |
| `src-tauri/gen/android/app/src/main/res/values/strings.xml` | Nama app di launcher: **Auralys** |
| `src-tauri/gen/android/app/src/main/res/mipmap-*` + `mipmap-anydpi-v26/` | Ikon adaptif baru (gradien oranye–oranye muda + not balok putih), ukuran mdpi–xxxhdpi |
| `src-tauri/gen/android/app/src/main/AndroidManifest.xml` | `roundIcon` ditambahkan |
| `src-tauri/gen/android/app/build.gradle.kts` | `usesCleartextTraffic = true` supaya WebView boleh memutar stream dari proxy lokal `http://127.0.0.1:<port>`; `signingConfigs.release` membaca `keystore.properties` (kalau ada) agar APK release langsung ter-sign |
| `src-tauri/gen/android/buildSrc/.../BuildTask.kt` | Diperbaiki: memanggil `../node_modules/@tauri-apps/cli/tauri.js` lewat `node` dari PATH (sebelumnya CLI menulis path absolut `C:\Program Files\nodejs\node` + argumen `tauri` yang tidak ketemu saat build dijalankan dengan `node node_modules/.../tauri.js`) |
| `src/App.css` | Layout HP (`@media (max-width: 820px)` + `@media (hover: none)`) yang sama dipakai iOS dan Android: tab bar atas, mini player dengan progress bar, expanded player, lirik, antrean |

> Catatan: `src/App.tsx` memakai **Media Session API** (metadata + tombol play/pause/next/prev di notifikasi/control center Android), jadi kontrol di layar kunci Android ikut berfungsi.

---

## Prasyarat (sudah terpasang di PC ini)

- **JDK 17** (`JAVA_HOME` sudah di-set)
- **Android SDK** di `C:\Android\Sdk` (`ANDROID_HOME` sudah di-set): `platforms;android-37.0`, `build-tools;37.0.0`, `ndk;28.2.13676358`, `cmake;3.22.1`
- **Rust target Android**:
  ```powershell
  rustup target add aarch64-linux-android armv7-linux-androideabi i686-linux-android x86_64-linux-android
  ```
- **adb** (dari `platform-tools`) untuk install via kabel USB

Kalau setup ulang dari nol:
```powershell
& "$env:ANDROID_HOME\cmdline-tools\latest\bin\sdkmanager.bat" --install "platforms;android-37.0" "build-tools;37.0.0"
```

---

## Build APK

Jalankan di folder `auralys-player`:

```powershell
# Hanya ARM 64-bit (mayoritas HP Android modern) — paling cepat
node node_modules/@tauri-apps/cli/tauri.js android build --apk --target aarch64

# Semua ABI (arm64 + armv7 + x86_64) — untuk HP lama atau emulator
node node_modules/@tauri-apps/cli/tauri.js android build --apk
```

Atau lewat npm script:

```powershell
npm run tauri android build -- --apk --target aarch64
```

Output APK ada di:

```
src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release.apk
```

Build pertama akan mengunduh Gradle + dependency dan mengompilasi Rust untuk Android (sekitar 5–15 menit). Build berikutnya jauh lebih cepat (hitungan detik–1 menit karena cache Gradle + Cargo dipakai).

### Signing (release)

APK release harus di-sign agar bisa di-install. Di PC ini sudah dibuat keystore lokal:

- Keystore: `src-tauri/gen/android/auralys-release.jks` (alias `auralys`, berlaku 10.000 hari)
- Konfigurasi: `src-tauri/gen/android/keystore.properties` (berisi `storeFile`, `keyAlias`, `storePassword`, `keyPassword`)

Keduanya **gitignored** (tidak ikut ke GitHub). `app/build.gradle.kts` membaca `keystore.properties` dan otomatis menandatangani APK release (terverifikasi dengan `apksigner verify`: APK Signature Scheme v2).

> **Penting**: simpan `auralys-release.jks` + `keystore.properties` (backup). Update APK berikutnya harus di-sign dengan keystore yang sama supaya bisa di-install di atas versi lama tanpa uninstall dulu. Kalau hilang, buat keystore baru atau uninstall app lama.

Kalau build di mesin lain tanpa keystore, Gradle akan menghasilkan `app-universal-release-unsigned.apk`; buat keystore baru dengan:

```powershell
keytool -genkeypair -v -keystore src-tauri/gen/android/auralys-release.jks -alias auralys -keyalg RSA -keysize 2048 -validity 10000
```

lalu isi `src-tauri/gen/android/keystore.properties`.

---

## Install ke HP Android

1. Aktifkan **Opsi pengembang → Debugging USB** di HP.
2. Sambungkan kabel USB, lalu:
   ```powershell
   adb devices
   adb install -r src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release.apk
   ```
3. Atau copy APK ke HP (WhatsApp/Drive/kabel), buka di File Manager, izinkan "Install unknown apps".

---

## Hal yang perlu dites di HP Android fisik

1. **Izin INTERNET** — sudah otomatis (`AndroidManifest.xml`).
2. **Pemutaran audio di background / layar terkunci** — WebView Android tetap memutar audio saat app di background, dan Media Session mengisi notifikasi kontrol. Tes: putar lagu → tekan Home / kunci layar → cek notifikasi & apakah lagu lanjut.
3. **Status bar / gesture bar** — pastikan konten tidak tertutup notch/status bar, dan keyboard pencarian mendorong konten dengan benar (padding native di `MainActivity.kt`).
4. **Tombol Back hardware/gesture** — saat ini tombol Back akan keluar dari app (default Tauri); kalau expanded player sedang terbuka, belum menutup expanded player. Bisa ditambahkan nanti.
5. **Volume** — slider volume memang disembunyikan di layout HP; tombol volume fisik mengatur volume media.
6. **Streaming** — proxy lokal berjalan di `127.0.0.1` di dalam app; pastikan lagu bisa diputar tanpa error `CLEARTEXT communication not permitted` (sudah diatasi lewat `usesCleartextTraffic = true`).

---

## Troubleshooting

| Gejala | Penyebab & solusi |
|---|---|
| `SDK location not found` | Pastikan `ANDROID_HOME=C:\Android\Sdk` (atau buat `src-tauri/gen/android/local.properties` berisi `sdk.dir=C\:\\Android\\Sdk`) |
| `Failed to install ... platform 37` | Jalankan perintah `sdkmanager` di atas |
| `linker 'aarch64-linux-android-clang' not found` | NDK belum terdeteksi; pastikan `ndk;28.2.13676358` ada dan `ndkVersion` sesuai |
| Build Rust lambat / disk penuh | Target `src-tauri/target/aarch64-linux-android/` bisa dihapus kapan saja; build ulang akan dibuat lagi |
| App terpasang tapi layar putih | Cek `adb logcat | Select-String "RustWebView|chromium|Tauri"`; pastikan `npm run build` menghasilkan `dist/` |
