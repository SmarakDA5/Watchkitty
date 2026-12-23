package com.watchkitty.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import androidx.annotation.OptIn
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.DefaultLoadControl
import androidx.media3.exoplayer.ExoPlayer
import org.json.JSONObject

/**
 * Shared ExoPlayer holder + Task-scoped MediaSession Service.
 * - Playback continues smoothly inside the app (floating miniplayer / audio bar) and while
 *   Watchkitty remains in the Overview/App Switcher (PiP video or audio-only mode).
 * - NO indefinite true background play: when the user swipes Watchkitty away from Overview
 *   (`onTaskRemoved`), playback stops immediately, notification closes, and player releases.
 * - Native `MediaSession` + `Notification.MediaStyle` integrates directly with Android's
 *   Control Center / Quick Settings Now Playing widget, lockscreen, and headset controls.
 */
object PlayerHolder {
    enum class LoopMode(val label: String) {
        OFF("Loop: Off"),
        ONCE("Loop: Once"),
        ONE("Loop: Video"),
        QUEUE("Loop: Queue");

        fun next(): LoopMode {
            val all = values()
            return all[(ordinal + 1) % all.size]
        }
    }

    var player: ExoPlayer? = null
    var currentVideoJson: JSONObject? = null
    var currentThumbnail: Bitmap? = null
    var lastThumbUrl: String = ""

    // Session-persistent preferences (preserved across autoplay, queue transitions & loops!)
    var sessionActive: Boolean = false
    var audioOnlyMode: Boolean = false
    var sessionQualityOverride: String? = null
    var floatingMiniActive: Boolean = false
    var autoplayEnabled: Boolean = true
    var backgroundPlayEnabled: Boolean = true
    var loopMode: LoopMode = LoopMode.OFF
    var loopOncePending: Boolean = false
    var abLoopStartSec: Double? = null
    var abLoopEndSec: Double? = null
    var sleepTimerDeadlineMs: Long? = null
    var sleepAtEndOfVideo: Boolean = false

    val queue: MutableList<JSONObject> = mutableListOf()
    var queueIndex: Int = -1

    // Callbacks wired by active PlayerActivity / MainActivity for seamless remote/PiP actions
    @Volatile var onRemoteSwitchVideo: ((JSONObject) -> Unit)? = null
    @Volatile var onRemoteSwitchAudioOnly: (() -> Unit)? = null
    @Volatile var onRemoteStateChanged: (() -> Unit)? = null

    fun setLoop(mode: LoopMode) {
        loopMode = mode
        loopOncePending = (mode == LoopMode.ONCE)
    }

    fun clearAbLoop() {
        abLoopStartSec = null
        abLoopEndSec = null
    }

    fun addToQueue(video: JSONObject): Int {
        val id = video.optString("id", "")
        if (id.isNotEmpty() && queue.none { it.optString("id") == id }) {
            queue.add(video)
        }
        return queue.size
    }

    fun nextInQueue(wrap: Boolean = false): JSONObject? {
        if (queue.isEmpty()) return null
        val nextIdx = if (queueIndex in queue.indices) queueIndex + 1 else 0
        return if (nextIdx < queue.size) {
            queueIndex = nextIdx
            queue[nextIdx]
        } else if (wrap) {
            queueIndex = 0
            queue[0]
        } else null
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
                15_000, // min buffer
                90_000, // max buffer ahead
                1_500,  // fast start
                3_000   // smooth resume after rebuffer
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
        try { player?.stop() } catch (_: Exception) {}
        try { player?.release() } catch (_: Exception) {}
        player = null
        currentVideoJson = null
        currentThumbnail = null
        lastThumbUrl = ""
        sessionActive = false
        floatingMiniActive = false
        sessionQualityOverride = null
        loopMode = LoopMode.OFF
        loopOncePending = false
        clearAbLoop()
        sleepTimerDeadlineMs = null
        sleepAtEndOfVideo = false
    }
}

