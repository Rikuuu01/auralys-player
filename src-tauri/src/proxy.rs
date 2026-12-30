use std::collections::HashMap;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::Mutex;
use std::time::Instant;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::innertube::{self, StreamInfo, TrackStreams, USER_AGENT_VISIONOS};

static PROXY_PORT: AtomicU16 = AtomicU16::new(0);

#[derive(Clone)]
struct CachedStream {
    streams: TrackStreams,
    title: String,
    author: String,
    needs_mv_lookup: bool,
    fetched_at: Instant,
}

static STREAM_CACHE: Mutex<Option<HashMap<String, CachedStream>>> = Mutex::new(None);

pub fn get_proxy_port() -> u16 {
    let p = PROXY_PORT.load(Ordering::SeqCst);
    if p != 0 {
        return p;
    }
    18492
}

pub async fn start_proxy_server() -> Result<u16, Box<dyn std::error::Error + Send + Sync>> {
    let listener = match TcpListener::bind("127.0.0.1:18492").await {
        Ok(l) => l,
        Err(_) => TcpListener::bind("127.0.0.1:0").await?,
    };

    let port = listener.local_addr()?.port();
    PROXY_PORT.store(port, Ordering::SeqCst);
    log::info!("Local stream proxy listening on 127.0.0.1:{}", port);

    tokio::spawn(async move {
        loop {
            match listener.accept().await {
                Ok((socket, _addr)) => {
                    tokio::spawn(async move {
                        handle_client(socket).await;
                    });
                }
                Err(e) => {
                    log::error!("Proxy accept error: {}", e);
                }
            }
        }
    });

    Ok(port)
}

pub async fn get_audio_stream(video_id: &str) -> Result<StreamInfo, String> {
    if let Ok(guard) = STREAM_CACHE.lock() {
        if let Some(ref cache) = *guard {
            if let Some(entry) = cache.get(video_id) {
                if entry.fetched_at.elapsed().as_secs() < 7200 {
                    return Ok(entry.streams.audio.clone());
                }
            }
        }
    }

    let (audio, direct_video, title, author, is_still_image_art) =
        innertube::get_audio_stream_data(video_id).await?;

    let streams = TrackStreams {
        audio: audio.clone(),
        video: direct_video,
    };

    if let Ok(mut guard) = STREAM_CACHE.lock() {
        if guard.is_none() {
            *guard = Some(HashMap::new());
        }
        if let Some(ref mut cache) = *guard {
            cache.insert(
                video_id.to_string(),
                CachedStream {
                    streams,
                    title: title.clone(),
                    author: author.clone(),
                    needs_mv_lookup: is_still_image_art,
                    fetched_at: Instant::now(),
                },
            );
        }
    }

    // In parallel background task, resolve official music video so audio is NEVER delayed!
    if is_still_image_art && !title.is_empty() {
        let vid = video_id.to_string();
        tokio::spawn(async move {
            let res = innertube::resolve_official_mv(&title, &author).await;
            if let Ok(mut guard) = STREAM_CACHE.lock() {
                if let Some(ref mut cache) = *guard {
                    if let Some(entry) = cache.get_mut(&vid) {
                        if let Some(mv) = res {
                            entry.streams.video = Some(mv);
                        }
                        entry.needs_mv_lookup = false;
                    }
                }
            }
        });
    }

    Ok(audio)
}

