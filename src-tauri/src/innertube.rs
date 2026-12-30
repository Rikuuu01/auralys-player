use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Song {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub thumbnail: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct StreamInfo {
    pub url: String,
    pub itag: u32,
    pub mime_type: String,
    pub bitrate: u64,
    pub content_length: u64,
    /// Durasi asli stream (ms) dari katalog InnerTube / parameter `dur` URL googlevideo.
    /// 0 kalau tidak diketahui. Dipakai untuk mengoreksi durasi yang dilaporkan AVFoundation
    /// di iOS (fMP4 googlevideo terbaca 2x panjang aslinya).
    #[serde(default)]
    pub duration_ms: u64,
    /// User-Agent milik client InnerTube yang menghasilkan URL ini (harus dipakai saat fetch ke googlevideo).
    #[serde(default)]
    pub user_agent: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TrackStreams {
    pub audio: StreamInfo,
    pub video: Option<StreamInfo>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct HomeShelf {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub songs: Vec<Song>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct HomeFeed {
    /// Lagu dari tangga lagu "Trending" YouTube Music (mis. Trending 20 Indonesia).
    pub trending: Vec<Song>,
    pub trending_title: String,
    /// Rak tematik: chart resmi YouTube Music + hasil pencarian (Rilis Baru, Populer, dll).
    pub shelves: Vec<HomeShelf>,
}

static VISITOR_ID: Mutex<Option<String>> = Mutex::new(None);

const USER_AGENT_WEB: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";
pub const USER_AGENT_VISIONOS: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15";

fn visitor_cache_path() -> std::path::PathBuf {
    std::env::temp_dir().join("auralys_visitor.txt")
}

fn get_cached_visitor_id() -> Option<String> {
    if let Ok(guard) = VISITOR_ID.lock() {
        if let Some(ref id) = *guard {
            return Some(id.clone());
        }
    }
    // Try reading from disk
    if let Ok(s) = std::fs::read_to_string(visitor_cache_path()) {
        let trimmed = s.trim().to_string();
        if !trimmed.is_empty() {
            if let Ok(mut guard) = VISITOR_ID.lock() {
                *guard = Some(trimmed.clone());
            }
            return Some(trimmed);
        }
    }
    None
}

fn set_cached_visitor_id(id: String) {
    if !id.is_empty() {
        if let Ok(mut guard) = VISITOR_ID.lock() {
            *guard = Some(id.clone());
        }
        let _ = std::fs::write(visitor_cache_path(), id);
    }
}

pub async fn fetch_fresh_visitor_id() -> Option<String> {
    let client = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(5))
        .timeout(std::time::Duration::from_secs(8))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    let body = serde_json::json!({
        "context": {
            "client": {
                "clientName": "WEB_REMIX",
                "clientVersion": "1.20240101.01.00",
                "hl": "en",
                "gl": "US"
            }
        },
        "query": "top hits"
    });

    // Koneksi seluler pertama kadang lambat / gagal sementara; coba dua kali.
    for _ in 0..2 {
        if let Ok(resp) = client
            .post("https://music.youtube.com/youtubei/v1/search?prettyPrint=false")
            .header("Content-Type", "application/json")
            .header("User-Agent", USER_AGENT_WEB)
            .json(&body)
            .send()
            .await
        {
            if let Ok(json) = resp.json::<serde_json::Value>().await {
                if let Some(vid) = json.pointer("/responseContext/visitorData").and_then(|v| v.as_str()) {
                    let s = vid.to_string();
                    set_cached_visitor_id(s.clone());
                    return Some(s);
                }
            }
        }
    }
    None
}

pub fn upgrade_thumbnail_to_hd(url: &str) -> String {
    if url.is_empty() {
        return String::new();
    }
    // Google User Content (yt3 / lh3): replace with =w544-h544-l90-rj
    // w544 is YouTube Music's official HD standard (pre-cached globally, 100% reliable)
    if url.contains("googleusercontent.com") {
        let base = match url.find('=') {
            Some(pos) => &url[..pos],
            None => url,
        };
        return format!("{}=w544-h544-l90-rj", base);
    }
    // YouTube image CDN (i.ytimg.com): replace with hqdefault.jpg
    if url.contains("i.ytimg.com") {
        if url.contains("/hqdefault.jpg") {
            return url.to_string();
        }
        for name in &["/maxresdefault.jpg", "/sddefault.jpg", "/mqdefault.jpg", "/default.jpg"] {
            if url.contains(name) {
                return url.replace(name, "/hqdefault.jpg");
            }
        }
    }
    url.to_string()
}

fn score_video_format(itag: u32, height: u64, bitrate: u64) -> u64 {
    // We prioritize H.264 720p (itag 136) and 1080p (itag 137) because they buffer instantly in <50ms,
    // use 100% GPU hardware acceleration on Windows, and keep audio/video in perfect lockstep.
    let base = match itag {
        136 => 100_000, // 720p H.264 MP4 - Optimal for instant startup & crisp HD
        137 => 95_000,  // 1080p H.264 MP4
        247 => 85_000,  // 720p VP9
        248 => 80_000,  // 1080p VP9
        135 => 60_000,  // 480p MP4
        244 => 55_000,  // 480p VP9
        134 => 40_000,  // 360p MP4
        243 => 35_000,  // 360p VP9
        _ => {
            if height >= 720 {
                70_000
            } else if height >= 480 {
                50_000
            } else {
                20_000
            }
        }
    };
    base + (bitrate / 1000).min(5000)
}

/// Parse satu `musicResponsiveListItemRenderer` (hasil pencarian, chart, atau playlist)
/// menjadi `Song`. Mengembalikan `None` kalau bukan lagu yang bisa diputar.
fn parse_responsive_song(r: &serde_json::Value) -> Option<Song> {
    let flex = r.get("flexColumns").and_then(|f| f.as_array())?;
    if flex.is_empty() {
        return None;
    }

    let title = flex
        .first()
        .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs/0/text"))
        .and_then(|t| t.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if title.is_empty() {
        return None;
    }

    let mut video_id = flex
        .first()
        .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs/0/navigationEndpoint/watchEndpoint/videoId"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if video_id.is_empty() {
        video_id = r
            .pointer("/playlistItemData/videoId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
    }
    if video_id.is_empty() {
        video_id = r
            .pointer("/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
    }
    if video_id.is_empty() {
        return None;
    }

    let mut artist = String::new();
    if flex.len() > 1 {
        if let Some(runs) = flex[1]
            .pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs")
            .and_then(|v| v.as_array())
        {
            for run in runs {
                if let Some(txt) = run.get("text").and_then(|t| t.as_str()) {
                    let trimmed = txt.trim();
                    if trimmed == "\u{2022}" || trimmed == "|" || trimmed == "\u{00b7}" || trimmed == "\u{2013}" {
                        break;
                    }
                    artist.push_str(txt);
                }
            }
        }
    }
    let artist = artist.trim().to_string();

    let raw_thumb = r
        .pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
        .and_then(|t| t.as_array())
        .and_then(|arr| arr.last())
        .and_then(|last| last.get("url"))
        .and_then(|u| u.as_str())
        .unwrap_or("");
    let thumbnail = if raw_thumb.is_empty() {
        upgrade_thumbnail_to_hd(&format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", video_id))
    } else {
        upgrade_thumbnail_to_hd(raw_thumb)
    };

    Some(Song {
        id: video_id,
        title,
        artist,
        thumbnail,
    })
}

pub async fn search_music(query: &str) -> Result<Vec<Song>, String> {
    let client = reqwest::Client::new();
    let mut client_ctx = serde_json::json!({
        "clientName": "WEB_REMIX",
        "clientVersion": "1.20240101.01.00",
        "hl": "en",
        "gl": "US"
    });

    if let Some(ref vid) = get_cached_visitor_id() {
        client_ctx["visitorData"] = serde_json::json!(vid);
    }

    // Filter by Song entity only (params: "EgWKAQIIAWoKEAkQAxAEEAUQEQ==")
    // This eliminates duplicate "Video", "Album", or "Artist" cards, returning 1 unified entry per song!
    let body = serde_json::json!({
        "context": {
            "client": client_ctx
        },
        "query": query,
        "params": "EgWKAQIIAWoKEAkQAxAEEAUQEQ=="
    });

    let mut req_builder = client
        .post("https://music.youtube.com/youtubei/v1/search?prettyPrint=false")
        .header("Content-Type", "application/json")
        .header("User-Agent", USER_AGENT_WEB);

    if let Some(ref vid) = get_cached_visitor_id() {
        req_builder = req_builder.header("X-Goog-Visitor-Id", vid);
    }

    let resp = req_builder
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Failed to send search request: {}", e))?;

    let json: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse search JSON: {}", e))?;

    // Extract visitorData to keep it fresh
    if let Some(vid) = json.pointer("/responseContext/visitorData").and_then(|v| v.as_str()) {
        set_cached_visitor_id(vid.to_string());
    }

    let mut songs = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();
    let mut seen_titles = std::collections::HashSet::new();

    let sections = json
        .pointer("/contents/tabbedSearchResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
        .and_then(|v| v.as_array());

    if let Some(sections) = sections {
        for s in sections {
            let empty_vec = Vec::new();
            let contents = if let Some(msr) = s.get("musicShelfRenderer") {
                msr.get("contents").and_then(|c| c.as_array()).unwrap_or(&empty_vec)
            } else if let Some(isr) = s.get("itemSectionRenderer") {
                isr.get("contents").and_then(|c| c.as_array()).unwrap_or(&empty_vec)
            } else {
                &empty_vec
            };

            for item in contents {
                let r = if let Some(rend) = item.get("musicResponsiveListItemRenderer") {
                    rend
                } else if let Some(shelf) = item.get("musicShelfRenderer") {
                    if let Some(first) = shelf.get("contents").and_then(|c| c.as_array()).and_then(|arr| arr.first()).and_then(|f| f.get("musicResponsiveListItemRenderer")) {
                        first
                    } else {
                        continue;
                    }
                } else {
                    continue;
                };

                let Some(song) = parse_responsive_song(r) else {
                    continue;
                };

                // Deduplicate by videoId and by normalized (title, artist)
                let title_key = format!("{}:{}", song.title.to_lowercase(), song.artist.to_lowercase());
                if seen_ids.insert(song.id.clone()) && seen_titles.insert(title_key) {
                    songs.push(song);
                }
            }
        }
    }

    Ok(songs)
}

pub async fn find_music_video_id(query: &str) -> Option<String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(3))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());
    let mut client_ctx = serde_json::json!({
        "clientName": "WEB_REMIX",
        "clientVersion": "1.20240101.01.00",
        "hl": "en",
        "gl": "US"
    });

    if let Some(ref vid) = get_cached_visitor_id() {
        client_ctx["visitorData"] = serde_json::json!(vid);
    }

    // EgWKAQIQAWoKEAkQAxAEEAUQEQ== filters specifically for the "Videos" (Official Music Videos) shelf
    let body = serde_json::json!({
        "context": {
            "client": client_ctx
        },
        "query": query,
        "params": "EgWKAQIQAWoKEAkQAxAEEAUQEQ=="
    });

    let mut req_builder = client
        .post("https://music.youtube.com/youtubei/v1/search?prettyPrint=false")
        .header("Content-Type", "application/json")
        .header("User-Agent", USER_AGENT_WEB);

    if let Some(ref vid) = get_cached_visitor_id() {
        req_builder = req_builder.header("X-Goog-Visitor-Id", vid);
    }

    let resp = req_builder.json(&body).send().await.ok()?;
    let json: serde_json::Value = resp.json().await.ok()?;

    let sections = json
        .pointer("/contents/tabbedSearchResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
        .and_then(|v| v.as_array())?;

    for s in sections {
        if let Some(contents) = s.pointer("/musicShelfRenderer/contents").and_then(|c| c.as_array()) {
            for item in contents {
                if let Some(r) = item.get("musicResponsiveListItemRenderer") {
                    let vid = r.pointer("/flexColumns/0/musicResponsiveListItemFlexColumnRenderer/text/runs/0/navigationEndpoint/watchEndpoint/videoId")
                        .and_then(|v| v.as_str())
                        .or_else(|| r.pointer("/playlistItemData/videoId").and_then(|v| v.as_str()))
                        .or_else(|| r.pointer("/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId").and_then(|v| v.as_str()));
                    if let Some(v) = vid {
                        if !v.is_empty() {
                            return Some(v.to_string());
                        }
                    }
                }
            }
        }
    }
    None
}

/// Client InnerTube yang dipakai untuk mengambil stream. Kalau satu client
/// sedang ditolak YouTube (LOGIN_REQUIRED / UNPLAYABLE / format tanpa URL),
/// client berikutnya dicoba otomatis.
struct PlayerClient {
    name: &'static str,
    user_agent: &'static str,
    context: fn() -> serde_json::Value,
}

/// Index client terakhir yang berhasil, supaya request berikutnya langsung
/// mencoba client yang sedang "sehat" lebih dulu.
static LAST_GOOD_PLAYER_CLIENT: AtomicUsize = AtomicUsize::new(0);

fn player_clients() -> [PlayerClient; 3] {
    [
        PlayerClient {
            name: "VISIONOS",
            user_agent: USER_AGENT_VISIONOS,
            context: || {
                serde_json::json!({
                    "clientName": "VISIONOS",
                    "clientVersion": "1.02",
                    "deviceMake": "Apple",
                    "deviceModel": "RealityDevice17,1",
                    "osName": "visionOS",
                    "osVersion": "26.5.23O471",
                    "hl": "en",
                    "gl": "US"
                })
            },
        },
        PlayerClient {
            name: "ANDROID_VR",
            user_agent: "com.google.android.apps.youtube.vr.oculus/1.65.10 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip",
            context: || {
                serde_json::json!({
                    "clientName": "ANDROID_VR",
                    "clientVersion": "1.65.10",
                    "deviceMake": "Oculus",
                    "deviceModel": "Quest 3",
                    "androidSdkVersion": 32,
                    "osName": "Android",
                    "osVersion": "12L",
                    "hl": "en",
                    "gl": "US"
                })
            },
        },
        PlayerClient {
            name: "IOS",
            user_agent: "com.google.ios.youtube/20.10.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)",
            context: || {
                serde_json::json!({
                    "clientName": "IOS",
                    "clientVersion": "20.10.4",
                    "deviceMake": "Apple",
                    "deviceModel": "iPhone16,2",
                    "osName": "iPhone",
                    "osVersion": "18.3.2.22D82",
                    "hl": "en",
                    "gl": "US"
                })
            },
        },
    ]
}

async fn request_player_json(
    client: &reqwest::Client,
    video_id: &str,
    visitor: Option<&str>,
    spec: &PlayerClient,
) -> Result<serde_json::Value, String> {
    let mut client_ctx = (spec.context)();
    if let Some(v) = visitor {
        client_ctx["visitorData"] = serde_json::json!(v);
    }
    let body = serde_json::json!({
        "context": { "client": client_ctx },
        "videoId": video_id,
        "contentCheckOk": true,
        "racyCheckOk": true
    });
    let mut req = client
        .post("https://www.youtube.com/youtubei/v1/player?prettyPrint=false")
        .header("Content-Type", "application/json")
        .header("User-Agent", spec.user_agent)
        .json(&body);
    if let Some(v) = visitor {
        req = req.header("X-Goog-Visitor-Id", v);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("network error: {}", e))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("HTTP {}", status.as_u16()));
    }
    resp.json::<serde_json::Value>()
        .await
        .map_err(|e| format!("JSON parse error: {}", e))
}

/// Cek apakah URL googlevideo benar-benar bisa menyajikan byte yang diminta.
/// Penting: sebagian client (mis. IOS / ANDROID_VR tanpa PO token) mengembalikan
/// playabilityStatus "OK" + URL, tetapi googlevideo hanya melayani ~1 MB pertama
/// dan menolak (HTTP 403) range di bagian akhir lagu. Kalau URL seperti itu dipilih,
/// <audio> di WebView akan gagal dengan "no supported source was found".
async fn probe_stream_range(
    client: &reqwest::Client,
    info: &StreamInfo,
    range: &str,
) -> Result<(), String> {
    let user_agent = if info.user_agent.is_empty() {
        USER_AGENT_VISIONOS
    } else {
        info.user_agent.as_str()
    };
    let resp = client
        .get(&info.url)
        .header("User-Agent", user_agent)
        .header("Range", range)
        .send()
        .await
        .map_err(|e| format!("probe error: {}", e))?;
    let status = resp.status();
    if status.is_success() {
        Ok(())
    } else {
        Err(format!("HTTP {}", status.as_u16()))
    }
}

/// Verifikasi awal + akhir file bisa diakses (bounded range, bukan `bytes=0-`
/// karena sebagian URL menolak range terbuka).
async fn verify_stream_url(client: &reqwest::Client, info: &StreamInfo) -> Result<(), String> {
    if info.url.is_empty() {
        return Err("URL stream kosong".to_string());
    }
    let tail_range = if info.content_length > 0 {
        let tail_start = info.content_length.saturating_sub(65_536);
        format!("bytes={}-{}", tail_start, info.content_length - 1)
    } else {
        "bytes=0-65535".to_string()
    };
    let (head, tail) = tokio::join!(
        probe_stream_range(client, info, "bytes=0-1023"),
        probe_stream_range(client, info, &tail_range),
    );
    head?;
    tail?;
    Ok(())
}

/// Ambil player JSON dari YouTube dengan fallback multi-client + refresh visitor id.
/// Mengembalikan JSON beserta User-Agent client yang berhasil (dibutuhkan proxy).
/// Setiap kandidat diverifikasi dulu URL-nya (awal + akhir file) sebelum dipilih.
pub async fn fetch_player_json(video_id: &str) -> Result<(serde_json::Value, String), String> {
    let client = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(6))
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    let clients = player_clients();
    let mut visitor = match get_cached_visitor_id() {
        Some(v) => Some(v),
        None => fetch_fresh_visitor_id().await,
    };

    let mut unique_errors: Vec<String> = Vec::new();
    let mut seen_errors = std::collections::HashSet::new();
    let push_error = |msg: String, unique_errors: &mut Vec<String>, seen_errors: &mut std::collections::HashSet<String>| {
        if seen_errors.insert(msg.clone()) {
            unique_errors.push(msg);
        }
    };

    // Pass 0: pakai visitor id yang ada. Pass 1: paksa visitor id baru lalu ulangi semua client.
    for pass in 0..2 {
        if pass == 1 {
            // Visitor id kadaluarsa adalah penyebab umum VISIONOS ditolak; coba
            // ambil yang baru beberapa kali sebelum menyerah.
            let mut fresh = None;
            for _ in 0..2 {
                if let Some(v) = fetch_fresh_visitor_id().await {
                    fresh = Some(v);
                    break;
                }
            }
            match fresh {
                Some(v) => visitor = Some(v),
                None => break,
            }
        }

        let mut transient_or_auth_failure = false;
        let start = LAST_GOOD_PLAYER_CLIENT.load(Ordering::Relaxed) % clients.len();
        for step in 0..clients.len() {
            let idx = (start + step) % clients.len();
            let spec = &clients[idx];
            match request_player_json(&client, video_id, visitor.as_deref(), spec).await {
                Ok(json) => {
                    let status = json
                        .pointer("/playabilityStatus/status")
                        .and_then(|v| v.as_str())
                        .unwrap_or("UNKNOWN");
                    let ua = spec.user_agent.to_string();
                    if status == "OK" {
                        match parse_stream_formats(&json, &ua) {
                            Ok((audio, _, _, _, _)) => {
                                match verify_stream_url(&client, &audio).await {
                                    Ok(()) => {
                                        LAST_GOOD_PLAYER_CLIENT.store(idx, Ordering::Relaxed);
                                        return Ok((json, ua));
                                    }
                                    Err(e) => {
                                        // Client ini "OK" tapi URL-nya tidak bisa dipakai penuh.
                                        // Ulangi dengan visitor baru (pass 1) bila masih pass 0.
                                        transient_or_auth_failure = true;
                                        push_error(
                                            format!("{}: stream tidak dapat dipakai ({})", spec.name, e),
                                            &mut unique_errors,
                                            &mut seen_errors,
                                        );
                                        continue;
                                    }
                                }
                            }
                            Err(e) => {
                                transient_or_auth_failure = true;
                                push_error(
                                    format!("{}: {}", spec.name, e),
                                    &mut unique_errors,
                                    &mut seen_errors,
                                );
                                continue;
                            }
                        }
                    }
                    let reason = json
                        .pointer("/playabilityStatus/reason")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    if status == "LOGIN_REQUIRED" || status == "UNKNOWN" || status == "ERROR" {
                        transient_or_auth_failure = true;
                    }
                    let msg = if reason.is_empty() {
                        format!("{}: {}", spec.name, status)
                    } else {
                        format!("{}: {} ({})", spec.name, status, reason)
                    };
                    push_error(msg, &mut unique_errors, &mut seen_errors);
                }
                Err(e) => {
                    transient_or_auth_failure = true;
                    push_error(
                        format!("{}: {}", spec.name, e),
                        &mut unique_errors,
                        &mut seen_errors,
                    );
                }
            }
        }
        if !transient_or_auth_failure {
            break;
        }
    }

    Err(format!(
        "Tidak bisa memutar lagu dari YouTube [{}]",
        unique_errors.join("; ")
    ))
}

/// Durasi asli format (ms): utamakan `approxDurationMs` / `durationMs` dari katalog,
/// fallback ke parameter `dur=<detik>` pada URL googlevideo.
fn extract_duration_ms(format: &serde_json::Value, url: &str) -> u64 {
    for key in ["approxDurationMs", "durationMs"] {
        if let Some(v) = format.get(key) {
            let parsed = v
                .as_u64()
                .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()));
            if let Some(ms) = parsed {
                if ms > 0 {
                    return ms;
                }
            }
        }
    }
    let query = url.split('?').nth(1).unwrap_or("");
    for param in query.split('&') {
        if let Some(val) = param.strip_prefix("dur=") {
            if let Ok(secs) = val.parse::<f64>() {
                if secs > 0.0 {
                    return (secs * 1000.0).round() as u64;
                }
            }
        }
    }
    0
}