class BackgroundPlaybackService : Service() {
    private val mainHandler = Handler(Looper.getMainLooper())
    private var mediaSession: MediaSession? = null

    companion object {
        const val CHANNEL_ID = "watchkitty_playback"
        const val NOTIF_ID = 1001
        const val ACTION_START = "com.watchkitty.app.action.START"
        const val ACTION_UPDATE = "com.watchkitty.app.action.UPDATE"
        const val ACTION_TOGGLE = "com.watchkitty.app.action.TOGGLE"
        const val ACTION_PREV = "com.watchkitty.app.action.PREV"
        const val ACTION_NEXT = "com.watchkitty.app.action.NEXT"
        const val ACTION_AUDIO_ONLY = "com.watchkitty.app.action.AUDIO_ONLY"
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
            try {
                context.stopService(Intent(context, BackgroundPlaybackService::class.java))
            } catch (_: Exception) {}
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        ensureChannel()
        initMediaSession()
    }

    private fun initMediaSession() {
        if (mediaSession != null) return
        val session = MediaSession(this, "WatchkittyMediaSession").apply {
            @Suppress("DEPRECATION")
            setFlags(
                MediaSession.FLAG_HANDLES_MEDIA_BUTTONS or
                    MediaSession.FLAG_HANDLES_TRANSPORT_CONTROLS
            )
            setCallback(object : MediaSession.Callback() {
                override fun onPlay() {
                    PlayerHolder.player?.playWhenReady = true
                    PlayerHolder.onRemoteStateChanged?.invoke()
                    syncSessionAndNotification()
                }

                override fun onPause() {
                    PlayerHolder.player?.playWhenReady = false
                    PlayerHolder.onRemoteStateChanged?.invoke()
                    syncSessionAndNotification()
                }

                override fun onSkipToNext() {
                    handleSkipNext()
                }

                override fun onSkipToPrevious() {
                    handleSkipPrev()
                }

                override fun onRewind() {
                    PlayerHolder.player?.let { it.seekTo((it.currentPosition - 10_000L).coerceAtLeast(0L)) }
                    syncSessionAndNotification()
                }

                override fun onFastForward() {
                    PlayerHolder.player?.let { it.seekTo((it.currentPosition + 10_000L).coerceAtMost(it.duration.coerceAtLeast(0L))) }
                    syncSessionAndNotification()
                }

                override fun onSeekTo(pos: Long) {
                    PlayerHolder.player?.seekTo(pos.coerceAtLeast(0L))
                    syncSessionAndNotification()
                }

                override fun onStop() {
                    stopAllAndSelf()
                }
            })
            isActive = true
        }
        mediaSession = session
    }

    private fun handleSkipNext() {
        val next = PlayerHolder.nextInQueue(wrap = PlayerHolder.loopMode == PlayerHolder.LoopMode.QUEUE) ?: return
        val cb = PlayerHolder.onRemoteSwitchVideo
        if (cb != null) {
            cb(next)
        } else {
            PlayerHolder.currentVideoJson = next
        }
        syncSessionAndNotification()
    }

    private fun handleSkipPrev() {
        val prev = PlayerHolder.prevInQueue() ?: return
        val cb = PlayerHolder.onRemoteSwitchVideo
        if (cb != null) {
            cb(prev)
        } else {
            PlayerHolder.currentVideoJson = prev
        }
        syncSessionAndNotification()
    }

