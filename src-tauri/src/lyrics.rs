use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct LyricsResult {
    pub id: Option<u64>,
    pub track_name: Option<String>,
    pub artist_name: Option<String>,
    pub plain_lyrics: Option<String>,
    pub synced_lyrics: Option<String>,
    pub instrumental: bool,
    pub provider: String,
}

static LYRICS_CACHE: Mutex<Option<HashMap<String, LyricsResult>>> = Mutex::new(None);

const BROWSER_UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const MOBILE_UA: &str =
    "Mozilla/5.0 (iPhone; CPU iPhone OS 16_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/16.0 Mobile/15E148 Safari/604.1";
const KURI_UA: &str = "KuriMusic/1.0 (https://github.com/Rikuuu01/auralys-player)";

static TIMESTAMP_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[\d{1,2}:\d{2}(?:[.:]\d{1,3})?\]").unwrap());
static HTML_TAG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").unwrap());
static DEC_ENTITY_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&#(\d+);").unwrap());
static HEX_ENTITY_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&#x([0-9a-fA-F]+);").unwrap());

/// Auto cascade priority (when no provider is forced). Only synced results are
/// compared in this order first; plain-only results are used as a last resort.
const AUTO_ORDER: [&str; 5] = ["lrclib", "qq", "kugou", "netease", "lyricsovh"];

pub fn clean_title(title: &str) -> String {
    let re_brackets = Regex::new(r"(?i)\s*[\(\[](feat\.|ft\.|official|audio|video|music video|lyric video|lyrics|remastered|version|acoustic|album version|explicit)[\s\S]*?[\)\]]").unwrap();
    let cleaned = re_brackets.replace_all(title, "");
    let re_dash = Regex::new(r"(?i)\s*-\s*(Acoustic|Official|Audio|Video|Live|Remix|Remastered).*").unwrap();
    let cleaned = re_dash.replace_all(&cleaned, "");
    cleaned.trim().to_string()
}

pub fn clean_artist(artist: &str) -> String {
    let a = artist.replace(" - Topic", "");
    let re_feat = Regex::new(r"(?i)\s*(feat\.|ft\.|&|,\s*).*").unwrap();
    let cleaned = re_feat.replace_all(&a, "");
    cleaned.trim().to_string()
}

fn normalize_lyric_text(raw: &str) -> String {
    raw.trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .trim()
        .to_string()
}

fn build_lyric_result(
    provider: &str,
    track: &str,
    artist: &str,
    raw: &str,
) -> Option<LyricsResult> {
    let text = normalize_lyric_text(raw);
    if text.is_empty() {
        return None;
    }
    // Reject empty shells that only contain metadata tags / timestamps.
    let stripped = TIMESTAMP_RE.replace_all(&text, "");
    if !stripped.chars().any(|c| c.is_alphanumeric()) {
        return None;
    }
    let synced = TIMESTAMP_RE.is_match(&text);
    Some(LyricsResult {
        id: None,
        track_name: Some(track.to_string()),
        artist_name: Some(artist.to_string()),
        plain_lyrics: if synced { None } else { Some(text.clone()) },
        synced_lyrics: if synced { Some(text) } else { None },
        instrumental: false,
        provider: provider.to_string(),
    })
}

fn strip_html(input: &str) -> String {
    HTML_TAG_RE.replace_all(input, "").trim().to_string()
}

fn decode_html_entities(input: &str) -> String {
    let out = input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ");
    let out = DEC_ENTITY_RE
        .replace_all(&out, |caps: &regex::Captures| {
            caps.get(1)
                .and_then(|m| m.as_str().parse::<u32>().ok())
                .and_then(char::from_u32)
                .map(|c| c.to_string())
                .unwrap_or_default()
        })
        .into_owned();
    HEX_ENTITY_RE
        .replace_all(&out, |caps: &regex::Captures| {
            caps.get(1)
                .and_then(|m| u32::from_str_radix(m.as_str(), 16).ok())
                .and_then(char::from_u32)
                .map(|c| c.to_string())
                .unwrap_or_default()
        })
        .into_owned()
}

