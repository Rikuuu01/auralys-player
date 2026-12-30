# Auralys Music Player (Windows Desktop)

Aplikasi pemutar musik desktop Windows kustom berbasis **Rust + React + Tauri v2**. Menggunakan arsitektur ekstraksi stream audio langsung dari YouTube Music (InnerTube API) seperti yang digunakan oleh Auralys & Metrolist.

---

## Fitur yang Sudah Terimplementasi

1. **Beranda (Home Recommendations)**:
   - Menampilkan lagu-lagu rekomendasi / trending langsung dari YouTube Music secara otomatis saat aplikasi dibuka.
   - Kartu album visual lengkap dengan cover artwork, judul, nama artis, dan tombol quick-play.

2. **Pencarian Musik Interaktif (Search)**:
   - Pencarian real-time untuk judul lagu, artis, atau album.
   - Hasil pencarian menampilkan daftar lagu dengan thumbnail, durasi, dan nama penyanyi.
   - Dukungan tombol favorit / suka (Heart).

3. **Media Player Bar (Persistent Bottom Player)**:
   - Panel pemutar audio di bagian bawah dengan efek glassmorphism modern.
   - Kontrol pemutaran: Putar / Jeda (*Play / Pause*), Lagu Berikutnya (*Next*), Lagu Sebelumnya (*Previous*).
   - Pengaturan antrean: Acak lagu (*Shuffle*), Ulangi (*Repeat One / Repeat All*).
   - *Interactive Seekbar*: Menampilkan durasi berjalan (`m:ss`), total durasi lagu, dan slider untuk lompat ke detik tertentu.
   - *Volume Slider*: Pengaturan volume suara real-time beserta tombol bisu (*Mute / Unmute*).

4. **Sistem Antrean (Queue List)**:
   - Tab antrean untuk melihat dan memilih daftar lagu yang akan diputar selanjutnya.
   - Auto-advance: otomatis memutar lagu berikutnya saat lagu yang sedang diputar selesai.

5. **Rust Backend (InnerTube Extraction)**:
   - `search_music`: Query ke endpoint `https://music.youtube.com/youtubei/v1/search` (Client `WEB_REMIX`).
   - `get_stream_url`: Ekstraksi stream audio langsung dari `https://www.youtube.com/youtubei/v1/player` (Client `ANDROID_VR`), menghasilkan URL audio HTTPS langsung (`googlevideo.com`) berformat AAC/Opus tanpa terkena throttling / cipher blocker.

---

## Cara Menjalankan Aplikasi

### Mode Pengembangan (Hot-Reload Dev Server)
Jalankan perintah berikut di folder `auralys-player`:
```powershell
npm run tauri dev
```

### Menjalankan File Executable Langsung (.exe)
Binary hasil kompilasi sudah siap dan dapat langsung dijalankan di:
```powershell
.\src-tauri\target\debug\app.exe
```

### Build Rilis Produksi (.msi / installer mandiri)
```powershell
npm run tauri build
```

---

## iOS (tanpa Mac)

Project ini juga sudah disiapkan untuk build ke **iOS** lewat **GitHub Actions (runner macOS)** + install via **Sideloadly (Windows)** dengan Apple ID gratis:

- Workflow CI: `.github/workflows/ios-build.yml`
- Konfigurasi iOS: `src-tauri/Info.ios.plist` + `scripts/ios-patch.mjs`
- Panduan lengkap (bahasa Indonesia): [`docs/IOS-BUILD.md`](docs/IOS-BUILD.md)

## Android

Project juga bisa di-build menjadi **APK Android** langsung dari PC Windows ini (JDK 17 + Android SDK + NDK sudah terpasang):

```powershell
node node_modules/@tauri-apps/cli/tauri.js android build --apk --target aarch64
```

- Project Android: `src-tauri/gen/android/` (sudah di-kustomisasi: nama **Auralys**, ikon adaptif baru, tema gelap, edge-to-edge + safe area native, izin HTTP lokal untuk proxy stream)
- Panduan lengkap (bahasa Indonesia): [`docs/ANDROID-BUILD.md`](docs/ANDROID-BUILD.md)