    private fun stopAllAndSelf() {
        PlayerHolder.release()
        mediaSession?.isActive = false
        try {
            if (Build.VERSION.SDK_INT >= 24) {
                stopForeground(STOP_FOREGROUND_REMOVE)
            } else {
                @Suppress("DEPRECATION")
                stopForeground(true)
            }
        } catch (_: Exception) {}
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        nm.cancel(NOTIF_ID)
        stopSelf()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        initMediaSession()
        val exo = PlayerHolder.player
        when (intent?.action) {
            ACTION_TOGGLE -> {
                if (exo != null) exo.playWhenReady = !exo.playWhenReady
                PlayerHolder.onRemoteStateChanged?.invoke()
                syncSessionAndNotification()
            }
            ACTION_PREV -> handleSkipPrev()
            ACTION_NEXT -> handleSkipNext()
            ACTION_AUDIO_ONLY -> {
                PlayerHolder.audioOnlyMode = true
                PlayerHolder.floatingMiniActive = false
                PlayerHolder.onRemoteSwitchAudioOnly?.invoke()
                syncSessionAndNotification()
            }
            ACTION_STOP -> {
                stopAllAndSelf()
                return START_NOT_STICKY
            }
            else -> {
                if (exo == null) {
                    stopAllAndSelf()
                    return START_NOT_STICKY
                }
                startForeground(NOTIF_ID, buildNotification())
                syncMediaSession()
            }
        }
        // Task-scoped: never restart orphaned playback in background after process kill.
        return START_NOT_STICKY
    }

    /** Crucial: stop video & audio the instant Watchkitty is swiped away from Overview/App Switcher. */
    override fun onTaskRemoved(rootIntent: Intent?) {
        stopAllAndSelf()
        super.onTaskRemoved(rootIntent)
    }

    override fun onDestroy() {
        mediaSession?.isActive = false
        mediaSession?.release()
        mediaSession = null
        super.onDestroy()
    }