pub async fn get_video_stream(video_id: &str) -> Result<StreamInfo, String> {
    // 1. Check if video already in cache
    let mut needs_lookup = false;
    let mut cached_title = String::new();
    let mut cached_author = String::new();

    if let Ok(guard) = STREAM_CACHE.lock() {
        if let Some(ref cache) = *guard {
            if let Some(entry) = cache.get(video_id) {
                if let Some(ref v) = entry.streams.video {
                    if entry.fetched_at.elapsed().as_secs() < 7200 && !entry.needs_mv_lookup {
                        return Ok(v.clone());
                    }
                }
                needs_lookup = entry.needs_mv_lookup;
                cached_title = entry.title.clone();
                cached_author = entry.author.clone();
            }
        }
    }

    if needs_lookup && !cached_title.is_empty() {
        let res = innertube::resolve_official_mv(&cached_title, &cached_author).await;
        if let Ok(mut guard) = STREAM_CACHE.lock() {
            if let Some(ref mut cache) = *guard {
                if let Some(entry) = cache.get_mut(video_id) {
                    if let Some(ref mv) = res {
                        entry.streams.video = Some(mv.clone());
                    }
                    entry.needs_mv_lookup = false;
                }
            }
        }
        if let Some(mv) = res {
            return Ok(mv);
        }
        // Fallback to direct video from initial fetch if official MV is not found
        if let Ok(guard) = STREAM_CACHE.lock() {
            if let Some(ref cache) = *guard {
                if let Some(entry) = cache.get(video_id) {
                    if let Some(ref direct) = entry.streams.video {
                        return Ok(direct.clone());
                    }
                }
            }
        }
    }

    // If not cached, fetch all track streams
    let streams = innertube::get_track_streams(video_id).await?;
    let video = streams
        .video
        .clone()
        .ok_or_else(|| "Video stream tidak tersedia untuk lagu ini".to_string())?;

    if let Ok(mut guard) = STREAM_CACHE.lock() {
        if guard.is_none() {
            *guard = Some(HashMap::new());
        }
        if let Some(ref mut cache) = *guard {
            cache.insert(
                video_id.to_string(),
                CachedStream {
                    streams,
                    title: cached_title,
                    author: cached_author,
                    needs_mv_lookup: false,
                    fetched_at: Instant::now(),
                },
            );
        }
    }

    Ok(video)
}

pub fn evict_cache(video_id: &str) {
    if let Ok(mut guard) = STREAM_CACHE.lock() {
        if let Some(ref mut cache) = *guard {
            cache.remove(video_id);
        }
    }
}

