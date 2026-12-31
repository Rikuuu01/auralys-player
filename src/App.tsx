import React, { useState, useEffect, useLayoutEffect, useRef, useMemo, useCallback } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  configureTabBar,
  getTabBarInsets,
  hideTabBar,
  onTabSelected,
  removeTabBar,
  selectTab,
  setAppearance,
  showTabBar,
  type TabItem,
} from "@sosweetham/tauri-plugin-system-components-api";
import {
  Play,
  Pause,
  SkipBack,
  SkipForward,
  Volume2,
  VolumeX,
  Volume1,
  Shuffle,
  Repeat,
  Repeat1,
  Search,
  Home,
  ListMusic,
  Heart,
  Music2,
  Loader2,
  Radio,
  AlertCircle,
  X,
  ChevronDown,
  Maximize2,
  Film,
  Mic2,
  AlignLeft,
  Sparkles,
  TrendingUp,
  History,
  Clock,
  Trash2,
  UserRound,
  Settings,
  Check,
  Infinity as InfinityIcon,
} from "lucide-react";
import "./App.css";

interface Song {
  id: string;
  title: string;
  artist: string;
  thumbnail: string;
}

interface StreamResult {
  audio_url: string;
  video_url?: string;
  has_video: boolean;
  /** Durasi asli lagu (detik) dari katalog; 0/undefined kalau tidak diketahui. */
  audio_duration?: number;
}

export interface SyllableWord {
  text: string;
  time: number;
  endTime?: number;
}

export interface LyricLine {
  time: number;
  endTime?: number;
  text: string;
  syllables?: SyllableWord[];
}

export interface LyricsData {
  id?: number;
  track_name?: string;
  artist_name?: string;
  plain_lyrics?: string;
  synced_lyrics?: string;
  instrumental: boolean;
  provider?: string;
}

export function parseLrc(lrc?: string): LyricLine[] {
  if (!lrc) return [];
  const rawLines = lrc.split("\n");
  const tempLines: { time: number; rawText: string }[] = [];
  const lineTagRegex = /\[(\d{2}):(\d{2})\.(\d{2,3})\]/g;

  for (const line of rawLines) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    let match;
    const timestamps: number[] = [];
    while ((match = lineTagRegex.exec(trimmed)) !== null) {
      const min = parseInt(match[1], 10);
      const sec = parseInt(match[2], 10);
      const ms = match[3].length === 2 ? parseInt(match[3], 10) * 10 : parseInt(match[3], 10);
      timestamps.push(min * 60 + sec + ms / 1000);
    }
    const cleanText = trimmed.replace(/\[\d{2}:\d{2}\.\d{2,3}\]/g, "").trim();
    if (timestamps.length > 0 && cleanText) {
      for (const t of timestamps) {
        tempLines.push({ time: t, rawText: cleanText });
      }
    }
  }

  tempLines.sort((a, b) => a.time - b.time);

  const result: LyricLine[] = [];

  for (let i = 0; i < tempLines.length; i++) {
    const item = tempLines[i];
    const nextTime = i + 1 < tempLines.length ? tempLines[i + 1].time : item.time + 5;
    const lineDuration = Math.max(0.6, Math.min(nextTime - item.time, 9));
    const lineEndTime = item.time + lineDuration;

    // Check for explicit syllable timestamps like <00:15.20>word or <15.20>word
    const sylTagRegex = /<(\d{2}:)?(\d{2})\.(\d{2,3})>([^<]+)/g;
    let sylMatch;
    const explicitSyllables: SyllableWord[] = [];

    while ((sylMatch = sylTagRegex.exec(item.rawText)) !== null) {
      const min = sylMatch[1] ? parseInt(sylMatch[1].replace(":", ""), 10) : 0;
      const sec = parseInt(sylMatch[2], 10);
      const ms = sylMatch[3].length === 2 ? parseInt(sylMatch[3], 10) * 10 : parseInt(sylMatch[3], 10);
      const wordTime = min * 60 + sec + ms / 1000;
      const wordText = sylMatch[4].trim();
      if (wordText) {
        explicitSyllables.push({
          text: wordText,
          time: wordTime,
        });
      }
    }

    let syllables: SyllableWord[] = [];
    const plainText = item.rawText.replace(/<[^>]+>/g, "").trim();

    if (explicitSyllables.length > 0) {
      for (let s = 0; s < explicitSyllables.length; s++) {
        const nextWordTime =
          s + 1 < explicitSyllables.length ? explicitSyllables[s + 1].time : lineEndTime;
        explicitSyllables[s].endTime = nextWordTime;
      }
      syllables = explicitSyllables;
    } else if (plainText) {
      // Generate intelligent syllable / word timings weighted across singing duration
      const words = plainText.split(/\s+/).filter((w) => w.length > 0);
      if (words.length > 0) {
        const totalWeight = words.reduce((acc, w) => acc + Math.max(w.length, 2), 0);
        let curTime = item.time;
        const activeSingDuration = lineDuration * 0.92;

        syllables = words.map((w) => {
          const weight = Math.max(w.length, 2);
          const dur = (weight / totalWeight) * activeSingDuration;
          const start = curTime;
          const end = start + dur;
          curTime = end;
          return {
            text: w,
            time: start,
            endTime: end,
          };
        });
      }
    }

    result.push({
      time: item.time,
      endTime: lineEndTime,
      text: plainText || item.rawText,
      syllables,
    });
  }

  return result;
}

// ===== Sinkronisasi lirik yang mulus (ala Apple Music) =====
// Satu ambang waktu untuk semua sumber (rAF, timeupdate, klik baris) supaya
// indeks baris aktif tidak pernah saling bertabrakan di batas pergantian baris.
const LYRIC_ACTIVE_LEAD = 0.15;

function findActiveLyricIndex(lines: LyricLine[], time: number): number {
  const t = time + LYRIC_ACTIVE_LEAD;
  let lo = 0;
  let hi = lines.length - 1;
  let ans = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (lines[mid].time <= t) {
      ans = mid;
      lo = mid + 1;
    } else {
      hi = mid - 1;
    }
  }
  return ans;
}

// Sapuan isi kata-per-kata pada baris aktif. Ditulis langsung ke CSS custom
// property tiap kata tanpa re-render React supaya tetap 60/120fps.
function updateLyricWordSweep(lineEl: HTMLElement, time: number): void {
  const words = lineEl.querySelectorAll<HTMLElement>(".auralys-word");
  for (let w = 0; w < words.length; w++) {
    const el = words[w];
    const start = parseFloat(el.dataset.start || "0");
    const end = parseFloat(el.dataset.end || "0");
    const dur = Math.max(0.05, end - start);
    const p = Math.max(0, Math.min(1, (time - start) / dur));
    const s1 = p <= 0 ? -8 : p * 108 - 8;
    const s2 = p >= 1 ? 108 : s1 + 8;
    el.style.setProperty("--wp1", `${s1.toFixed(1)}%`);
    el.style.setProperty("--wp2", `${s2.toFixed(1)}%`);
  }
}

const formatLyricTooltipTime = (secs: number): string => {
  if (!Number.isFinite(secs)) return "0:00";
  const m = Math.floor(secs / 60);
  const s = Math.floor(secs % 60);
  return `${m}:${s < 10 ? "0" : ""}${s}`;
};

interface LyricLineRowProps {
  line: LyricLine;
  index: number;
  isActive: boolean;
  isPast: boolean;
  alpha: number;
  blur: number;
  scale: number;
  isActivating: boolean;
  onSelect: (lineTime: number) => void;
}

// Baris lirik di-memo: saat baris aktif berganti, hanya baris di sekitar
// baris aktif yang dirender ulang — bukan seluruh daftar lirik.
const LyricLineRow = React.memo(function LyricLineRow({
  line,
  index,
  isActive,
  isPast,
  alpha,
  blur,
  scale,
  isActivating,
  onSelect,
}: LyricLineRowProps) {
  const words = line.syllables && line.syllables.length > 0 ? line.syllables : null;
  return (
    <div
      id={`lyric-line-${index}`}
      className={`lyric-line ${isActive ? "active" : isPast ? "past" : "future"}`}
      style={
        {
          "--lyric-alpha": alpha,
          "--lyric-blur": `${blur}px`,
          "--lyric-scale": scale,
          ...(isActivating ? { animationDelay: `${Math.min(index, 18) * 0.035}s` } : {}),
        } as React.CSSProperties
      }
      onClick={() => onSelect(line.time)}
      title={`Lompat ke ${formatLyricTooltipTime(line.time)}`}
    >
      {words ? (
        <span className="syllable-wrapper">
          {words.map((syl, sIdx) => {
            const wordStart = syl.time;
            const wordEnd = syl.endTime ?? wordStart + 0.35;
            return (
              <React.Fragment key={sIdx}>
                <span className="auralys-word" data-start={wordStart} data-end={wordEnd}>
                  {syl.text}
                </span>
                {sIdx < words.length - 1 ? " " : ""}
              </React.Fragment>
            );
          })}
        </span>
      ) : (
        line.text
      )}
    </div>
  );
});

type TabType = "home" | "search" | "you";

// iOS (iPhone/iPad) ignores HTMLMediaElement.volume (hardware buttons control it),
// so the in-app volume slider is hidden there and mute uses the `muted` flag instead.
const IS_IOS =
  typeof navigator !== "undefined" &&
  (/iPad|iPhone|iPod/.test(navigator.userAgent) ||
    (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1));

// Native Liquid Glass tab bar only exists inside the Tauri iOS shell (a real
// UIKit UITabBar hosted over the WKWebView by tauri-plugin-system-components).
// Plain web preview, Android and desktop keep the HTML sidebar/dock instead.
const HAS_TAURI_IOS = () =>
  IS_IOS && typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

// Tabs shown by the native iOS tab bar (SF Symbols). Same ids as TabType so
// taps can drive setActiveTab directly.
const NATIVE_TAB_ITEMS: TabItem[] = [
  { id: "home", title: "Beranda", sfSymbol: "house.fill" },
  { id: "search", title: "Pencarian", sfSymbol: "magnifyingglass" },
  { id: "you", title: "Kamu", sfSymbol: "person.crop.circle.fill" },
];

export function getHdThumbnail(url?: string): string {
  if (!url) return "";
  // Fix any stale 1080p URLs from previous cache
  let cleanUrl = url;
  if (cleanUrl.includes("=w1080") || cleanUrl.includes("=s1080")) {
    cleanUrl = cleanUrl.replace(/=w1080-h1080-l90-rj|=s1080/, "=w544-h544-l90-rj");
  }
  // Di iOS pakai thumbnail lebih kecil (320px) supaya memori gambar WebContent
  // tetap ringan — decode bitmap 544px untuk puluhan kartu bisa memicu jetsam.
  const googleSuffix = IS_IOS ? "=w320-h320-l90-rj" : "=w544-h544-l90-rj";
  if (cleanUrl.includes("googleusercontent.com")) {
    const idx = cleanUrl.indexOf("=");
    return idx !== -1 ? `${cleanUrl.substring(0, idx)}${googleSuffix}` : `${cleanUrl}${googleSuffix}`;
  }
  // Upgrade YouTube thumbnail to hqdefault (guaranteed on 100% of videos, idempotent)
  if (cleanUrl.includes("i.ytimg.com")) {
    const file = IS_IOS ? "mqdefault.jpg" : "hqdefault.jpg";
    return cleanUrl.replace(/\/(default|mqdefault|hqdefault|sddefault|maxresdefault)\.jpg.*/, `/${file}`);
  }
  return cleanUrl;
}

// Background layar pemutar memakai thumbnail resolusi sangat kecil (320x180).
// Saat di-stretch full-screen hasilnya sudah lembut tanpa perlu `filter: blur(80px)`
// yang sangat mahal di GPU/memori dan bisa mematikan proses WebContent iOS.
function getBackdropThumbnail(song: Song): string {
  if (song.id && /^[A-Za-z0-9_-]{11}$/.test(song.id)) {
    return `https://i.ytimg.com/vi/${song.id}/mqdefault.jpg`;
  }
  return getHdThumbnail(song.thumbnail);
}

// Android native bridge (injected by MainActivity through addJavascriptInterface).
// Keeps a foreground service + media notification alive while music is loaded so
// playback continues in the background, and forwards notification buttons to JS.
interface AuralysNativeBridge {
  setPlayback?: (playing: boolean, title: string, artist: string) => void;
  stopPlayback?: () => void;
}

function getNativeBridge(): AuralysNativeBridge | null {
  try {
    return (window as unknown as { AuralysNative?: AuralysNativeBridge }).AuralysNative ?? null;
  } catch {
    return null;
  }
}

// Durasi efektif lagu: durasi asli dari katalog sebagai batas atas.
// AVFoundation di iOS membaca file AAC fMP4 dari googlevideo sebagai 2x panjang
// aslinya (mis. lagu 3:33 terbaca 7:06), lalu memutar keheningan setelah sampel
// terakhir. Semua tampilan/seek/akhir-lagu memakai durasi efektif ini.
function computeEffectiveDuration(nativeDuration: number, expectedDuration: number): number {
  const nativeValid = Number.isFinite(nativeDuration) && nativeDuration > 0;
  if (expectedDuration > 0) {
    return nativeValid ? Math.min(nativeDuration, expectedDuration) : expectedDuration;
  }
  return nativeValid ? nativeDuration : 0;
}

// True bila durasi yang dilaporkan engine jauh melebihi durasi asli (kasus iOS 2x).
function isDurationInflated(nativeDuration: number, expectedDuration: number): boolean {
  if (expectedDuration <= 0) return false;
  if (!Number.isFinite(nativeDuration)) return true;
  return nativeDuration > expectedDuration + Math.max(2, expectedDuration * 0.1);
}

// Push current playback position to the OS Now Playing / lock screen UI.
function updateMediaSessionPosition(audio: HTMLAudioElement, effectiveDuration?: number) {
  if (typeof navigator === "undefined" || !("mediaSession" in navigator)) return;
  const ms = navigator.mediaSession;
  if (typeof ms.setPositionState !== "function") return;
  const dur =
    effectiveDuration !== undefined && effectiveDuration > 0
      ? effectiveDuration
      : audio.duration;
  if (!Number.isFinite(dur) || dur <= 0) return;
  try {
    ms.setPositionState({
      duration: dur,
      playbackRate: audio.playbackRate || 1,
      position: Math.min(Math.max(audio.currentTime, 0), dur),
    });
  } catch {
    // Some engines reject position updates while idle; harmless to ignore.
  }
}

const FALLBACK_ART_SVG =
  "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 120 120' width='100%25' height='100%25'%3E%3Crect width='120' height='120' rx='16' fill='%23191923'/%3E%3Cpath d='M44 38v36a11 11 0 1 1-7-10.2V44l28-6v28a11 11 0 1 1-7-10.2V32z' fill='%23ff6b4a' opacity='0.75'/%3E%3C/svg%3E";

const handleImageError = (e: React.SyntheticEvent<HTMLImageElement, Event>, originalUrl?: string) => {
  const img = e.currentTarget;
  const stage = parseInt(img.dataset.fallbackStage || "0", 10);
  img.dataset.fallbackStage = String(stage + 1);

  if (stage === 0) {
    if (img.src.includes("=w544") || img.src.includes("=w1080")) {
      img.src = img.src.replace(/=(w\d+|s\d+).*/, "=w120-h120-l90-rj");
      return;
    }
    if (img.src.includes("/hqdefault.jpg")) {
      img.src = img.src.replace("/hqdefault.jpg", "/mqdefault.jpg");
      return;
    }
    if (originalUrl && img.src !== originalUrl) {
      img.src = originalUrl;
      return;
    }
  } else if (stage === 1) {
    if (img.src.includes("googleusercontent.com")) {
      const idx = img.src.indexOf("=");
      if (idx !== -1) {
        img.src = `${img.src.substring(0, idx)}=s192`;
        return;
      }
    }
    if (img.src.includes("i.ytimg.com")) {
      img.src = img.src.replace(/\/.*default\.jpg.*/, "/default.jpg");
      return;
    }
  }

  // Gracefully fallback to modern music note placeholder SVG
  img.src = FALLBACK_ART_SVG;
};

// ===== Local library: frequently played songs & search history =====
interface SearchHistoryItem {
  query: string;
  at: number;
}

interface PlayStat {
  song: Song;
  count: number;
  lastPlayed: number;
}

const SEARCH_HISTORY_KEY = "auralys_search_history_v1";
const PLAY_STATS_KEY = "auralys_play_stats_v1";
const MAX_SEARCH_HISTORY = 12;
const MAX_PLAY_STATS = 200;
const SHELF_LIMIT = 12;

// ===== Sumber lirik (diatur dari Pengaturan) =====
export type LyricsProviderId = "auto" | "lrclib" | "netease" | "qq" | "kugou" | "lyricsovh";

interface LyricsProviderOption {
  id: LyricsProviderId;
  label: string;
  shortLabel: string;
  description: string;
  tag: string;
}

const LYRICS_PROVIDER_KEY = "auralys_lyrics_provider_v1";

