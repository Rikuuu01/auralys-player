# Auralys Music Player (Windows Desktop)

Aplikasi pemutar musik desktop Windows kustom berbasis **Rust + React + Tauri v2**. Menggunakan arsitektur ekstraksi stream audio langsung dari YouTube Music (InnerTube API) seperti yang digunakan oleh Auralys & Metrolist.

---

## Fitur yang Sudah Terimplementasi

1. **Beranda ala Spotify (Home Shelves)**:
   - **Sering Diputar**: lagu yang paling sering diputar (dihitung otomatis dari riwayat putar di perangkat, dengan badge jumlah putaran).
   - **Terakhir Diputar**: lagu yang terakhir diputar untuk lanjut mendengarkan.
   - **Rekomendasi Untukmu**: rak lagu dari YouTube Music yang berganti suasana tiap 6 jam (gabungan dua seed pencarian + urutan diacak) sehingga tidak itu-itu saja.
   - Semua riwayat putar disimpan lokal di `localStorage` (`auralys_play_stats_v1`).

2. **Pencarian Musik Interaktif (Search) + Riwayat Pencarian**:
   - Pencarian real-time untuk judul lagu, artis, atau album.
   - **Pencarian Terakhir**: kata kunci yang pernah dicari tersimpan otomatis (maks. 12, tanpa duplikat) di `localStorage` (`auralys_search_history_v1`); bisa diklik untuk mencari ulang, dihapus satu per satu, atau dihapus semua.
   - Hasil pencarian menampilkan daftar lagu dengan thumbnail, durasi, dan nama penyanyi.
   - Dukungan tombol favorit / suka (Heart).

3. **Media Player Bar (Persistent Bottom Player)**:
   - Panel pemutar audio di bagian bawah dengan efek glassmorphism modern.
   - Kontrol pemutaran: Putar / Jeda (*Play / Pause*), Lagu Berikutnya (*Next*), Lagu Sebelumnya (*Previous*).
   - Pengaturan antrean: Acak lagu (*Shuffle*), Ulangi (*Repeat One / Repeat All*).
   - *Interactive Seekbar*: Menampilkan durasi berjalan (`m:ss`), total durasi lagu, dan slider untuk lompat ke detik tertentu.
   - *Volume Slider*: Pengaturan volume suara real-time beserta tombol bisu (*Mute / Unmute*).

4. **Sistem Antrean (Queue List)**:
   - Tab antrean di dalam pemutar layar penuh untuk melihat dan memilih daftar lagu yang akan diputar selanjutnya.
   - Auto-advance: otomatis memutar lagu berikutnya saat lagu yang sedang diputar selesai.

5. **Navigasi Dock & Halaman Kamu (Profil)**:
   - Navigasi utama hanya punya tiga tujuan: **Beranda**, **Pencarian**, dan **Kamu** (tab antrean di navigasi utama sudah dihapus).
   - Di ponsel, navigasi tampil sebagai dock kapsul mengambang di atas mini player dengan pill aktif bergaya kaca.
   - Halaman **Kamu** menampilkan profil lokal, statistik (total lagu diputar, jumlah favorit, riwayat pencarian), daftar **Favorit Kamu**, dan **Sering Diputar**.

6. **Rust Backend (InnerTube Extraction)**:
   - `search_music`: Query ke endpoint `https://music.youtube.com/youtubei/v1/search` (Client `WEB_REMIX`).
   - `get_stream_url`: Ekstraksi stream audio langsung dari `https://www.youtube.com/youtubei/v1/player` dengan fallback multi-client (`VISIONOS` → `ANDROID_VR` → `IOS`), menghasilkan URL audio HTTPS langsung (`googlevideo.com`) berformat AAC/Opus. Proxy lokal `127.0.0.1` meneruskan stream dengan retry URL segar bila token kedaluwarsa.

7. **Pemutaran di Background (Android & iOS)**:
   - Android: foreground service `PlaybackService` + wake lock + notifikasi media (tombol Sebelumnya / Putar-Jeda / Berikutnya) menjaga audio WebView tetap jalan saat aplikasi di background atau layar terkunci. `MainActivity.onPause()` langsung me-resume WebView agar Chromium tidak menghentikan audio.
   - iOS: `UIBackgroundModes: audio` + `AVAudioSession` kategori `playback`, elemen `<audio>` permanen di DOM, dan pemulihan otomatis bila WKWebView menjeda audio tanpa diminta (mis. saat pindah tab Pemutar/Lirik/Antrean atau kembali dari background).
   - Koreksi durasi iOS: AVFoundation membaca file AAC fMP4 dari `googlevideo` sebagai 2x durasi aslinya (lagu 3:33 terbaca 7:06 lalu hening setelah sampel terakhir). `get_stream_url` kini mengirim `audio_duration` asli (dari `approxDurationMs` / parameter `dur` URL), dan UI memakai durasi itu untuk total waktu, seekbar, MediaSession, serta berpindah lagu di akhir asli meskipun engine masih melaporkan sisa hening.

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
