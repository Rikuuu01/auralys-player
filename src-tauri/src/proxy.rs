use std::collections::HashMap;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::innertube::{self, StreamInfo, TrackStreams, USER_AGENT_VISIONOS};

static PROXY_PORT: AtomicU16 = AtomicU16::new(0);

/// Client HTTP bersama untuk upstream googlevideo. Penting: JANGAN pakai `.timeout()`
/// total di sini — itu memotong streaming lagu setelah beberapa detik. Pakai
/// connect_timeout + read_timeout (reset tiap chunk berhasil dibaca).
fn upstream_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(30))
            .pool_idle_timeout(Duration::from_secs(90))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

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
            if let Some((_, val)) = line.split_once(':') {
                range_header_val = Some(val.trim().to_string());
            }
            break;
        }
    }

    // Tentukan byte range yang diminta client. Ke upstream selalu kirim range
    // tertutup (`bytes=start-end`): sebagian URL googlevideo menolak range terbuka
    // (`bytes=0-`) atau range sangat besar dengan HTTP 403. Untuk request tanpa
    // Range, client tetap dijawab 200 OK (bukan 206) meski upstream diambil
    // memakai range tertutup 0..len-1.
    let total_len = stream_info.content_length;
    let mut resp_status_code: u16 = 200;
    let mut resp_status_reason = "OK";
    let mut resp_content_range: Option<String> = None;
    let mut resp_content_length: Option<u64> = None;
    let mut upstream_range: Option<String> = None;
    let mut known_length_response = false;

    if total_len > 0 {
        if let Some(ref raw_range) = range_header_val {
            match parse_byte_range(raw_range, total_len) {
                Some((start, end)) => {
                    resp_status_code = 206;
                    resp_status_reason = "Partial Content";
                    resp_content_range = Some(format!("bytes {}-{}/{}", start, end, total_len));
                    resp_content_length = Some(end - start + 1);
                    upstream_range = Some(format!("bytes={}-{}", start, end));
                    known_length_response = true;
                }
                None => {
                    let resp = format!(
                        "HTTP/1.1 416 Range Not Satisfiable\r\n\
                        Content-Range: bytes */{}\r\n\
                        Content-Length: 0\r\n\
                        Access-Control-Allow-Origin: *\r\n\
                        Connection: close\r\n\r\n",
                        total_len
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                    return;
                }
            }
        } else {
            resp_content_length = Some(total_len);
            upstream_range = Some(format!("bytes=0-{}", total_len - 1));
            known_length_response = true;
        }
    } else if let Some(ref raw_range) = range_header_val {
        // Panjang tidak diketahui: teruskan range client apa adanya.
        resp_status_code = 206;
        resp_status_reason = "Partial Content";
        upstream_range = Some(raw_range.clone());
    }

    let mut upstream_resp: Option<reqwest::Response> = None;
    let mut last_error: Option<String> = None;

    // Coba URL dari cache dulu; kalau upstream error (token kedaluwarsa / 403 / 5xx)
    // atau gagal konek, buang cache, ambil URL segar, lalu coba sekali lagi.
    for attempt in 0..2 {
        let info_result: Result<StreamInfo, String> = if attempt == 0 {
            Ok(stream_info.clone())
        } else {
            evict_cache(video_id);
            if stream_type == "video" {
                get_video_stream(video_id).await
            } else {
                get_audio_stream(video_id).await
            }
        };

        let info = match info_result {
            Ok(i) => i,
            Err(e) => {
                last_error = Some(e);
                continue;
            }
        };

        let client = upstream_client();
        let mut req = if method == "HEAD" {
            client.head(&info.url)
        } else {
            client.get(&info.url)
        };
        let user_agent = if info.user_agent.is_empty() {
            USER_AGENT_VISIONOS
        } else {
            info.user_agent.as_str()
        };
        req = req.header("User-Agent", user_agent);
        if let Some(ref range) = upstream_range {
            req = req.header("Range", range);
        }

        match req.send().await {
            Ok(resp) => {
                let status = resp.status();
                if status.is_success() {
                    upstream_resp = Some(resp);
                    break;
                }
                last_error = Some(format!("upstream HTTP {}", status.as_u16()));
                // Percobaan kedua tetap error → teruskan respons error ke browser.
                if attempt == 1 {
                    upstream_resp = Some(resp);
                    break;
                }
            }
            Err(e) => {
                last_error = Some(format!("upstream error: {}", e));
            }
        }
    }

    let upstream_resp = match upstream_resp {
        Some(r) => r,
        None => {
            let msg = last_error.unwrap_or_else(|| "Stream tidak tersedia".to_string());
            let resp = format!(
                "HTTP/1.1 502 Bad Gateway\r\nContent-Type: text/plain; charset=utf-8\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                msg.len(),
                msg
            );
            let _ = socket.write_all(resp.as_bytes()).await;
            return;
        }
    };

    let upstream_status = upstream_resp.status();
    let upstream_ok = upstream_status.is_success();

    let fallback_mime = if stream_type == "video" { "video/mp4" } else { "audio/mp4" };
    let content_type = upstream_resp
        .headers()
        .get("Content-Type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or(fallback_mime)
        .to_string();

    let (status_code, status_reason, content_length, content_range) =
        if upstream_ok && known_length_response {
            (
                resp_status_code,
                resp_status_reason.to_string(),
                resp_content_length,
                resp_content_range,
            )
        } else {
            let parsed_length = upstream_resp
                .headers()
                .get("Content-Length")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok());
            let upstream_range_hdr = upstream_resp
                .headers()
                .get("Content-Range")
                .and_then(|v| v.to_str().ok())
                .map(|v| v.to_string());
            (
                upstream_status.as_u16(),
                upstream_status.canonical_reason().unwrap_or("OK").to_string(),
                parsed_length,
                upstream_range_hdr,
            )
        };

    let mut response_headers = format!(
        "HTTP/1.1 {} {}\r\n\
        Content-Type: {}\r\n\
        Accept-Ranges: bytes\r\n\
        Access-Control-Allow-Origin: *\r\n\
        Access-Control-Allow-Methods: GET, HEAD, OPTIONS\r\n\
        Access-Control-Allow-Headers: Range, Content-Type, Accept\r\n\
        Access-Control-Expose-Headers: Content-Length, Content-Range, Accept-Ranges\r\n",
        status_code, status_reason, content_type
    );

    if let Some(cl) = content_length {
        response_headers.push_str(&format!("Content-Length: {}\r\n", cl));
    }
    if let Some(cr) = content_range {
        response_headers.push_str(&format!("Content-Range: {}\r\n", cr));
    }
    // Satu koneksi hanya melayani satu request lalu ditutup; jangan klaim keep-alive.
    response_headers.push_str("Connection: close\r\n\r\n");

    if socket.write_all(response_headers.as_bytes()).await.is_err() {
        return;
    }

    if method == "HEAD" {
        return;
    }

    // Stream the body chunks from upstream to client
    let mut stream = upstream_resp;
    loop {
        match stream.chunk().await {
            Ok(Some(chunk)) => {
                if socket.write_all(&chunk).await.is_err() {
                    // Client closed connection (e.g. user seeked or changed track)
                    break;
                }
            }
            Ok(None) => break,
            Err(e) => {
                log::warn!("Upstream body error for {}: {}", video_id, e);
                break;
            }
        }
    }
    let _ = socket.shutdown().await;
}