fn normalize_for_match(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// Rough similarity score used to pick the right song out of a search list so
/// we do not return lyrics for an unrelated cover/remix that happens to rank first.
fn score_match(title: &str, artist: &str, cand_title: &str, cand_artist: &str) -> i32 {
    let nt = normalize_for_match(title);
    let ct = normalize_for_match(cand_title);
    if nt.is_empty() || ct.is_empty() {
        return 0;
    }
    let mut score = if ct == nt {
        30
    } else if ct.contains(&nt) {
        22
    } else if nt.contains(&ct) {
        12
    } else {
        0
    };
    if score == 0 {
        return 0;
    }

    let na = normalize_for_match(artist);
    let ca = normalize_for_match(cand_artist);
    if !na.is_empty() && !ca.is_empty() {
        if ca == na {
            score += 20;
        } else if ca.contains(&na) || na.contains(&ca) {
            score += 12;
        } else {
            let overlap = artist
                .to_lowercase()
                .split(|c: char| !c.is_alphanumeric())
                .filter(|t| t.len() >= 2)
                .filter(|t| ca.contains(*t))
                .count() as i32;
            score += (overlap * 6).min(12);
        }
    }
    score
}

fn pick_candidate_index(
    title: &str,
    artist: &str,
    candidates: &[(String, String)],
) -> Option<usize> {
    let mut best: Option<(usize, i32)> = None;
    for (i, (ct, ca)) in candidates.iter().enumerate() {
        let score = score_match(title, artist, ct, ca);
        if score <= 0 {
            continue;
        }
        if best.map_or(true, |(_, best_score)| score > best_score) {
            best = Some((i, score));
        }
    }
    best.map(|(i, _)| i)
}

// ============================================================================
// Provider: LRCLIB (global community database, synced + plain)
// ============================================================================

#[derive(Deserialize)]
struct LrclibResp {
    id: Option<u64>,
    #[serde(rename = "trackName")]
    track_name: Option<String>,
    #[serde(rename = "artistName")]
    artist_name: Option<String>,
    #[serde(rename = "plainLyrics")]
    plain_lyrics: Option<String>,
    #[serde(rename = "syncedLyrics")]
    synced_lyrics: Option<String>,
    #[serde(default)]
    instrumental: bool,
}

impl LrclibResp {
    fn into_result(self) -> Option<LyricsResult> {
        if self.synced_lyrics.is_none() && self.plain_lyrics.is_none() && !self.instrumental {
            return None;
        }
        Some(LyricsResult {
            id: self.id,
            track_name: self.track_name,
            artist_name: self.artist_name,
            plain_lyrics: self.plain_lyrics,
            synced_lyrics: self.synced_lyrics,
            instrumental: self.instrumental,
            provider: "LRCLIB".to_string(),
        })
    }
}

async fn fetch_from_lrclib(
    client: &reqwest::Client,
    clean_t: &str,
    clean_a: &str,
    duration: Option<f64>,
) -> Option<LyricsResult> {
    // 1. Try exact lookup with duration
    let mut params = vec![("track_name", clean_t), ("artist_name", clean_a)];
    let dur_str = duration.map(|d| format!("{}", d.round() as u64));
    if let Some(ref ds) = dur_str {
        params.push(("duration", ds.as_str()));
    }

    if let Ok(resp) = client
        .get("https://lrclib.net/api/get")
        .query(&params)
        .header("User-Agent", KURI_UA)
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(res) = resp.json::<LrclibResp>().await {
                if let Some(result) = res.into_result() {
                    return Some(result);
                }
            }
        }
    }

    // 2. Try exact lookup without duration
    if duration.is_some() {
        let params_no_dur = [("track_name", clean_t), ("artist_name", clean_a)];
        if let Ok(resp) = client
            .get("https://lrclib.net/api/get")
            .query(&params_no_dur)
            .header("User-Agent", KURI_UA)
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(res) = resp.json::<LrclibResp>().await {
                    if let Some(result) = res.into_result() {
                        return Some(result);
                    }
                }
            }
        }
    }

    // 3. Fallback to /api/search?q=...
    let q = format!("{} {}", clean_t, clean_a);
    if let Ok(resp) = client
        .get("https://lrclib.net/api/search")
        .query(&[("q", q.as_str())])
        .header("User-Agent", KURI_UA)
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(results) = resp.json::<Vec<LrclibResp>>().await {
                // Prefer synced matches, otherwise fall back to the first hit.
                let mut plain_fallback = None;
                for item in results {
                    let has_synced = item.synced_lyrics.is_some();
                    if let Some(result) = item.into_result() {
                        if has_synced {
                            return Some(result);
                        }
                        if plain_fallback.is_none() {
                            plain_fallback = Some(result);
                        }
                    }
                }
                if plain_fallback.is_some() {
                    return plain_fallback;
                }
            }
        }
    }

    None
}

