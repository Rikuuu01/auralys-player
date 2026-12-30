# Build Auralys untuk iOS tanpa Mac

Panduan ini menjelaskan cara mengubah `auralys-player` (Tauri v2 + React + Rust) menjadi aplikasi iOS (`.ipa`) **tanpa komputer Mac** dan **tanpa akun Apple Developer berbayar**.

Alurnya:

```
Windows (kode + git)  →  GitHub Actions (runner macOS milik GitHub)  →  artifact .ipa (unsigned)
      →  Sideloadly di Windows (sign dengan Apple ID gratis)  →  iPhone
```

> Kenapa harus lewat macOS? Semua perintah `tauri ios ...` (compile Swift/ObjC + Rust untuk iOS, `xcodebuild`, packaging `.ipa`) hanya tersedia di macOS. Di folder ini, bagian macOS-nya dikerjakan otomatis oleh runner `macos-latest` di GitHub Actions.

---

## Apa saja yang sudah disiapkan di folder ini

| File | Fungsi |
|---|---|
| `.github/workflows/ios-build.yml` | Workflow GitHub Actions: init project iOS, build `.ipa` unsigned, upload sebagai artifact |
| `src-tauri/Info.ios.plist` | Konfigurasi iOS: nama aplikasi di home screen, `UIBackgroundModes: audio`, izin ATS untuk proxy lokal `127.0.0.1` |
| `scripts/ios-patch.mjs` | Dipanggil workflow setelah `tauri ios init`: mengatur `AVAudioSession` kategori `playback` di `main.mm` (agar musik jalan saat layar terkunci), menambahkan `AVFoundation.framework` ke `project.yml` lalu regenerate project Xcode via `xcodegen`, dan mengganti ikon iOS dari `src-tauri/icons/icon.png` |
| `src-tauri/Cargo.toml` | `crate-type` ditambah `staticlib` + `cdylib` (syarat build mobile Tauri) |
| `src/App.tsx` | Integrasi **Media Session API** (metadata + tombol play/pause/next/prev/seek di lock screen), dan penyesuaian volume untuk iOS (iOS mengabaikan `audio.volume`, jadi slider volume disembunyikan dan mute memakai flag `muted`) |
| `index.html` | `viewport-fit=cover` untuk layar ber-notch |
| `src-tauri/.gitignore` | `gen/apple` diabaikan karena dibuat ulang oleh CI |

`src-tauri/gen/apple` (project Xcode) **tidak perlu ada di repo** — workflow membuatnya otomatis lewat `npx tauri ios init --ci`.

---

## Prasyarat

1. **Akun GitHub** (gratis).
2. **Git** di Windows. Belum ada? Install dari <https://git-scm.com/download/win>.
3. **iPhone** dengan iOS 15 atau lebih baru + kabel USB.
4. **Windows**: install **Apple Devices** (dari Microsoft Store) atau **iTunes** (versi non-Microsoft Store) supaya driver iPhone terbaca, lalu install **Sideloadly** dari <https://sideloadly.io> (tersedia untuk Windows 64-bit).
5. **Apple ID gratis** (akun iCloud biasa). Tidak perlu bayar $99.

---

## Langkah 1 — Push folder `auralys-player` ke GitHub

Workflow mengasumsikan **root repository = isi folder `auralys-player`** (jadi `package.json` ada di root repo, dan `.github/workflows/ios-build.yml` ikut terkirim).

> Jangan push folder `Auralys-analyzed` secara keseluruhan: isinya ada `Auralys-4.3.5.apk`, installer `.msi`, `classes*.dex`, dan `msi_extracted/` milik aplikasi pihak lain — ukurannya besar dan tidak ada gunanya untuk build iOS.