const LYRICS_PROVIDERS: LyricsProviderOption[] = [
  {
    id: "auto",
    label: "Otomatis (Multi-Sumber)",
    shortLabel: "Otomatis",
    description:
      "Mencari dari semua sumber sekaligus, lalu memilih lirik tersinkron terbaik yang tersedia.",
    tag: "Disarankan",
  },
  {
    id: "lrclib",
    label: "LRCLIB",
    shortLabel: "LRCLIB",
    description: "Database lirik komunitas global dengan lirik tersinkron dan teks biasa.",
    tag: "Global",
  },
  {
    id: "netease",
    label: "NetEase Cloud Music",
    shortLabel: "NetEase",
    description: "Katalog luas lagu Asia dan Indonesia, umumnya dengan lirik tersinkron.",
    tag: "Asia",
  },
  {
    id: "qq",
    label: "QQ Music",
    shortLabel: "QQ Music",
    description: "Lirik tersinkron dari QQ Music, kuat untuk lagu Indonesia dan Mandarin.",
    tag: "Asia",
  },
  {
    id: "kugou",
    label: "Kugou Music",
    shortLabel: "Kugou",
    description: "Lirik tersinkron dari katalog Kugou Music.",
    tag: "Asia",
  },
  {
    id: "lyricsovh",
    label: "Lyrics.ovh",
    shortLabel: "Lyrics.ovh",
    description: "Cadangan lirik teks biasa (tidak tersinkron) untuk lagu internasional.",
    tag: "Cadangan",
  },
];

function loadLyricsProvider(): LyricsProviderId {
  try {
    const raw = localStorage.getItem(LYRICS_PROVIDER_KEY);
    if (raw && LYRICS_PROVIDERS.some((p) => p.id === raw)) {
      return raw as LyricsProviderId;
    }
  } catch {
    // ignore localStorage errors
  }
  return "auto";
}