// ============================================================================
// Provider: NetEase Cloud Music (strong Asian + Indonesian catalogue)
// ============================================================================

#[derive(Deserialize)]
struct NeSearchResp {
    result: Option<NeSearchResult>,
}

#[derive(Deserialize)]
struct NeSearchResult {
    #[serde(default)]
    songs: Vec<NeSong>,
}

#[derive(Deserialize)]
struct NeSong {
    id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    artists: Vec<NeArtist>,
    #[serde(default)]
    ar: Vec<NeArtist>,
}

#[derive(Deserialize, Default)]
struct NeArtist {
    #[serde(default)]
    name: String,
}

impl NeSong {
    fn artist_names(&self) -> String {
        let list = if !self.artists.is_empty() {
            &self.artists
        } else {
            &self.ar
        };
        list.iter()
            .map(|a| a.name.as_str())
            .filter(|n| !n.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[derive(Deserialize)]
struct NeLyricResp {
    lrc: Option<NeLrc>,
}

#[derive(Deserialize)]
struct NeLrc {
    #[serde(default)]
    lyric: String,
}

async fn fetch_from_netease(
    client: &reqwest::Client,
    clean_t: &str,
    clean_a: &str,
) -> Option<LyricsResult> {
    let query = if clean_a.is_empty() {
        clean_t.to_string()
    } else {
        format!("{} {}", clean_t, clean_a)
    };

    let search_resp = client
        .get("https://music.163.com/api/search/get")
        .query(&[
            ("csrf_token", ""),
            ("s", query.as_str()),
            ("type", "1"),
            ("offset", "0"),
            ("total", "true"),
            ("limit", "5"),
        ])
        .header("User-Agent", BROWSER_UA)
        .header("Referer", "https://music.163.com/")
        .header("Accept", "application/json, text/plain, */*")
        .send()
        .await
        .ok()?;
    if !search_resp.status().is_success() {
        return None;
    }
    let body: NeSearchResp = search_resp.json().await.ok()?;
    let songs = body.result?.songs;
    if songs.is_empty() {
        return None;
    }

    let pairs: Vec<(String, String)> = songs
        .iter()
        .map(|s| (s.name.clone(), s.artist_names()))
        .collect();
    let idx = pick_candidate_index(clean_t, clean_a, &pairs)?;
    let song = &songs[idx];
    let id_str = song.id.to_string();

    let lyric_resp = client
        .get("https://music.163.com/api/song/lyric")
        .query(&[
            ("id", id_str.as_str()),
            ("lv", "1"),
            ("kv", "1"),
            ("tv", "-1"),
        ])
        .header("User-Agent", BROWSER_UA)
        .header("Referer", "https://music.163.com/")
        .header("Accept", "application/json, text/plain, */*")
        .send()
        .await
        .ok()?;
    if !lyric_resp.status().is_success() {
        return None;
    }
    let lyric_body: NeLyricResp = lyric_resp.json().await.ok()?;
    let raw = lyric_body.lrc?.lyric;
    let decoded = decode_html_entities(&raw);
    build_lyric_result("NetEase", clean_t, clean_a, &decoded)
}

// ============================================================================
// Provider: QQ Music (strong Asian + Indonesian catalogue, synced LRC)
// ============================================================================

#[derive(Deserialize)]
struct QqSmartResp {
    data: Option<QqSmartData>,
}

#[derive(Deserialize)]
struct QqSmartData {
    song: Option<QqSmartSong>,
}

#[derive(Deserialize)]
struct QqSmartSong {
    #[serde(default)]
    itemlist: Vec<QqSongItem>,
}

#[derive(Deserialize)]
struct QqSongItem {
    #[serde(default)]
    mid: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    singer: String,
}

#[derive(Deserialize)]
struct QqLyricResp {
    #[serde(default)]
    lyric: Option<String>,
    #[serde(default)]
    retcode: Option<i32>,
}

async fn qq_smartbox(client: &reqwest::Client, key: &str) -> Vec<QqSongItem> {
    let resp = client
        .get("https://c.y.qq.com/splcloud/fcgi-bin/smartbox_new.fcg")
        .query(&[("key", key), ("format", "json")])
        .header("User-Agent", BROWSER_UA)
        .header("Referer", "https://y.qq.com/")
        .header("Accept", "application/json, text/plain, */*")
        .send()
        .await;
    match resp {
        Ok(r) if r.status().is_success() => r
            .json::<QqSmartResp>()
            .await
            .ok()
            .and_then(|b| b.data)
            .and_then(|d| d.song)
            .map(|s| s.itemlist)
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

async fn fetch_from_qq(
    client: &reqwest::Client,
    clean_t: &str,
    clean_a: &str,
) -> Option<LyricsResult> {
    let mut items = Vec::new();
    if !clean_a.is_empty() {
        items = qq_smartbox(client, &format!("{} {}", clean_t, clean_a)).await;
    }
    if items.is_empty() {
        items = qq_smartbox(client, clean_t).await;
    }
    if items.is_empty() {
        return None;
    }

    let pairs: Vec<(String, String)> = items
        .iter()
        .map(|i| (i.name.clone(), i.singer.clone()))
        .collect();
    let idx = pick_candidate_index(clean_t, clean_a, &pairs).unwrap_or(0);
    let mid = items[idx].mid.clone();
    if mid.is_empty() {
        return None;
    }

    let lyric_resp = client
        .get("https://c.y.qq.com/lyric/fcgi-bin/fcg_query_lyric_new.fcg")
        .query(&[
            ("songmid", mid.as_str()),
            ("format", "json"),
            ("nobase64", "1"),
        ])
        .header("User-Agent", BROWSER_UA)
        .header("Referer", "https://y.qq.com/portal/player.html")
        .header("Accept", "application/json, text/plain, */*")
        .send()
        .await
        .ok()?;
    if !lyric_resp.status().is_success() {
        return None;
    }
    let body: QqLyricResp = lyric_resp.json().await.ok()?;
    if body.retcode.unwrap_or(0) != 0 {
        return None;
    }
    let raw = body.lyric?;
    let decoded = decode_html_entities(&raw);
    build_lyric_result("QQ Music", clean_t, clean_a, &decoded)
}

// ============================================================================
// Provider: Kugou Music (synced LRC, base64-encoded download)
// ============================================================================

#[derive(Deserialize)]
struct KgSearchResp {
    data: Option<KgSearchData>,
}

#[derive(Deserialize)]
struct KgSearchData {
    #[serde(default)]
    info: Vec<KgSong>,
}

#[derive(Deserialize)]
struct KgSong {
    #[serde(default)]
    hash: String,
    #[serde(default)]
    songname: String,
    #[serde(default)]
    singername: String,
    #[serde(default)]
    duration: u64,
}

#[derive(Deserialize)]
struct KgKrcsResp {
    #[serde(default)]
    candidates: Vec<KgCandidate>,
}

#[derive(Deserialize)]
struct KgCandidate {
    #[serde(default)]
    id: String,
    #[serde(default)]
    accesskey: String,
    #[serde(default)]
    song: String,
    #[serde(default)]
    singer: String,
}

#[derive(Deserialize)]
struct KgDownloadResp {
    #[serde(default)]
    content: String,
}

async fn fetch_from_kugou(
    client: &reqwest::Client,
    clean_t: &str,
    clean_a: &str,
    duration: Option<f64>,
) -> Option<LyricsResult> {
    let query = if clean_a.is_empty() {
        clean_t.to_string()
    } else {
        format!("{} {}", clean_t, clean_a)
    };

    let search_resp = client
        .get("https://mobiles.kugou.com/api/v3/search/song")
        .query(&[
            ("format", "json"),
            ("keyword", query.as_str()),
            ("page", "1"),
            ("pagesize", "5"),
            ("showtype", "1"),
        ])
        .header("User-Agent", MOBILE_UA)
        .header("Accept", "application/json")
        .send()
        .await
        .ok()?;
    if !search_resp.status().is_success() {
        return None;
    }
    let body: KgSearchResp = search_resp.json().await.ok()?;
    let songs = body.data?.info;
    if songs.is_empty() {
        return None;
    }

    let pairs: Vec<(String, String)> = songs
        .iter()
        .map(|s| (strip_html(&s.songname), strip_html(&s.singername)))
        .collect();
    let idx = pick_candidate_index(clean_t, clean_a, &pairs).unwrap_or(0);
    let song = &songs[idx];
    let title = strip_html(&song.songname);
    let artist = strip_html(&song.singername);
    if title.is_empty() || song.hash.is_empty() {
        return None;
    }

    let dur_ms = if song.duration > 0 {
        song.duration * 1000
    } else {
        duration.map(|d| (d * 1000.0).round() as u64).unwrap_or(0)
    };
    let dur_str = dur_ms.to_string();
    let keyword = format!("{} {}", title, artist);

    let krcs_resp = client
        .get("https://krcs.kugou.com/search")
        .query(&[
            ("ver", "1"),
            ("man", "yes"),
            ("client", "mobi"),
            ("keyword", keyword.as_str()),
            ("duration", dur_str.as_str()),
            ("hash", song.hash.as_str()),
        ])
        .header("User-Agent", BROWSER_UA)
        .header("Accept", "application/json")
        .send()
        .await
        .ok()?;
    if !krcs_resp.status().is_success() {
        return None;
    }
    let krcs: KgKrcsResp = krcs_resp.json().await.ok()?;
    if krcs.candidates.is_empty() {
        return None;
    }
    let cand_pairs: Vec<(String, String)> = krcs
        .candidates
        .iter()
        .map(|c| (c.song.clone(), c.singer.clone()))
        .collect();
    let cand_idx = pick_candidate_index(clean_t, clean_a, &cand_pairs).unwrap_or(0);
    let cand = &krcs.candidates[cand_idx];
    if cand.id.is_empty() || cand.accesskey.is_empty() {
        return None;
    }

    let download_resp = client
        .get("https://lyrics.kugou.com/download")
        .query(&[
            ("ver", "1"),
            ("client", "pc"),
            ("id", cand.id.as_str()),
            ("accesskey", cand.accesskey.as_str()),
            ("fmt", "lrc"),
            ("charset", "utf8"),
        ])
        .header("User-Agent", BROWSER_UA)
        .header("Accept", "application/json")
        .send()
        .await
        .ok()?;
    if !download_resp.status().is_success() {
        return None;
    }
    let download: KgDownloadResp = download_resp.json().await.ok()?;
    if download.content.trim().is_empty() {
        return None;
    }
    let decoded = BASE64_STANDARD.decode(download.content.trim()).ok()?;
    let text = String::from_utf8_lossy(&decoded);
    build_lyric_result("Kugou", clean_t, clean_a, &text)
}

// ============================================================================
// Provider: Lyrics.ovh (plain lyrics fallback for international songs)
// ============================================================================

#[derive(Deserialize)]
struct LyricsOvhResp {
    #[serde(default)]
    lyrics: Option<String>,
}

async fn fetch_from_lyricsovh(
    client: &reqwest::Client,
    clean_t: &str,
    clean_a: &str,
) -> Option<LyricsResult> {
    if clean_a.is_empty() || clean_t.is_empty() {
        return None;
    }
    let url = format!(
        "https://api.lyrics.ovh/v1/{}/{}",
        urlencoding_path(clean_a),
        urlencoding_path(clean_t)
    );
    let resp = client
        .get(&url)
        .header("User-Agent", BROWSER_UA)
        .header("Accept", "application/json")
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body: LyricsOvhResp = resp.json().await.ok()?;
    let raw = body.lyrics?;
    // Lyrics.ovh sometimes prefixes "Paroles de la chanson ... par ..." lines.
    let lines: Vec<&str> = raw
        .lines()
        .filter(|line| {
            let l = line.trim_start().to_lowercase();
            !(l.starts_with("paroles de la chanson") && l.contains(" par "))
        })
        .collect();
    let text = lines.join("\n");
    build_lyric_result("Lyrics.ovh", clean_t, clean_a, &text)
}

// ============================================================================
// Encoding helpers
// ============================================================================

fn urlencoding_inner(s: &str, space_as_plus: bool) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        match *b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char);
            }
            b' ' => {
                if space_as_plus {
                    out.push('+');
                } else {
                    out.push_str("%20");
                }
            }
            _ => {
                out.push_str(&format!("%{:02X}", b));
            }
        }
    }
    out
}