/// Parse satu range `bytes=start-end`, `bytes=start-`, atau `bytes=-suffix`
/// terhadap total panjang file. Mengembalikan (start, end) inklusif.
fn parse_byte_range(header: &str, total: u64) -> Option<(u64, u64)> {
    if total == 0 {
        return None;
    }
    let spec = header.trim().strip_prefix("bytes=")?;
    let spec = spec.split(',').next()?.trim();
    let (start_s, end_s) = spec.split_once('-')?;
    let start_s = start_s.trim();
    let end_s = end_s.trim();
    if start_s.is_empty() {
        let suffix: u64 = end_s.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total.saturating_sub(suffix);
        Some((start, total - 1))
    } else {
        let start: u64 = start_s.parse().ok()?;
        if start >= total {
            return None;
        }
        let end = if end_s.is_empty() {
            total - 1
        } else {
            end_s.parse::<u64>().ok()?.min(total - 1)
        };
        if end < start {
            return None;
        }
        Some((start, end))
    }
}

#[cfg(test)]
mod tests {
    use super::parse_byte_range;

    #[test]
    fn parses_byte_ranges() {
        assert_eq!(parse_byte_range("bytes=0-", 100), Some((0, 99)));
        assert_eq!(parse_byte_range("bytes=0-9", 100), Some((0, 9)));
        assert_eq!(parse_byte_range("bytes=90-200", 100), Some((90, 99)));
        assert_eq!(parse_byte_range("bytes=-10", 100), Some((90, 99)));
        assert_eq!(parse_byte_range("bytes=100-", 100), None);
        assert_eq!(parse_byte_range("bytes=5-4", 100), None);
        assert_eq!(parse_byte_range("items=0-1", 100), None);
    }
}