function loadSearchHistory(): SearchHistoryItem[] {
  try {
    const raw = localStorage.getItem(SEARCH_HISTORY_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed
      .filter(
        (item): item is SearchHistoryItem =>
          !!item && typeof item.query === "string" && item.query.trim().length > 0
      )
      .map((item) => ({
        query: item.query.trim(),
        at: typeof item.at === "number" ? item.at : 0,
      }))
      .slice(0, MAX_SEARCH_HISTORY);
  } catch {
    return [];
  }
}

function loadPlayStats(): Record<string, PlayStat> {
  try {
    const raw = localStorage.getItem(PLAY_STATS_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object") return {};
    const result: Record<string, PlayStat> = {};
    for (const [id, value] of Object.entries<any>(parsed)) {
      const song = value?.song;
      if (
        song &&
        typeof song.id === "string" &&
        song.id === id &&
        typeof song.title === "string" &&
        typeof value.count === "number" &&
        value.count > 0
      ) {
        result[id] = {
          song: {
            id: song.id,
            title: song.title,
            artist: typeof song.artist === "string" ? song.artist : "",
            thumbnail: typeof song.thumbnail === "string" ? song.thumbnail : "",
          },
          count: Math.floor(value.count),
          lastPlayed: typeof value.lastPlayed === "number" ? value.lastPlayed : 0,
        };
      }
    }
    return result;
  } catch {
    return {};
  }
}

// ===== Snapshot sesi pemutaran (pemulihan setelah proses WebView dimuat ulang) =====
// Di iOS, proses WebContent WKWebView bisa dihentikan sistem saat memori/GPU
// tinggi; Tauri lalu memuat ulang halaman sehingga state React kembali ke
// beranda. Dengan snapshot ini lagu, antrean, dan posisi terakhir dipulihkan
// (dalam keadaan dijeda — ketuk putar untuk melanjutkan dari posisi itu).
const NOW_PLAYING_KEY = "auralys_now_playing_v1";

interface SavedNowPlaying {
  queue: Song[];
  currentIndex: number;
  currentTime: number;
  duration: number;
  savedAt: number;
}

function loadSavedNowPlaying(): SavedNowPlaying | null {
  try {
    const raw = localStorage.getItem(NOW_PLAYING_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw);
    if (!parsed || !Array.isArray(parsed.queue)) return null;
    const queue: Song[] = parsed.queue
      .filter(
        (song: any) =>
          song && typeof song.id === "string" && typeof song.title === "string"
      )
      .map((song: any) => ({
        id: song.id,
        title: song.title,
        artist: typeof song.artist === "string" ? song.artist : "",
        thumbnail: typeof song.thumbnail === "string" ? song.thumbnail : "",
      }));
    if (queue.length === 0) return null;
    const rawIndex = typeof parsed.currentIndex === "number" ? Math.floor(parsed.currentIndex) : 0;
    const currentIndex = Math.min(Math.max(0, rawIndex), queue.length - 1);
    return {
      queue,
      currentIndex,
      currentTime:
        typeof parsed.currentTime === "number" && parsed.currentTime > 0 ? parsed.currentTime : 0,
      duration:
        typeof parsed.duration === "number" && parsed.duration > 0 ? parsed.duration : 0,
      savedAt: typeof parsed.savedAt === "number" ? parsed.savedAt : 0,
    };
  } catch {
    return null;
  }
}

const SAVED_NOW_PLAYING = loadSavedNowPlaying();

// ===== Beranda ala YouTube Music: chart resmi + rak tematik + chip suasana =====
interface HomeShelf {
  id: string;
  title: string;
  subtitle: string;
  songs: Song[];
}

interface HomeFeed {
  trending: Song[];
  trending_title: string;
  shelves: HomeShelf[];
}

interface HomeChipQuery {
  title: string;
  subtitle: string;
  query: string;
}

interface HomeChip {
  id: string;
  label: string;
  queries: HomeChipQuery[];
}

const HOME_FEED_CACHE_KEY = "auralys_home_feed_v2";

function buildHomeChips(year: number): HomeChip[] {
  return [
    {
      id: "galau",
      label: "Galau",
      queries: [
        { title: "Lagu Galau Populer", subtitle: "Teman setia saat hati sedang sendu", query: "Lagu Galau Indonesia Populer" },
        { title: "Pop Balada Indonesia", subtitle: "Balada melankolis yang bikin hanyut", query: "Pop Balada Indonesia" },
        { title: "Dangdut Galau", subtitle: "Ambyar tapi tetap asyik", query: "Dangdut Sedih Lebay" },
      ],
    },
    {
      id: "santai",
      label: "Santai",
      queries: [
        { title: "Chill & Santai", subtitle: "Lagu santai untuk menemani harimu", query: "Lagu Santai Indonesia" },
        { title: "Akustik Pilihan", subtitle: "Gitar akustik dan suasana hangat", query: "Akustik Indonesia Populer" },
        { title: "Indie Indonesia", subtitle: "Karya indie lokal yang patut didengar", query: "Indie Indonesia Populer" },
      ],
    },
    {
      id: "semangat",
      label: "Semangat",
      queries: [
        { title: "Lagu Semangat", subtitle: "Bangkit dan lanjutkan langkahmu", query: "Lagu Semangat Indonesia" },
        { title: "Lagu Motivasi", subtitle: "Siraman semangat untuk hari yang panjang", query: "Lagu Motivasi" },
      ],
    },
    {
      id: "fokus",
      label: "Fokus",
      queries: [
        { title: "Fokus & Belajar", subtitle: "Lofi dan instrumental untuk konsentrasi", query: "Lofi Fokus Belajar" },
        { title: "Deep Work", subtitle: "Ambient tenang untuk bekerja", query: "Deep Work Music Focus" },
      ],
    },
    {
      id: "tidur",
      label: "Tidur",
      queries: [
        { title: "Menjelang Tidur", subtitle: "Musik lembut untuk tidur nyenyak", query: "Musik Relaksasi Tidur" },
        { title: "Tidur Nyenyak", subtitle: "Suara lembut penenang malam", query: "Musik Tidur Nyenyak" },
        { title: "Sleep Piano", subtitle: "Piano tenang penenang malam", query: "Sleep Piano Music" },
      ],
    },
    {
      id: "pop",
      label: "Pop",
      queries: [
        { title: "Pop Indonesia Terbaru", subtitle: "Pop lokal yang lagi ramai", query: `Pop Indonesia Terbaru ${year}` },
        { title: "Pop Hits Global", subtitle: "Hit pop dunia", query: `Pop Hits ${year}` },
      ],
    },
    {
      id: "dangdut",
      label: "Dangdut",
      queries: [
        { title: "Dangdut Terbaru", subtitle: "Dangdut pilihan yang lagi naik daun", query: `Dangdut Terbaru ${year}` },
        { title: "Dangdut Koplo", subtitle: "Koplo untuk suasana ramai", query: "Dangdut Koplo Populer" },
        { title: "Dangdut Galau", subtitle: "Ambyar tapi tetap asyik", query: "Dangdut Sedih Lebay" },
      ],
    },
    {
      id: "kpop",
      label: "K-Pop",
      queries: [
        { title: "K-Pop Trending", subtitle: "K-pop yang sedang tren", query: `K-Pop Trending ${year}` },
        { title: "K-Pop Hits", subtitle: "Hit K-pop sepanjang masa", query: "K-Pop Hits Terbaru" },
      ],
    },
    {
      id: "indo",
      label: "Indo",
      queries: [
        { title: "Hits Indonesia", subtitle: "Lagu Indonesia terbaru", query: `Lagu Indonesia Terbaru ${year}` },
        { title: "Populer Indonesia", subtitle: "Lagu yang paling banyak diputar", query: `Lagu Populer Indonesia ${year}` },
        { title: "Indie Indonesia", subtitle: "Karya indie lokal yang patut didengar", query: "Indie Indonesia Populer" },
      ],
    },
    {
      id: "global",
      label: "Global",
      queries: [
        { title: "Top Global Hits", subtitle: "Hit dunia yang sedang populer", query: "Top Hits Global" },
        { title: "Viral TikTok", subtitle: "Lagu yang viral di media sosial", query: `Viral TikTok Songs ${year}` },
        { title: "Global Top 50", subtitle: "Tangga lagu populer dunia", query: "Global Top 50 Songs" },
      ],
    },
  ];
}

const HOME_CHIPS = buildHomeChips(new Date().getFullYear());

function normalizeHomeSong(song: Song): Song {
  return { ...song, thumbnail: getHdThumbnail(song.thumbnail) };
}

function loadCachedHomeFeed(): HomeFeed | null {
  try {
    const raw = localStorage.getItem(HOME_FEED_CACHE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw);
    const feed = parsed && parsed.feed ? parsed.feed : parsed;
    if (!feed || !Array.isArray(feed.shelves)) return null;
    const shelves: HomeShelf[] = feed.shelves
      .filter((s: any) => s && typeof s.title === "string" && Array.isArray(s.songs))
      .map((s: any) => ({
        id: String(s.id || s.title),
        title: String(s.title),
        subtitle: typeof s.subtitle === "string" ? s.subtitle : "",
        songs: s.songs
          .filter((song: any) => song && typeof song.id === "string" && typeof song.title === "string")
          .map(normalizeHomeSong),
      }))
      .filter((s: HomeShelf) => s.songs.length > 0);
    const trending: Song[] = Array.isArray(feed.trending)
      ? feed.trending
          .filter((song: any) => song && typeof song.id === "string" && typeof song.title === "string")
          .map(normalizeHomeSong)
      : [];
    if (trending.length === 0 && shelves.length === 0) return null;
    return {
      trending,
      trending_title: typeof feed.trending_title === "string" ? feed.trending_title : "Trending di YouTube Music",
      shelves,
    };
  } catch {
    return null;
  }
}

const EMPTY_HOME_FEED: HomeFeed = {
  trending: [],
  trending_title: "Trending di YouTube Music",
  shelves: [],
};

export default function App() {
  const [activeTab, setActiveTab] = useState<TabType>("home");
  // iOS native Liquid Glass tab bar: "on" replaces the HTML dock with a real
  // UITabBar; inset is how much vertical space that bar occupies at the bottom.
  const [nativeTabBar, setNativeTabBar] = useState(false);
  const [nativeTabInset, setNativeTabInset] = useState(0);
  const [homeFeed, setHomeFeed] = useState<HomeFeed>(() => loadCachedHomeFeed() ?? EMPTY_HOME_FEED);
  const [isLoadingHome, setIsLoadingHome] = useState<boolean>(() => loadCachedHomeFeed() === null);
  const [activeHomeChip, setActiveHomeChip] = useState<string>("all");
  const [chipShelves, setChipShelves] = useState<Record<string, HomeShelf[]>>({});
  const [searchResults, setSearchResults] = useState<Song[]>([]);
  const [queue, setQueue] = useState<Song[]>(() => SAVED_NOW_PLAYING?.queue ?? []);
  const [currentIndex, setCurrentIndex] = useState<number>(() => SAVED_NOW_PLAYING?.currentIndex ?? -1);
  const currentSong = currentIndex >= 0 && currentIndex < queue.length ? queue[currentIndex] : null;
  const [searchQuery, setSearchQuery] = useState("");
  const [lastSearchQuery, setLastSearchQuery] = useState("");
  const [searchHistory, setSearchHistory] = useState<SearchHistoryItem[]>(() => loadSearchHistory());
  const [playStats, setPlayStats] = useState<Record<string, PlayStat>>(() => loadPlayStats());
  const [errorMessage, setErrorMessage] = useState<string | null>(null);

  const [isPlaying, setIsPlaying] = useState(false);
  const [isLoadingStream, setIsLoadingStream] = useState(false);
  const [isSearching, setIsSearching] = useState(false);
  const [currentTime, setCurrentTime] = useState(() => SAVED_NOW_PLAYING?.currentTime ?? 0);
  const [duration, setDuration] = useState(() => SAVED_NOW_PLAYING?.duration ?? 0);
  const [volume, setVolume] = useState(0.8);
  const [isMuted, setIsMuted] = useState(false);
  const [isShuffle, setIsShuffle] = useState(false);
  const [repeatMode, setRepeatMode] = useState<"off" | "all" | "one">("off");
  const [isAutoplayEnabled, setIsAutoplayEnabled] = useState(true);
  const [seedSong, setSeedSong] = useState<Song | null>(null);
  const [isLoadingAutoplay, setIsLoadingAutoplay] = useState(false);
  const [favorites, setFavorites] = useState<Set<string>>(new Set());
  const [isExpandedPlayerOpen, setIsExpandedPlayerOpen] = useState(false);
  const [expandedTab, setExpandedTab] = useState<"stage" | "lyrics" | "queue">("stage");
  const [lyricsActivationKey, setLyricsActivationKey] = useState(0);
  const [isLyricsActivating, setIsLyricsActivating] = useState(false);
  const [playerMode, setPlayerMode] = useState<"song" | "video">("song");
  const [currentStream, setCurrentStream] = useState<StreamResult | null>(null);

  const [lyricsData, setLyricsData] = useState<LyricsData | null>(null);
  const [parsedLyrics, setParsedLyrics] = useState<LyricLine[]>([]);
  const [isLoadingLyrics, setIsLoadingLyrics] = useState(false);
  const [activeLyricIndex, setActiveLyricIndex] = useState<number>(-1);
  const [isUserScrollingLyrics, setIsUserScrollingLyrics] = useState(false);
  const [lyricsProvider, setLyricsProvider] = useState<LyricsProviderId>(() => loadLyricsProvider());
  const [isSettingsOpen, setIsSettingsOpen] = useState(false);

  const audioRef = useRef<HTMLAudioElement | null>(null);
  const videoRef = useRef<HTMLVideoElement | null>(null);
  const miniVideoRef = useRef<HTMLVideoElement | null>(null);
  const parsedLyricsRef = useRef<LyricLine[]>([]);
  const lyricsContainerRef = useRef<HTMLDivElement | null>(null);
  const userScrollTimeoutRef = useRef<any>(null);
  const lyricsScrollAnimRef = useRef<number | null>(null);
  const lyricsProgrammaticScrollRef = useRef(false);
  const lyricsLastProgrammaticTopRef = useRef(-1);
  const handleNextRef = useRef<() => void>(() => {});
  const handlePreviousRef = useRef<() => void>(() => {});
  const autoplayReqIdRef = useRef<number>(0);
  // Playback reliability helpers
  const playReqIdRef = useRef(0);
  const loadingStreamRef = useRef(false);
  const unlockingAudioRef = useRef(false);
  const unlockSrcRef = useRef<string | null>(null);
  const currentSongRef = useRef<Song | null>(null);
  const activeSongRef = useRef<Song | null>(null);
  const queueRef = useRef<Song[]>([]);
  const currentIndexRef = useRef<number>(-1);
  const durationRef = useRef<number>(0);
  const displayedTimeRef = useRef<number>(0);
  // URL stream lagu asli yang sedang terpasang di <audio>. Dipisahkan dari
  // audio.src karena di iOS src bisa berisi URL halaman / klip senyap sementara
  // (unlockIosAudio) saat belum ada lagu yang benar-benar dimuat.
  const audioStreamSrcRef = useRef<string | null>(null);
  const pendingResumeRef = useRef<{ songId: string; time: number } | null>(
    SAVED_NOW_PLAYING && SAVED_NOW_PLAYING.currentTime > 0.5
      ? {
          songId: SAVED_NOW_PLAYING.queue[SAVED_NOW_PLAYING.currentIndex].id,
          time: SAVED_NOW_PLAYING.currentTime,
        }
      : null
  );
  const playerModeRef = useRef<"song" | "video">("song");
  const recoveringRef = useRef(false);
  const consecutiveFailuresRef = useRef(0);
  const lastStreamErrorRef = useRef<string>("");
  const lastProgressAtRef = useRef<number>(0);
  const lastProgressTimeRef = useRef<number>(-1);
  const skipTimerRef = useRef<number | null>(null);
  const handleAudioErrorRef = useRef<() => void>(() => {});
  const searchReqIdRef = useRef(0);
  const chipRequestsRef = useRef<Set<string>>(new Set());
  // True selama pengguna menginginkan lagu berjalan (bukan sedang dijeda / gagal total).
  // Dipakai untuk memulihkan playback bila WebView menjeda audio tanpa diminta.
  const wantPlayingRef = useRef(false);
  const togglePlayRef = useRef<() => void>(() => {});
  // Durasi asli lagu dari katalog backend (detik); 0 kalau tidak diketahui.
  const expectedDurationRef = useRef(0);
  // Mencegah lagu yang sama memicu pindah-lagu dua kali (onended + deteksi akhir manual).
  const trackEndHandledRef = useRef(false);

  currentSongRef.current = currentSong;
  queueRef.current = queue;
  currentIndexRef.current = currentIndex;
  durationRef.current = duration;
  displayedTimeRef.current = currentTime;
  playerModeRef.current = playerMode;

  // ===== Native iOS Liquid Glass tab bar (iOS 26+/27, Tauri iOS shell) =====
  // Replaces the HTML glass dock with a real UIKit UITabBar mounted over the
  // WKWebView. If the plugin is unavailable or rejects, the HTML dock stays.
  const refreshNativeTabInset = useCallback(async () => {
    try {
      const insets = await getTabBarInsets();
      // While hidden (expanded player open) the plugin reports 0; keep the
      // last visible measurement so the layout doesn't jump underneath.
      if (insets && Number.isFinite(insets.bottom) && insets.bottom > 0) {
        setNativeTabInset(Math.max(0, insets.bottom));
      }
    } catch {
      // Keep the previous inset; layout stays usable even if measuring fails.
    }
  }, []);

  useEffect(() => {
    if (!HAS_TAURI_IOS()) return;
    let disposed = false;
    let listener: { unregister: () => Promise<void> } | null = null;
    let remeasureTimer: number | null = null;

    (async () => {
      try {
        listener = await onTabSelected(({ id }) => {
          if (disposed) return;
          if (id === "home" || id === "search" || id === "you") {
            setActiveTab(id);
          }
        });
        // App is dark-only: keep the native glass bar/status bar in dark mode.
        await setAppearance("dark").catch(() => {});
        await configureTabBar({
          items: NATIVE_TAB_ITEMS,
          selectedId: "home",
          tint: "#ff6b4a",
        });
        const insets = await getTabBarInsets();
        if (!insets || !Number.isFinite(insets.bottom)) {
          throw new Error("native tab bar insets unavailable");
        }
        if (disposed) return;
        setNativeTabInset(Math.max(0, insets.bottom));
        setNativeTabBar(true);
        // Re-measure once the overlay has finished its first layout pass.
        remeasureTimer = window.setTimeout(() => {
          void refreshNativeTabInset();
        }, 300);
      } catch (err) {
        void listener?.unregister().catch(() => {});
        listener = null;
        if (disposed) return;
        // Make sure nothing half-configured stays on top before showing the HTML dock.
        void removeTabBar().catch(() => {});
        setNativeTabBar(false);
        console.warn("Native iOS tab bar unavailable, using HTML dock:", err);
      }
    })();

    const onViewportChange = () => {
      if (remeasureTimer !== null) window.clearTimeout(remeasureTimer);
      remeasureTimer = window.setTimeout(() => {
        void refreshNativeTabInset();
      }, 150);
    };
    window.addEventListener("resize", onViewportChange);
    window.addEventListener("orientationchange", onViewportChange);

    return () => {
      disposed = true;
      window.removeEventListener("resize", onViewportChange);
      window.removeEventListener("orientationchange", onViewportChange);
      if (remeasureTimer !== null) window.clearTimeout(remeasureTimer);
      void listener?.unregister().catch(() => {});
      void removeTabBar().catch(() => {});
    };
  }, [refreshNativeTabInset]);

  // Keep the native selection in sync with JS-driven tab changes (e.g. the
  // search input focusing switches to "search").
  useEffect(() => {
    if (!nativeTabBar) return;
    void selectTab(activeTab).catch(() => {});
  }, [nativeTabBar, activeTab]);

  // The native bar is a real view above the WKWebView, so it would float over
  // the full-screen expanded player. Hide it there and bring it back on close.
  useEffect(() => {
    if (!nativeTabBar) return;
    let cancelled = false;
    (async () => {
      try {
        if (isExpandedPlayerOpen) {
          await hideTabBar();
        } else {
          await showTabBar();
          if (!cancelled) await refreshNativeTabInset();
        }
      } catch {
        // Non-fatal: bar simply stays in its previous visibility.
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [nativeTabBar, isExpandedPlayerOpen, refreshNativeTabInset]);

  const topPlayed = useMemo<PlayStat[]>(
    () =>
      Object.values(playStats)
        .filter((stat) => stat.count > 0)
        .sort((a, b) => b.count - a.count || b.lastPlayed - a.lastPlayed)
        .slice(0, SHELF_LIMIT),
    [playStats]
  );
  const topPlayedSongs = useMemo(() => topPlayed.map((stat) => stat.song), [topPlayed]);
  const recentlyPlayed = useMemo<PlayStat[]>(
    () =>
      Object.values(playStats)
        .sort((a, b) => b.lastPlayed - a.lastPlayed)
        .slice(0, SHELF_LIMIT),
    [playStats]
  );
  const recentlyPlayedSongs = useMemo(() => recentlyPlayed.map((stat) => stat.song), [recentlyPlayed]);
  const totalPlayCount = useMemo(
    () => Object.values(playStats).reduce((sum, stat) => sum + stat.count, 0),
    [playStats]
  );
  const homeSongs = useMemo<Song[]>(() => {
    const seen = new Set<string>();
    const out: Song[] = [];
    const add = (song: Song) => {
      if (!seen.has(song.id)) {
        seen.add(song.id);
        out.push(song);
      }
    };
    homeFeed.trending.forEach(add);
    homeFeed.shelves.forEach((shelf) => shelf.songs.forEach(add));
    return out;
  }, [homeFeed]);
  const favoriteSongs = useMemo(() => {
    if (favorites.size === 0) return [];
    const catalog = new Map<string, Song>();
    for (const stat of Object.values(playStats)) catalog.set(stat.song.id, stat.song);
    for (const song of topPlayedSongs) catalog.set(song.id, song);
    for (const song of recentlyPlayedSongs) catalog.set(song.id, song);
    for (const song of queue) catalog.set(song.id, song);
    for (const song of homeSongs) catalog.set(song.id, song);
    for (const song of searchResults) catalog.set(song.id, song);
    return Array.from(favorites)
      .map((id) => catalog.get(id))
      .filter((song): song is Song => Boolean(song));
  }, [favorites, playStats, topPlayedSongs, recentlyPlayedSongs, queue, homeSongs, searchResults]);

  useEffect(() => {
    parsedLyricsRef.current = parsedLyrics;
    // Lirik baru (ganti lagu / provider): batalkan animasi gulir lama dan mulai dari atas
    if (lyricsScrollAnimRef.current !== null) {
      cancelAnimationFrame(lyricsScrollAnimRef.current);
      lyricsScrollAnimRef.current = null;
    }
    lyricsProgrammaticScrollRef.current = false;
    lyricsLastProgrammaticTopRef.current = 0;
    if (lyricsContainerRef.current) {
      lyricsContainerRef.current.scrollTop = 0;
    }
    if (parsedLyrics.length > 0) {
      const cur = audioRef.current ? audioRef.current.currentTime : 0;
      setActiveLyricIndex(findActiveLyricIndex(parsedLyrics, cur));
    }
  }, [parsedLyrics]);

  // Persist pilihan sumber lirik dari Pengaturan
  useEffect(() => {
    try {
      localStorage.setItem(LYRICS_PROVIDER_KEY, lyricsProvider);
    } catch {
      // ignore localStorage errors
    }
  }, [lyricsProvider]);

  // Close expanded player / settings with Escape key
  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      if (isSettingsOpen) {
        setIsSettingsOpen(false);
        return;
      }
      if (isExpandedPlayerOpen) {
        setIsExpandedPlayerOpen(false);
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [isExpandedPlayerOpen, isSettingsOpen]);

  // Sync video playback when switching modes, song changes, or overlay toggles
  useEffect(() => {
    if (playerMode === "video" && currentStream?.video_url) {
      if (videoRef.current) {
        if (!videoRef.current.src || videoRef.current.src !== currentStream.video_url) {
          videoRef.current.src = currentStream.video_url;
        }
        videoRef.current.currentTime = audioRef.current?.currentTime || 0;
        if (isPlaying) {
          videoRef.current.play().catch(() => {});
        }
      }
      if (miniVideoRef.current) {
        if (!miniVideoRef.current.src || miniVideoRef.current.src !== currentStream.video_url) {
          miniVideoRef.current.src = currentStream.video_url;
        }
        miniVideoRef.current.currentTime = audioRef.current?.currentTime || 0;
        if (isPlaying) {
          miniVideoRef.current.play().catch(() => {});
        }
      }
    }
  }, [playerMode, currentStream, isPlaying, isExpandedPlayerOpen]);

  // Auto-dismiss error banner
  useEffect(() => {
    if (errorMessage) {
      const timer = setTimeout(() => {
        setErrorMessage(null);
      }, 5000);
      return () => clearTimeout(timer);
    }
  }, [errorMessage]);

  // Initialize the persistent <audio> element (rendered once in JSX so it stays
  // attached to the DOM for the whole app lifetime — detached Audio objects are
  // less reliable in iOS WKWebView).
  useEffect(() => {
    const audio = audioRef.current;
    if (!audio) return;

    audio.volume = volume;

    // Akhir lagu yang andal: di iOS AVFoundation membaca AAC fMP4 googlevideo
    // sebagai 2x durasi asli dan terus "memutar" keheningan setelah sampel
    // terakhir, jadi event `ended` baru datang jauh terlambat. Pindah lagu saat
    // timeline mencapai durasi asli dari katalog.
    const handleTrackEnded = () => {
      if (trackEndHandledRef.current) return;
      trackEndHandledRef.current = true;
      handleNextRef.current();
    };
    const maybeFinishInflatedTrack = (tolerance: number): boolean => {
      const expected = expectedDurationRef.current;
      if (expected <= 0) return false;
      if (!isDurationInflated(audio.duration, expected)) return false;
      if (
        audio.currentTime >= expected - tolerance ||
        lastProgressTimeRef.current >= expected - tolerance
      ) {
        handleTrackEnded();
        return true;
      }
      return false;
    };
    const syncEffectiveDuration = () => {
      if (unlockingAudioRef.current) return;
      const eff = computeEffectiveDuration(audio.duration, expectedDurationRef.current);
      if (eff > 0) setDuration(eff);
      updateMediaSessionPosition(audio, eff);
    };

    audio.ontimeupdate = () => {
      const cur = audio.currentTime;
      lastProgressAtRef.current = performance.now();
      lastProgressTimeRef.current = cur;
      setCurrentTime(cur);
      updateMediaSessionPosition(
        audio,
        computeEffectiveDuration(audio.duration, expectedDurationRef.current)
      );

      // Realtime lyric line sync (ambang sama dengan loop rAF)
      const lines = parsedLyricsRef.current;
      if (lines.length > 0) {
        const activeIdx = findActiveLyricIndex(lines, cur);
        setActiveLyricIndex(activeIdx);
        if (activeIdx >= 0) {
          const activeEl = document.getElementById(`lyric-line-${activeIdx}`);
          if (activeEl) updateLyricWordSweep(activeEl, cur);
        }
      }

      if (videoRef.current && !videoRef.current.paused) {
        if (Math.abs(videoRef.current.currentTime - cur) > 0.4) {
          videoRef.current.currentTime = cur;
        }
      }
      if (miniVideoRef.current && !miniVideoRef.current.paused) {
        if (Math.abs(miniVideoRef.current.currentTime - cur) > 0.4) {
          miniVideoRef.current.currentTime = cur;
        }
      }

      maybeFinishInflatedTrack(0.25);
    };

    audio.onloadedmetadata = syncEffectiveDuration;
    audio.ondurationchange = syncEffectiveDuration;

    // Keep React state in sync when playback is toggled from the lock screen / headset controls
    audio.onplay = () => {
      if (unlockingAudioRef.current) return;
      lastProgressAtRef.current = performance.now();
      setIsPlaying(true);
    };
    audio.onplaying = () => {
      lastProgressAtRef.current = performance.now();
    };
    audio.onseeking = () => {
      lastProgressAtRef.current = performance.now();
    };
    audio.onpause = () => {
      if (unlockingAudioRef.current) return;
      setIsPlaying(false);
      // Kalau engine menjeda audio padahal kita masih ingin bermain (mis. iOS
      // menjeda saat pindah tab Pemutar/Lirik/Antrean), lanjutkan otomatis.
      if (
        wantPlayingRef.current &&
        !loadingStreamRef.current &&
        audio.src &&
        !audio.ended
      ) {
        schedulePauseRecovery();
      }
    };

    audio.onended = () => {
      handleTrackEnded();
    };

    // Pemulihan jeda tak terduga: coba play() lagi setelah jeda singkat, hanya
    // bila kita memang masih ingin bermain. Di iOS hanya dilakukan saat aplikasi
    // terlihat (agar tidak melawan interupsi aplikasi lain di background).
    let resumeTimer: number | null = null;
    let disposed = false;
    const tryRecoverUnexpectedPause = () => {
      if (disposed) return;
      const a = audioRef.current;
      if (!a || unlockingAudioRef.current || loadingStreamRef.current) return;
      if (!wantPlayingRef.current || !a.paused || !a.src || a.ended) return;
      if (IS_IOS && document.visibilityState !== "visible") return;
      lastProgressAtRef.current = performance.now();
      const p = a.play();
      if (p && typeof p.then === "function") {
        p.catch(() => {
          // Tetap ditolak (mis. interupsi audio sistem) — dicoba lagi saat app aktif.
        });
      }
    };
    const schedulePauseRecovery = () => {
      if (resumeTimer !== null) return;
      resumeTimer = window.setTimeout(() => {
        resumeTimer = null;
        tryRecoverUnexpectedPause();
      }, 120);
    };
    const handleAppActive = () => {
      if (document.visibilityState === "hidden") return;
      if (wantPlayingRef.current) {
        window.setTimeout(tryRecoverUnexpectedPause, 150);
      }
    };
    document.addEventListener("visibilitychange", handleAppActive);
    window.addEventListener("focus", handleAppActive);
    window.addEventListener("pageshow", handleAppActive);

    // Lock screen / Now Playing remote controls (iOS, Android, desktop browsers)
    if ("mediaSession" in navigator) {
      const ms = navigator.mediaSession;
      const registerHandler = (
        action: MediaSessionAction,
        handler: (details: MediaSessionActionDetails) => void
      ) => {
        try {
          ms.setActionHandler(action, handler);
        } catch {
          // Action not supported by this engine (e.g. older iOS)
        }
      };
      registerHandler("play", () => {
        wantPlayingRef.current = true;
        audioRef.current?.play().catch(() => {});
      });
      registerHandler("pause", () => {
        wantPlayingRef.current = false;
        audioRef.current?.pause();
      });
      registerHandler("stop", () => {
        wantPlayingRef.current = false;
        audioRef.current?.pause();
      });
      registerHandler("previoustrack", () => {
        handlePreviousRef.current();
      });
      registerHandler("nexttrack", () => {
        handleNextRef.current();
      });
      registerHandler("seekto", (details) => {
        const target = details.seekTime;
        if (typeof target === "number" && audioRef.current) {
          const eff = computeEffectiveDuration(
            audioRef.current.duration,
            expectedDurationRef.current
          );
          const clamped = eff > 0 ? Math.min(Math.max(target, 0), eff) : target;
          audioRef.current.currentTime = clamped;
          updateMediaSessionPosition(audioRef.current, eff);
        }
      });
    }

    audio.onerror = () => {
      if (unlockingAudioRef.current || (unlockSrcRef.current && audio.src === unlockSrcRef.current)) {
        return;
      }
      // Abaikan src kosong / error karena dibatalkan (mis. ganti lagu cepat)
      if (!audio.getAttribute("src")) return;
      if (audio.error && audio.error.code === MediaError.MEDIA_ERR_ABORTED) return;
      handleAudioErrorRef.current();
    };

    // iOS only allows audio.play() during a user gesture. Unlock this persistent
    // <audio> element with a tiny silent clip on the first touch, so the later
    // play() call (after the async stream lookup) is allowed too.
    const SILENT_WAV =
      "data:audio/wav;base64,UklGRmQBAABXQVZFZm10IBAAAAABAAEAQB8AAIA+AAACABAAZGF0YUABAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA==";
    let iosUnlocked = false;
    const finishUnlock = (a: HTMLAudioElement) => {
      if (unlockSrcRef.current && a.src === unlockSrcRef.current) {
        a.pause();
        a.removeAttribute("src");
        a.load();
      }
      unlockSrcRef.current = null;
      unlockingAudioRef.current = false;
    };
    const unlockIosAudio = () => {
      if (!IS_IOS || iosUnlocked) return;
      const a = audioRef.current;
      if (!a) return;
      if (audioStreamSrcRef.current) {
        // Real track already loaded → playback was already allowed.
        iosUnlocked = true;
        return;
      }
      iosUnlocked = true;
      unlockingAudioRef.current = true;
      try {
        a.src = SILENT_WAV;
        unlockSrcRef.current = a.src;
        const p = a.play();
        if (p && typeof p.then === "function") {
          p.then(
            () => finishUnlock(a),
            () => {
              unlockSrcRef.current = null;
              unlockingAudioRef.current = false;
              iosUnlocked = false;
              if (!a.src || a.src === window.location.href) {
                a.removeAttribute("src");
              }
            }
          );
        } else {
          finishUnlock(a);
        }
      } catch {
        if (unlockSrcRef.current && a.src === unlockSrcRef.current) {
          a.removeAttribute("src");
        }
        unlockSrcRef.current = null;
        unlockingAudioRef.current = false;
        iosUnlocked = false;
      }
    };
    if (IS_IOS) {
      document.addEventListener("touchstart", unlockIosAudio, { capture: true, passive: true });
      document.addEventListener("click", unlockIosAudio, { capture: true });
    }

    // Watchdog: kalau audio berhenti maju di tengah lagu (stream proxy putus / URL
    // kedaluwarsa), picu pemuatan ulang stream otomatis dari posisi terakhir.
    const watchdog = window.setInterval(() => {
      const a = audioRef.current;
      if (!a || a.paused || a.ended) return;
      if (loadingStreamRef.current || recoveringRef.current || unlockingAudioRef.current) return;
      // Jangan muat ulang stream bila timeline sudah di ujung asli lagu (durasi
      // yang dilaporkan engine digandakan): itu akhir lagu, bukan stall.
      if (maybeFinishInflatedTrack(1.0)) return;
      if (a.readyState < 3 && performance.now() - lastProgressAtRef.current > 15000) {
        lastProgressAtRef.current = performance.now();
        handleAudioErrorRef.current();
      }
    }, 3000);

    // Load initial home feed
    loadHomeFeed();

    return () => {
      disposed = true;
      window.clearInterval(watchdog);
      if (resumeTimer !== null) {
        window.clearTimeout(resumeTimer);
        resumeTimer = null;
      }
      document.removeEventListener("visibilitychange", handleAppActive);
      window.removeEventListener("focus", handleAppActive);
      window.removeEventListener("pageshow", handleAppActive);
      if (skipTimerRef.current) {
        window.clearTimeout(skipTimerRef.current);
        skipTimerRef.current = null;
      }
      if (IS_IOS) {
        document.removeEventListener("touchstart", unlockIosAudio, { capture: true });
        document.removeEventListener("click", unlockIosAudio, { capture: true });
      }
      audio.onerror = null;
      audio.onended = null;
      audio.ontimeupdate = null;
      audio.onloadedmetadata = null;
      audio.ondurationchange = null;
      audio.onplay = null;
      audio.onplaying = null;
      audio.onseeking = null;
      audio.onpause = null;
      audio.pause();
      audio.removeAttribute("src");
      audio.load();
      audioStreamSrcRef.current = null;
    };
  }, []);

  // Simpan snapshot lagu/antrean/posisi secara berkala supaya kalau WKWebView
  // iOS memuat ulang halaman (WebContent dihentikan sistem), sesi tidak hilang.
  useEffect(() => {
    const saveSnapshot = () => {
      const q = queueRef.current;
      const idx = currentIndexRef.current;
      if (!q || q.length === 0 || idx < 0 || idx >= q.length) return;
      const a = audioRef.current;
      const nativeTime =
        a && audioStreamSrcRef.current && Number.isFinite(a.currentTime) ? a.currentTime : 0;
      const t =
        nativeTime > 0
          ? nativeTime
          : displayedTimeRef.current > 0
          ? displayedTimeRef.current
          : 0;
      try {
        localStorage.setItem(
          NOW_PLAYING_KEY,
          JSON.stringify({
            queue: q.slice(0, 200),
            currentIndex: idx,
            currentTime: t > 0 ? t : 0,
            duration: durationRef.current,
            savedAt: Date.now(),
          })
        );
      } catch {
        // Abaikan quota localStorage
      }
    };
    saveSnapshot();
    const timer = window.setInterval(saveSnapshot, 1000);
    const onHide = () => {
      if (document.visibilityState === "hidden") saveSnapshot();
    };
    document.addEventListener("visibilitychange", onHide);
    window.addEventListener("pagehide", saveSnapshot);
    return () => {
      saveSnapshot();
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", onHide);
      window.removeEventListener("pagehide", saveSnapshot);
    };
  }, [queue, currentIndex]);

  // Publish current track metadata to the OS media controls (lock screen / notification shade)
  useEffect(() => {
    if (typeof navigator === "undefined" || !("mediaSession" in navigator)) return;
    try {
      if (!currentSong) {
        navigator.mediaSession.metadata = null;
        return;
      }
      const artwork = getHdThumbnail(currentSong.thumbnail);
      navigator.mediaSession.metadata = new MediaMetadata({
        title: currentSong.title,
        artist: currentSong.artist,
        album: "Kuri Music",
        artwork: artwork ? [{ src: artwork, sizes: "544x544" }] : [],
      });
    } catch {
      // MediaMetadata is not available in this engine
    }
  }, [currentSong]);

  // Keep the OS playback state (play/pause icon on lock screen) in sync
  useEffect(() => {
    if (typeof navigator === "undefined" || !("mediaSession" in navigator)) return;
    try {
      navigator.mediaSession.playbackState = currentSong
        ? isPlaying
          ? "playing"
          : "paused"
        : "none";
    } catch {
      // ignore
    }
  }, [isPlaying, currentSong]);

  // Android: sinkronkan status ke foreground service + notifikasi media (no-op di platform lain).
  useEffect(() => {
    const bridge = getNativeBridge();
    if (!bridge) return;
    try {
      if (currentSong && bridge.setPlayback) {
        bridge.setPlayback(
          Boolean(isPlaying),
          currentSong.title || "Kuri Music",
          currentSong.artist || ""
        );
      } else if (!currentSong && bridge.stopPlayback) {
        bridge.stopPlayback();
      }
    } catch {
      // Abaikan kegagalan bridge native
    }
  }, [isPlaying, currentSong]);

  // Tombol Play/Pause, Next, Previous dari notifikasi / layar kunci Android.
  useEffect(() => {
    const onNativeCommand = (event: Event) => {
      const cmd = (event as CustomEvent<string>).detail;
      if (cmd === "toggle") togglePlayRef.current();
      else if (cmd === "next") handleNextRef.current();
      else if (cmd === "previous") handlePreviousRef.current();
      else if (cmd === "stop") {
        wantPlayingRef.current = false;
        audioRef.current?.pause();
      }
    };
    window.addEventListener("auralys-native-command", onNativeCommand as EventListener);
    return () => {
      window.removeEventListener("auralys-native-command", onNativeCommand as EventListener);
      try {
        getNativeBridge()?.stopPlayback?.();
      } catch {
        // ignore
      }
    };
  }, []);

  // Smooth 60/144 FPS Auralys-style pixel-sweep lyrics sync (updates DOM CSS vars directly without React re-render churn)
  useEffect(() => {
    let animId: number;
    let lastReactTick = 0;

    const updateSmoothTime = (timestamp: number) => {
      if (audioRef.current && !audioRef.current.paused) {
        const cur = audioRef.current.currentTime;

        if (timestamp - lastReactTick >= 100) {
          lastReactTick = timestamp;
          setCurrentTime(cur);
        }

        const lines = parsedLyricsRef.current;
        if (lines.length > 0) {
          const activeIdx = findActiveLyricIndex(lines, cur);
          setActiveLyricIndex((prev) => (prev !== activeIdx ? activeIdx : prev));

          // Semua baris sudah membawa span kata, jadi sapuan bisa langsung ditulis
          // ke baris baru bahkan sebelum React selesai mengganti kelas aktif.
          if (activeIdx >= 0) {
            const activeEl = document.getElementById(`lyric-line-${activeIdx}`);
            if (activeEl) updateLyricWordSweep(activeEl, cur);
          }
        }
      }
      animId = requestAnimationFrame(updateSmoothTime);
    };

    if (isExpandedPlayerOpen && expandedTab === "lyrics" && isPlaying) {
      animId = requestAnimationFrame(updateSmoothTime);
    }
    return () => {
      if (animId) cancelAnimationFrame(animId);
    };
  }, [isExpandedPlayerOpen, expandedTab, isPlaying]);

  // Load realtime lyrics whenever currentSong changes
  useEffect(() => {
    if (!currentSong) {
      setLyricsData(null);
      setParsedLyrics([]);
      setActiveLyricIndex(-1);
      return;
    }

    let isMounted = true;
    setIsLoadingLyrics(true);
    setLyricsData(null);
    setParsedLyrics([]);
    setActiveLyricIndex(-1);

    invoke<LyricsData>("get_lyrics", {
      title: currentSong.title,
      artist: currentSong.artist,
      duration: duration > 0 ? duration : undefined,
      preferredProvider: lyricsProvider === "auto" ? undefined : lyricsProvider,
    })
      .then((data) => {
        if (!isMounted) return;
        setLyricsData(data);
        if (data.synced_lyrics) {
          const parsed = parseLrc(data.synced_lyrics);
          setParsedLyrics(parsed);
        } else {
          setParsedLyrics([]);
        }
      })
      .catch((err) => {
        console.warn("Lyrics fetch error:", err);
      })
      .finally(() => {
        if (isMounted) setIsLoadingLyrics(false);
      });

    return () => {
      isMounted = false;
    };
  }, [currentSong?.id, lyricsProvider]);

  // Gulir mulus ala Apple Music: animasi rAF dengan easing (bukan scroll-behavior CSS),
  // sehingga baris aktif selalu mendarat tepat di tengah dan gerakan bisa dihentikan
  // dengan mulus begitu pengguna menyentuh/menggulir sendiri.
  const stopLyricsAutoScroll = () => {
    if (lyricsScrollAnimRef.current !== null) {
      cancelAnimationFrame(lyricsScrollAnimRef.current);
      lyricsScrollAnimRef.current = null;
    }
    lyricsProgrammaticScrollRef.current = false;
  };

  const animateLyricsScrollTo = (targetTop: number) => {
    const container = lyricsContainerRef.current;
    if (!container) return;
    const maxTop = Math.max(0, container.scrollHeight - container.clientHeight);
    const target = Math.max(0, Math.min(maxTop, targetTop));
    const start = container.scrollTop;
    const delta = target - start;
    if (lyricsScrollAnimRef.current !== null) {
      cancelAnimationFrame(lyricsScrollAnimRef.current);
      lyricsScrollAnimRef.current = null;
    }
    lyricsLastProgrammaticTopRef.current = target;
    if (Math.abs(delta) < 1) {
      lyricsProgrammaticScrollRef.current = false;
      return;
    }
    lyricsProgrammaticScrollRef.current = true;
    const startedAt = performance.now();
    const duration = Math.min(820, Math.max(340, 300 + Math.abs(delta) * 0.4));
    const step = (now: number) => {
      const c = lyricsContainerRef.current;
      if (!c || !lyricsProgrammaticScrollRef.current) {
        lyricsScrollAnimRef.current = null;
        return;
      }
      const p = Math.min(1, (now - startedAt) / duration);
      // easeOutCubic: melaju halus lalu melambat lembut tepat di baris aktif
      const eased = 1 - Math.pow(1 - p, 3);
      c.scrollTop = start + delta * eased;
      if (p < 1) {
        lyricsScrollAnimRef.current = requestAnimationFrame(step);
      } else {
        c.scrollTop = target;
        lyricsScrollAnimRef.current = null;
        lyricsProgrammaticScrollRef.current = false;
        lyricsLastProgrammaticTopRef.current = target;
      }
    };
    lyricsScrollAnimRef.current = requestAnimationFrame(step);
  };

  const scrollLyricsToLine = (index: number) => {
    const container = lyricsContainerRef.current;
    if (!container || index < 0) return;
    const el = document.getElementById(`lyric-line-${index}`);
    if (!el) return;
    // offsetTop relatif terhadap .lyrics-scroll-container (position: relative)
    const target = el.offsetTop + el.offsetHeight / 2 - container.clientHeight / 2;
    animateLyricsScrollTo(target);
  };

  const markLyricsUserScroll = () => {
    stopLyricsAutoScroll();
    lyricsLastProgrammaticTopRef.current = -1;
    setIsUserScrollingLyrics(true);
    if (userScrollTimeoutRef.current) clearTimeout(userScrollTimeoutRef.current);
    userScrollTimeoutRef.current = setTimeout(() => {
      setIsUserScrollingLyrics(false);
    }, 4000);
  };

  const handleLyricsScroll = () => {
    const container = lyricsContainerRef.current;
    if (!container) return;
    // Abaikan event scroll yang berasal dari animasi otomatis kita sendiri
    if (lyricsProgrammaticScrollRef.current) return;
    if (Math.abs(container.scrollTop - lyricsLastProgrammaticTopRef.current) < 2) return;
    markLyricsUserScroll();
  };

  // Wheel / sentuhan pengguna: hentikan animasi otomatis, beri kendali penuh ke pengguna
  const handleLyricsUserInteract = () => {
    markLyricsUserScroll();
  };

  // Auto-scroll: jaga baris aktif tetap di tengah tanpa memicu mode "user scroll"
  useEffect(() => {
    if (
      isExpandedPlayerOpen &&
      expandedTab === "lyrics" &&
      activeLyricIndex >= 0 &&
      !isUserScrollingLyrics &&
      lyricsContainerRef.current
    ) {
      scrollLyricsToLine(activeLyricIndex);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeLyricIndex, parsedLyrics, isExpandedPlayerOpen, expandedTab, isUserScrollingLyrics]);

  // Tulis progress kata baris aktif tepat sebelum paint (anti-kilatan abu-abu saat ganti baris)
  useLayoutEffect(() => {
    if (!isExpandedPlayerOpen || expandedTab !== "lyrics" || activeLyricIndex < 0) return;
    const activeEl = document.getElementById(`lyric-line-${activeLyricIndex}`);
    if (activeEl) {
      const cur = audioRef.current ? audioRef.current.currentTime : 0;
      updateLyricWordSweep(activeEl, cur);
    }
  }, [activeLyricIndex, parsedLyrics, isExpandedPlayerOpen, expandedTab]);

  // Saat keluar dari tab lirik: hentikan animasi gulir & reset status user scroll
  useEffect(() => {
    if (isExpandedPlayerOpen && expandedTab === "lyrics") return;
    stopLyricsAutoScroll();
    if (userScrollTimeoutRef.current) {
      clearTimeout(userScrollTimeoutRef.current);
      userScrollTimeoutRef.current = null;
    }
    setIsUserScrollingLyrics(false);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isExpandedPlayerOpen, expandedTab]);

  // Bersihkan resource saat komponen dilepas
  useEffect(() => {
    return () => {
      if (lyricsScrollAnimRef.current !== null) cancelAnimationFrame(lyricsScrollAnimRef.current);
      if (userScrollTimeoutRef.current) clearTimeout(userScrollTimeoutRef.current);
    };
  }, []);

  const scrollToActiveLyric = () => {
    if (userScrollTimeoutRef.current) {
      clearTimeout(userScrollTimeoutRef.current);
      userScrollTimeoutRef.current = null;
    }
    if (isUserScrollingLyrics) {
      // Efek auto-scroll akan menggulir ke baris aktif begitu state ini false
      setIsUserScrollingLyrics(false);
    } else {
      scrollLyricsToLine(activeLyricIndex);
    }
  };

  const handleLyricClick = useCallback((lineTime: number) => {
    if (audioRef.current) {
      audioRef.current.currentTime = lineTime;
      setCurrentTime(lineTime);
    }
    if (videoRef.current) {
      videoRef.current.currentTime = lineTime;
    }
    if (miniVideoRef.current) {
      miniVideoRef.current.currentTime = lineTime;
    }
    if (userScrollTimeoutRef.current) {
      clearTimeout(userScrollTimeoutRef.current);
      userScrollTimeoutRef.current = null;
    }
    // Langsung tandai baris yang diklik (termasuk saat lagu sedang dijeda)
    const lines = parsedLyricsRef.current;
    if (lines.length > 0) {
      const idx = findActiveLyricIndex(lines, lineTime);
      if (idx >= 0) {
        setActiveLyricIndex(idx);
        const targetEl = document.getElementById(`lyric-line-${idx}`);
        if (targetEl) updateLyricWordSweep(targetEl, lineTime);
      }
    }
    setIsUserScrollingLyrics(false);
  }, []);

  const handleSelectTab = (tab: "stage" | "lyrics" | "queue") => {
    if (tab === "lyrics" && expandedTab !== "lyrics") {
      setLyricsActivationKey((prev) => prev + 1);
      setIsLyricsActivating(true);
    }
    setExpandedTab(tab);
  };

  const openLyrics = () => {
    if (isExpandedPlayerOpen && expandedTab === "lyrics") {
      setIsExpandedPlayerOpen(false);
    } else {
      setLyricsActivationKey((prev) => prev + 1);
      setIsLyricsActivating(true);
      setExpandedTab("lyrics");
      setIsExpandedPlayerOpen(true);
    }
  };

  useEffect(() => {
    if (!isLyricsActivating) return;
    const timer = setTimeout(() => setIsLyricsActivating(false), 1150);
    return () => clearTimeout(timer);
  }, [isLyricsActivating, lyricsActivationKey]);

  const loadHomeFeed = async () => {
    try {
      if (homeSongs.length === 0) {
        setIsLoadingHome(true);
      }
      let nextFeed: HomeFeed | null = null;
      try {
        const raw = await invoke<HomeFeed | null>("get_home_feed");
        if (raw && ((raw.trending && raw.trending.length > 0) || (raw.shelves && raw.shelves.length > 0))) {
          nextFeed = {
            trending: (raw.trending || []).map(normalizeHomeSong),
            trending_title: raw.trending_title || "Trending di YouTube Music",
            shelves: (raw.shelves || [])
              .filter((shelf) => shelf && Array.isArray(shelf.songs) && shelf.songs.length > 0)
              .map((shelf) => ({
                id: String(shelf.id || shelf.title),
                title: shelf.title,
                subtitle: shelf.subtitle || "",
                songs: shelf.songs.map(normalizeHomeSong),
              })),
          };
        }
      } catch (err) {
        console.error("Error loading home feed:", err);
      }
      if (!nextFeed) {
        // Fallback: command lama atau backend belum mendukung get_home_feed.
        const rawSongs: Song[] = await invoke("get_home_songs");
        if (rawSongs && rawSongs.length > 0) {
          const songs = rawSongs.map(normalizeHomeSong);
          nextFeed = {
            trending: [],
            trending_title: "Trending di YouTube Music",
            shelves: [
              {
                id: "rec",
                title: "Rekomendasi Untukmu",
                subtitle: "Pilihan lagu dari YouTube Music, diperbarui berkala",
                songs,
              },
            ],
          };
        }
      }
      if (nextFeed) {
        setHomeFeed(nextFeed);
        try {
          localStorage.setItem(
            HOME_FEED_CACHE_KEY,
            JSON.stringify({ fetchedAt: Date.now(), feed: nextFeed })
          );
        } catch {
          // ignore localStorage quota
        }
        const flat = nextFeed.trending.concat(...nextFeed.shelves.map((shelf) => shelf.songs));
        if (queueRef.current.length === 0 && flat.length > 0) {
          setQueue(flat);
        }
      }
    } catch (err) {
      console.error("Error loading home songs:", err);
      if (homeSongs.length === 0) {
        setErrorMessage(String(err));
      }
    } finally {
      setIsLoadingHome(false);
    }
  };

  const loadChipShelves = async (chipId: string) => {
    const chip = HOME_CHIPS.find((c) => c.id === chipId);
    if (!chip || chipRequestsRef.current.has(chipId)) return;
    chipRequestsRef.current.add(chipId);
    try {
      const results: HomeShelf[] = await Promise.all(
        chip.queries.map(async (q, idx) => {
          try {
            const songs: Song[] = await invoke("search_music", { query: q.query });
            return {
              id: `${chipId}-${idx}`,
              title: q.title,
              subtitle: q.subtitle,
              songs: (songs || []).slice(0, 20).map(normalizeHomeSong),
            };
          } catch {
            return { id: `${chipId}-${idx}`, title: q.title, subtitle: q.subtitle, songs: [] as Song[] };
          }
        })
      );
      setChipShelves((prev) => ({
        ...prev,
        [chipId]: results.filter((shelf) => shelf.songs.length > 0),
      }));
    } finally {
      chipRequestsRef.current.delete(chipId);
      // Kalau semua query gagal, tandai sudah dicoba agar tidak fetch berulang;
      // pengguna bisa menekan chip lain lalu kembali untuk mencoba lagi.
      setChipShelves((prev) => (prev[chipId] === undefined ? { ...prev, [chipId]: [] } : prev));
    }
  };

  const handleSelectHomeChip = (chipId: string) => {
    setActiveHomeChip(chipId);
    if (chipId !== "all" && chipShelves[chipId] === undefined) {
      void loadChipShelves(chipId);
    }
  };

  const recordPlay = (song: Song) => {
    setPlayStats((prev) => {
      const existing = prev[song.id];
      const next: Record<string, PlayStat> = {
        ...prev,
        [song.id]: {
          song: {
            id: song.id,
            title: song.title,
            artist: song.artist,
            thumbnail: song.thumbnail,
          },
          count: (existing?.count || 0) + 1,
          lastPlayed: Date.now(),
        },
      };
      const entries = Object.entries(next);
      if (entries.length > MAX_PLAY_STATS) {
        entries.sort((a, b) => a[1].lastPlayed - b[1].lastPlayed);
        for (const [id] of entries.slice(0, entries.length - MAX_PLAY_STATS)) {
          delete next[id];
        }
      }
      try {
        localStorage.setItem(PLAY_STATS_KEY, JSON.stringify(next));
      } catch {
        // ignore localStorage quota
      }
      return next;
    });
  };

  const addSearchHistory = (rawQuery: string) => {
    const q = rawQuery.trim().replace(/\s+/g, " ");
    if (!q) return;
    setSearchHistory((prev) => {
      const deduped = prev.filter((item) => item.query.toLowerCase() !== q.toLowerCase());
      const next = [{ query: q, at: Date.now() }, ...deduped].slice(0, MAX_SEARCH_HISTORY);
      try {
        localStorage.setItem(SEARCH_HISTORY_KEY, JSON.stringify(next));
      } catch {
        // ignore localStorage quota
      }
      return next;
    });
  };

  const removeSearchHistory = (query: string) => {
    setSearchHistory((prev) => {
      const next = prev.filter((item) => item.query !== query);
      try {
        localStorage.setItem(SEARCH_HISTORY_KEY, JSON.stringify(next));
      } catch {
        // ignore
      }
      return next;
    });
  };

  const clearSearchHistory = () => {
    setSearchHistory([]);
    try {
      localStorage.removeItem(SEARCH_HISTORY_KEY);
    } catch {
      // ignore
    }
  };

  const runSearch = async (rawQuery: string) => {
    const q = rawQuery.trim();
    if (!q) return;

    const reqId = ++searchReqIdRef.current;
    setSearchQuery(q);
    setLastSearchQuery(q);
    setSearchResults([]);
    setIsSearching(true);
    setActiveTab("search");
    try {
      const results: Song[] = await invoke("search_music", { query: q });
      if (reqId !== searchReqIdRef.current) return;
      const hdResults = results.map((s) => ({ ...s, thumbnail: getHdThumbnail(s.thumbnail) }));
      setSearchResults(hdResults);
      addSearchHistory(q);
    } catch (err) {
      if (reqId !== searchReqIdRef.current) return;
      console.error("Search error:", err);
      setLastSearchQuery("");
      setErrorMessage(String(err));
    } finally {
      if (reqId === searchReqIdRef.current) {
        setIsSearching(false);
      }
    }
  };

  const handleSearch = async (e: React.FormEvent) => {
    e.preventDefault();
    await runSearch(searchQuery);
  };

  const clearSearchInput = () => {
    searchReqIdRef.current++;
    setSearchQuery("");
    setSearchResults([]);
    setLastSearchQuery("");
    setIsSearching(false);
  };

  const fetchGenreAutoplay = async (
    baseSong: Song,
    mode: "replace_upcoming" | "append"
  ): Promise<Song[]> => {
    const reqId = ++autoplayReqIdRef.current;
    setIsLoadingAutoplay(true);
    try {
      const rawRadio: Song[] = await invoke("get_autoplay_queue", { videoId: baseSong.id });
      if (reqId !== autoplayReqIdRef.current) return [];
      const hdRadio = rawRadio.map((s) => ({ ...s, thumbnail: getHdThumbnail(s.thumbnail) }));
      if (hdRadio.length === 0) return [];

      if (mode === "replace_upcoming") {
        const nextQueue = [baseSong, ...hdRadio];
        setQueue(nextQueue);
        setCurrentIndex(0);
        return hdRadio;
      } else {
        let added: Song[] = [];
        setQueue((prev) => {
          const existingIds = new Set(prev.map((s) => s.id));
          added = hdRadio.filter((s) => !existingIds.has(s.id));
          return added.length > 0 ? [...prev, ...added] : prev;
        });
        return added;
      }
    } catch (err) {
      console.error("Autoplay genre fetch error:", err);
      return [];
    } finally {
      if (reqId === autoplayReqIdRef.current) {
        setIsLoadingAutoplay(false);
      }
    }
  };

  const MAX_STREAM_RETRIES = 2;
  const MAX_CONSECUTIVE_FAILURES = 2;

  /**
   * Ambil URL stream segar dari backend lalu mulai pemutaran.
   * Mengembalikan status supaya pemanggil bisa memutuskan retry / auto-next.
   */
  const loadAndPlay = async (
    song: Song,
    opts?: { forceRefresh?: boolean; resumeAt?: number | null; silent?: boolean }
  ): Promise<"ok" | "cancelled" | "blocked" | "failed"> => {
    const audio = audioRef.current;
    if (!audio) return "failed";
    const reqId = ++playReqIdRef.current;
    activeSongRef.current = song;
    audioStreamSrcRef.current = null;
    loadingStreamRef.current = true;
    setIsLoadingStream(true);
    if (!opts?.silent) setErrorMessage(null);

    try {
      let stream: StreamResult | null = null;
      let lastErr: any = null;
      const attempts = opts?.forceRefresh ? 2 : 1;
      for (let i = 0; i < attempts; i++) {
        try {
          stream = await invoke<StreamResult>("get_stream_url", {
            videoId: song.id,
            forceRefresh: Boolean(opts?.forceRefresh) || i > 0,
          });
          break;
        } catch (e) {
          lastErr = e;
        }
      }
      if (reqId !== playReqIdRef.current) return "cancelled";
      if (!stream) {
        const msg =
          typeof lastErr === "string"
            ? lastErr
            : lastErr?.message || String(lastErr || "Stream tidak tersedia");
        lastStreamErrorRef.current = msg;
        console.error("Error getting stream URL:", lastErr);
        return "failed";
      }

      // Posisi lanjutan: dari pemanggil, atau dari snapshot sesi (pulih setelah reload).
      const pendingResume = pendingResumeRef.current;
      const resumeAt =
        opts?.resumeAt !== undefined
          ? opts.resumeAt
          : pendingResume && pendingResume.songId === song.id
          ? pendingResume.time
          : null;
      pendingResumeRef.current = null;

      setCurrentStream(stream);
      unlockSrcRef.current = null;
      unlockingAudioRef.current = false;
      const realDuration =
        typeof stream.audio_duration === "number" && stream.audio_duration > 0
          ? stream.audio_duration
          : 0;
      expectedDurationRef.current = realDuration;
      trackEndHandledRef.current = false;
      if (realDuration > 0) setDuration(realDuration);
      audio.src = stream.audio_url;
      audioStreamSrcRef.current = stream.audio_url;

      if (resumeAt && resumeAt > 0.5) {
        const seekOnce = () => {
          try {
            const limit = realDuration > 0 ? realDuration : audio.duration;
            if (!isFinite(limit) || resumeAt < limit - 1) {
              audio.currentTime = resumeAt;
              lastProgressTimeRef.current = resumeAt;
            }
          } catch {
            // Abaikan kalau metadata belum siap
          }
        };
        audio.addEventListener("loadedmetadata", seekOnce, { once: true });
      }

      wantPlayingRef.current = true;
      try {
        const p = audio.play();
        if (p && typeof p.then === "function") {
          await p;
        }
      } catch (playErr: any) {
        if (reqId !== playReqIdRef.current) return "cancelled";
        if (playErr?.name === "NotAllowedError") {
          wantPlayingRef.current = false;
          setIsPlaying(false);
          setErrorMessage("Pemutaran diblokir sistem. Ketuk tombol putar untuk melanjutkan.");
          return "blocked";
        }
        if (playErr?.name === "AbortError") return "cancelled";
        lastStreamErrorRef.current = playErr?.message || String(playErr || "Gagal memutar audio");
        console.error("Audio play error:", playErr);
        return "failed";
      }
      if (reqId !== playReqIdRef.current) return "cancelled";

      consecutiveFailuresRef.current = 0;
      lastProgressAtRef.current = performance.now();
      lastProgressTimeRef.current = audio.currentTime || 0;
      setIsPlaying(true);

      const targetMode = playerModeRef.current;
      if (stream.video_url && targetMode === "video") {
        if (videoRef.current) {
          videoRef.current.src = stream.video_url;
          videoRef.current.currentTime = 0;
          videoRef.current.play().catch(() => {});
        }
        if (miniVideoRef.current) {
          miniVideoRef.current.src = stream.video_url;
          miniVideoRef.current.currentTime = 0;
          miniVideoRef.current.play().catch(() => {});
        }
      }
      return "ok";
    } finally {
      if (reqId === playReqIdRef.current) {
        loadingStreamRef.current = false;
        setIsLoadingStream(false);
      }
    }
  };

  /**
   * Dipanggil saat stream gagal dimuat / putus di tengah lagu / macet (watchdog):
   * ambil URL segar (bypass cache) dan lanjutkan dari posisi terakhir. Kalau tetap
   * gagal setelah beberapa percobaan, lompat otomatis ke lagu berikutnya.
   */
  const handlePlaybackFailure = async () => {
    const audio = audioRef.current;
    const song = activeSongRef.current || currentSongRef.current;
    if (!audio || !song || recoveringRef.current) return;
    if (skipTimerRef.current) {
      window.clearTimeout(skipTimerRef.current);
      skipTimerRef.current = null;
    }
    recoveringRef.current = true;
    try {
      const resumeAt = audio.currentTime > 1 ? audio.currentTime : null;
      for (let attempt = 1; attempt <= MAX_STREAM_RETRIES; attempt++) {
        if (activeSongRef.current?.id !== song.id) return;
        console.warn(
          `[playback] retry ${attempt}/${MAX_STREAM_RETRIES} untuk ${song.id}`,
          lastStreamErrorRef.current
        );
        const res = await loadAndPlay(song, { forceRefresh: true, resumeAt, silent: true });
        if (res === "ok") {
          setErrorMessage(null);
          return;
        }
        if (res === "cancelled" || res === "blocked") return;
        if (activeSongRef.current?.id !== song.id) return;
      }

      // Semua percobaan gagal.
      wantPlayingRef.current = false;
      setIsPlaying(false);
      consecutiveFailuresRef.current += 1;
      const failures = consecutiveFailuresRef.current;
      const reason = lastStreamErrorRef.current;
      const hasNextOption = queueRef.current.length > 1 || (isAutoplayEnabled && !!seedSong);
      if (hasNextOption && failures <= MAX_CONSECUTIVE_FAILURES) {
        setErrorMessage(`Gagal memutar "${song.title}". Mencoba lagu berikutnya…`);
        skipTimerRef.current = window.setTimeout(() => {
          skipTimerRef.current = null;
          if (activeSongRef.current?.id === song.id) {
            handleNextRef.current();
          }
        }, 1500);
      } else {
        setErrorMessage(
          `Gagal memutar "${song.title}".${reason ? ` ${reason}` : " Periksa koneksi internet lalu coba lagi."}`
        );
      }
    } finally {
      recoveringRef.current = false;
    }
  };

  const playSong = async (
    song: Song,
    newQueue?: Song[],
    index?: number,
    initialMode?: "song" | "video"
  ) => {
    if (!audioRef.current) return;
    if (!song.id) {
      setErrorMessage("ID lagu tidak valid.");
      return;
    }

    activeSongRef.current = song;
    if (skipTimerRef.current) {
      window.clearTimeout(skipTimerRef.current);
      skipTimerRef.current = null;
    }

    if (initialMode) {
      setPlayerMode(initialMode);
      playerModeRef.current = initialMode;
      if (initialMode === "video") {
        setIsExpandedPlayerOpen(true);
      }
    }

    if (newQueue) {
      // Lagu awal baru dipilih dari Home/Search: jadikan seed genre autoplay
      setSeedSong(song);
      if (isAutoplayEnabled) {
        setQueue([song]);
        setCurrentIndex(0);
        fetchGenreAutoplay(song, "replace_upcoming");
      } else {
        setQueue(newQueue);
        setCurrentIndex(index !== undefined ? index : 0);
      }
    } else {
      const existsIndex = queue.findIndex((s) => s.id === song.id);
      if (existsIndex !== -1) {
        setCurrentIndex(existsIndex);
        if (!seedSong) {
          setSeedSong(song);
        }
        // Jika mendekati akhir antrean dan Autoplay aktif, isi ulang berdasarkan lagu awal
        if (isAutoplayEnabled && existsIndex >= queue.length - 3 && !isLoadingAutoplay) {
          fetchGenreAutoplay(seedSong || song, "append");
        }
      } else {
        setSeedSong(song);
        if (isAutoplayEnabled) {
          setQueue([song]);
          setCurrentIndex(0);
          fetchGenreAutoplay(song, "replace_upcoming");
        } else {
          const updated = [...queue, song];
          setQueue(updated);
          setCurrentIndex(updated.length - 1);
        }
      }
    }

    setIsPlaying(false);
    const res = await loadAndPlay(song);
    if (res === "ok") {
      recordPlay(song);
    } else if (res === "failed") {
      void handlePlaybackFailure();
    }
  };

  handleAudioErrorRef.current = () => {
    void handlePlaybackFailure();
  };

  const togglePlay = () => {
    const audio = audioRef.current;
    if (!audio) return;
    // Cek lewat ref stream asli, bukan audio.src/atributnya: di iOS handler
    // unlockIosAudio (capture, berjalan sebelum onClick) bisa sesaat memasang
    // klip senyap, dan tanpa src properti audio.src bisa berisi URL halaman.
    const hasLoadedSrc = Boolean(audioStreamSrcRef.current);
    if (isPlaying) {
      wantPlayingRef.current = false;
      audio.pause();
      videoRef.current?.pause();
      miniVideoRef.current?.pause();
      setIsPlaying(false);
    } else {
      if (hasLoadedSrc) {
        // Kalau lagu sebelumnya berhenti di akhir antrean (repeat off) pada kasus
        // durasi tergandakan, tombol putar memulai ulang lagu itu dari awal.
        if (trackEndHandledRef.current && !loadingStreamRef.current) {
          const eff = computeEffectiveDuration(
            audio.duration,
            expectedDurationRef.current
          );
          if (eff > 0 && audio.currentTime >= eff - 1.5) {
            audio.currentTime = 0;
            setCurrentTime(0);
          }
          trackEndHandledRef.current = false;
        }
        wantPlayingRef.current = true;
        lastProgressAtRef.current = performance.now();
        const p = audio.play();
        if (p && typeof p.then === "function") {
          p.catch((err: any) => {
            if (err?.name === "NotAllowedError") {
              setIsPlaying(false);
              setErrorMessage("Ketuk tombol putar untuk memulai pemutaran.");
            }
            // Error media lain ditangani oleh audio.onerror (retry otomatis)
          });
        }
        if (playerMode === "video") {
          videoRef.current?.play().catch(() => {});
          miniVideoRef.current?.play().catch(() => {});
        }
        setIsPlaying(true);
      } else if (currentSong) {
        playSong(currentSong);
      }
    }
  };
  togglePlayRef.current = togglePlay;

  const switchPlayerMode = (mode: "song" | "video") => {
    setPlayerMode(mode);
    if (mode === "video") {
      setExpandedTab("stage");
      setIsExpandedPlayerOpen(true);
      setTimeout(() => {
        if (currentStream?.video_url) {
          if (videoRef.current) {
            if (!videoRef.current.src || videoRef.current.src !== currentStream.video_url) {
              videoRef.current.src = currentStream.video_url;
            }
            videoRef.current.currentTime = audioRef.current?.currentTime || 0;
            if (isPlaying) {
              videoRef.current.play().catch(() => {});
            }
          }
          if (miniVideoRef.current) {
            if (!miniVideoRef.current.src || miniVideoRef.current.src !== currentStream.video_url) {
              miniVideoRef.current.src = currentStream.video_url;
            }
            miniVideoRef.current.currentTime = audioRef.current?.currentTime || 0;
            if (isPlaying) {
              miniVideoRef.current.play().catch(() => {});
            }
          }
        }
      }, 50);
    } else {
      videoRef.current?.pause();
      miniVideoRef.current?.pause();
    }
  };

  const handleNext = async () => {
    if (queue.length === 0) return;

    if (repeatMode === "one" && audioRef.current) {
      wantPlayingRef.current = true;
      trackEndHandledRef.current = false;
      audioRef.current.currentTime = 0;
      lastProgressAtRef.current = performance.now();
      const p = audioRef.current.play();
      if (p && typeof p.catch === "function") p.catch(() => {});
      return;
    }

    let nextIdx = currentIndex + 1;
    if (isShuffle) {
      nextIdx = Math.floor(Math.random() * queue.length);
    } else if (nextIdx >= queue.length) {
      if (isAutoplayEnabled) {
        const base = seedSong || currentSong;
        if (base) {
          const added = await fetchGenreAutoplay(base, "append");
          if (added.length > 0) {
            playSong(added[0]);
            return;
          }
        }
      }
      if (repeatMode === "all") {
        nextIdx = 0;
      } else {
        wantPlayingRef.current = false;
        // Hentikan juga elemen audio: pada kasus durasi tergandakan (iOS) audio
        // masih berjalan di keheningan saat akhir asli terdeteksi.
        audioRef.current?.pause();
        setIsPlaying(false);
        return;
      }
    }

    setCurrentIndex(nextIdx);
    playSong(queue[nextIdx]);
  };

  handleNextRef.current = handleNext;

  const handlePrevious = () => {
    if (!audioRef.current || queue.length === 0) return;

    if (audioRef.current.currentTime > 3) {
      trackEndHandledRef.current = false;
      audioRef.current.currentTime = 0;
      setCurrentTime(0);
      return;
    }

    let prevIdx = currentIndex - 1;
    if (prevIdx < 0) {
      prevIdx = queue.length - 1;
    }

    setCurrentIndex(prevIdx);
    playSong(queue[prevIdx]);
  };

  handlePreviousRef.current = handlePrevious;

  const handleSeek = (e: React.ChangeEvent<HTMLInputElement>) => {
    const raw = parseFloat(e.target.value);
    const time = duration > 0 ? Math.min(Math.max(raw, 0), duration) : raw;
    setCurrentTime(time);
    if (audioRef.current) {
      audioRef.current.currentTime = time;
    }
    if (videoRef.current) {
      videoRef.current.currentTime = time;
    }
    if (miniVideoRef.current) {
      miniVideoRef.current.currentTime = time;
    }
  };

  const handleVolume = (e: React.ChangeEvent<HTMLInputElement>) => {
    const val = parseFloat(e.target.value);
    setVolume(val);
    setIsMuted(val === 0);
    if (audioRef.current) {
      audioRef.current.muted = val === 0;
      // HTMLMediaElement.volume is read-only on iOS; hardware buttons control it there.
      if (!IS_IOS) {
        audioRef.current.volume = val;
      }
    }
  };

  const toggleMute = () => {
    if (!audioRef.current) return;
    if (isMuted) {
      audioRef.current.muted = false;
      if (!IS_IOS) {
        audioRef.current.volume = volume > 0 ? volume : 0.5;
      }
      setIsMuted(false);
    } else {
      audioRef.current.muted = true;
      setIsMuted(true);
    }
  };

  const toggleFavorite = (id: string) => {
    const updated = new Set(favorites);
    if (updated.has(id)) {
      updated.delete(id);
    } else {
      updated.add(id);
    }
    setFavorites(updated);
  };

  const toggleRepeat = () => {
    if (repeatMode === "off") setRepeatMode("all");
    else if (repeatMode === "all") setRepeatMode("one");
    else setRepeatMode("off");
  };

  const formatTime = (secs: number) => {
    if (isNaN(secs)) return "0:00";
    const m = Math.floor(secs / 60);
    const s = Math.floor(secs % 60);
    return `${m}:${s < 10 ? "0" : ""}${s}`;
  };

  const greeting = (() => {
    const hour = new Date().getHours();
    if (hour >= 4 && hour < 11) return "Selamat pagi";
    if (hour >= 11 && hour < 15) return "Selamat siang";
    if (hour >= 15 && hour < 18) return "Selamat sore";
    return "Selamat malam";
  })();

  // Progress fill (accent) untuk semua slider seek: player bar, tab Pemutar, dan header Lirik.
  const seekPercent =
    Number.isFinite(duration) && duration > 0
      ? Math.max(0, Math.min(100, (currentTime / duration) * 100))
      : 0;
  const seekStyle = { "--seek-progress": `${seekPercent}%` } as React.CSSProperties;

  const renderSongCard = (
    song: Song,
    list: Song[],
    idx: number,
    keyPrefix: string,
    badge?: string
  ) => (
    <div
      key={`${keyPrefix}-${song.id}-${idx}`}
      className={`song-card shelf-card ${currentSong?.id === song.id ? "active" : ""}`}
      onClick={() => playSong(song, list, idx)}
    >
      <div className="card-thumb-wrapper">
        <img
          src={getHdThumbnail(song.thumbnail)}
          alt={song.title}
          className="card-thumb"
          loading="lazy"
          referrerPolicy="no-referrer"
          onError={(e) => handleImageError(e, song.thumbnail)}
        />
        {badge && <span className="shelf-badge">{badge}</span>}
        <div className="card-play-overlay">
          <div className="play-circle-btn">
            <Play size={18} fill="#fff" />
          </div>
        </div>
      </div>
      <div className="card-info">
        <span className="card-title" title={song.title}>{song.title}</span>
        <span className="card-artist" title={song.artist}>{song.artist}</span>
      </div>
    </div>
  );

  const renderTrendingCard = (song: Song, list: Song[], idx: number) => (
    <div
      key={`trend-${song.id}-${idx}`}
      className={`song-card shelf-card trending-card ${currentSong?.id === song.id ? "active" : ""}`}
      onClick={() => playSong(song, list, idx)}
    >
      <div className="trending-art">
        <span className="trending-rank">#{idx + 1}</span>
        <div className="card-thumb-wrapper">
          <img
            src={getHdThumbnail(song.thumbnail)}
            alt={song.title}
            className="card-thumb"
            loading="lazy"
            referrerPolicy="no-referrer"
            onError={(e) => handleImageError(e, song.thumbnail)}
          />
          <div className="card-play-overlay">
            <div className="play-circle-btn">
              <Play size={18} fill="#fff" />
            </div>
          </div>
        </div>
      </div>
      <div className="card-info">
        <span className="card-title" title={song.title}>{song.title}</span>
        <span className="card-artist" title={song.artist}>{song.artist}</span>
      </div>
    </div>
  );

  const renderShelfSkeletons = (keyPrefix: string, sections = 2) => (
    <>
      {Array.from({ length: sections }).map((_, s) => (
        <section key={`${keyPrefix}-sk-${s}`} className="home-section">
          <div className="section-head">
            <div>
              <div className="skeleton-line title home-skeleton-title" />
              <div className="skeleton-line artist home-skeleton-subtitle" />
            </div>
          </div>
          <div className="media-shelf">
            {Array.from({ length: 6 }).map((_, i) => (
              <div key={i} className="song-card shelf-card skeleton-card">
                <div className="card-thumb-wrapper skeleton-thumb" />
                <div className="card-info">
                  <div className="skeleton-line title" />
                  <div className="skeleton-line artist" />
                </div>
              </div>
            ))}
          </div>
        </section>
      ))}
    </>
  );

  const renderFeedShelf = (shelf: HomeShelf, keyPrefix: string) => (
    <section className="home-section" key={`${keyPrefix}-${shelf.id}`}>
      <div className="section-head">
        <div>
          <h2 className="section-title">{shelf.title}</h2>
          {shelf.subtitle && <p className="section-subtitle">{shelf.subtitle}</p>}
        </div>
        {shelf.songs.length > 0 && (
          <button
            className="section-action"
            onClick={() => playSong(shelf.songs[0], shelf.songs, 0)}
            title={`Putar semua lagu di ${shelf.title}`}
          >
            <Play size={13} fill="currentColor" />
            <span>Putar semua</span>
          </button>
        )}
      </div>
      <div className="media-shelf">
        {shelf.songs.map((song, idx) =>
          renderSongCard(song, shelf.songs, idx, `${keyPrefix}-${shelf.id}`)
        )}
      </div>
    </section>
  );

  return (
    <div
      className={`app-container${IS_IOS ? " ios-device" : ""}${nativeTabBar ? " native-tabbar" : ""}`}
      style={
        nativeTabBar
          ? ({ "--native-bar-inset": `${nativeTabInset}px` } as React.CSSProperties)
          : undefined
      }
    >
      {/* Persistent audio element: stays attached to the DOM for the app's lifetime */}
      <audio ref={audioRef} preload="auto" />

      {/* Toast Notification Banner */}
      {errorMessage && (
        <div className="toast-banner">
          <AlertCircle size={18} color="#ff4d4f" />
          <span>{errorMessage}</span>
          <button className="toast-close" onClick={() => setErrorMessage(null)}>
            <X size={16} />
          </button>
        </div>
      )}

      {/* Sidebar */}
      <aside className="sidebar">
        <div className="brand">
          <div className="brand-icon">
            <img src="/kuri-mark.png" alt="Kuri Music" draggable={false} />
          </div>
          <span className="brand-name">Kuri Music</span>
        </div>

        <nav className="nav-list">
          <div
            className={`nav-item ${activeTab === "home" ? "active" : ""}`}
            onClick={() => setActiveTab("home")}
          >
            <Home size={18} />
            <span>Beranda</span>
          </div>

          <div
            className={`nav-item ${activeTab === "search" ? "active" : ""}`}
            onClick={() => setActiveTab("search")}
          >
            <Search size={18} />
            <span>Pencarian</span>
          </div>

          <div
            className={`nav-item ${activeTab === "you" ? "active" : ""}`}
            onClick={() => setActiveTab("you")}
          >
            <UserRound size={18} />
            <span>Kamu</span>
          </div>
        </nav>
      </aside>

      {/* Main Content Area */}
      <main className="main-content">
        {activeTab === "search" && (
        <header className="header">
          <form className="search-box" onSubmit={handleSearch}>
            <Search size={16} color="var(--text-muted)" />
            <input
              type="text"
              className="search-input"
              placeholder="Cari lagu, artis, atau album..."
              value={searchQuery}
              onChange={(e) => {
                const value = e.target.value;
                setSearchQuery(value);
                if (value.trim() === "" && (searchResults.length > 0 || lastSearchQuery || isSearching)) {
                  clearSearchInput();
                }
              }}
              onFocus={() => {
                if (activeTab !== "search" && !lastSearchQuery && searchResults.length === 0) {
                  setActiveTab("search");
                }
              }}
              enterKeyHint="search"
              autoComplete="off"
              autoCapitalize="none"
              autoCorrect="off"
              spellCheck={false}
            />
            {isSearching && <Loader2 size={16} className="spinner" color="var(--accent)" />}
            {!isSearching && searchQuery.trim() !== "" && (
              <button
                type="button"
                className="search-clear-btn"
                aria-label="Hapus pencarian"
                onClick={clearSearchInput}
              >
                <X size={14} />
              </button>
            )}
          </form>

          <div className="header-status">
            <span className="status-dot"></span>
            <span>InnerTube Connected</span>
          </div>
        </header>
        )}

        {/* Home View */}
        {activeTab === "home" && (
          <div className="view-container home-view">
            <div className="home-greeting">
              <h1 className="view-title">{greeting}</h1>
              <p className="view-subtitle">Musik yang sedang tren di YouTube Music, dipilih untukmu.</p>
            </div>

            {/* YouTube Music-style mood & genre chips */}
            <div className="home-chips" role="tablist" aria-label="Jelajahi suasana dan genre">
              <button
                type="button"
                role="tab"
                aria-selected={activeHomeChip === "all"}
                className={`home-chip ${activeHomeChip === "all" ? "active" : ""}`}
                onClick={() => handleSelectHomeChip("all")}
              >
                <Sparkles size={14} />
                <span>Semua</span>
              </button>
              {HOME_CHIPS.map((chip) => (
                <button
                  key={chip.id}
                  type="button"
                  role="tab"
                  aria-selected={activeHomeChip === chip.id}
                  className={`home-chip ${activeHomeChip === chip.id ? "active" : ""}`}
                  onClick={() => handleSelectHomeChip(chip.id)}
                >
                  {chip.label}
                </button>
              ))}
            </div>

            {activeHomeChip === "all" ? (
              <>
                {isLoadingHome && homeFeed.trending.length === 0 && homeFeed.shelves.length === 0 ? (
                  renderShelfSkeletons("home", 3)
                ) : (
                  <>
                    {homeFeed.trending.length > 0 && (
                      <section className="home-section trending-section">
                        <div className="section-head">
                          <div>
                            <h2 className="section-title">
                              <TrendingUp size={18} />
                              {homeFeed.trending_title || "Trending di YouTube Music"}
                            </h2>
                            <p className="section-subtitle">
                              Tangga lagu yang lagi ramai diputar di YouTube Music Indonesia
                            </p>
                          </div>
                          <button
                            className="section-action"
                            onClick={() => playSong(homeFeed.trending[0], homeFeed.trending, 0)}
                            title="Putar semua lagu Trending"
                          >
                            <Play size={13} fill="currentColor" />
                            <span>Putar semua</span>
                          </button>
                        </div>
                        <div className="media-shelf trending-shelf">
                          {homeFeed.trending.map((song, idx) =>
                            renderTrendingCard(song, homeFeed.trending, idx)
                          )}
                        </div>
                      </section>
                    )}

                    {homeFeed.shelves.map((shelf) => renderFeedShelf(shelf, "feed"))}
                  </>
                )}

                {topPlayed.length > 0 && (
                  <section className="home-section">
                    <div className="section-head">
                      <div>
                        <h2 className="section-title">
                          <TrendingUp size={18} />
                          Sering Diputar
                        </h2>
                        <p className="section-subtitle">Lagu yang paling sering kamu putar</p>
                      </div>
                    </div>
                    <div className="media-shelf">
                      {topPlayed.map((stat, idx) =>
                        renderSongCard(stat.song, topPlayedSongs, idx, "top", `${stat.count}×`)
                      )}
                    </div>
                  </section>
                )}

                {recentlyPlayed.length > 0 && (
                  <section className="home-section">
                    <div className="section-head">
                      <div>
                        <h2 className="section-title">
                          <History size={18} />
                          Terakhir Diputar
                        </h2>
                        <p className="section-subtitle">Lanjutkan dari lagu yang terakhir kamu dengarkan</p>
                      </div>
                    </div>
                    <div className="media-shelf">
                      {recentlyPlayed.map((stat, idx) =>
                        renderSongCard(stat.song, recentlyPlayedSongs, idx, "recent")
                      )}
                    </div>
                  </section>
                )}

                {topPlayed.length === 0 && recentlyPlayed.length === 0 && (
                  <div className="home-empty-hint">
                    <Sparkles size={18} />
                    <span>Lagu yang sering kamu putar dan terakhir diputar akan muncul di sini.</span>
                  </div>
                )}

                {!isLoadingHome && homeFeed.trending.length === 0 && homeFeed.shelves.length === 0 && (
                  <div className="home-empty-hint">
                    <AlertCircle size={18} />
                    <span>Beranda belum bisa dimuat. Periksa koneksi internet lalu buka lagi aplikasinya.</span>
                  </div>
                )}
              </>
            ) : chipShelves[activeHomeChip] === undefined ? (
              renderShelfSkeletons(`chip-${activeHomeChip}`, 2)
            ) : chipShelves[activeHomeChip].length > 0 ? (
              chipShelves[activeHomeChip].map((shelf) => renderFeedShelf(shelf, `chip-${activeHomeChip}`))
            ) : (
              <div className="home-empty-hint">
                <AlertCircle size={18} />
                <span>Belum ada lagu untuk kategori ini. Coba pilih suasana atau genre lain.</span>
              </div>
            )}
          </div>
        )}

        {/* Search Results View */}
        {activeTab === "search" && (
          <div className="view-container">
            <div>
              <h1 className="view-title">
                {lastSearchQuery ? `Hasil Pencarian: "${lastSearchQuery}"` : "Cari Musik"}
              </h1>
              <p className="view-subtitle">
                {isSearching
                  ? `Mencari "${lastSearchQuery}"...`
                  : lastSearchQuery
                  ? searchResults.length > 0
                    ? `Ditemukan ${searchResults.length} lagu`
                    : `Tidak ada lagu yang cocok dengan "${lastSearchQuery}"`
                  : "Ketik judul lagu atau nama artis di kotak pencarian di atas"}
              </p>
            </div>

            {isSearching ? (
              <div className="song-list">
                {Array.from({ length: 6 }).map((_, i) => (
                  <div key={i} className="song-row skeleton-card">
                    <div className="skeleton-row-thumb" />
                    <div className="row-info">
                      <div className="skeleton-line title" />
                      <div className="skeleton-line artist" />
                    </div>
                  </div>
                ))}
              </div>
            ) : searchResults.length > 0 ? (
              <div className="song-list">
                {searchResults.map((song, idx) => (
                  <div
                    key={`${song.id}-${idx}`}
                    className={`song-row ${currentSong?.id === song.id ? "active" : ""}`}
                    onClick={() => playSong(song, searchResults, idx)}
                  >
                    <img
                      src={getHdThumbnail(song.thumbnail)}
                      alt={song.title}
                      className="row-thumb"
                      referrerPolicy="no-referrer"
                      onError={(e) => handleImageError(e, song.thumbnail)}
                    />
                    <div className="row-info">
                      <span className="row-title">{song.title}</span>
                      <span className="row-artist">{song.artist}</span>
                    </div>
                    <button
                      className="control-btn"
                      title="Tonton Video Musik HD"
                      onClick={(e) => {
                        e.stopPropagation();
                        playSong(song, searchResults, idx, "video");
                      }}
                    >
                      <Film size={18} />
                    </button>
                    <button
                      className="control-btn"
                      onClick={(e) => {
                        e.stopPropagation();
                        toggleFavorite(song.id);
                      }}
                    >
                      <Heart
                        size={18}
                        color={favorites.has(song.id) ? "var(--accent)" : "var(--text-muted)"}
                        fill={favorites.has(song.id) ? "var(--accent)" : "none"}
                      />
                    </button>
                  </div>
                ))}
              </div>
            ) : lastSearchQuery ? (
              <div className="search-empty-state">
                <Search size={22} />
                <p>
                  Tidak ada hasil untuk "{lastSearchQuery}". Coba kata kunci lain atau pilih dari
                  pencarian terakhir di bawah.
                </p>
              </div>
            ) : null}

            {!isSearching && searchResults.length === 0 && (
              <section className="search-history-section">
                <div className="section-head">
                  <div>
                    <h2 className="section-title">
                      <History size={18} />
                      Pencarian Terakhir
                    </h2>
                    <p className="section-subtitle">Riwayat pencarian tersimpan di perangkat ini</p>
                  </div>
                  {searchHistory.length > 0 && (
                    <button
                      className="section-action"
                      onClick={clearSearchHistory}
                      title="Hapus semua riwayat pencarian"
                    >
                      <Trash2 size={13} />
                      <span>Hapus</span>
                    </button>
                  )}
                </div>
                {searchHistory.length > 0 ? (
                  <div className="search-history-list">
                    {searchHistory.map((item) => (
                      <div key={item.query} className="search-history-chip">
                        <button
                          className="chip-main"
                          onClick={() => runSearch(item.query)}
                          title={`Cari ulang: ${item.query}`}
                        >
                          <Clock size={14} />
                          <span>{item.query}</span>
                        </button>
                        <button
                          className="chip-remove"
                          aria-label={`Hapus ${item.query}`}
                          onClick={() => removeSearchHistory(item.query)}
                        >
                          <X size={13} />
                        </button>
                      </div>
                    ))}
                  </div>
                ) : (
                  <div className="home-empty-hint">
                    <Clock size={18} />
                    <span>
                      Belum ada riwayat pencarian. Kata kunci yang kamu cari akan tersimpan otomatis
                      di sini.
                    </span>
                  </div>
                )}
              </section>
            )}
          </div>
        )}

        {/* You / Profile View */}
        {activeTab === "you" && (
          <div className="view-container you-view">
            <div className="you-topbar">
              <div className="you-topbar-label">
                <span className="status-dot"></span>
                <span>Profil Lokal</span>
              </div>
              <button
                type="button"
                className="settings-trigger-btn"
                onClick={() => setIsSettingsOpen(true)}
                aria-label="Buka Pengaturan"
                title="Pengaturan"
              >
                <Settings size={18} />
                <span>Pengaturan</span>
              </button>
            </div>

            <section className="you-hero">
              <div className="you-avatar">
                <UserRound size={34} />
              </div>
              <div className="you-identity">
                <h1 className="view-title">Kamu</h1>
                <p className="view-subtitle">
                  Profil lokal Kuri Music • data tersimpan di perangkat ini
                </p>
              </div>
            </section>

            <div className="you-stats">
              <div className="you-stat">
                <Play size={18} />
                <span className="you-stat-value">{totalPlayCount}</span>
                <span className="you-stat-label">Lagu diputar</span>
              </div>
              <div className="you-stat">
                <Heart size={18} />
                <span className="you-stat-value">{favorites.size}</span>
                <span className="you-stat-label">Favorit</span>
              </div>
              <div className="you-stat">
                <History size={18} />
                <span className="you-stat-value">{searchHistory.length}</span>
                <span className="you-stat-label">Pencarian</span>
              </div>
            </div>

            <section className="home-section">
              <div className="section-head">
                <div>
                  <h2 className="section-title">
                    <Heart size={18} />
                    Favorit Kamu
                  </h2>
                  <p className="section-subtitle">Lagu yang kamu tandai dengan hati</p>
                </div>
              </div>
              {favoriteSongs.length > 0 ? (
                <div className="song-list">
                  {favoriteSongs.map((song, idx) => (
                    <div
                      key={song.id}
                      className={`song-row ${currentSong?.id === song.id ? "active" : ""}`}
                      onClick={() => playSong(song, favoriteSongs, idx)}
                    >
                      <img
                        src={getHdThumbnail(song.thumbnail)}
                        alt={song.title}
                        className="row-thumb"
                        referrerPolicy="no-referrer"
                        onError={(e) => handleImageError(e, song.thumbnail)}
                      />
                      <div className="row-info">
                        <span className="row-title">{song.title}</span>
                        <span className="row-artist">{song.artist}</span>
                      </div>
                      <button
                        className="control-btn"
                        title="Hapus dari favorit"
                        onClick={(e) => {
                          e.stopPropagation();
                          toggleFavorite(song.id);
                        }}
                      >
                        <Heart size={18} color="var(--accent)" fill="var(--accent)" />
                      </button>
                    </div>
                  ))}
                </div>
              ) : (
                <div className="home-empty-hint">
                  <Heart size={18} />
                  <span>
                    Belum ada lagu favorit. Ketuk ikon hati pada sebuah lagu untuk menyimpannya di
                    sini.
                  </span>
                </div>
              )}
            </section>

            {topPlayed.length > 0 && (
              <section className="home-section">
                <div className="section-head">
                  <div>
                    <h2 className="section-title">
                      <TrendingUp size={18} />
                      Sering Diputar
                    </h2>
                    <p className="section-subtitle">Lagu yang paling sering kamu putar</p>
                  </div>
                </div>
                <div className="song-list">
                  {topPlayed.slice(0, 5).map((stat, idx) => (
                    <div
                      key={stat.song.id}
                      className={`song-row ${currentSong?.id === stat.song.id ? "active" : ""}`}
                      onClick={() => playSong(stat.song, topPlayedSongs, idx)}
                    >
                      <img
                        src={getHdThumbnail(stat.song.thumbnail)}
                        alt={stat.song.title}
                        className="row-thumb"
                        referrerPolicy="no-referrer"
                        onError={(e) => handleImageError(e, stat.song.thumbnail)}
                      />
                      <div className="row-info">
                        <span className="row-title">{stat.song.title}</span>
                        <span className="row-artist">{stat.song.artist}</span>
                      </div>
                      <span className="you-play-count">{stat.count}×</span>
                    </div>
                  ))}
                </div>
              </section>
            )}
          </div>
        )}
      </main>

      {/* Bottom Media Player Bar */}
      <footer className="player-bar">
        {/* Thin progress line shown on top of the mini player on phones */}
        <div className="player-progress" aria-hidden="true">
          <div
            className="player-progress-fill"
            style={{
              width: `${duration > 0 ? Math.min(100, Math.max(0, (currentTime / duration) * 100)) : 0}%`,
            }}
          />
        </div>

        {/* Left Track Info */}
        <div className="player-left">
          {currentSong ? (
            <>
              <div
                className="current-thumb-wrapper"
                onClick={() => setIsExpandedPlayerOpen(true)}
                title="Klik untuk membuka layar penuh pemutar"
              >
                <img
                  src={getHdThumbnail(currentSong.thumbnail)}
                  alt={currentSong.title}
                  className="current-thumb"
                  referrerPolicy="no-referrer"
                  onError={(e) => handleImageError(e, currentSong.thumbnail)}
                />
                <div className="thumb-hover-overlay">
                  <Maximize2 size={16} />
                </div>
              </div>
              <div
                className="current-info clickable"
                onClick={() => setIsExpandedPlayerOpen(true)}
                title="Klik untuk membuka layar penuh pemutar"
              >
                <span className="current-title" title={currentSong.title}>
                  {currentSong.title}
                </span>
                <span className="current-artist" title={currentSong.artist}>
                  {currentSong.artist}
                </span>
              </div>

              {/* Mode switch pill in bottom bar */}
              <div className="mini-mode-pill">
                <button
                  className={`mini-pill-btn ${playerMode === "song" ? "active" : ""}`}
                  onClick={(e) => {
                    e.stopPropagation();
                    switchPlayerMode("song");
                  }}
                  title="Mode Lagu (Audio)"
                >
                  <Music2 size={12} style={{ marginRight: 3, verticalAlign: -1 }} />
                  Lagu
                </button>
                <button
                  className={`mini-pill-btn ${playerMode === "video" ? "active" : ""}`}
                  onClick={(e) => {
                    e.stopPropagation();
                    switchPlayerMode("video");
                  }}
                  title="Mode Video (Tonton MV HD)"
                >
                  <Film size={12} style={{ marginRight: 3, verticalAlign: -1 }} />
                  Video
                </button>
              </div>
              <button
                className="control-btn"
                onClick={() => toggleFavorite(currentSong.id)}
              >
                <Heart
                  size={18}
                  color={favorites.has(currentSong.id) ? "var(--accent)" : "var(--text-muted)"}
                  fill={favorites.has(currentSong.id) ? "var(--accent)" : "none"}
                />
              </button>
            </>
          ) : (
            <span style={{ fontSize: 13, color: "var(--text-faint)" }}>
              Tidak ada lagu yang sedang diputar
            </span>
          )}
        </div>

        {/* Center Controls & Seekbar */}
        <div className="player-center">
          <div className="player-controls">
            <button
              className={`control-btn ${isShuffle ? "active" : ""}`}
              onClick={() => setIsShuffle(!isShuffle)}
              title="Acak"
            >
              <Shuffle size={16} />
            </button>

            <button className="control-btn" onClick={handlePrevious} title="Sebelumnya">
              <SkipBack size={18} />
            </button>

            <button className="play-main-btn" onClick={togglePlay} title="Putar / Jeda">
              {isLoadingStream ? (
                <Loader2 size={20} className="spinner" />
              ) : isPlaying ? (
                <Pause size={20} fill="currentColor" />
              ) : (
                <Play size={20} fill="currentColor" style={{ marginLeft: 2 }} />
              )}
            </button>

            <button className="control-btn" onClick={handleNext} title="Berikutnya">
              <SkipForward size={18} />
            </button>

            <button
              className={`control-btn ${repeatMode !== "off" ? "active" : ""}`}
              onClick={toggleRepeat}
              title={`Ulangi: ${repeatMode}`}
            >
              {repeatMode === "one" ? <Repeat1 size={16} /> : <Repeat size={16} />}
            </button>

            <button
              className={`control-btn ${isAutoplayEnabled ? "active" : ""}`}
              onClick={() => setIsAutoplayEnabled((prev) => !prev)}
              title={
                isAutoplayEnabled
                  ? `Autoplay Genre Aktif${seedSong ? ` (${seedSong.title})` : ""}`
                  : "Autoplay Genre Nonaktif"
              }
            >
              <InfinityIcon size={16} />
            </button>
          </div>

          <div className="player-seekbar">
            <span className="time-label">{formatTime(currentTime)}</span>
            <input
              type="range"
              className="seek-slider"
              style={seekStyle}
              min={0}
              max={duration || 100}
              step={0.1}
              value={currentTime}
              onChange={handleSeek}
              aria-label="Posisi lagu"
            />
            <span className="time-label">{formatTime(duration)}</span>
          </div>
        </div>

        {/* Right Volume Controls */}
        <div className="player-right">
          <button className="control-btn" onClick={toggleMute} title="Volume / Mute">
            {isMuted || volume === 0 ? (
              <VolumeX size={18} />
            ) : volume < 0.5 ? (
              <Volume1 size={18} />
            ) : (
              <Volume2 size={18} />
            )}
          </button>

          {!IS_IOS && (
            <input
              type="range"
              className="volume-slider"
              min={0}
              max={1}
              step={0.01}
              value={isMuted ? 0 : volume}
              onChange={handleVolume}
            />
          )}

          {currentSong && (
            <button
              className={`control-btn ${isExpandedPlayerOpen && expandedTab === "lyrics" ? "active" : ""}`}
              onClick={openLyrics}
              title="Lirik Sinkron Realtime"
            >
              <Mic2 size={18} />
            </button>
          )}

          {currentSong && (
            <button
              className="control-btn"
              onClick={() => {
                setExpandedTab("stage");
                setIsExpandedPlayerOpen(true);
              }}
              title="Perbesar Layar Penuh Pemutar"
            >
              <Maximize2 size={18} />
            </button>
          )}
        </div>
      </footer>

      {/* Floating Mini PIP Video Player when browsing while Video mode is active */}
      {playerMode === "video" && currentStream?.video_url && !isExpandedPlayerOpen && (
        <div
          className="mini-pip-video-container"
          onClick={() => setIsExpandedPlayerOpen(true)}
          title="Klik untuk memperbesar video layar penuh"
        >
          <video
            ref={miniVideoRef}
            src={currentStream.video_url}
            className="mini-pip-video"
            muted
            autoPlay
            playsInline
            onLoadedMetadata={() => {
              if (miniVideoRef.current && audioRef.current) {
                miniVideoRef.current.currentTime = audioRef.current.currentTime;
                if (isPlaying) {
                  miniVideoRef.current.play().catch(() => {});
                }
              }
            }}
          />
          <div className="mini-pip-overlay">
            <Maximize2 size={16} />
            <span>Perbesar Video</span>
          </div>
        </div>
      )}

      {/* Expanded Now Playing Overlay */}
      {isExpandedPlayerOpen && currentSong && (
        <div className="expanded-player-overlay">
          {/* Ambient blurred backdrop using current album art */}
          <div
            className="expanded-backdrop"
            style={{ backgroundImage: `url(${getBackdropThumbnail(currentSong)})` }}
          />
          <div className={`expanded-backdrop-tint ${expandedTab === "lyrics" ? "lyrics-mode" : ""}`} />

          {/* Top Bar / Header */}
          <div className="expanded-topbar">
            <button
              className="expanded-collapse-btn"
              onClick={() => setIsExpandedPlayerOpen(false)}
              title="Tutup Layar Penuh (Esc)"
            >
              <ChevronDown size={20} />
              <span>Tutup</span>
            </button>

            <div style={{ display: "flex", alignItems: "center", gap: 12 }}>
              <div className="player-mode-switcher">
                <button
                  className={`mode-tab ${playerMode === "song" ? "active" : ""}`}
                  onClick={() => switchPlayerMode("song")}
                  title="Mode Lagu (Audio HD + Cover Art)"
                >
                  <Music2 size={14} />
                  <span>Lagu</span>
                </button>
                <button
                  className={`mode-tab ${playerMode === "video" ? "active" : ""}`}
                  onClick={() => switchPlayerMode("video")}
                  title="Mode Video (Music Video 720p HD)"
                >
                  <Film size={14} />
                  <span>Video</span>
                </button>
              </div>

              <button
                className="expanded-topbar-btn"
                onClick={() => toggleFavorite(currentSong.id)}
                title="Favorit"
              >
                <Heart
                  size={20}
                  color={favorites.has(currentSong.id) ? "var(--accent)" : "var(--text-muted)"}
                  fill={favorites.has(currentSong.id) ? "var(--accent)" : "none"}
                />
              </button>
            </div>
          </div>

          {/* Unified Now Playing View: artwork, lyrics, and queue share one stage */}
          <div className="expanded-content">
            <div className="expanded-visual-stage">
              {expandedTab === "lyrics" ? (
                <div
                  className={`expanded-lyrics-panel ${isLyricsActivating ? "lyrics-activating" : ""}`}
                >
                  {/* Sumber lirik aktif (pemilihan sumber ada di Pengaturan) */}
                  <div className="lyrics-provider-bar">
                    <div className="lyrics-provider-badge">
                      <Sparkles size={13} color="var(--accent)" />
                      <span>
                        Sumber:{" "}
                        <strong>
                          {lyricsData?.provider && lyricsData.provider !== "None"
                            ? lyricsData.provider
                            : lyricsProvider === "auto"
                            ? "Otomatis (Multi-Sumber)"
                            : LYRICS_PROVIDERS.find((p) => p.id === lyricsProvider)?.label ??
                              "Otomatis"}
                        </strong>
                      </span>
                    </div>
                  </div>

                  {isLoadingLyrics ? (
                    <div className="lyrics-empty-state">
                      <Loader2 size={36} className="spinner" color="var(--accent)" />
                      <p>Sedang mencari dan menyinkronkan lirik...</p>
                    </div>
                  ) : lyricsData?.instrumental ? (
                    <div className="lyrics-empty-state">
                      <Music2 size={48} color="var(--accent)" />
                      <h3>Musik Instrumental</h3>
                      <p>Lagu ini tidak memiliki vokal atau lirik kata-per-kata.</p>
                    </div>
                  ) : parsedLyrics.length > 0 ? (
                    <>
                      <div
                        className="lyrics-scroll-container"
                        ref={lyricsContainerRef}
                        onScroll={handleLyricsScroll}
                        onWheel={handleLyricsUserInteract}
                        onTouchStart={handleLyricsUserInteract}
                      >
                        {parsedLyrics.map((line, idx) => {
                          const isActive = idx === activeLyricIndex;
                          const isPast = activeLyricIndex >= 0 && idx < activeLyricIndex;
                          const distance = activeLyricIndex >= 0 ? Math.abs(idx - activeLyricIndex) : idx;
                          const clampedDist = Math.min(distance, 4);
                          const lyricAlpha = isActive ? 1 : Math.max(0.18, 0.58 - 0.1 * clampedDist);
                          const lyricBlur = isActive ? 0 : clampedDist * 0.7;
                          // Skala bertahap gaya Apple Music: baris aktif paling besar,
                          // makin jauh makin kecil (hanya transform, tanpa reflow layout).
                          const lyricScale = isActive ? 1.035 : Math.max(0.92, 0.985 - clampedDist * 0.014);

                          return (
                            <LyricLineRow
                              key={idx}
                              line={line}
                              index={idx}
                              isActive={isActive}
                              isPast={isPast}
                              alpha={lyricAlpha}
                              blur={lyricBlur}
                              scale={lyricScale}
                              isActivating={isLyricsActivating}
                              onSelect={handleLyricClick}
                            />
                          );
                        })}
                      </div>
                      {isUserScrollingLyrics && (
                        <button className="lyrics-sync-pill" onClick={scrollToActiveLyric}>
                          <Sparkles size={14} />
                          <span>Kembali ke Lirik Aktif</span>
                        </button>
                      )}
                    </>
                  ) : lyricsData?.plain_lyrics ? (
                    <div className="lyrics-scroll-container">
                      <div className="lyrics-plain-text">
                        {lyricsData.plain_lyrics}
                      </div>
                    </div>
                  ) : (
                    <div className="lyrics-empty-state">
                      <AlignLeft size={44} color="var(--text-faint)" />
                      <h3>Lirik Belum Tersedia</h3>
                      <p>
                        Lirik belum ditemukan di sumber yang aktif. Coba ganti sumber lirik di
                        Pengaturan (tab Kamu).
                      </p>
                    </div>
                  )}
                </div>
              ) : expandedTab === "queue" ? (
                <div className="expanded-queue-panel">
                  <div className="expanded-queue-header">
                    <ListMusic size={18} color="var(--accent)" />
                    <h2>Antrean Pemutaran</h2>
                    <span className="expanded-queue-count">{queue.length} lagu</span>
                  </div>
                  <div className="song-list">
                    {queue.map((song, idx) => (
                      <div
                        key={`${song.id}-${idx}`}
                        className={`song-row ${idx === currentIndex ? "active" : ""}`}
                        onClick={() => {
                          setCurrentIndex(idx);
                          playSong(song);
                        }}
                      >
                        <span style={{ fontSize: 13, color: "var(--text-faint)", width: 24 }}>
                          {idx + 1}
                        </span>
                        <img
                          src={getHdThumbnail(song.thumbnail)}
                          alt={song.title}
                          className="row-thumb"
                          referrerPolicy="no-referrer"
                          onError={(e) => handleImageError(e, song.thumbnail)}
                        />
                        <div className="row-info">
                          <span className="row-title">{song.title}</span>
                          <span className="row-artist">{song.artist}</span>
                        </div>
                        {idx === currentIndex && (
                          <Radio size={16} color="var(--accent)" className="spinner" />
                        )}
                      </div>
                    ))}
                  </div>
                </div>
              ) : (
                /* Big Hero Artwork OR Video Player */
                <div className="expanded-art-container">
                  {playerMode === "song" ? (
                    <div className={`expanded-art-card ${isPlaying ? "playing" : ""}`}>
                      <img
                        src={getHdThumbnail(currentSong.thumbnail)}
                        alt={currentSong.title}
                        className="expanded-art-img"
                        referrerPolicy="no-referrer"
                        onError={(e) => handleImageError(e, currentSong.thumbnail)}
                      />
                    </div>
                  ) : (
                    <div className="expanded-video-card">
                      {currentStream?.video_url ? (
                        <>
                          <video
                            ref={videoRef}
                            src={currentStream.video_url}
                            className="expanded-video-player"
                            muted
                            autoPlay
                            playsInline
                            onClick={togglePlay}
                            onLoadedMetadata={() => {
                              if (videoRef.current && audioRef.current) {
                                videoRef.current.currentTime = audioRef.current.currentTime;
                                if (isPlaying) {
                                  videoRef.current.play().catch(() => {});
                                }
                              }
                            }}
                          />
                          <div className="video-hd-pill">Full HD 720p</div>
                        </>
                      ) : (
                        <div className="video-not-found-card">
                          <Loader2 size={36} className="spinner" color="var(--accent)" />
                          <span>Sedang memuat video musik Full HD...</span>
                        </div>
                      )}
                    </div>
                  )}
                </div>
              )}
            </div>

            {/* Bottom dock: Track Info, Timeline & Controls */}
            <div className="expanded-details-container">
              <div className="expanded-track-info">
                <h1 className="expanded-title" title={currentSong.title}>
                  {currentSong.title}
                </h1>
                <p className="expanded-artist" title={currentSong.artist}>
                  {currentSong.artist}
                </p>
              </div>

              {/* Seekbar / Timeline */}
              <div className="expanded-seekbar-section">
                <input
                  type="range"
                  className="expanded-seek-slider"
                  style={seekStyle}
                  min={0}
                  max={duration || 100}
                  step={0.1}
                  value={currentTime}
                  onChange={handleSeek}
                  aria-label="Posisi lagu"
                />
                <div className="expanded-time-row">
                  <span>{formatTime(currentTime)}</span>
                  <span>{formatTime(duration)}</span>
                </div>
              </div>

              {/* Main Playback Controls: Lirik (kiri) ... Antrean (kanan) */}
              <div className="expanded-controls-row">
                <button
                  className={`expanded-control-btn control-shortcut ${expandedTab === "lyrics" ? "active" : ""}`}
                  onClick={() => handleSelectTab(expandedTab === "lyrics" ? "stage" : "lyrics")}
                  title={expandedTab === "lyrics" ? "Tutup Lirik" : "Tampilkan Lirik"}
                  aria-label="Lirik"
                  aria-pressed={expandedTab === "lyrics"}
                >
                  <Mic2 size={20} />
                </button>

                <button
                  className={`expanded-control-btn ${isShuffle ? "active" : ""}`}
                  onClick={() => setIsShuffle(!isShuffle)}
                  title="Acak"
                >
                  <Shuffle size={20} />
                </button>

                <button
                  className="expanded-control-btn"
                  onClick={handlePrevious}
                  title="Sebelumnya"
                >
                  <SkipBack size={24} />
                </button>

                <button
                  className="expanded-play-btn"
                  onClick={togglePlay}
                  title="Putar / Jeda"
                >
                  {isLoadingStream ? (
                    <Loader2 size={32} className="spinner" />
                  ) : isPlaying ? (
                    <Pause size={32} fill="currentColor" />
                  ) : (
                    <Play size={32} fill="currentColor" style={{ marginLeft: 4 }} />
                  )}
                </button>

                <button
                  className="expanded-control-btn"
                  onClick={handleNext}
                  title="Berikutnya"
                >
                  <SkipForward size={24} />
                </button>

                <button
                  className={`expanded-control-btn ${repeatMode !== "off" ? "active" : ""}`}
                  onClick={toggleRepeat}
                  title={`Ulangi: ${repeatMode}`}
                >
                  {repeatMode === "one" ? <Repeat1 size={20} /> : <Repeat size={20} />}
                </button>

                <button
                  className={`expanded-control-btn ${isAutoplayEnabled ? "active" : ""}`}
                  onClick={() => setIsAutoplayEnabled((prev) => !prev)}
                  title={
                    isAutoplayEnabled
                      ? `Autoplay Genre Aktif${seedSong ? ` (${seedSong.title})` : ""}`
                      : "Autoplay Genre Nonaktif"
                  }
                >
                  <InfinityIcon size={20} />
                </button>

                <button
                  className={`expanded-control-btn control-shortcut ${expandedTab === "queue" ? "active" : ""}`}
                  onClick={() => handleSelectTab(expandedTab === "queue" ? "stage" : "queue")}
                  title={expandedTab === "queue" ? "Tutup Antrean" : `Antrean (${queue.length})`}
                  aria-label="Antrean"
                  aria-pressed={expandedTab === "queue"}
                >
                  <ListMusic size={20} />
                </button>
              </div>

              {/* Bottom Extra Toolbar: Volume + Stream Badge */}
              <div className="expanded-bottom-toolbar">
                <div className="expanded-volume-control">
                  <button className="expanded-vol-btn" onClick={toggleMute}>
                    {isMuted || volume === 0 ? (
                      <VolumeX size={18} />
                    ) : volume < 0.5 ? (
                      <Volume1 size={18} />
                    ) : (
                      <Volume2 size={18} />
                    )}
                  </button>
                  {!IS_IOS && (
                    <input
                      type="range"
                      className="expanded-volume-slider"
                      min={0}
                      max={1}
                      step={0.01}
                      value={isMuted ? 0 : volume}
                      onChange={handleVolume}
                    />
                  )}
                </div>

                <div className="expanded-stream-badge">
                  <Radio size={14} className="badge-icon pulse" />
                  <span>
                    {playerMode === "video" ? "720p HD • High Bitrate" : "160 kbps • Opus Hi-Fi"}
                  </span>
                </div>
              </div>
            </div>
          </div>
        </div>
      )}

      {/* Settings Modal (dibuka dari tombol Pengaturan di tab Kamu) */}
      {isSettingsOpen && (
        <div
          className="settings-overlay"
          role="presentation"
          onClick={(e) => {
            if (e.target === e.currentTarget) setIsSettingsOpen(false);
          }}
        >
          <div
            className="settings-modal"
            role="dialog"
            aria-modal="true"
            aria-labelledby="settings-title"
          >
            <div className="settings-header">
              <div className="settings-title-wrap">
                <div className="settings-title-icon">
                  <Settings size={20} color="#fff" />
                </div>
                <div>
                  <h2 id="settings-title" className="settings-title">
                    Pengaturan
                  </h2>
                  <p className="settings-subtitle">Sesuaikan pengalaman mendengarkanmu</p>
                </div>
              </div>
              <button
                type="button"
                className="settings-close-btn"
                onClick={() => setIsSettingsOpen(false)}
                aria-label="Tutup Pengaturan"
              >
                <X size={18} />
              </button>
            </div>

            <section className="settings-section" aria-labelledby="settings-lyrics-title">
              <div className="settings-section-head">
                <h3 id="settings-lyrics-title" className="settings-section-title">
                  <Mic2 size={16} color="var(--accent)" />
                  Sumber Lirik
                </h3>
                <p className="settings-section-desc">
                  Pilih sumber yang dipakai untuk mencari lirik lagu yang sedang diputar. Jika
                  sumber pilihan tidak menemukan hasil, Kuri Music otomatis mencoba sumber lain.
                </p>
              </div>

              <div className="settings-provider-list" role="radiogroup" aria-label="Sumber lirik">
                {LYRICS_PROVIDERS.map((provider) => {
                  const active = lyricsProvider === provider.id;
                  return (
                    <button
                      key={provider.id}
                      type="button"
                      role="radio"
                      aria-checked={active}
                      data-provider={provider.id}
                      className={`settings-provider-option ${active ? "active" : ""}`}
                      onClick={() => setLyricsProvider(provider.id)}
                    >
                      <span className="settings-provider-radio" aria-hidden="true">
                        {active && <Check size={13} strokeWidth={3} />}
                      </span>
                      <span className="settings-provider-info">
                        <span className="settings-provider-name">
                          {provider.label}
                          <span className="settings-provider-tag">{provider.tag}</span>
                        </span>
                        <span className="settings-provider-desc">{provider.description}</span>
                      </span>
                    </button>
                  );
                })}
              </div>
            </section>

            <div className="settings-footer">
              <span className="settings-footer-note">
                Pilihan tersimpan otomatis di perangkat ini.
              </span>
              <button
                type="button"
                className="settings-done-btn"
                onClick={() => setIsSettingsOpen(false)}
              >
                Selesai
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
