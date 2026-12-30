package com.kuri.music

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.ViewGroup
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  private var appWebView: WebView? = null
  private val mainHandler = Handler(Looper.getMainLooper())
  private var playbackActive = false

  override fun onCreate(savedInstanceState: Bundle?) {
    // Edge-to-edge is mandatory on recent Android versions, so we ask for
    // transparent bars with light icons (the app is always dark).
    enableEdgeToEdge(
      statusBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
      navigationBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
    )
    super.onCreate(savedInstanceState)

    // Keep the web content out from under the status bar, display cutout,
    // gesture bar and the on-screen keyboard (Android WebView does not expose
    // reliable CSS safe-area insets, so the padding is applied natively).
    val content = findViewById<ViewGroup>(android.R.id.content)
    content.setBackgroundColor(Color.parseColor("#0f0e13"))
    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      val bars = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
      )
      val ime = insets.getInsets(WindowInsetsCompat.Type.ime())
      view.setPadding(bars.left, bars.top, bars.right, maxOf(bars.bottom, ime.bottom))
      WindowInsetsCompat.CONSUMED
    }
    ViewCompat.requestApplyInsets(content)

    // Teruskan tombol Play/Pause, Next, Previous dari notifikasi media ke web app.
    PlaybackService.commandListener = { command ->
      mainHandler.post {
        val js =
          "window.dispatchEvent(new CustomEvent('auralys-native-command',{detail:'" +
            command +
            "'}));"
        appWebView?.evaluateJavascript(js, null)
      }
    }
  }

  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    appWebView = webView
    // Jembatan JS -> native untuk background playback (lihat NativeBridge di bawah).
    webView.addJavascriptInterface(NativeBridge(), "AuralysNative")
  }

  override fun onPause() {
    super.onPause()
    // WryActivity.onPause() memanggil WebView.onPause(), yang menghentikan audio
    // HTML5 di WebView. Selama ada lagu yang dimuat, langsung resume WebView agar
    // musik tetap jalan di background; prosesnya dijaga oleh PlaybackService
    // (foreground service + wake lock).
    if (playbackActive) {
      appWebView?.onResume()
    }
  }

  override fun onDestroy() {
    PlaybackService.commandListener = null
    playbackActive = false
    stopService(Intent(this, PlaybackService::class.java))
    super.onDestroy()
  }

  private fun requestNotificationPermissionIfNeeded() {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
      if (checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) !=
        PackageManager.PERMISSION_GRANTED
      ) {
        mainHandler.post {
          if (!isFinishing && !isDestroyed) {
            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 4201)
          }
        }
      }
    }
  }

  inner class NativeBridge {
    /** Dipanggil dari JS tiap status putar / lagu berubah (lihat App.tsx). */
    @JavascriptInterface
    fun setPlayback(playing: Boolean, title: String, artist: String) {
      playbackActive = true
      val intent = Intent(applicationContext, PlaybackService::class.java).apply {
        action = PlaybackService.ACTION_UPDATE
        putExtra(PlaybackService.EXTRA_TITLE, title)
        putExtra(PlaybackService.EXTRA_ARTIST, artist)
        putExtra(PlaybackService.EXTRA_PLAYING, playing)
      }
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
        ContextCompat.startForegroundService(applicationContext, intent)
      } else {
        applicationContext.startService(intent)
      }
      if (playing) {
        requestNotificationPermissionIfNeeded()
      }
    }

    /** Dipanggil saat tidak ada lagu yang dimuat / aplikasi ditutup. */
    @JavascriptInterface
    fun stopPlayback() {
      playbackActive = false
      stopService(Intent(applicationContext, PlaybackService::class.java))
    }
  }
}
