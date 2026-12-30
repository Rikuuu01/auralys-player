use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;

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

// Convert TTML format (used by lrc.red and Apple Music) to LRC format
pub fn ttml_to_lrc(ttml: &str) -> Option<String> {
    let p_regex = Regex::new(r#"(?is)<p[^>]*begin="([^"]+)"[^>]*>(.*?)</p>"#).ok()?;
    let tag_cleaner = Regex::new(r"<[^>]+>").ok()?;

    let mut lines = Vec::new();
    for cap in p_regex.captures_iter(ttml) {
        let begin = cap.get(1)?.as_str();
        let raw_text = cap.get(2)?.as_str();
        let clean_text = tag_cleaner.replace_all(raw_text, "").trim().to_string();
        if clean_text.is_empty() {
            continue;
        }

        // Parse time: "00:01:23.450" or "01:23.45" or "12.34s"
        let sec: f64 = if begin.contains(':') {
            let parts: Vec<&str> = begin.split(':').collect();
            if parts.len() == 3 {
                let h: f64 = parts[0].parse().unwrap_or(0.0);
                let m: f64 = parts[1].parse().unwrap_or(0.0);
                let s: f64 = parts[2].trim_end_matches('s').parse().unwrap_or(0.0);
                h * 3600.0 + m * 60.0 + s
            } else if parts.len() == 2 {
                let m: f64 = parts[0].parse().unwrap_or(0.0);
                let s: f64 = parts[1].trim_end_matches('s').parse().unwrap_or(0.0);
                m * 60.0 + s
            } else {
                continue;
            }
        } else {
            begin.trim_end_matches('s').parse().unwrap_or(0.0)
        };

        let min = (sec / 60.0).floor() as u64;
        let rem_sec = sec % 60.0;
        lines.append(&mut vec![format!("[{:02}:{:05.2}] {}", min, rem_sec, clean_text)]);
    }

    if lines.is_empty() {
        None
    } else {
        Some(lines.join("\n"))
    }
}

// Provider 1: LRCLIB (Primary - Fastest & Highest Coverage for Global + Indonesian Songs)
async fn fetch_from_lrclib(
    client: &reqwest::Client,
    clean_t: &str,
    clean_a: &str,
    duration: Option<f64>,
) -> Option<LyricsResult> {
    // 1. Try exact lookup with duration
    let mut params = vec![
        ("track_name", clean_t),
        ("artist_name", clean_a),
    ];
    let dur_str = duration.map(|d| format!("{}", d.round() as u64));
    if let Some(ref ds) = dur_str {
        params.push(("duration", ds.as_str()));
    }

    if let Ok(resp) = client
        .get("https://lrclib.net/api/get")
        .query(&params)
        .header("User-Agent", "KuriMusic/1.0 (https://github.com/mhdfa/kuri-music)")
        .send()
        .await
    {
        if resp.status().is_success() {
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
            if let Ok(res) = resp.json::<LrclibResp>().await {
                if res.synced_lyrics.is_some() || res.plain_lyrics.is_some() || res.instrumental {
                    return Some(LyricsResult {
                        id: res.id,
                        track_name: res.track_name,
                        artist_name: res.artist_name,
                        plain_lyrics: res.plain_lyrics,
                        synced_lyrics: res.synced_lyrics,
                        instrumental: res.instrumental,
                        provider: "LRCLIB".to_string(),
                    });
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
            .header("User-Agent", "KuriMusic/1.0")
            .send()
            .await
        {
            if resp.status().is_success() {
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
                if let Ok(res) = resp.json::<LrclibResp>().await {
                    if res.synced_lyrics.is_some() || res.plain_lyrics.is_some() || res.instrumental {
                        return Some(LyricsResult {
                            id: res.id,
                            track_name: res.track_name,
                            artist_name: res.artist_name,
                            plain_lyrics: res.plain_lyrics,
                            synced_lyrics: res.synced_lyrics,
                            instrumental: res.instrumental,
                            provider: "LRCLIB".to_string(),
                        });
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
        .header("User-Agent", "KuriMusic/1.0")
        .send()
        .await
    {
        if resp.status().is_success() {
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
            if let Ok(results) = resp.json::<Vec<LrclibResp>>().await {
                if let Some(first) = results.into_iter().next() {
                    return Some(LyricsResult {
                        id: first.id,
                        track_name: first.track_name,
                        artist_name: first.artist_name,
                        plain_lyrics: first.plain_lyrics,
                        synced_lyrics: first.synced_lyrics,
                        instrumental: first.instrumental,
                        provider: "LRCLIB".to_string(),
                    });
                }
            }
        }
    }

    None
}

// Provider 2: BetterLyrics API
async fn fetch_from_betterlyrics(
    client: &reqwest::Client,
    clean_t: &str,
    clean_a: &str,
) -> Option<LyricsResult> {
    let url = format!(
        "https://api.betterlyrics.org/getLyrics?a={}&s={}",
        urlencoding_simple(clean_a),
        urlencoding_simple(clean_t)
    );

    if let Ok(resp) = client
        .get(&url)
        .header("User-Agent", "KuriMusic/1.0 (https://github.com/mhdfa/kuri-music)")
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(text) = resp.text().await {
                // If it's valid LRC format
                if text.contains('[') && text.contains(']') {
                    return Some(LyricsResult {
                        id: None,
                        track_name: Some(clean_t.to_string()),
                        artist_name: Some(clean_a.to_string()),
                        plain_lyrics: None,
                        synced_lyrics: Some(text),
                        instrumental: false,
                        provider: "BetterLyrics".to_string(),
                    });
                }
            }
        }
    }

    None
}

// Provider 3: lrc.red API
async fn fetch_from_lrcred(
    client: &reqwest::Client,
    clean_t: &str,
    clean_a: &str,
) -> Option<LyricsResult> {
    // Attempt querying lrc.red matching
    let query_url = format!(
        "https://lrc.red/api/lyrics?title={}&artist={}",
        urlencoding_simple(clean_t),
        urlencoding_simple(clean_a)
    );

    if let Ok(resp) = client
        .get(&query_url)
        .header("User-Agent", "KuriMusic/1.0 (contact@kuri.app)")
        .header("Accept", "application/json, text/plain")
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(body) = resp.text().await {
                if body.contains("<tt") || body.contains("<p begin=") {
                    if let Some(lrc) = ttml_to_lrc(&body) {
                        return Some(LyricsResult {
                            id: None,
                            track_name: Some(clean_t.to_string()),
                            artist_name: Some(clean_a.to_string()),
                            plain_lyrics: None,
                            synced_lyrics: Some(lrc),
                            instrumental: false,
                            provider: "lrc.red".to_string(),
                        });
                    }
                } else if body.contains('[') && body.contains(']') {
                    return Some(LyricsResult {
                        id: None,
                        track_name: Some(clean_t.to_string()),
                        artist_name: Some(clean_a.to_string()),
                        plain_lyrics: None,
                        synced_lyrics: Some(body),
                        instrumental: false,
                        provider: "lrc.red".to_string(),
                    });
                }
            }
        }
    }

    None
}

fn urlencoding_simple(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        match *b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char);
            }
            b' ' => out.push('+'),
            _ => {
                out.push_str(&format!("%{:02X}", b));
            }
        }
    }
    out
}

pub async fn fetch_lyrics(
    title: &str,
    artist: &str,
    duration: Option<f64>,
    preferred_provider: Option<&str>,
) -> Result<LyricsResult, String> {
    let cache_key = format!(
        "{}:{}:{}",
        title.to_lowercase(),
        artist.to_lowercase(),
        preferred_provider.unwrap_or("auto")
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
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    let pref = preferred_provider.unwrap_or("auto").to_lowercase();

    let mut result: Option<LyricsResult> = None;

    // If specific provider selected:
    if pref == "betterlyrics" {
        result = fetch_from_betterlyrics(&client, &ct, &ca).await;
    } else if pref == "lrc.red" || pref == "lrcred" {
        result = fetch_from_lrcred(&client, &ct, &ca).await;
    } else if pref == "lrclib" {
        result = fetch_from_lrclib(&client, &ct, &ca, duration).await;
    }

    // Default cascade: LRCLIB -> BetterLyrics -> lrc.red
    if result.is_none() {
        result = fetch_from_lrclib(&client, &ct, &ca, duration).await;
    }
    if result.is_none() {
        result = fetch_from_betterlyrics(&client, &ct, &ca).await;
    }
    if result.is_none() {
        result = fetch_from_lrcred(&client, &ct, &ca).await;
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

    if let Ok(mut guard) = LYRICS_CACHE.lock() {
        if guard.is_none() {
            *guard = Some(HashMap::new());
        }
        if let Some(ref mut cache) = *guard {
            cache.insert(cache_key, res.clone());
        }
    }

    Ok(res)
}
