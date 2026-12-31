package com.kuri.music

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat

/**
 * Foreground service yang menjaga audio WebView tetap hidup saat aplikasi di
 * background / layar mati. Service ini tidak memutar audio sendiri: ia memegang
 * partial wake lock, menampilkan notifikasi media, dan meneruskan tombol
 * notifikasi kembali ke web app lewat [commandListener].
 */
class PlaybackService : Service() {

  companion object {
    const val CHANNEL_ID = "auralys_playback"
    const val NOTIFICATION_ID = 4201

    const val ACTION_UPDATE = "com.kuri.music.action.UPDATE_PLAYBACK"
    const val ACTION_TOGGLE = "com.kuri.music.action.TOGGLE"
    const val ACTION_NEXT = "com.kuri.music.action.NEXT"
    const val ACTION_PREVIOUS = "com.kuri.music.action.PREVIOUS"

    const val EXTRA_TITLE = "title"
    const val EXTRA_ARTIST = "artist"
    const val EXTRA_PLAYING = "playing"

    @Volatile
    var currentTitle: String = ""

    @Volatile
    var currentArtist: String = ""

    @Volatile
    var currentPlaying: Boolean = false

    /** Dipasang oleh MainActivity; meneruskan perintah tombol notifikasi ke JS. */
    @Volatile
    var commandListener: ((String) -> Unit)? = null
  }

  private var wakeLock: PowerManager.WakeLock? = null

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onCreate() {
    super.onCreate()
    ensureChannel()
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    when (intent?.action) {
      ACTION_TOGGLE -> {
        commandListener?.invoke("toggle")
        return START_STICKY
      }
      ACTION_NEXT -> {
        commandListener?.invoke("next")
        return START_STICKY
      }
      ACTION_PREVIOUS -> {
        commandListener?.invoke("previous")
        return START_STICKY
      }
      ACTION_UPDATE -> {
        currentTitle = intent.getStringExtra(EXTRA_TITLE) ?: currentTitle
        currentArtist = intent.getStringExtra(EXTRA_ARTIST) ?: currentArtist
        currentPlaying = intent.getBooleanExtra(EXTRA_PLAYING, currentPlaying)
        val notification = buildNotification()
        ServiceCompat.startForeground(
          this,
          NOTIFICATION_ID,
          notification,
          if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
          } else {
            0
          }
        )
        updateWakeLock()
      }
      else -> {
        // Service dihidupkan ulang oleh sistem setelah dibunuh; tunggu UPDATE berikutnya.
        currentPlaying = false
      }
    }
    return START_STICKY
  }

  override fun onTaskRemoved(rootIntent: Intent?) {
    // Aplikasi di-swipe dari recents: WebView ikut mati, jadi hentikan layanan.
    stopForeground(STOP_FOREGROUND_REMOVE)
    stopSelf()
    super.onTaskRemoved(rootIntent)
  }

  override fun onDestroy() {
    releaseWakeLock()
    super.onDestroy()
  }

  private fun ensureChannel() {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
      val manager = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
      if (manager.getNotificationChannel(CHANNEL_ID) == null) {
        val channel = NotificationChannel(
          CHANNEL_ID,
          "Pemutaran Musik",
          NotificationManager.IMPORTANCE_LOW
        ).apply {
          description = "Kontrol pemutaran Kuri Music di latar belakang"
          setShowBadge(false)
          enableLights(false)
          enableVibration(false)
        }
        manager.createNotificationChannel(channel)
      }
    }
  }

  private fun buildNotification(): Notification {
    val openApp = Intent(this, MainActivity::class.java).apply {
      flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
    }
    val contentIntent = PendingIntent.getActivity(
      this,
      0,
      openApp,
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
    )

    val title = currentTitle.ifBlank { "Kuri Music" }
    val text = if (currentPlaying) {
      currentArtist.ifBlank { "Sedang memutar" }
    } else {
      "Dijeda"
    }

    val prevIntent = PendingIntent.getService(
      this,
      1,
      Intent(this, PlaybackService::class.java).setAction(ACTION_PREVIOUS),
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
    )
    val toggleIntent = PendingIntent.getService(
      this,
      2,
      Intent(this, PlaybackService::class.java).setAction(ACTION_TOGGLE),
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
    )
    val nextIntent = PendingIntent.getService(
      this,
      3,
      Intent(this, PlaybackService::class.java).setAction(ACTION_NEXT),
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
    )

    return NotificationCompat.Builder(this, CHANNEL_ID)
      .setSmallIcon(R.drawable.ic_stat_music)
      .setContentTitle(title)
      .setContentText(text)
      .setContentIntent(contentIntent)
      .setOnlyAlertOnce(true)
      .setShowWhen(false)
      .setOngoing(currentPlaying)
      .setSilent(true)
      .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
      .setPriority(NotificationCompat.PRIORITY_LOW)
      .setCategory(NotificationCompat.CATEGORY_TRANSPORT)
      .addAction(android.R.drawable.ic_media_previous, "Sebelumnya", prevIntent)
      .addAction(
        if (currentPlaying) android.R.drawable.ic_media_pause else android.R.drawable.ic_media_play,
        if (currentPlaying) "Jeda" else "Putar",
        toggleIntent
      )
      .addAction(android.R.drawable.ic_media_next, "Berikutnya", nextIntent)
      .build()
  }

  private fun updateWakeLock() {
    if (!currentPlaying) {
      releaseWakeLock()
      return
    }
    val pm = getSystemService(Context.POWER_SERVICE) as PowerManager
    if (wakeLock == null) {
      wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "Auralys:Playback").apply {
        setReferenceCounted(false)
      }
    }
    try {
      // Segarkan timeout tiap update (maks. 6 jam sekali acquire).
      if (wakeLock?.isHeld == true) {
        wakeLock?.release()
      }
      wakeLock?.acquire(6 * 60 * 60 * 1000L)
    } catch (_: Exception) {
      // Abaikan kegagalan wake lock
    }
  }

  private fun releaseWakeLock() {
    try {
      if (wakeLock?.isHeld == true) {
        wakeLock?.release()
      }
    } catch (_: Exception) {
      // ignore
    }
    wakeLock = null
  }
}