pub fn parse_stream_formats(
    json: &serde_json::Value,
    user_agent: &str,
) -> Result<(StreamInfo, Option<StreamInfo>, String, String, bool), String> {
    let empty_vec = Vec::new();
    let adaptive = json
        .pointer("/streamingData/adaptiveFormats")
        .and_then(|v| v.as_array())
        .unwrap_or(&empty_vec);

    let progressive = json
        .pointer("/streamingData/formats")
        .and_then(|v| v.as_array())
        .unwrap_or(&empty_vec);

    let all_formats = [adaptive.as_slice(), progressive.as_slice()].concat();

    let mut selected_audio: Option<(StreamInfo, i32)> = None;
    let mut best_video: Option<(StreamInfo, u64)> = None;

    for f in all_formats {
        let mime = f.get("mimeType").and_then(|m| m.as_str()).unwrap_or("");
        let url = match f.get("url").and_then(|u| u.as_str()) {
            Some(u) => u,
            None => continue,
        };
        let itag = f.get("itag").and_then(|i| i.as_u64()).unwrap_or(0) as u32;
        let bitrate = f.get("bitrate").and_then(|b| b.as_u64()).unwrap_or(0);
        let height = f.get("height").and_then(|h| h.as_u64()).unwrap_or(0);
        let content_length = f
            .get("contentLength")
            .and_then(|c| c.as_str())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);

        let info = StreamInfo {
            url: url.to_string(),
            itag,
            mime_type: mime.to_string(),
            bitrate,
            content_length,
            duration_ms: extract_duration_ms(&f, url),
            user_agent: user_agent.to_string(),
        };

        if mime.starts_with("audio/") || mime.contains("codecs=\"mp4a") {
            // AAC (itag 140/139) paling kompatibel di iOS, Android, dan desktop;
            // Opus (251) jadi cadangan. URL dengan parameter `n=` di-throttle YouTube,
            // dan audio track non-default biasanya dub bahasa lain.
            let mut score: i32 = match itag {
                140 => 100,
                251 => 80,
                139 => 60,
                250 => 40,
                249 => 30,
                _ => 10,
            };
            if url.contains("&n=") || url.contains("?n=") {
                score -= 70;
            }
            if let Some(audio_track) = f.get("audioTrack") {
                if audio_track.get("audioIsDefault").and_then(|v| v.as_bool()) == Some(false) {
                    score -= 50;
                }
            }
            if selected_audio.as_ref().map_or(true, |(_, s)| score > *s) {
                selected_audio = Some((info, score));
            }
        } else if mime.starts_with("video/mp4") || mime.starts_with("video/webm") {
            let score = score_video_format(itag, height, bitrate);
            if best_video.as_ref().map_or(true, |(_, s)| score > *s) {
                best_video = Some((info, score));
            }
        }
    }

    let (audio, _) = selected_audio.ok_or_else(|| "Tidak ditemukan stream audio langsung".to_string())?;
    let direct_video = best_video.map(|(v, _)| v);

    let title = json
        .pointer("/videoDetails/title")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let author = json
        .pointer("/videoDetails/author")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let mv_type = json
        .pointer("/videoDetails/musicVideoType")
        .and_then(|v| v.as_str())
        .unwrap_or("");

    let is_still_image_art = mv_type == "MUSIC_VIDEO_TYPE_ATV"
        || direct_video.as_ref().map_or(true, |v| v.content_length < 2_500_000);

    Ok((audio, direct_video, title, author, is_still_image_art))
}

