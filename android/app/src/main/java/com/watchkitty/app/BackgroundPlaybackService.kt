package com.watchkitty.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.IBinder
import androidx.annotation.OptIn
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.DefaultLoadControl
import androidx.media3.exoplayer.ExoPlayer
import org.json.JSONObject

/**
 * Shared ExoPlayer holder + Foreground Media Service so audio continues smoothly
 * when the user switches apps, turns off the screen, or returns to Home on phone/TV.
 */
object PlayerHolder {
    var player: ExoPlayer? = null
    var currentVideoJson: JSONObject? = null
    var audioOnlyMode: Boolean = false
    var backgroundPlayEnabled: Boolean = true
    var autoplayEnabled: Boolean = true
    val queue: MutableList<JSONObject> = mutableListOf()
    var queueIndex: Int = -1

    fun addToQueue(video: JSONObject): Int {
        val id = video.optString("id", "")
        if (id.isNotEmpty() && queue.none { it.optString("id") == id }) {
            queue.add(video)
        }
        return queue.size
    }

    fun nextInQueue(): JSONObject? {
        if (queue.isEmpty()) return null
        val nextIdx = if (queueIndex in queue.indices) queueIndex + 1 else 0
        if (nextIdx >= queue.size) return null
        queueIndex = nextIdx
        return queue[nextIdx]
    }

    fun prevInQueue(): JSONObject? {
        if (queueIndex > 0 && queueIndex - 1 in queue.indices) {
            queueIndex -= 1
            return queue[queueIndex]
        }
        return null
    }

    fun removeAt(idx: Int) {
        if (idx !in queue.indices) return
        queue.removeAt(idx)
        queueIndex = when {
            queueIndex == idx -> -1
            queueIndex > idx -> queueIndex - 1
            else -> queueIndex
        }
    }

    fun moveItem(idx: Int, delta: Int) {
        val target = idx + delta
        if (idx !in queue.indices || target !in queue.indices) return
        val tmp = queue[idx]
        queue[idx] = queue[target]
        queue[target] = tmp
        queueIndex = when (queueIndex) {
            idx -> target
            target -> idx
            else -> queueIndex
        }
    }

    @OptIn(UnstableApi::class)
    fun getOrCreate(context: Context): ExoPlayer {
        val existing = player
        if (existing != null) return existing
        val loadControl = DefaultLoadControl.Builder()
            .setBufferDurationsMs(
                15_000, // min buffer before steady state
                90_000, // max buffer ahead (reduces rebuffering stalls)
                1_500,  // fast start buffer
                3_000   // resume smoothly after rebuffer
            )
            .setPrioritizeTimeOverSizeThresholds(true)
            .build()
        val audioAttrs = AudioAttributes.Builder()
            .setUsage(C.USAGE_MEDIA)
            .setContentType(C.AUDIO_CONTENT_TYPE_MOVIE)
            .build()
        val exo = ExoPlayer.Builder(context.applicationContext)
            .setLoadControl(loadControl)
            .setAudioAttributes(audioAttrs, true)
            .setHandleAudioBecomingNoisy(true)
            .build()
        player = exo
        return exo
    }

    fun release() {
        player?.release()
        player = null
        currentVideoJson = null
    }
}

class BackgroundPlaybackService : Service() {
    companion object {
        const val CHANNEL_ID = "watchkitty_playback"
        const val NOTIF_ID = 1001
        const val ACTION_START = "com.watchkitty.app.action.START"
        const val ACTION_TOGGLE = "com.watchkitty.app.action.TOGGLE"
        const val ACTION_RW = "com.watchkitty.app.action.RW"
        const val ACTION_FF = "com.watchkitty.app.action.FF"
        const val ACTION_STOP = "com.watchkitty.app.action.STOP"

        fun startOrUpdate(context: Context) {
            val intent = Intent(context, BackgroundPlaybackService::class.java).setAction(ACTION_START)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                context.startForegroundService(intent)
            } else {
                context.startService(intent)
            }
        }

        fun stop(context: Context) {
            context.stopService(Intent(context, BackgroundPlaybackService::class.java))
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        ensureChannel()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val exo = PlayerHolder.player
        when (intent?.action) {
            ACTION_TOGGLE -> {
                if (exo != null) exo.playWhenReady = !exo.playWhenReady
                updateNotification()
            }
            ACTION_RW -> {
                if (exo != null) exo.seekTo((exo.currentPosition - 10_000L).coerceAtLeast(0L))
                updateNotification()
            }
            ACTION_FF -> {
                if (exo != null) exo.seekTo((exo.currentPosition + 10_000L).coerceAtMost(exo.duration.coerceAtLeast(0L)))
                updateNotification()
            }
            ACTION_STOP -> {
                PlayerHolder.release()
                stopForeground(true)
                stopSelf()
                return START_NOT_STICKY
            }
            else -> {
                startForeground(NOTIF_ID, buildNotification())
            }
        }
        return START_STICKY
    }

    private fun ensureChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
            val ch = NotificationChannel(CHANNEL_ID, "Watchkitty Playback", NotificationManager.IMPORTANCE_LOW)
            nm.createNotificationChannel(ch)
        }
    }

    private fun updateNotification() {
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        nm.notify(NOTIF_ID, buildNotification())
    }

    private fun buildNotification(): Notification {
        val title = PlayerHolder.currentVideoJson?.optString("title", "Watchkitty") ?: "Watchkitty"
        val isPlaying = PlayerHolder.player?.playWhenReady == true &&
            PlayerHolder.player?.playbackState != Player.STATE_ENDED
        val subtitle = if (PlayerHolder.audioOnlyMode) {
            "Audio-only (saving data)"
        } else {
            "Background playback"
        }

        val piFlags = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        } else {
            PendingIntent.FLAG_UPDATE_CURRENT
        }

        val openIntent = Intent(this, PlayerActivity::class.java).apply {
            putExtra("video_json", PlayerHolder.currentVideoJson?.toString() ?: "{}")
            addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
        }
        val contentPi = PendingIntent.getActivity(this, 0, openIntent, piFlags)
        val rwPi = PendingIntent.getService(this, 1, Intent(this, BackgroundPlaybackService::class.java).setAction(ACTION_RW), piFlags)
        val togglePi = PendingIntent.getService(this, 2, Intent(this, BackgroundPlaybackService::class.java).setAction(ACTION_TOGGLE), piFlags)
        val ffPi = PendingIntent.getService(this, 3, Intent(this, BackgroundPlaybackService::class.java).setAction(ACTION_FF), piFlags)
        val stopPi = PendingIntent.getService(this, 4, Intent(this, BackgroundPlaybackService::class.java).setAction(ACTION_STOP), piFlags)

        val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            Notification.Builder(this, CHANNEL_ID)
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(this)
        }

        builder
            .setSmallIcon(R.drawable.ic_launcher)
            .setContentTitle(title)
            .setContentText(subtitle)
            .setContentIntent(contentPi)
            .setOngoing(isPlaying)
            .addAction(Notification.Action.Builder(android.R.drawable.ic_media_rew, "-10s", rwPi).build())
            .addAction(
                Notification.Action.Builder(
                    if (isPlaying) android.R.drawable.ic_media_pause else android.R.drawable.ic_media_play,
                    if (isPlaying) "Pause" else "Play",
                    togglePi
                ).build()
            )
            .addAction(Notification.Action.Builder(android.R.drawable.ic_media_ff, "+10s", ffPi).build())
            .addAction(Notification.Action.Builder(android.R.drawable.ic_menu_close_clear_cancel, "Stop", stopPi).build())

        return builder.build()
    }
}