    private fun ensureChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
            val ch = NotificationChannel(
                CHANNEL_ID,
                "Watchkitty Playback",
                NotificationManager.IMPORTANCE_LOW
            ).apply {
                description = "Active media playback controls while Watchkitty is open or in Recents"
                setShowBadge(false)
            }
            nm.createNotificationChannel(ch)
        }
    }

    private fun syncSessionAndNotification() {
        syncMediaSession()
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        if (PlayerHolder.player != null && PlayerHolder.currentVideoJson != null) {
            nm.notify(NOTIF_ID, buildNotification())
        }
    }

    private fun syncMediaSession() {
        val session = mediaSession ?: return
        val exo = PlayerHolder.player ?: return
        val cur = PlayerHolder.currentVideoJson ?: return

        val thumbUrl = cur.optString("thumbnail_url", "")
        if (thumbUrl.isNotEmpty() && thumbUrl != PlayerHolder.lastThumbUrl) {
            PlayerHolder.lastThumbUrl = thumbUrl
            WatchkittyCore.executor.execute {
                val bmp = WatchkittyCore.fetchBitmap(thumbUrl)
                if (bmp != null) {
                    mainHandler.post {
                        PlayerHolder.currentThumbnail = bmp
                        if (mediaSession != null && PlayerHolder.player != null) {
                            syncSessionAndNotification()
                        }
                    }
                }
            }
        }

        val durMs = exo.duration.takeIf { it > 0L } ?: (cur.optLong("duration_seconds", 0L) * 1000L)
        val meta = MediaMetadata.Builder()
            .putString(MediaMetadata.METADATA_KEY_TITLE, cur.optString("title", "Watchkitty"))
            .putString(MediaMetadata.METADATA_KEY_ARTIST, cur.optString("channel_name", "Watchkitty"))
            .putString(
                MediaMetadata.METADATA_KEY_ALBUM,
                if (PlayerHolder.audioOnlyMode) "Audio-only" else "Watchkitty"
            )
            .putLong(MediaMetadata.METADATA_KEY_DURATION, durMs)
        PlayerHolder.currentThumbnail?.let {
            meta.putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, it)
            meta.putBitmap(MediaMetadata.METADATA_KEY_DISPLAY_ICON, it)
        }
        session.setMetadata(meta.build())

        val stateCode = when {
            exo.playbackState == Player.STATE_BUFFERING -> PlaybackState.STATE_BUFFERING
            exo.playWhenReady && exo.playbackState != Player.STATE_ENDED -> PlaybackState.STATE_PLAYING
            else -> PlaybackState.STATE_PAUSED
        }
        val actions = PlaybackState.ACTION_PLAY or
            PlaybackState.ACTION_PAUSE or
            PlaybackState.ACTION_PLAY_PAUSE or
            PlaybackState.ACTION_SKIP_TO_PREVIOUS or
            PlaybackState.ACTION_SKIP_TO_NEXT or
            PlaybackState.ACTION_REWIND or
            PlaybackState.ACTION_FAST_FORWARD or
            PlaybackState.ACTION_SEEK_TO or
            PlaybackState.ACTION_STOP

        session.setPlaybackState(
            PlaybackState.Builder()
                .setActions(actions)
                .setState(stateCode, exo.currentPosition.coerceAtLeast(0L), exo.playbackParameters.speed)
                .build()
        )
        session.isActive = true
    }

    @Suppress("DEPRECATION")
    private fun buildNotification(): Notification {
        val cur = PlayerHolder.currentVideoJson
        val title = cur?.optString("title", "Watchkitty") ?: "Watchkitty"
        val channel = cur?.optString("channel_name", "").orEmpty()
        val isPlaying = PlayerHolder.player?.playWhenReady == true &&
            PlayerHolder.player?.playbackState != Player.STATE_ENDED
        val modeTxt = if (PlayerHolder.audioOnlyMode) "Audio-only" else "Video miniplayer"
        val subtitle = if (channel.isNotEmpty()) "$channel · $modeTxt" else modeTxt

        val piFlags = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        } else {
            PendingIntent.FLAG_UPDATE_CURRENT
        }

        val openIntent = Intent(this, PlayerActivity::class.java).apply {
            putExtra("video_json", cur?.toString() ?: "{}")
            addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
        }
        val contentPi = PendingIntent.getActivity(this, 0, openIntent, piFlags)
        val prevPi = PendingIntent.getService(this, 1, Intent(this, BackgroundPlaybackService::class.java).setAction(ACTION_PREV), piFlags)
        val togglePi = PendingIntent.getService(this, 2, Intent(this, BackgroundPlaybackService::class.java).setAction(ACTION_TOGGLE), piFlags)
        val nextPi = PendingIntent.getService(this, 3, Intent(this, BackgroundPlaybackService::class.java).setAction(ACTION_NEXT), piFlags)
        val stopPi = PendingIntent.getService(this, 4, Intent(this, BackgroundPlaybackService::class.java).setAction(ACTION_STOP), piFlags)

        val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            Notification.Builder(this, CHANNEL_ID)
        } else {
            Notification.Builder(this)
        }

        val style = Notification.MediaStyle()
            .setShowActionsInCompactView(0, 1, 2)
        mediaSession?.sessionToken?.let { style.setMediaSession(it) }

        builder
            .setSmallIcon(R.drawable.ic_launcher)
            .setContentTitle(title)
            .setContentText(subtitle)
            .setContentIntent(contentPi)
            .setCategory(Notification.CATEGORY_TRANSPORT)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .setOngoing(isPlaying)
            .setStyle(style)
            .addAction(Notification.Action.Builder(android.R.drawable.ic_media_previous, "Prev", prevPi).build())
            .addAction(
                Notification.Action.Builder(
                    if (isPlaying) android.R.drawable.ic_media_pause else android.R.drawable.ic_media_play,
                    if (isPlaying) "Pause" else "Play",
                    togglePi
                ).build()
            )
            .addAction(Notification.Action.Builder(android.R.drawable.ic_media_next, "Next", nextPi).build())
            .addAction(Notification.Action.Builder(android.R.drawable.ic_menu_close_clear_cancel, "Stop", stopPi).build())

        PlayerHolder.currentThumbnail?.let { builder.setLargeIcon(it) }
        return builder.build()
    }
}