fn urlencoding_path(s: &str) -> String {
    urlencoding_inner(s, false)
}

fn normalize_provider_key(pref: &str) -> Option<&'static str> {
    match pref {
        "lrclib" => Some("lrclib"),
        "netease" | "163" | "neteasecloudmusic" => Some("netease"),
        "qq" | "qqmusic" => Some("qq"),
        "kugou" | "kg" => Some("kugou"),
        "lyricsovh" | "lyrics.ovh" | "ovh" => Some("lyricsovh"),
        _ => None,
    }
}

async fn fetch_by_key(
    client: &reqwest::Client,
    key: &str,
    clean_t: &str,
    clean_a: &str,
    duration: Option<f64>,
) -> Option<LyricsResult> {
    match key {
        "lrclib" => fetch_from_lrclib(client, clean_t, clean_a, duration).await,
        "qq" => fetch_from_qq(client, clean_t, clean_a).await,
        "kugou" => fetch_from_kugou(client, clean_t, clean_a, duration).await,
        "netease" => fetch_from_netease(client, clean_t, clean_a).await,
        "lyricsovh" => fetch_from_lyricsovh(client, clean_t, clean_a).await,
        _ => None,
    }
}

/// Pick the best available result: time-synced lyrics first (in AUTO_ORDER
/// priority), then plain text / instrumental fallbacks.
fn pick_best(found: &[(&'static str, LyricsResult)]) -> Option<LyricsResult> {
    for want_synced in [true, false] {
        for key in AUTO_ORDER {
            if let Some((_, r)) = found
                .iter()
                .find(|(k, r)| *k == key && (r.synced_lyrics.is_some() == want_synced))
            {
                return Some(r.clone());
            }
        }
    }
    None
}

// ============================================================================
// Entry point
// ============================================================================

pub async fn fetch_lyrics(
    title: &str,
    artist: &str,
    duration: Option<f64>,
    preferred_provider: Option<&str>,
) -> Result<LyricsResult, String> {
    let pref = preferred_provider.unwrap_or("auto").trim().to_lowercase();
    let cache_key = format!(
        "{}:{}:{}",
        title.to_lowercase(),
        artist.to_lowercase(),
        pref
    );

    if let Ok(guard) = LYRICS_CACHE.lock() {
        if let Some(ref cache) = *guard {
            if let Some(res) = cache.get(&cache_key) {
                return Ok(res.clone());
            }
        }
    }

    let ct = clean_title(title);
    let ca = clean_artist(artist);

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(6))
        .connect_timeout(Duration::from_secs(4))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    let pref_key = normalize_provider_key(&pref);
    let mut result: Option<LyricsResult> = None;

    // 1. A forced provider (Settings) is queried first and wins whenever it
    //    returns something, keeping provider switching fast.
    if let Some(pk) = pref_key {
        result = fetch_by_key(&client, pk, &ct, &ca, duration).await;
    }

    // 2. Auto mode, or the preferred provider missed: try LRCLIB first because
    //    it is the fastest and highest quality source. A synced / instrumental
    //    hit returns immediately; a plain-only hit is kept as a fallback.
    if result.is_none() {
        let mut found: Vec<(&'static str, LyricsResult)> = Vec::new();

        if pref_key != Some("lrclib") {
            if let Some(r) = fetch_from_lrclib(&client, &ct, &ca, duration).await {
                if r.synced_lyrics.is_some() || r.instrumental {
                    result = Some(r);
                } else {
                    found.push(("lrclib", r));
                }
            }
        }

        // 3. Remaining providers run concurrently: one slow / dead source never
        //    holds back the others.
        if result.is_none() {
            let (qq, kugou, netease, lyricsovh) = tokio::join!(
                async {
                    if pref_key == Some("qq") {
                        None
                    } else {
                        fetch_from_qq(&client, &ct, &ca).await
                    }
                },
                async {
                    if pref_key == Some("kugou") {
                        None
                    } else {
                        fetch_from_kugou(&client, &ct, &ca, duration).await
                    }
                },
                async {
                    if pref_key == Some("netease") {
                        None
                    } else {
                        fetch_from_netease(&client, &ct, &ca).await
                    }
                },
                async {
                    if pref_key == Some("lyricsovh") {
                        None
                    } else {
                        fetch_from_lyricsovh(&client, &ct, &ca).await
                    }
                },
            );
            if let Some(r) = qq {
                found.push(("qq", r));
            }
            if let Some(r) = kugou {
                found.push(("kugou", r));
            }
            if let Some(r) = netease {
                found.push(("netease", r));
            }
            if let Some(r) = lyricsovh {
                found.push(("lyricsovh", r));
            }
            result = pick_best(&found);
        }
    }

    let res = result.unwrap_or(LyricsResult {
        id: None,
        track_name: Some(title.to_string()),
        artist_name: Some(artist.to_string()),
        plain_lyrics: None,
        synced_lyrics: None,
        instrumental: false,
        provider: "None".to_string(),
    });

    // Cache successful lookups only, so transient network failures can recover.
    if res.provider != "None" {
        if let Ok(mut guard) = LYRICS_CACHE.lock() {
            if guard.is_none() {
                *guard = Some(HashMap::new());
            }
            if let Some(ref mut cache) = *guard {
                cache.insert(cache_key, res.clone());
            }
        }
    }

    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "network diagnostic: probes live lyric providers"]
    async fn probe_providers() {
        let cases = [
            ("Dunia Yang Nanti", "Raim Laode", Some(202.0), None),
            ("Sial", "Mahalini", None, Some("netease")),
            ("Hati-Hati di Jalan", "Tulus", None, Some("qq")),
            ("Perfect", "Ed Sheeran", None, Some("kugou")),
            ("Perfect", "Ed Sheeran", None, Some("lyricsovh")),
            ("Dunia Yang Nanti", "Raim Laode", None, Some("netease")),
            ("Dunia Yang Nanti", "Raim Laode", None, Some("kugou")),
            ("Dunia Yang Nanti", "Raim Laode", None, Some("lrclib")),
        ];
        for (title, artist, duration, pref) in cases {
            let res = fetch_lyrics(title, artist, duration, pref).await.unwrap();
            let synced_len = res.synced_lyrics.as_ref().map(|s| s.len()).unwrap_or(0);
            let plain_len = res.plain_lyrics.as_ref().map(|s| s.len()).unwrap_or(0);
            let head = res
                .synced_lyrics
                .as_deref()
                .or(res.plain_lyrics.as_deref())
                .unwrap_or("")
                .chars()
                .take(70)
                .collect::<String>()
                .replace('\n', " | ");
            println!(
                "{title} / {artist} pref={pref:?} => provider={} synced={synced_len} plain={plain_len} head={head}",
                res.provider
            );
            assert_ne!(res.provider, "None", "no lyrics for {title} / {artist}");
        }
    }
}