1. Buat repository baru yang **kosong** di GitHub (tanpa README/.gitignore), misal `auralys-player`.
   - **Public** = menit runner macOS GitHub gratis tanpa batas kuota (cukup untuk build personal).
   - **Private** = memakai kuota menit gratis akun GitHub (menit macOS dihitung berkali lipat dan cepat habis); kalau privat, alternatif gratisnya lihat bagian [Alternatif runner](#alternatif-runner-macos-gratis-lain).
2. Buka PowerShell di folder `auralys-player`:

```powershell
cd F:\AllProject\Auralys-analyzed\auralys-player

git init
git add .
git commit -m "Initial commit: Auralys Tauri app"
git branch -M main
git remote add origin https://github.com/<USERNAME>/auralys-player.git
git push -u origin main
```

Cek dulu `git status` sebelum commit: pastikan `node_modules/`, `dist/`, `src-tauri/target/`, dan `src-tauri/gen/apple/` **tidak** ikut (sudah diatur `.gitignore`). Kalau ada folder `Auralys-analyzed` lain di atasnya, `cd` ke `auralys-player` dulu seperti di atas.

---

## Langkah 2 — Jalankan build di GitHub Actions

1. Buka repo di GitHub → tab **Actions**.
2. Pilih workflow **iOS Build (unsigned IPA)** → klik **Run workflow** → **Run workflow**.
   - Workflow juga otomatis jalan kalau kamu push tag `ios-v*` (mis. `git tag ios-v1 && git push --tags`).
3. Tunggu ±10–20 menit (build pertama paling lama karena compile Rust dari nol; build berikutnya lebih cepat berkat cache).
4. Kalau sudah hijau ✅, buka halaman run tersebut → bagian **Artifacts** → unduh **`auralys-ios-unsigned-ipa`** (berisi `Auralys-unsigned.ipa`).

Kalau gagal, buka step yang merah untuk melihat log. Bagian yang paling mungkin bermasalah saat pertama kali ada di bagian [Troubleshooting](#troubleshooting).

---

## Langkah 3 — Install ke iPhone dengan Sideloadly (Windows)

1. Colok iPhone ke PC, pilih **Trust This Computer** di iPhone.
2. Buka **Sideloadly**.
3. Drag file `Auralys-unsigned.ipa` ke kotak **IPA**.
4. Isi **Apple ID** kamu (akun gratis biasa).
5. Klik **Start**. Kalau diminta password Apple ID / kode 2FA, masukkan.
6. Setelah selesai, di iPhone: **Settings → General → VPN & Device Management** → pilih profil developer (Apple ID kamu) → **Trust**.
7. (iOS 16+) Aktifkan **Developer Mode**: **Settings → Privacy & Security → Developer Mode → On** → restart iPhone.
8. Buka app **Auralys** di home screen.

### Masa berlaku 7 hari

Apple ID gratis hanya memberi profil provisioning **7 hari**. Setelah lewat, app tidak mau dibuka — tinggal ulangi Langkah 3 dengan `.ipa` yang sama (atau build baru) untuk re-sign. Maksimal 3 app dari Apple ID gratis aktif bersamaan.

Kalau nanti mau lebih praktis (TestFlight, tidak expired tiap 7 hari, bisa dibagikan): perlu **Apple Developer Program ($99/tahun)**. Untuk itu, tambahkan secret signing di repo lalu ubah step build menjadi build signed (lihat bagian [Naik ke akun berbayar](#naik-ke-akun-berbayar-testflight--app-store)).

---

## Mengganti nama aplikasi & ikon

- **Nama di home screen**: ubah `CFBundleDisplayName` di `src-tauri/Info.ios.plist` (sekarang `Auralys`).
- **Ikon**: ganti `src-tauri/icons/icon.png`. File saat ini 512×512; idealnya ganti dengan PNG **1024×1024** (kuadrat, tanpa transparansi) supaya ikon iOS tajam. `scripts/ios-patch.mjs` akan meng-generate ulang semua ukuran AppIcon dari file itu saat build (memakai `sips` di macOS).
- **Bundle ID**: `com.kuri.music` di `src-tauri/tauri.conf.json` (`identifier`). Boleh diganti, tapi bebas saja untuk sideload.
- **Nama di dalam aplikasi**: teks `Kuri Music` ada di `src/App.tsx` (kelas `brand-name`) dan `<title>` di `index.html`. Di layar HP wordmark ini disembunyikan (hanya ikon), jadi yang terlihat di iPhone adalah nama dari `CFBundleDisplayName` (`Auralys`).

---

## Tampilan iOS (yang sudah dirapikan)

Layout HP (lebar ≤ 820px) sekarang punya tampilan sendiri, desktop tidak berubah:

- **Safe area**: padding atas/bawah mengikuti notch/Dynamic Island dan home indicator (`env(safe-area-inset-*)`), termasuk di sidebar, player bar, expanded player, lirik, dan antrean. Status bar dipaksa terang (`UIStatusBarStyleLightContent`) dan seluruh UI gelap (`UIUserInterfaceStyle: Dark`, termasuk keyboard).
- **Navigasi**: sidebar 240px berubah menjadi tab bar atas (ikon + Beranda / Pencarian / Antrean); header hanya berisi kotak pencarian (font 16px agar iOS tidak auto-zoom saat mengetik).
- **Daftar lagu**: grid 2 kolom dengan badge play selalu terlihat (karena tidak ada hover di layar sentuh), baris lagu dengan area sentuh lebih besar.
- **Mini player bawah**: tinggi 64px + safe area, berisi artwork, judul/artis, tombol prev/play/next, dan garis progres tipis di tepi atas. Seekbar, shuffle/repeat/autoplay, volume, dan tombol antrean/lirik pindah ke expanded player (volume memang diatur tombol fisik iPhone).
- **Expanded player**: top bar 2 baris (Tutup + Lagu/Video + Favorit, lalu tab Pemutar / Lirik / Antrean), artwork menyesuaikan tinggi layar, kontrol utama tetap muat dalam satu baris, dan bisa di-scroll bila layar sangat pendek.
- **Lirik**: header lagu ringkas (artwork kecil + judul + prev/play/next + seekbar), bar pemilih provider bisa digeser horizontal, ukuran lirik disesuaikan.
- **Sentuhan**: efek hover yang "nyangkut" di iOS dinonaktifkan (`@media (hover: none)`), diganti feedback `:active`; slider punya area sentuh lebih tinggi; teks tidak bisa diseleksi, tap-highlight dihilangkan.

> Catatan: perubahan visual ada di `src/App.css` (blok `@media (max-width: 820px)` dan `@media (hover: none)` di bagian paling bawah), `src/index.css`, `src/App.tsx`, dan `src-tauri/Info.ios.plist`. Setelah mengubah tampilan, push ke GitHub lalu jalankan ulang workflow untuk mendapat IPA baru.

---

## Batasan & hal yang perlu dites di iPhone fisik

1. **Audio saat layar terkunci / app di background**
   Sudah dikonfigurasi: `UIBackgroundModes: audio` (Info.ios.plist) + `AVAudioSession` kategori `playback` (patch `main.mm`). Tapi audio diputar oleh elemen `<audio>` di dalam WKWebView. Di iOS, WebKit kadang menghentikan audio web saat app benar-benar di background/terkunci di beberapa versi iOS. **Tes dulu**: putar lagu → kunci layar → tunggu 1–2 menit → cek masih jalan atau tidak. Kalau putus, langkah berikutnya adalah memindahkan playback ke `AVPlayer` native (perubahan besar; WKWebView hanya untuk UI).
2. **Kontrol lock screen** memakai Media Session API (`navigator.mediaSession`). Dukungan di WKWebView bervariasi antar versi iOS; di Safari biasa berfungsi penuh.
3. **Volume**: tombol volume fisik iPhone yang mengatur volume (iOS mengabaikan `audio.volume`), slider volume disembunyikan di iOS.
4. **Autoplay lagu berikutnya** setelah lagu selesai butuh `audio.play()` tanpa gesture. Karena pemutaran pertama dipicu tap user, biasanya lanjut; kalau iOS memblokir, perlu penyesuaian.
5. **Tampilan**: layout HP sudah dirapikan (lihat bagian "Tampilan iOS" di atas) dan dites di viewport 375×667 & 390×844, tapi tetap perlu dicek di iPhone fisik — terutama orientasi landscape (iPhone Pro Max landscape masih memakai layout desktop) dan video mode.
6. **App Store**: aplikasi yang mengekstrak stream YouTube Music kemungkinan besar **ditolak App Store** (kebijakan hak cipta/ToS YouTube). Jalur sideload / TestFlight internal adalah cara realistis untuk pemakaian pribadi. Gunakan hanya untuk penggunaan pribadi.
7. **Video mode** memutar video lewat proxy lokal yang sama; di iOS perilakunya belum dites dan kemungkinan perlu penyesuaian (inline playback/fullscreen).

---

## Troubleshooting

| Gejala | Penyebab & solusi |
|---|---|
| Step `Initialize iOS project` gagal: `xcodegen: command not found` | Step `brew install xcodegen` gagal / runner tidak punya Homebrew. Cek log step tersebut; biasanya cukup re-run workflow. |
| Error `Signing for ... requires a development team` | Pastikan build memakai `--no-sign` (sudah ada di workflow). Jangan pakai `--export-method` untuk build unsigned. |
| Step `Build unsigned IPA` gagal saat compile Rust (`ring`/`aws-lc-rs`) | Biasanya karena target belum terpasang atau cache rusak. Hapus cache Rust di tab Actions → Caches, lalu re-run. |
| `No main.mm found` di `ios-patch.mjs` | Struktur template Tauri berubah (versi CLI baru). Cek isi `src-tauri/gen/apple` di log artifact / update path di `scripts/ios-patch.mjs`. |
| App terpasang tapi layar putih / gagal ambil data | Biasanya ATS atau proxy lokal. Cek `NSAppTransportSecurity` & `UIBackgroundModes` di step `Verify Info.plist keys`. Pastikan `Info.ios.plist` ter-merge (lihat log step itu). |
| Lagu tidak mau mulai (tapi UI muncul) | Cek apakah `http://127.0.0.1:<port>/stream?...` bisa dimuat di WKWebView. `NSAllowsArbitraryLoads` + `NSAllowsLocalNetworking` seharusnya cukup. Kalau tidak, langkah berikutnya adalah menyajikan audio lewat skema kustom atau mengubah proxy. |
| Sideloadly: `Unable to connect to device` | Pastikan Apple Devices/iTunes terinstall, kabel data (bukan kabel charge-only), dan Trust This Computer sudah diklik. |
| App langsung tertutup setelah dibuka | Lihat **Settings → Privacy & Security → Analytics & Improvements → Analytics Data** untuk crash log, atau colok ke PC dan lihat Console. Sering karena Info.plist/entitlement atau audio session. |
| Sideloadly: `Provisioning profile doesn't include ...` | Apple ID gratis tidak mendukung capability tertentu (mis. Push Notifications). Fitur yang dipakai saat ini hanya background audio — didukung. |

---

## Alternatif runner macOS gratis lain

Kalau repo harus **private** dan kuota GitHub Actions habis:

- **Codemagic** (<https://codemagic.io>) — ada kuota Mac gratis per bulan untuk individu; bisa menjalankan script yang sama (`npm ci`, `tauri ios init`, `tauri ios build --no-sign`).
- **Rent cloud Mac** (MacinCloud, Scaleway Mac mini, AWS EC2 Mac) — bayar per jam; bisa SSH dan jalankan perintah `tauri ios init/build` persis seperti di workflow.
- **Workflow di repo ini bisa dipindah hampir mentah-mentah** ke layanan CI lain karena isinya hanya shell steps.

---

## Naik ke akun berbayar (TestFlight / App Store)

Kalau suatu saat punya Apple Developer Program ($99/tahun):

1. Buat App ID + profil provisioning (App Store / Ad Hoc) di Apple Developer / App Store Connect.
2. Ekspor sertifikat distribusi jadi `.p12` + password, dan profil provisioning jadi `.mobileprovision`; ubah ke base64 dan simpan sebagai **GitHub Secrets** (`IOS_CERTIFICATE`, `IOS_CERTIFICATE_PASSWORD`, `IOS_MOBILE_PROVISION`, `APPLE_TEAM_ID`, serta API key App Store Connect untuk upload otomatis).
3. Di workflow, set environment variable `APPLE_DEVELOPMENT_TEAM` (dan `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_PROVISIONING_PROFILE` sesuai dokumentasi signing Tauri), lalu ganti step build menjadi build signed (hapus `--no-sign`):

```bash
npx tauri ios build --ci --export-method app-store-connect --target aarch64
```

4. Untuk TestFlight, upload `.ipa` dengan `xcrun altool`/`notarytool` atau aplikasi **Transporter** di Windows/Mac, atau langsung dari CI dengan `APPLE_API_KEY`, `APPLE_API_ISSUER`, `APPLE_API_KEY_PATH`.

> Ingat: untuk App Store, kebijakan konten YouTube tetap jadi risiko penolakan terbesar — bukan masalah teknis.

---

## Referensi

- Tauri v2 iOS: <https://tauri.app/start/prerequisites/#ios> dan <https://tauri.app/distribute/app-store/>
- GitHub Actions macOS runners: <https://docs.github.com/actions/using-github-hosted-runners/about-github-hosted-runners>
- Sideloadly: <https://sideloadly.io>
- Apple Developer Program: <https://developer.apple.com/programs/>