pub async fn get_audio_stream_data(
    video_id: &str,
) -> Result<(StreamInfo, Option<StreamInfo>, String, String, bool), String> {
    let (json, user_agent) = fetch_player_json(video_id).await?;
    parse_stream_formats(&json, &user_agent)
}

pub async fn fetch_video_format(video_id: &str) -> Option<StreamInfo> {
    let (json, user_agent) = fetch_player_json(video_id).await.ok()?;
    let empty_vec = Vec::new();
    let adaptive = json
        .pointer("/streamingData/adaptiveFormats")
        .and_then(|v| v.as_array())
        .unwrap_or(&empty_vec);

    let progressive = json
        .pointer("/streamingData/formats")
        .and_then(|v| v.as_array())
        .unwrap_or(&empty_vec);

    let all_formats = [adaptive.as_slice(), progressive.as_slice()].concat();

    let mut best_video: Option<(StreamInfo, u64)> = None;
    for f in all_formats {
        let mime = f.get("mimeType").and_then(|m| m.as_str()).unwrap_or("");
        let url = match f.get("url").and_then(|u| u.as_str()) {
            Some(u) => u,
            None => continue,
        };
        let itag = f.get("itag").and_then(|i| i.as_u64()).unwrap_or(0) as u32;
        let bitrate = f.get("bitrate").and_then(|b| b.as_u64()).unwrap_or(0);
        let height = f.get("height").and_then(|h| h.as_u64()).unwrap_or(0);
        let content_length = f
            .get("contentLength")
            .and_then(|c| c.as_str())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);

        let info = StreamInfo {
            url: url.to_string(),
            itag,
            mime_type: mime.to_string(),
            bitrate,
            content_length,
            duration_ms: extract_duration_ms(&f, url),
            user_agent: user_agent.clone(),
        };

        if mime.starts_with("video/mp4") || mime.starts_with("video/webm") {
            let score = score_video_format(itag, height, bitrate);
            if best_video.as_ref().map_or(true, |(_, s)| score > *s) {
                best_video = Some((info, score));
            }
        }
    }
    best_video.map(|(v, _)| v)
}

