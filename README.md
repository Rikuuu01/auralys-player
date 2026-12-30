# Auralys Music Player (Windows Desktop)

Aplikasi pemutar musik desktop Windows kustom berbasis **Rust + React + Tauri v2**. Menggunakan arsitektur ekstraksi stream audio langsung dari YouTube Music (InnerTube API) seperti yang digunakan oleh Auralys & Metrolist.

---

## Fitur yang Sudah Terimplementasi

1. **Beranda ala YouTube Music (Trending & Rak Tematik)**:
   - **Chip suasana & genre**: Semua, Galau, Santai, Semangat, Fokus, Tidur, Pop, Dangdut, K-Pop, Indo, Global — tiap chip memuat rak lagu sendiri lewat pencarian YouTube Music (di-cache selama sesi).
   - **Trending 20 Indonesia**: tangga lagu *Trending* resmi YouTube Music (diambil dari halaman Tangga Lagu `FEmusic_charts` + playlist chart regional, bukan query pencarian) dengan kartu berperingkat #1–#20 dan tombol **Putar semua**.
   - **Rak resmi & tematik**: chart **Video Musik Teratas Harian - Indonesia**, **Rilis Baru**, **Populer di Indonesia**, **Dangdut Trending**, **K-Pop Trending**, **Top Global Hits** — semuanya bisa diputar langsung.
   - **Sering Diputar** & **Terakhir Diputar**: berdasarkan riwayat putar lokal (`auralys_play_stats_v1`), dengan badge jumlah putaran.
   - Feed di-cache di `localStorage` (`auralys_home_feed_v2`) agar beranda langsung tampil saat dibuka; ada fallback ke `get_home_songs` lama bila feed baru gagal.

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
   - Di ponsel, navigasi tampil sebagai dock di **dasar layar** (di bawah mini player). Mini player melayang tepat di atas dock dengan sudut membulat; konten diberi ruang bawah agar tidak tertutup keduanya.
   - Halaman **Kamu** menampilkan profil lokal, statistik (total lagu diputar, jumlah favorit, riwayat pencarian), daftar **Favorit Kamu**, dan **Sering Diputar**.

6. **Lirik Sinkron ala Apple Music**:
   - Transisi baris aktif yang mulus: tipografi tiap baris identik di semua state (tanpa reflow/lompatan saat berganti baris), penekanan lewat `transform: scale()` + `opacity` + sapuan kata-per-kata, dan baris jauh memudar/blur bertahap.
   - Auto-scroll memakai animasi rAF dengan easing `easeOutCubic` (bukan `scroll-behavior: smooth`), jadi baris aktif selalu mendarat tepat di tengah; gulir manual (wheel/sentuhan) langsung mengambil alih, memunculkan pill **Kembali ke Lirik Aktif**, lalu kembali otomatis setelah 4 detik.
   - Satu ambang waktu (`LYRIC_ACTIVE_LEAD = 0.15s`) untuk rAF, `timeupdate`, dan klik baris — tidak ada kedipan dua baris; baris di-memo (`React.memo`) sehingga hanya baris sekitar yang dirender ulang; span kata selalu ada di DOM dan progress-nya ditulis langsung ke CSS variable (60/120fps, aman di HP).

7. **Rust Backend (InnerTube Extraction)**:
   - `search_music`: Query ke endpoint `https://music.youtube.com/youtubei/v1/search` (Client `WEB_REMIX`).
   - `get_home_feed`: Mengambil chart resmi dari `https://music.youtube.com/youtubei/v1/browse` (`FEmusic_charts`, lalu playlist chart regional) dan rak tematik paralel; mengembalikan `{ trending, trending_title, shelves }`.
   - `get_stream_url`: Ekstraksi stream audio langsung dari `https://www.youtube.com/youtubei/v1/player` dengan fallback multi-client (`VISIONOS` → `ANDROID_VR` → `IOS`), menghasilkan URL audio HTTPS langsung (`googlevideo.com`) berformat AAC/Opus. Proxy lokal `127.0.0.1` meneruskan stream dengan retry URL segar bila token kedaluwarsa.

8. **Pemutaran di Background (Android & iOS)**:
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