async fn handle_client(mut socket: TcpStream) {
    let mut buf = [0u8; 4096];
    let mut n = 0;
    while n < buf.len() {
        match socket.read(&mut buf[n..]).await {
            Ok(0) => return,
            Ok(bytes) => {
                n += bytes;
                if buf[..n].windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            Err(_) => return,
        }
    }

    let req_str = String::from_utf8_lossy(&buf[..n]);
    let first_line = req_str.lines().next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");

    // Handle CORS preflight OPTIONS
    if method == "OPTIONS" {
        let resp = "HTTP/1.1 204 No Content\r\n\
            Access-Control-Allow-Origin: *\r\n\
            Access-Control-Allow-Methods: GET, HEAD, OPTIONS\r\n\
            Access-Control-Allow-Headers: Range, Content-Type, Accept\r\n\
            Access-Control-Max-Age: 86400\r\n\
            Content-Length: 0\r\n\r\n";
        let _ = socket.write_all(resp.as_bytes()).await;
        return;
    }

    if !path.starts_with("/stream") {
        let _ = socket.write_all(b"HTTP/1.1 404 Not Found\r\n\r\n").await;
        return;
    }

    // Extract videoId and stream type: ?v=VIDEO_ID&type=audio|video
    let (video_id, stream_type) = path
        .split('?')
        .nth(1)
        .map(|q| {
            let mut v = "";
            let mut t = "audio";
            for param in q.split('&') {
                if param.starts_with("v=") {
                    v = &param[2..];
                } else if param.starts_with("type=") {
                    t = &param[5..];
                }
            }
            (v, t)
        })
        .unwrap_or(("", "audio"));

    if video_id.is_empty() {
        let _ = socket.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\nMissing video ID").await;
        return;
    }

    let stream_info = if stream_type == "video" {
        match get_video_stream(video_id).await {
            Ok(v) => v,
            Err(e) => {
                let resp = format!(
                    "HTTP/1.1 404 Not Found\r\nContent-Type: text/plain\r\nAccess-Control-Allow-Origin: *\r\n\r\n{}",
                    e
                );
                let _ = socket.write_all(resp.as_bytes()).await;
                return;
            }
        }
    } else {
        match get_audio_stream(video_id).await {
            Ok(a) => a,
            Err(err) => {
                let resp = format!(
                    "HTTP/1.1 502 Bad Gateway\r\nContent-Type: text/plain\r\nAccess-Control-Allow-Origin: *\r\n\r\n{}",
                    err
                );
                let _ = socket.write_all(resp.as_bytes()).await;
                return;
            }
        }
    };

    // Extract Range header from client
    let mut range_header_val: Option<String> = None;
    for line in req_str.lines() {
        if line.to_ascii_lowercase().starts_with("range:") {
            if let Some(val) = line.split(':').nth(1) {
                range_header_val = Some(val.trim().to_string());
            }
            break;
        }
    }

    let range_to_send = range_header_val.unwrap_or_else(|| "bytes=0-".to_string());

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    let send_upstream = |url: &str| {
        let mut req = if method == "HEAD" {
            client.head(url)
        } else {
            client.get(url)
        };
        req = req
            .header("User-Agent", USER_AGENT_VISIONOS)
            .header("Range", &range_to_send);
        req
    };

    let mut upstream_resp = match send_upstream(&stream_info.url).send().await {
        Ok(resp) => resp,
        Err(e) => {
            let resp = format!(
                "HTTP/1.1 502 Bad Gateway\r\nContent-Type: text/plain\r\nAccess-Control-Allow-Origin: *\r\n\r\n{}",
                e
            );
            let _ = socket.write_all(resp.as_bytes()).await;
            return;
        }
    };

    // If upstream returns 403 or 410 (expired URL token), evict cache and retry once
    if upstream_resp.status().is_client_error() {
        evict_cache(video_id);
        let fresh_info = if stream_type == "video" {
            get_video_stream(video_id).await.ok()
        } else {
            get_audio_stream(video_id).await.ok()
        };
        if let Some(fresh) = fresh_info {
            if let Ok(retry_resp) = send_upstream(&fresh.url).send().await {
                if retry_resp.status().is_success() || retry_resp.status().as_u16() == 206 {
                    upstream_resp = retry_resp;
                }
            }
        }
    }

    let status = upstream_resp.status();
    let status_code = status.as_u16();
    let status_reason = status.canonical_reason().unwrap_or("OK");

    let fallback_mime = if stream_type == "video" { "video/mp4" } else { "audio/mp4" };
    let content_type = upstream_resp
        .headers()
        .get("Content-Type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or(fallback_mime);

    let content_length = upstream_resp
        .headers()
        .get("Content-Length")
        .and_then(|v| v.to_str().ok());

    let content_range = upstream_resp
        .headers()
        .get("Content-Range")
        .and_then(|v| v.to_str().ok());

    let mut response_headers = format!(
        "HTTP/1.1 {} {}\r\n\
        Content-Type: {}\r\n\
        Accept-Ranges: bytes\r\n\
        Access-Control-Allow-Origin: *\r\n\
        Access-Control-Allow-Methods: GET, HEAD, OPTIONS\r\n\
        Access-Control-Allow-Headers: Range, Content-Type, Accept\r\n",
        status_code, status_reason, content_type
    );

    if let Some(cl) = content_length {
        response_headers.push_str(&format!("Content-Length: {}\r\n", cl));
    }
    if let Some(cr) = content_range {
        response_headers.push_str(&format!("Content-Range: {}\r\n", cr));
    }
    response_headers.push_str("Connection: keep-alive\r\n\r\n");

    if socket.write_all(response_headers.as_bytes()).await.is_err() {
        return;
    }

    if method == "HEAD" {
        return;
    }

    // Stream the body chunks from upstream to client
    let mut stream = upstream_resp;
    while let Ok(Some(chunk)) = stream.chunk().await {
        if socket.write_all(&chunk).await.is_err() {
            // Client closed connection (e.g. user seeked or changed track)
            break;
        }
    }
}