pub async fn resolve_official_mv(title: &str, author: &str) -> Option<StreamInfo> {
    let clean_author = author.replace(" - Topic", "");
    let q = format!("{} {}", title, clean_author.trim());
    if let Some(mv_vid) = find_music_video_id(&q).await {
        return fetch_video_format(&mv_vid).await;
    }
    None
}

pub async fn get_track_streams(video_id: &str) -> Result<TrackStreams, String> {
    let (audio, direct_video, title, author, is_still_image_art) =
        get_audio_stream_data(video_id).await?;

    let mut video = direct_video;
    if is_still_image_art && !title.is_empty() {
        if let Some(mv) = resolve_official_mv(&title, &author).await {
            video = Some(mv);
        }
    }

    Ok(TrackStreams { audio, video })
}

#[allow(dead_code)]
pub async fn get_stream_url(video_id: &str) -> Result<StreamInfo, String> {
    let (audio, _, _, _, _) = get_audio_stream_data(video_id).await?;
    Ok(audio)
}

pub async fn get_home_recommendations() -> Result<Vec<Song>, String> {
    // Beranda berganti suasana tiap 6 jam: gabungkan dua seed pencarian berbeda
    // (satu utama + satu pelengkap) supaya daftar rekomendasi tidak itu-itu saja.
    const QUERIES: &[&str] = &[
        "Top Hits Global",
        "Lagu Populer Indonesia",
        "Trending Music Hits",
        "Top Hits 2026",
        "Lagu Indonesia Terbaru",
        "Global Top 50 Songs",
        "Pop Hits Playlist",
        "Hits Indonesia 2026",
    ];
    let slot = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| (d.as_secs() / (6 * 60 * 60)) as usize)
        .unwrap_or(0);
    let first = QUERIES[slot % QUERIES.len()];
    let second = QUERIES[(slot * 3 + 4) % QUERIES.len()];

    let (a, b) = tokio::join!(search_music(first), search_music(second));
    let mut songs = match a {
        Ok(list) => list,
        Err(e) => match &b {
            Ok(list) => list.clone(),
            Err(_) => return Err(e),
        },
    };

    if let Ok(more) = b {
        let mut seen_ids: std::collections::HashSet<String> =
            songs.iter().map(|s| s.id.clone()).collect();
        let mut seen_titles: std::collections::HashSet<String> = songs
            .iter()
            .map(|s| format!("{}:{}", s.title.to_lowercase(), s.artist.to_lowercase()))
            .collect();
        for s in more {
            if songs.len() >= 30 {
                break;
            }
            let key = format!("{}:{}", s.title.to_lowercase(), s.artist.to_lowercase());
            if seen_ids.insert(s.id.clone()) && seen_titles.insert(key) {
                songs.push(s);
            }
        }
    }

    // Acak urutan secara deterministik per slot 6 jam supaya tampilan tidak monoton.
    let mut rng: u64 = (slot as u64)
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    for i in (1..songs.len()).rev() {
        rng = rng
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let j = ((rng >> 33) as usize) % (i + 1);
        songs.swap(i, j);
    }

    Ok(songs)
}

