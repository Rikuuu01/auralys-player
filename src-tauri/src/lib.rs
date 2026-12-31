mod innertube;
mod lyrics;
mod proxy;

use innertube::Song;
use lyrics::LyricsResult;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct StreamResult {
    pub audio_url: String,
    pub video_url: Option<String>,
    pub has_video: bool,
    /// Durasi asli lagu (detik) dari katalog; 0 kalau tidak diketahui.
    pub audio_duration: f64,
}

#[tauri::command]
async fn search_music(query: String) -> Result<Vec<Song>, String> {
    innertube::search_music(&query).await
}

#[tauri::command]
async fn get_stream_url(video_id: String, force_refresh: Option<bool>) -> Result<StreamResult, String> {
    if force_refresh.unwrap_or(false) {
        proxy::evict_cache(&video_id);
    }
    // Resolve (and cache) the stream now so that failures are reported to the UI
    // immediately, and the proxy request that follows is served from cache.
    let audio = proxy::get_audio_stream(&video_id).await?;
    let port = proxy::get_proxy_port();
    let audio_url = format!("http://127.0.0.1:{}/stream?v={}&type=audio", port, video_id);
    let video_url = format!("http://127.0.0.1:{}/stream?v={}&type=video", port, video_id);
    Ok(StreamResult {
        audio_url,
        video_url: Some(video_url),
        has_video: true,
        audio_duration: audio.duration_ms as f64 / 1000.0,
    })
}

#[tauri::command]
async fn get_home_songs() -> Result<Vec<Song>, String> {
    innertube::get_home_recommendations().await
}

#[tauri::command]
async fn get_home_feed() -> Result<innertube::HomeFeed, String> {
    innertube::get_home_feed().await
}

#[tauri::command]
async fn get_autoplay_queue(video_id: String) -> Result<Vec<Song>, String> {
    innertube::get_radio_queue(&video_id).await
}

#[tauri::command]
async fn get_lyrics(
    title: String,
    artist: String,
    duration: Option<f64>,
    preferred_provider: Option<String>,
) -> Result<LyricsResult, String> {
    lyrics::fetch_lyrics(&title, &artist, duration, preferred_provider.as_deref()).await
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();

    // iOS only: native Liquid Glass tab bar over the WKWebView (iOS 26+).
    // Android/desktop keep the HTML sidebar/dock from the web frontend.
    #[cfg(target_os = "ios")]
    let builder = builder.plugin(tauri_plugin_system_components::init());

    builder
        .setup(|app| {
            if cfg!(debug_assertions) {
                app.handle().plugin(
                    tauri_plugin_log::Builder::default()
                        .level(log::LevelFilter::Info)
                        .build(),
                )?;
            }

            // Start local streaming proxy server
            tauri::async_runtime::block_on(async {
                if let Err(e) = proxy::start_proxy_server().await {
                    log::error!("Failed to start streaming proxy: {}", e);
                }
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            search_music,
            get_stream_url,
            get_home_songs,
            get_home_feed,
            get_autoplay_queue,
            get_lyrics
        ])
        .run(tauri::generate_context!())
        .expect("error while building tauri application");
}
