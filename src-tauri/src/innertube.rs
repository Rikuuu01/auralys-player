use serde::{Deserialize, Serialize};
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
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TrackStreams {
    pub audio: StreamInfo,
    pub video: Option<StreamInfo>,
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
        .timeout(std::time::Duration::from_secs(4))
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

                let flex = match r.get("flexColumns").and_then(|f| f.as_array()) {
                    Some(f) if !f.is_empty() => f,
                    _ => continue,
                };

                let title = flex
                    .first()
                    .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs/0/text"))
                    .and_then(|t| t.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();

                if title.is_empty() {
                    continue;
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
                    continue;
                }

                let mut artist = String::new();
                if flex.len() > 1 {
                    if let Some(runs) = flex[1].pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs").and_then(|v| v.as_array()) {
                        for run in runs {
                            if let Some(txt) = run.get("text").and_then(|t| t.as_str()) {
                                if txt.trim() == "•" || txt.trim() == "|" {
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
                let thumbnail = upgrade_thumbnail_to_hd(raw_thumb);

                // Deduplicate by videoId and by normalized (title, artist)
                let title_key = format!("{}:{}", title.to_lowercase(), artist.to_lowercase());
                if seen_ids.insert(video_id.clone()) && seen_titles.insert(title_key) {
                    songs.push(Song {
                        id: video_id,
                        title,
                        artist,
                        thumbnail,
                    });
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

pub async fn fetch_player_json(video_id: &str) -> Result<serde_json::Value, String> {
    let mut visitor_id = get_cached_visitor_id();
    if visitor_id.is_none() {
        visitor_id = fetch_fresh_visitor_id().await;
    }

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(6))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    let make_request = |vid: Option<&str>| {
        let mut client_ctx = serde_json::json!({
            "clientName": "VISIONOS",
            "clientVersion": "1.02",
            "deviceMake": "Apple",
            "deviceModel": "RealityDevice17,1",
            "osName": "visionOS",
            "osVersion": "26.5.23O471",
            "hl": "en",
            "gl": "US"
        });
        if let Some(v) = vid {
            client_ctx["visitorData"] = serde_json::json!(v);
        }
        let body = serde_json::json!({
            "context": {
                "client": client_ctx
            },
            "videoId": video_id
        });
        let mut req = client
            .post("https://www.youtube.com/youtubei/v1/player?prettyPrint=false")
            .header("Content-Type", "application/json")
            .header("User-Agent", USER_AGENT_VISIONOS)
            .json(&body);
        if let Some(v) = vid {
            req = req.header("X-Goog-Visitor-Id", v);
        }
        req
    };

    let resp = make_request(visitor_id.as_deref())
        .send()
        .await
        .map_err(|e| format!("Player network error: {}", e))?;

    let mut json: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("Player JSON parse error: {}", e))?;

    let initial_status = json
        .pointer("/playabilityStatus/status")
        .and_then(|v| v.as_str())
        .unwrap_or("UNKNOWN")
        .to_string();

    // If status is not OK (e.g. LOGIN_REQUIRED), fetch fresh visitorData and retry once!
    if initial_status != "OK" {
        if let Some(fresh_vid) = fetch_fresh_visitor_id().await {
            if let Ok(retry_resp) = make_request(Some(&fresh_vid)).send().await {
                if let Ok(retry_json) = retry_resp.json::<serde_json::Value>().await {
                    let retry_status = retry_json
                        .pointer("/playabilityStatus/status")
                        .and_then(|v| v.as_str())
                        .unwrap_or("UNKNOWN");
                    if retry_status == "OK" {
                        return Ok(retry_json);
                    }
                    json = retry_json;
                }
            }
        }
    }

    let final_status = json
        .pointer("/playabilityStatus/status")
        .and_then(|v| v.as_str())
        .unwrap_or("UNKNOWN");

    if final_status != "OK" {
        let reason = json
            .pointer("/playabilityStatus/reason")
            .and_then(|v| v.as_str())
            .unwrap_or(final_status);
        return Err(format!("Status pemutaran: {} ({})", final_status, reason));
    }

    Ok(json)
}

pub fn parse_stream_formats(
    json: &serde_json::Value,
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

    let mut selected_audio: Option<StreamInfo> = None;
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
        };

        if mime.starts_with("audio/") || mime.contains("codecs=\"mp4a") {
            // Prioritize itag 140 (AAC 128k MP4) or itag 251 (Opus 160k WebM)
            if itag == 140 {
                selected_audio = Some(info);
            } else if itag == 251 && selected_audio.as_ref().map_or(true, |a| a.itag != 140) {
                selected_audio = Some(info);
            } else if selected_audio.is_none() {
                selected_audio = Some(info);
            }
        } else if mime.starts_with("video/mp4") || mime.starts_with("video/webm") {
            let score = score_video_format(itag, height, bitrate);
            if best_video.as_ref().map_or(true, |(_, s)| score > *s) {
                best_video = Some((info, score));
            }
        }
    }

    let audio = selected_audio.ok_or_else(|| "Tidak ditemukan stream audio langsung".to_string())?;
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
    let json = fetch_player_json(video_id).await?;
    parse_stream_formats(&json)
}

pub async fn fetch_video_format(video_id: &str) -> Option<StreamInfo> {
    let json = fetch_player_json(video_id).await.ok()?;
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
    search_music("Top Hits Global").await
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
                        if t == "•" || t == "|" {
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