fn music_browse_context() -> serde_json::Value {
    serde_json::json!({
        "client": {
            "clientName": "WEB_REMIX",
            "clientVersion": "1.20240101.01.00",
            "hl": "id",
            "gl": "ID"
        }
    })
}

async fn browse_music(client: &reqwest::Client, body: &serde_json::Value) -> Result<serde_json::Value, String> {
    let resp = client
        .post("https://music.youtube.com/youtubei/v1/browse?prettyPrint=false")
        .header("Content-Type", "application/json")
        .header("User-Agent", USER_AGENT_WEB)
        .json(body)
        .send()
        .await
        .map_err(|e| format!("Failed to send browse request: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("Browse request failed with status {}", resp.status()));
    }
    resp.json::<serde_json::Value>()
        .await
        .map_err(|e| format!("Failed to parse browse JSON: {}", e))
}

/// Ambil daftar chart resmi dari halaman Tangga Lagu YouTube Music (FEmusic_charts):
/// pasangan (judul chart, browseId playlist).
async fn fetch_chart_items(client: &reqwest::Client) -> Vec<(String, String)> {
    let body = serde_json::json!({
        "context": music_browse_context(),
        "browseId": "FEmusic_charts"
    });
    let Ok(json) = browse_music(client, &body).await else {
        return Vec::new();
    };
    let mut items = Vec::new();
    let sections = json
        .pointer("/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
        .and_then(|v| v.as_array());
    if let Some(sections) = sections {
        for section in sections {
            let Some(contents) = section
                .get("musicCarouselShelfRenderer")
                .and_then(|c| c.get("contents"))
                .and_then(|c| c.as_array())
            else {
                continue;
            };
            for item in contents {
                let Some(two_row) = item.get("musicTwoRowItemRenderer") else {
                    continue;
                };
                let title: String = two_row
                    .pointer("/title/runs")
                    .and_then(|r| r.as_array())
                    .map(|runs| {
                        runs.iter()
                            .filter_map(|r| r.get("text").and_then(|t| t.as_str()))
                            .collect()
                    })
                    .unwrap_or_default();
                let browse_id = two_row
                    .pointer("/navigationEndpoint/browseEndpoint/browseId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if !title.is_empty() && (browse_id.starts_with("VL") || browse_id.starts_with("MPRE")) {
                    items.push((title, browse_id.to_string()));
                }
            }
        }
    }
    items
}

/// Ambil lagu-lagu dari halaman playlist/chart YouTube Music.
fn extract_playlist_songs(json: &serde_json::Value, limit: usize) -> Vec<Song> {
    let mut songs: Vec<Song> = Vec::new();
    let mut seen_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut seen_titles: std::collections::HashSet<String> = std::collections::HashSet::new();

    let mut shelves: Vec<&serde_json::Value> = Vec::new();
    for pointer in [
        "/contents/twoColumnBrowseResultsRenderer/secondaryContents/sectionListRenderer/contents",
        "/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents",
        "/contents/singleColumnBrowseResultsRenderer/contents/0/sectionListRenderer/contents",
    ] {
        if let Some(arr) = json.pointer(pointer).and_then(|v| v.as_array()) {
            shelves.extend(arr.iter());
        }
    }

    for shelf in shelves {
        let items = shelf
            .get("musicPlaylistShelfRenderer")
            .and_then(|s| s.get("contents"))
            .and_then(|c| c.as_array())
            .or_else(|| {
                shelf
                    .get("musicShelfRenderer")
                    .and_then(|s| s.get("contents"))
                    .and_then(|c| c.as_array())
            });
        let Some(items) = items else {
            continue;
        };
        for item in items {
            let Some(r) = item.get("musicResponsiveListItemRenderer") else {
                continue;
            };
            let Some(song) = parse_responsive_song(r) else {
                continue;
            };
            let title_key = format!("{}:{}", song.title.to_lowercase(), song.artist.to_lowercase());
            if seen_ids.insert(song.id.clone()) && seen_titles.insert(title_key) {
                songs.push(song);
                if songs.len() >= limit {
                    return songs;
                }
            }
        }
    }
    songs
}

async fn fetch_chart_playlist(client: &reqwest::Client, browse_id: &str, limit: usize) -> Result<Vec<Song>, String> {
    let body = serde_json::json!({
        "context": music_browse_context(),
        "browseId": browse_id
    });
    let json = browse_music(client, &body).await?;
    Ok(extract_playlist_songs(&json, limit))
}

/// Beranda ala YouTube Music: tangga lagu Trending resmi + rak tematik.
pub async fn get_home_feed() -> Result<HomeFeed, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    let year = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| 1970 + d.as_secs() / 31_556_952)
        .unwrap_or(2026);

    // 1) Cari chart resmi yang sedang tampil di YouTube Music (regional mengikuti IP).
    let chart_items = fetch_chart_items(&client).await;
    let trending_item = chart_items
        .iter()
        .find(|(title, _)| title.to_lowercase().contains("trending"))
        .or_else(|| chart_items.first())
        .cloned();
    let secondary_chart = chart_items
        .iter()
        .find(|(title, id)| {
            Some(id) != trending_item.as_ref().map(|(_, tid)| tid)
                && (title.contains("100") || title.to_lowercase().contains("top") || title.contains("Teratas"))
        })
        .cloned();

    // 2) Rak tematik dari pencarian YouTube Music.
    let queries: [(&str, &str, &str, String); 5] = [
        ("rilis-baru", "Rilis Baru", "Lagu-lagu baru yang sedang ramai", format!("Lagu Baru {}", year)),
        ("populer", "Populer di Indonesia", "Lagu yang paling banyak diputar", format!("Lagu Populer Indonesia {}", year)),
        ("dangdut", "Dangdut Trending", "Dangdut pilihan yang lagi naik daun", format!("Dangdut Terbaru {}", year)),
        ("kpop", "K-Pop Trending", "K-pop yang sedang tren", format!("K-Pop Trending {}", year)),
        ("global", "Top Global Hits", "Hit dunia yang sedang populer", "Top Hits Global".to_string()),
    ];

    let trending_fut = async {
        match &trending_item {
            Some((_, id)) => fetch_chart_playlist(&client, id, 20).await.unwrap_or_default(),
            None => Vec::new(),
        }
    };
    let chart_shelf_fut = async {
        match &secondary_chart {
            Some((_, id)) => fetch_chart_playlist(&client, id, 20).await.unwrap_or_default(),
            None => Vec::new(),
        }
    };
    let search_fut = |query: String| async move {
        search_music(&query).await.unwrap_or_default()
    };

    let (trending, chart_shelf_songs, s0, s1, s2, s3, s4) = tokio::join!(
        trending_fut,
        chart_shelf_fut,
        search_fut(queries[0].3.clone()),
        search_fut(queries[1].3.clone()),
        search_fut(queries[2].3.clone()),
        search_fut(queries[3].3.clone()),
        search_fut(queries[4].3.clone()),
    );
    let search_results = [s0, s1, s2, s3, s4];

    let trending_title = trending_item
        .as_ref()
        .map(|(t, _)| t.clone())
        .unwrap_or_else(|| "Trending di YouTube Music".to_string());

    let mut shelves: Vec<HomeShelf> = Vec::new();
    if let Some((title, _)) = &secondary_chart {
        if !chart_shelf_songs.is_empty() {
            shelves.push(HomeShelf {
                id: "chart".to_string(),
                title: title.clone(),
                subtitle: "Tangga lagu resmi YouTube Music Indonesia".to_string(),
                songs: chart_shelf_songs,
            });
        }
    }
    for ((id, title, subtitle, _), mut songs) in queries.iter().zip(search_results.into_iter()) {
        songs.truncate(20);
        if !songs.is_empty() {
            shelves.push(HomeShelf {
                id: id.to_string(),
                title: title.to_string(),
                subtitle: subtitle.to_string(),
                songs,
            });
        }
    }

    if trending.is_empty() && shelves.is_empty() {
        // Fallback terakhir: rekomendasi lama kalau chart & pencarian gagal semua.
        let songs = get_home_recommendations().await?;
        return Ok(HomeFeed {
            trending: Vec::new(),
            trending_title,
            shelves: vec![HomeShelf {
                id: "rec".to_string(),
                title: "Rekomendasi Untukmu".to_string(),
                subtitle: "Pilihan lagu dari YouTube Music, diperbarui berkala".to_string(),
                songs,
            }],
        });
    }

    Ok(HomeFeed {
        trending,
        trending_title,
        shelves,
    })
}

pub async fn get_radio_queue(video_id: &str) -> Result<Vec<Song>, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    let mut client_ctx = serde_json::json!({
        "clientName": "WEB_REMIX",
        "clientVersion": "1.20240101.01.00",
        "hl": "en",
        "gl": "ID"
    });

    if let Some(ref vid) = get_cached_visitor_id() {
        client_ctx["visitorData"] = serde_json::json!(vid);
    }

    let playlist_id = format!("RDAMVM{}", video_id);
    let body = serde_json::json!({
        "context": {
            "client": client_ctx
        },
        "videoId": video_id,
        "playlistId": playlist_id,
        "isAudioOnly": true
    });

    let mut req_builder = client
        .post("https://music.youtube.com/youtubei/v1/next?prettyPrint=false")
        .header("Content-Type", "application/json")
        .header("User-Agent", USER_AGENT_WEB);

    if let Some(ref vid) = get_cached_visitor_id() {
        req_builder = req_builder.header("X-Goog-Visitor-Id", vid);
    }

    let resp = req_builder
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Failed to fetch radio queue: {}", e))?;

    let json: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse radio JSON: {}", e))?;

    if let Some(vid) = json.pointer("/responseContext/visitorData").and_then(|v| v.as_str()) {
        set_cached_visitor_id(vid.to_string());
    }

    let mut songs = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();
    seen_ids.insert(video_id.to_string());

    let contents = json
        .pointer("/contents/singleColumnMusicWatchNextResultsRenderer/tabbedRenderer/watchNextTabbedResultsRenderer/tabs/0/tabRenderer/content/musicQueueRenderer/content/playlistPanelRenderer/contents")
        .and_then(|v| v.as_array());

    if let Some(items) = contents {
        for item in items {
            let renderer = item.get("playlistPanelVideoRenderer").or_else(|| {
                item.pointer("/playlistPanelVideoWrapperRenderer/primaryRenderer/playlistPanelVideoRenderer")
            });
            let r = match renderer {
                Some(v) => v,
                None => continue,
            };

            let vid = r
                .get("videoId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if vid.is_empty() || !seen_ids.insert(vid.clone()) {
                continue;
            }

            let title = r
                .pointer("/title/runs/0/text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if title.is_empty() {
                continue;
            }

            let mut artist = String::new();
            let byline = r
                .pointer("/longBylineText/runs")
                .or_else(|| r.pointer("/shortBylineText/runs"))
                .and_then(|v| v.as_array());
            if let Some(runs) = byline {
                for run in runs {
                    if let Some(txt) = run.get("text").and_then(|t| t.as_str()) {
                        let t = txt.trim();
                        if t == "â€¢" || t == "|" {
                            break;
                        }
                        artist.push_str(txt);
                    }
                }
            }
            let artist = artist.trim().to_string();

            let raw_thumb = r
                .pointer("/thumbnail/thumbnails")
                .and_then(|t| t.as_array())
                .and_then(|arr| arr.last())
                .and_then(|last| last.get("url"))
                .and_then(|u| u.as_str())
                .unwrap_or("");
            let thumbnail = upgrade_thumbnail_to_hd(raw_thumb);

            songs.push(Song {
                id: vid,
                title,
                artist,
                thumbnail,
            });
        }
    }

    Ok(songs)
}
