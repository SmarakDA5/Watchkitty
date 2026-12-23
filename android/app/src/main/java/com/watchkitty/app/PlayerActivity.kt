package com.watchkitty.app

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.app.AlertDialog
import android.app.PendingIntent
import android.app.PictureInPictureParams
import android.app.RemoteAction
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Typeface
import android.graphics.drawable.Drawable
import android.graphics.drawable.Icon
import android.graphics.drawable.StateListDrawable
import android.media.AudioManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.text.TextUtils
import android.util.Rational
import android.view.GestureDetector
import android.view.Gravity
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.WindowManager
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.common.PlaybackParameters
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.hls.HlsMediaSource
import androidx.media3.exoplayer.source.MergingMediaSource
import androidx.media3.exoplayer.source.ProgressiveMediaSource
import androidx.media3.exoplayer.source.SingleSampleMediaSource
import androidx.media3.ui.PlayerView
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import kotlin.math.abs

/**
 * Watchkitty Android / Android TV Player (API 21–36):
 * - Portrait (16:9 + details, timestamps/jump, advanced loops, queue/related switcher) & Landscape fullscreen
 * - Zero status-bar overlap via safe WindowInsets padding
 * - Exact matched InnerTube client User-Agent & Referer + multi-attempt HTTP 403 rotation recovery
 * - Persistent Audio-only & Quality settings across autoplay, queue switches, and loops
 * - In-app floating miniplayer on Back + OS Picture-in-Picture (API 26+) on Home/App Switcher
 *   with an Audio-only action button that cancels the miniplayer and keeps audio playing tied to the task
 * - Task-scoped MediaSession + MediaStyle Control Center widget (NO indefinite background play)
 */
@OptIn(UnstableApi::class)
class PlayerActivity : Activity() {
    private val uiHandler = Handler(Looper.getMainLooper())
    private var player: ExoPlayer? = null
    private var playerListener: Player.Listener? = null
    private var isTv = false
    private var isInPip = false
    private var switchingToAudioFromPip = false
    private var closingExplicitly = false

    private lateinit var rootLayout: LinearLayout
    private lateinit var statusSpacer: View
    private lateinit var videoFrame: FrameLayout
    private lateinit var topOverlayBar: LinearLayout
    private lateinit var detailsScroll: ScrollView
    private lateinit var detailsContainer: LinearLayout
    private lateinit var playerView: PlayerView
    private lateinit var audioOnlyCard: LinearLayout
    private lateinit var audioCardTitle: TextView
    private lateinit var audioCardSub: TextView
    private lateinit var audioCardInfo: TextView
    private lateinit var titleOverlay: TextView
    private lateinit var statusOverlay: TextView
    private lateinit var gestureHud: TextView
    private lateinit var sponsorBar: SponsorSegmentBarView
    private lateinit var skipBtn: TextView
    private lateinit var fsOverlayBtn: TextView
    private lateinit var queueOverlayBtn: TextView

    private lateinit var videoSummary: JSONObject
    private var videoDetails: JSONObject? = null
    private var currentStreams: JSONObject? = null
    private var videoId: String = ""
    private var selectedCaptionUrl: String? = null
    private var selectedCaptionLang: String? = null
    private var descExpanded = false
    private var isSubscribed = false
    private var showQueueInSheet = false

    private var prefs: JSONObject = JSONObject()
    private var sbPrefs: JSONObject = JSONObject()
    private var segments: MutableList<SkipSeg> = mutableListOf()
    private val skippedUuids = mutableSetOf<String>()
    private var relatedVideos: List<JSONObject> = emptyList()
    private var timestampsList: List<Pair<String, Double>> = emptyList()

    private var currentSpeed = 1.0f
    private var preBurstSpeed: Float? = null
    private var preMuteVolume = 1.0f
    private var refreshAttempts = 0
    private var lastSavedPos = 0.0
    private var isSaved = false

    // Gesture state
    private lateinit var gestureDetector: GestureDetector
    private var touchSlop = 16
    private var downX = 0f
    private var downY = 0f
    private var lastDragX = 0f
    private var lastDragY = 0f
    private var dragMode = DragMode.NONE
    private var dragSeekTargetMs = 0L
    private var brightnessFrac = 0.6f
    private var isLongPressBurst = false

    private enum class DragMode { NONE, HORIZONTAL, VERTICAL_LEFT, VERTICAL_RIGHT }
    private data class SkipSeg(val uuid: String, val start: Double, val end: Double, val category: String)

    private val ACTION_PIP_TOGGLE = "com.watchkitty.app.pip.TOGGLE"
    private val ACTION_PIP_NEXT = "com.watchkitty.app.pip.NEXT"
    private val ACTION_PIP_AUDIO = "com.watchkitty.app.pip.AUDIO"

    private val pipReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            when (intent?.action) {
                ACTION_PIP_TOGGLE -> {
                    player?.let { it.playWhenReady = !it.playWhenReady }
                    updatePipParams()
                    startBgServiceSafely()
                }
                ACTION_PIP_NEXT -> playNextAuto()
                ACTION_PIP_AUDIO -> switchToAudioOnlyAndExitPip()
            }
        }
    }

    private val hideHudRunnable = Runnable { gestureHud.visibility = View.GONE }

    private val tickRunnable = object : Runnable {
        override fun run() {
            evaluateTick()
            uiHandler.postDelayed(this, 250L)
        }
    }

    @SuppressLint("UnspecifiedRegisterReceiverFlag")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        isTv = WatchkittyCore.isTelevision(this)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        touchSlop = ViewConfiguration.get(this).scaledTouchSlop

        val raw = intent.getStringExtra("video_json") ?: "{}"
        videoSummary = JSONObject(raw)
        videoId = videoSummary.optString("id", "")

        val curAttr = window.attributes.screenBrightness
        brightnessFrac = if (curAttr in 0f..1f) curAttr else 0.6f

        val filter = IntentFilter().apply {
            addAction(ACTION_PIP_TOGGLE)
            addAction(ACTION_PIP_NEXT)
            addAction(ACTION_PIP_AUDIO)
        }
        if (Build.VERSION.SDK_INT >= 33) {
            registerReceiver(pipReceiver, filter, Context.RECEIVER_NOT_EXPORTED)
        } else {
            registerReceiver(pipReceiver, filter)
        }

        setContentView(buildUi())
        applyOrientationLayout()
        setupGestures()

        if (videoId.isEmpty()) {
            setStatus("Invalid video ID")
            return
        }

        if (Build.VERSION.SDK_INT >= 33 &&
            checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 101)
        }

        val resumingSame = PlayerHolder.player != null &&
            PlayerHolder.currentVideoJson?.optString("id") == videoId
        showQueueInSheet = PlayerHolder.queue.isNotEmpty()

        val exo = PlayerHolder.getOrCreate(this)
        player = exo
        playerView.player = exo
        currentSpeed = exo.playbackParameters.speed

        // Wire remote/MediaSession callbacks to this active player
        PlayerHolder.onRemoteSwitchVideo = { next -> uiHandler.post { switchToVideo(next) } }
        PlayerHolder.onRemoteSwitchAudioOnly = { uiHandler.post { switchToAudioOnlyAndExitPip() } }
        PlayerHolder.onRemoteStateChanged = { uiHandler.post { updatePipParams() } }

        val listener = object : Player.Listener {
            override fun onPlayerError(error: PlaybackException) {
                val msg = error.message ?: error.errorCodeName
                val isHttpAuth = msg.contains("403") || msg.contains("410") || msg.contains("Response code") || msg.contains("Source error")
                if (refreshAttempts < 2 && isHttpAuth) {
                    refreshAttempts += 1
                    setStatus("Stream rejected ($refreshAttempts/2) — switching InnerTube client…")
                    loadStreams(forceRefresh = true, resumeSec = exo.currentPosition / 1000.0)
                } else {
                    setStatus("Playback error: $msg")
                }
            }

            override fun onPlaybackStateChanged(state: Int) {
                when (state) {
                    Player.STATE_BUFFERING -> setStatus("Buffering…")
                    Player.STATE_READY -> {
                        setStatus("")
                        sponsorBar.durationSec = (exo.duration.coerceAtLeast(0L)) / 1000.0
                        sponsorBar.invalidate()
                        updatePipParams()
                    }
                    Player.STATE_ENDED -> {
                        saveProgressNow()
                        handlePlaybackEnded()
                    }
                    else -> {}
                }
                if (state != Player.STATE_IDLE) {
                    startBgServiceSafely()
                }
            }

            override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) {
                updatePipParams()
                startBgServiceSafely()
            }
        }
        playerListener = listener
        exo.addListener(listener)

        loadVideoData(resumingSame)
        uiHandler.postDelayed(tickRunnable, 400L)
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        applyOrientationLayout()
    }

    override fun onPictureInPictureModeChanged(isInPictureInPictureMode: Boolean, newConfig: Configuration) {
        super.onPictureInPictureModeChanged(isInPictureInPictureMode, newConfig)
        isInPip = isInPictureInPictureMode
        if (isInPip) {
            statusSpacer.visibility = View.GONE
            topOverlayBar.visibility = View.GONE
            detailsScroll.visibility = View.GONE
            skipBtn.visibility = View.GONE
            sponsorBar.visibility = View.GONE
            playerView.useController = false
            videoFrame.layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        } else {
            topOverlayBar.visibility = View.VISIBLE
            sponsorBar.visibility = View.VISIBLE
            playerView.useController = true
            applyOrientationLayout()
        }
        rootLayout.requestLayout()
    }

    override fun onUserLeaveHint() {
        super.onUserLeaveHint()
        if (isTv || switchingToAudioFromPip || closingExplicitly) return
        val exo = player ?: return
        // Auto-enter OS floating PiP miniplayer when leaving app while watching VIDEO (not audio-only!)
        if (!PlayerHolder.audioOnlyMode && exo.playWhenReady && Build.VERSION.SDK_INT >= 26) {
            enterWatchkittyPip()
        }
    }

    @Deprecated("Deprecated in Java")
    override fun onBackPressed() {
        if (isTv || closingExplicitly) {
            super.onBackPressed()
            return
        }
        val exo = player
        if (exo != null && !PlayerHolder.audioOnlyMode && exo.playWhenReady) {
            // Auto-switch to the in-app draggable floating miniplayer!
            PlayerHolder.floatingMiniActive = true
            startBgServiceSafely()
            finish()
            return
        }
        super.onBackPressed()
    }

    override fun onResume() {
        super.onResume()
        val p = pal()
        rootLayout.setBackgroundColor(p.bg)
        detailsScroll.setBackgroundColor(p.bg)
        PlayerHolder.floatingMiniActive = false
        if (player != null && playerView.player !== player) {
            playerView.player = player
        }
        renderDetailsSheet()
        applyOrientationLayout()
    }

    private fun enterWatchkittyPip() {
        if (Build.VERSION.SDK_INT < 26 || isTv || PlayerHolder.audioOnlyMode) return
        try {
            enterPictureInPictureMode(buildPipParams())
        } catch (_: Exception) {}
    }

    private fun buildPipParams(): PictureInPictureParams {
        val builder = PictureInPictureParams.Builder()
            .setAspectRatio(Rational(16, 9))
        val exo = player
        val isPlaying = exo?.playWhenReady == true
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        val actions = ArrayList<RemoteAction>()

        // Audio-only RemoteAction: cancels PiP window and switches strictly to audio!
        val audioPi = PendingIntent.getBroadcast(this, 31, Intent(ACTION_PIP_AUDIO).setPackage(packageName), flags)
        actions.add(RemoteAction(Icon.createWithResource(this, android.R.drawable.ic_lock_silent_mode_off), "Audio", "Audio only", audioPi))

        val togglePi = PendingIntent.getBroadcast(this, 32, Intent(ACTION_PIP_TOGGLE).setPackage(packageName), flags)
        val toggleIcon = if (isPlaying) android.R.drawable.ic_media_pause else android.R.drawable.ic_media_play
        actions.add(RemoteAction(Icon.createWithResource(this, toggleIcon), if (isPlaying) "Pause" else "Play", "Play or pause", togglePi))

        val nextPi = PendingIntent.getBroadcast(this, 33, Intent(ACTION_PIP_NEXT).setPackage(packageName), flags)
        actions.add(RemoteAction(Icon.createWithResource(this, android.R.drawable.ic_media_next), "Next", "Next video", nextPi))

        builder.setActions(actions)
        if (Build.VERSION.SDK_INT >= 31) {
            builder.setAutoEnterEnabled(!PlayerHolder.audioOnlyMode && isPlaying && !isTv)
        }
        return builder.build()
    }

    private fun updatePipParams() {
        if (Build.VERSION.SDK_INT >= 26 && !isTv) {
            try { setPictureInPictureParams(buildPipParams()) } catch (_: Exception) {}
        }
    }

    private fun switchToAudioOnlyAndExitPip() {
        val exo = player ?: return
        val resumeSec = exo.currentPosition / 1000.0
        PlayerHolder.audioOnlyMode = true
        PlayerHolder.floatingMiniActive = false
        switchingToAudioFromPip = true
        updateAudioOnlyUi()
        renderDetailsSheet()
        loadStreams(forceRefresh = false, resumeSec = resumeSec)
        startBgServiceSafely()
        if (isInPip) {
            // Cancel/dismiss PiP cleanly while keeping audio playing tied to the Watchkitty task.
            moveTaskToBack(true)
        }
        uiHandler.postDelayed({ switchingToAudioFromPip = false }, 800L)
        showHud("Audio-only ON (miniplayer closed)")
    }

    private fun dp(v: Int): Int = (v * resources.displayMetrics.density).toInt()
    private fun pal(): WatchkittyCore.RetroPalette = WatchkittyCore.palette()

    private fun setStatus(msg: String) {
        if (msg.isBlank()) {
            statusOverlay.text = ""
            statusOverlay.visibility = View.GONE
        } else {
            statusOverlay.text = msg
            statusOverlay.visibility = View.VISIBLE
        }
    }

    private fun isLandscapeNow(): Boolean =
        resources.configuration.orientation == Configuration.ORIENTATION_LANDSCAPE || isTv

    private fun applyOrientationLayout() {
        if (isInPip) return
        val land = isLandscapeNow()
        if (land) {
            statusSpacer.visibility = View.GONE
            videoFrame.layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f)
            detailsScroll.visibility = View.GONE
            fsOverlayBtn.text = "Exit FS"
            queueOverlayBtn.visibility = View.VISIBLE
            setSystemBarsHidden(true)
            WatchkittyCore.applySystemBarInsets(this, rootLayout, null, null, forceDarkBars = true)
        } else {
            statusSpacer.visibility = View.VISIBLE
            val dm = resources.displayMetrics
            val videoH = (dm.widthPixels * 9 / 16).coerceAtLeast(dp(200)).coerceAtMost((dm.heightPixels * 0.42f).toInt())
            videoFrame.layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, videoH)
            detailsScroll.visibility = View.VISIBLE
            fsOverlayBtn.text = "Full"
            queueOverlayBtn.visibility = View.GONE
            setSystemBarsHidden(false)
            // Keep videoFrame at FULL unobstructed 16:9 by putting the status bar inset in statusSpacer!
            WatchkittyCore.applySystemBarInsets(this, rootLayout, statusSpacer, detailsScroll, forceDarkBars = true)
        }
        rootLayout.requestLayout()
    }

    private fun setSystemBarsHidden(hidden: Boolean) {
        try {
            if (Build.VERSION.SDK_INT >= 30) {
                val ctrl = window.insetsController
                if (hidden) ctrl?.hide(WindowInsets.Type.statusBars() or WindowInsets.Type.navigationBars())
                else ctrl?.show(WindowInsets.Type.statusBars() or WindowInsets.Type.navigationBars())
            } else {
                @Suppress("DEPRECATION")
                window.decorView.systemUiVisibility = if (hidden) {
                    (View.SYSTEM_UI_FLAG_FULLSCREEN or
                        View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or
                        View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY)
                } else View.SYSTEM_UI_FLAG_VISIBLE
            }
        } catch (_: Exception) {}
    }

    private fun toggleOrientationFullscreen() {
        if (isTv) return
        requestedOrientation = if (isLandscapeNow()) {
            ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
        } else {
            ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        }
        uiHandler.postDelayed({
            if (!isFinishing) requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_FULL_USER
        }, 3500L)
    }

    private fun buildUi(): View {
        val p = pal()
        rootLayout = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(p.bg)
        }

        statusSpacer = View(this).apply {
            tag = "status_spacer"
            setBackgroundColor(Color.BLACK)
        }
        rootLayout.addView(statusSpacer, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0))

        videoFrame = FrameLayout(this).apply { setBackgroundColor(Color.BLACK) }
        playerView = PlayerView(this).apply {
            useController = true
            setShowBuffering(PlayerView.SHOW_BUFFERING_NEVER)
            setShutterBackgroundColor(Color.BLACK)
        }
        videoFrame.addView(playerView, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))

        audioOnlyCard = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER
            setBackgroundColor(Color.parseColor("#131210"))
            setPadding(dp(24), dp(24), dp(24), dp(24))
            visibility = View.GONE
        }
        audioOnlyCard.addView(TextView(this).apply {
            text = "AUDIO-ONLY DATA SAVER"
            textSize = 11f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.parseColor("#7CBBB3"))
            gravity = Gravity.CENTER
        })
        audioCardTitle = TextView(this).apply {
            text = videoSummary.optString("title", "")
            textSize = 16f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.parseColor("#F0E8DA"))
            gravity = Gravity.CENTER
            maxLines = 2
            setPadding(0, dp(8), 0, dp(4))
        }
        audioCardSub = TextView(this).apply {
            text = videoSummary.optString("channel_name", "")
            textSize = 13f
            setTextColor(Color.parseColor("#B8AC99"))
            gravity = Gravity.CENTER
        }
        audioCardInfo = TextView(this).apply {
            text = "Only audio is fetched. Zero video data downloaded."
            textSize = 11f
            setTextColor(Color.parseColor("#8D867C"))
            gravity = Gravity.CENTER
            setPadding(0, dp(8), 0, 0)
        }
        audioOnlyCard.addView(audioCardTitle)
        audioOnlyCard.addView(audioCardSub)
        audioOnlyCard.addView(audioCardInfo)
        videoFrame.addView(audioOnlyCard, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))

        topOverlayBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setBackgroundColor(Color.parseColor("#77000000"))
            setPadding(dp(8), dp(6), dp(8), dp(6))
        }
        titleOverlay = TextView(this).apply {
            text = videoSummary.optString("title", "Loading…")
            textSize = 12.5f
            setTextColor(Color.parseColor("#F0E8DA"))
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
            setPadding(dp(8), 0, dp(8), 0)
        }
        queueOverlayBtn = overlayBtn("Queue") { showQueueDialog() }
        val miniBtn = overlayBtn("Mini") {
            if (!isTv && !PlayerHolder.audioOnlyMode) {
                PlayerHolder.floatingMiniActive = true
                startBgServiceSafely()
                finish()
            } else {
                showHud("Miniplayer is for video mode")
            }
        }
        val ccBtn = overlayBtn("CC") { showCaptionsDialog() }
        val qBtn = overlayBtn("Q") { showQualityDialog() }
        fsOverlayBtn = overlayBtn("Full") { toggleOrientationFullscreen() }

        topOverlayBar.addView(overlayBtn("Back") { onBackPressed() })
        topOverlayBar.addView(titleOverlay, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        topOverlayBar.addView(queueOverlayBtn)
        topOverlayBar.addView(spaceW(dp(4)))
        if (!isTv) {
            topOverlayBar.addView(miniBtn)
            topOverlayBar.addView(spaceW(dp(4)))
        }
        topOverlayBar.addView(ccBtn)
        topOverlayBar.addView(spaceW(dp(4)))
        topOverlayBar.addView(qBtn)
        if (!isTv) {
            topOverlayBar.addView(spaceW(dp(4)))
            topOverlayBar.addView(fsOverlayBtn)
        }
        videoFrame.addView(topOverlayBar, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.TOP))

        statusOverlay = TextView(this).apply {
            text = "Resolving streams…"
            textSize = 12f
            setTextColor(Color.parseColor("#F0E8DA"))
            background = WatchkittyCore.roundedCardDrawable(Color.parseColor("#CC1A1815"), Color.parseColor("#AB503E"), dp(12).toFloat(), dp(1).coerceAtLeast(1))
            setPadding(dp(12), dp(6), dp(12), dp(6))
            visibility = View.VISIBLE
        }
        videoFrame.addView(statusOverlay, FrameLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.TOP or Gravity.CENTER_HORIZONTAL).apply {
            topMargin = dp(48)
        })

        gestureHud = TextView(this).apply {
            textSize = 14f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.WHITE)
            background = WatchkittyCore.roundedCardDrawable(Color.parseColor("#CC131210"), Color.parseColor("#7CBBB3"), dp(10).toFloat(), dp(1).coerceAtLeast(1))
            setPadding(dp(14), dp(8), dp(14), dp(8))
            visibility = View.GONE
        }
        videoFrame.addView(gestureHud, FrameLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.CENTER).apply {
            bottomMargin = dp(32)
        })

        skipBtn = TextView(this).apply {
            text = "Skip segment"
            textSize = 12f
            setTypeface(null, Typeface.BOLD)
            visibility = View.GONE
            setTextColor(Color.parseColor("#131210"))
            background = WatchkittyCore.roundedCardDrawable(Color.parseColor("#7CBBB3"), 0, dp(16).toFloat(), 0)
            setPadding(dp(14), dp(7), dp(14), dp(7))
            isFocusable = true
            isClickable = true
            setOnClickListener { manualSkipCurrent() }
        }
        videoFrame.addView(skipBtn, FrameLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM or Gravity.END).apply {
            bottomMargin = dp(52)
            rightMargin = dp(12)
        })

        sponsorBar = SponsorSegmentBarView(this)
        videoFrame.addView(sponsorBar, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(5), Gravity.BOTTOM).apply { bottomMargin = dp(1) })
        rootLayout.addView(videoFrame)

        detailsScroll = ScrollView(this).apply {
            isFillViewport = true
            setBackgroundColor(p.bg)
        }
        detailsContainer = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(12), dp(10), dp(12), dp(24))
        }
        detailsScroll.addView(detailsContainer)
        rootLayout.addView(detailsScroll, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f))
        return rootLayout
    }

    private fun overlayBtn(label: String, onClick: () -> Unit): TextView = TextView(this).apply {
        text = label
        textSize = 11f
        setTextColor(Color.parseColor("#F0E8DA"))
        background = WatchkittyCore.roundedCardDrawable(Color.parseColor("#AA1A1815"), Color.parseColor("#88AB503E"), dp(12).toFloat(), dp(1).coerceAtLeast(1))
        setPadding(dp(8), dp(4), dp(8), dp(4))
        isFocusable = true
        isClickable = true
        setOnClickListener { onClick() }
    }

    private fun chipBtn(label: String, active: Boolean = false, onClick: () -> Unit): TextView = TextView(this).apply {
        val p = pal()
        text = label
        textSize = 11.5f
        setTypeface(null, if (active) Typeface.BOLD else Typeface.NORMAL)
        setTextColor(if (active) p.frameText else p.textPrimary)
        val normal = WatchkittyCore.roundedCardDrawable(if (active) p.frame else p.surface, if (active) p.frame else p.border, dp(16).toFloat(), dp(1).coerceAtLeast(1))
        val focused = WatchkittyCore.roundedCardDrawable(if (active) p.frame else p.elevated, p.accent, dp(16).toFloat(), dp(2).coerceAtLeast(2))
        background = StateListDrawable().apply {
            addState(intArrayOf(android.R.attr.state_focused), focused)
            addState(intArrayOf(android.R.attr.state_pressed), focused)
            addState(intArrayOf(), normal)
        }
        setPadding(dp(10), dp(6), dp(10), dp(6))
        isFocusable = true
        isClickable = true
        setOnClickListener { onClick() }
    }

    private fun cardDrawable(): Drawable {
        val p = pal()
        val normal = WatchkittyCore.roundedCardDrawable(p.surface, p.border, dp(12).toFloat(), dp(1).coerceAtLeast(1))
        val focused = WatchkittyCore.roundedCardDrawable(p.elevated, p.accent, dp(12).toFloat(), dp(2).coerceAtLeast(2))
        return StateListDrawable().apply {
            addState(intArrayOf(android.R.attr.state_focused), focused)
            addState(intArrayOf(android.R.attr.state_pressed), focused)
            addState(intArrayOf(), normal)
        }
    }

    private fun spaceW(px: Int): View = View(this).apply { layoutParams = LinearLayout.LayoutParams(px, 1) }
    private fun spaceH(px: Int): View = View(this).apply { layoutParams = LinearLayout.LayoutParams(1, px) }

    private fun showHud(msg: String) {
        gestureHud.text = msg
        gestureHud.visibility = View.VISIBLE
        uiHandler.removeCallbacks(hideHudRunnable)
        uiHandler.postDelayed(hideHudRunnable, 900L)
    }

    private fun loadVideoData(resumingSame: Boolean) {
        val targetId = videoId
        WatchkittyCore.executor.execute {
            WatchkittyCore.ensureInit(this)
            prefs = WatchkittyCore.loadPreferences().getOrNull() ?: JSONObject()
            sbPrefs = WatchkittyCore.loadSponsorBlockPrefs().getOrNull() ?: JSONObject()
            PlayerHolder.backgroundPlayEnabled = prefs.optBoolean("background_play", true)
            PlayerHolder.autoplayEnabled = prefs.optBoolean("autoplay_next", true)

            // Only initialize audio-only from prefs at the start of a brand-new session!
            // During autoplay / queue transitions / loops, preserve the user's active session mode & quality!
            if (!PlayerHolder.sessionActive) {
                PlayerHolder.sessionActive = true
                PlayerHolder.audioOnlyMode = prefs.optBoolean("audio_only_mode", false)
            }

            var savedFound = false
            val savedList = WatchkittyCore.listSavedVideos().getOrNull() ?: JSONArray()
            for (i in 0 until savedList.length()) {
                if (savedList.getJSONObject(i).optString("video_id") == targetId) {
                    savedFound = true
                    break
                }
            }
            WatchkittyCore.recordWatch(videoSummary, 0.0)
            val resumeSec = if (!resumingSame && prefs.optBoolean("resume_playback", true)) {
                WatchkittyCore.getProgress(targetId).getOrNull()?.optDouble("position_seconds", 0.0) ?: 0.0
            } else 0.0

            val segArr = if (prefs.optBoolean("sponsorblock_enabled", true)) {
                WatchkittyCore.fetchSponsorSegments(targetId).getOrNull() ?: JSONArray()
            } else JSONArray()
            val parsedSegs = mutableListOf<SkipSeg>()
            for (i in 0 until segArr.length()) {
                val o = segArr.getJSONObject(i)
                parsedSegs.add(SkipSeg(o.optString("uuid"), o.optDouble("start", 0.0), o.optDouble("end", 0.0), o.optString("category", "Sponsor")))
            }

            val detailsObj = WatchkittyCore.getVideoDetails(targetId).getOrNull()
            val relArr = detailsObj?.optJSONArray("related_videos")
            val relList = mutableListOf<JSONObject>()
            if (relArr != null) {
                for (i in 0 until relArr.length()) relList.add(relArr.getJSONObject(i))
            }
            val desc = detailsObj?.optString("description", "").orEmpty()
            val durS = detailsObj?.optLong("duration_seconds", 0L)?.toDouble() ?: videoSummary.optDouble("duration_seconds", 0.0)
            val stamps = if (desc.isNotEmpty()) WatchkittyCore.extractTimestamps(desc, durS) else emptyList()

            val cid = detailsObj?.optString("channel_id", "").takeUnless { it == "null" }
                ?: videoSummary.optString("channel_id", "").takeUnless { it == "null" }.orEmpty()
            var subbed = false
            if (cid.isNotEmpty()) {
                val subs = WatchkittyCore.listSubscriptions().getOrNull() ?: JSONArray()
                for (i in 0 until subs.length()) {
                    if (subs.getJSONObject(i).optString("channel_id") == cid) {
                        subbed = true
                        break
                    }
                }
            }

            uiHandler.post {
                if (videoId != targetId) return@post
                isSaved = savedFound
                isSubscribed = subbed
                videoDetails = detailsObj
                relatedVideos = relList
                timestampsList = stamps
                segments = parsedSegs
                sponsorBar.segments = parsedSegs
                sponsorBar.invalidate()
                updateAudioOnlyUi()
                PlayerHolder.currentVideoJson = videoSummary
                renderDetailsSheet()
                if (resumingSame) {
                    setStatus("")
                    startBgServiceSafely()
                } else {
                    loadStreams(forceRefresh = false, resumeSec = resumeSec)
                }
            }
        }
    }

    private fun handlePlaybackEnded() {
        val exo = player ?: return
        if (PlayerHolder.sleepAtEndOfVideo) {
            PlayerHolder.sleepAtEndOfVideo = false
            exo.playWhenReady = false
            showHud("Sleep timer ended playback")
            renderDetailsSheet()
            return
        }
        when (PlayerHolder.loopMode) {
            PlayerHolder.LoopMode.ONCE -> {
                if (PlayerHolder.loopOncePending) {
                    PlayerHolder.loopOncePending = false
                    PlayerHolder.loopMode = PlayerHolder.LoopMode.OFF
                    exo.seekTo(0L)
                    exo.playWhenReady = true
                    showHud("Replaying once")
                    renderDetailsSheet()
                    return
                }
            }
            PlayerHolder.LoopMode.ONE -> {
                exo.seekTo(0L)
                exo.playWhenReady = true
                showHud("Looping video")
                return
            }
            PlayerHolder.LoopMode.QUEUE -> {
                val next = PlayerHolder.nextInQueue(wrap = true) ?: relatedVideos.firstOrNull()
                if (next != null) {
                    switchToVideo(next)
                    return
                }
            }
            PlayerHolder.LoopMode.OFF -> {}
        }
        if (PlayerHolder.autoplayEnabled) {
            playNextAuto()
        }
    }

    private fun renderDetailsSheet() {
        val p = pal()
        detailsContainer.removeAllViews()

        // Row 1: Primary controls
        val actScroll = HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
            setPadding(0, 0, 0, dp(8))
        }
        val actRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        val liked = WatchkittyCore.likedIds.contains(videoId)
        val qLabel = PlayerHolder.sessionQualityOverride ?: prefs.optString("default_quality", "720p")
        val chips: List<Triple<String, Boolean, () -> Unit>> = listOf(
            Triple("Prev", false) { playPrev() },
            Triple("Next", false) { playNextAuto() },
            Triple(PlayerHolder.loopMode.label, PlayerHolder.loopMode != PlayerHolder.LoopMode.OFF) {
                PlayerHolder.setLoop(PlayerHolder.loopMode.next())
                renderDetailsSheet()
                showHud(PlayerHolder.loopMode.label)
            },
            Triple("Controls", PlayerHolder.abLoopStartSec != null || PlayerHolder.sleepTimerDeadlineMs != null || PlayerHolder.sleepAtEndOfVideo) {
                showAdvancedControlsDialog()
            },
            Triple("Jump", false) { showTimestampJumpDialog() },
            Triple(if (PlayerHolder.audioOnlyMode) "Audio ON" else "Audio only", PlayerHolder.audioOnlyMode) { toggleAudioOnlyMode() },
            Triple(if (PlayerHolder.autoplayEnabled) "Autoplay: ON" else "Autoplay: OFF", PlayerHolder.autoplayEnabled) { toggleAutoplay() },
            Triple("${currentSpeed}x", abs(currentSpeed - 1.0f) > 0.05f) { cycleSpeed() },
            Triple(qLabel, PlayerHolder.sessionQualityOverride != null) { showQualityDialog() },
            Triple(if (selectedCaptionLang != null) "CC: $selectedCaptionLang" else "CC", selectedCaptionUrl != null) { showCaptionsDialog() },
            Triple("Download", false) { showDownloadDialog() },
            Triple(if (liked) "Liked" else "Like", liked) { toggleLike() },
            Triple("Share", false) { shareVideo() },
            Triple("+Q", false) {
                Toast.makeText(this, "Queued (${PlayerHolder.addToQueue(videoSummary)})", Toast.LENGTH_SHORT).show()
                renderDetailsSheet()
            },
            Triple(if (isSaved) "Saved" else "Save", isSaved) { toggleSave() },
            Triple("Stop", false) {
                closingExplicitly = true
                BackgroundPlaybackService.stop(this)
                PlayerHolder.release()
                finish()
            }
        )
        for ((label, active, fn) in chips) {
            actRow.addView(chipBtn(label, active, fn))
            actRow.addView(spaceW(dp(6)))
        }
        actScroll.addView(actRow)
        detailsContainer.addView(actScroll)

        // Status chips for active A–B loop or sleep timer
        val statusBadges = mutableListOf<String>()
        if (PlayerHolder.abLoopStartSec != null) {
            val aStr = WatchkittyCore.formatDuration(PlayerHolder.abLoopStartSec!!.toLong()).ifEmpty { "0:00" }
            val bStr = PlayerHolder.abLoopEndSec?.let { WatchkittyCore.formatDuration(it.toLong()) } ?: "…"
            statusBadges.add("A–B Loop: $aStr → $bStr")
        }
        if (PlayerHolder.sleepAtEndOfVideo) {
            statusBadges.add("Sleep: End of video")
        } else PlayerHolder.sleepTimerDeadlineMs?.let { dl ->
            val remMin = ((dl - System.currentTimeMillis()) / 60_000L).coerceAtLeast(1L)
            statusBadges.add("Sleep: ~${remMin}m")
        }
        if (statusBadges.isNotEmpty()) {
            detailsContainer.addView(TextView(this).apply {
                text = statusBadges.joinToString("  ·  ")
                textSize = 11.5f
                setTypeface(null, Typeface.BOLD)
                setTextColor(if (WatchkittyCore.isLightTheme) p.frame else p.accent)
                setPadding(0, 0, 0, dp(8))
            })
        }

        // Title + meta + channel + expandable description
        val titleCard = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = cardDrawable()
            setPadding(dp(12), dp(10), dp(12), dp(10))
        }
        titleCard.addView(TextView(this).apply {
            text = videoDetails?.optString("title").takeUnless { it.isNullOrEmpty() } ?: videoSummary.optString("title", "Video")
            textSize = 15.5f
            setTypeface(null, Typeface.BOLD)
            setTextColor(p.textPrimary)
        })
        val rawPub = videoDetails?.optString("published_text").takeUnless { it.isNullOrEmpty() || it == "null" }
            ?: videoSummary.optString("published_text").takeUnless { it.isEmpty() || it == "null" }
        val cleanPub = rawPub?.substringBefore('T')
        val metaParts = listOfNotNull(
            videoDetails?.optString("view_count_text").takeUnless { it.isNullOrEmpty() || it == "null" }
                ?: videoSummary.optString("view_count_text").takeUnless { it.isEmpty() || it == "null" },
            cleanPub
        )
        if (metaParts.isNotEmpty()) {
            titleCard.addView(spaceH(dp(4)))
            titleCard.addView(TextView(this).apply {
                text = metaParts.joinToString(" · ")
                textSize = 12f
                setTextColor(p.textSecondary)
            })
        }

        val chId = videoDetails?.optString("channel_id").takeUnless { it.isNullOrEmpty() || it == "null" }
            ?: videoSummary.optString("channel_id").takeUnless { it.isEmpty() || it == "null" }.orEmpty()
        val chName = videoDetails?.optString("channel_name").takeUnless { it.isNullOrEmpty() } ?: videoSummary.optString("channel_name", "")
        val subText = videoDetails?.optString("subscriber_count_text").takeUnless { it.isNullOrEmpty() || it == "null" }.orEmpty()
        if (chName.isNotEmpty()) {
            val chRow = LinearLayout(this).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                setPadding(0, dp(10), 0, 0)
            }
            val chInfo = LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                isFocusable = true
                isClickable = true
                setOnClickListener {
                    if (chId.isNotEmpty()) startActivity(Intent(this@PlayerActivity, ChannelActivity::class.java).putExtra("channel_id", chId))
                }
            }
            chInfo.addView(TextView(this).apply {
                text = chName
                textSize = 13.5f
                setTypeface(null, Typeface.BOLD)
                setTextColor(if (WatchkittyCore.isLightTheme) p.frame else p.accent)
            })
            if (subText.isNotEmpty()) chInfo.addView(TextView(this).apply { text = subText; textSize = 11f; setTextColor(p.textMuted) })
            chRow.addView(chInfo, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
            if (chId.isNotEmpty()) {
                chRow.addView(chipBtn(if (isSubscribed) "Subscribed" else "Subscribe", active = !isSubscribed) {
                    toggleSubscribe(chId, chName, subText)
                })
            }
            titleCard.addView(chRow)
        }

        val desc = videoDetails?.optString("description", "").orEmpty()
        if (desc.isNotBlank()) {
            titleCard.addView(spaceH(dp(8)))
            titleCard.addView(TextView(this).apply {
                text = if (descExpanded) desc else desc.take(220) + if (desc.length > 220) "…  (tap to expand)" else ""
                textSize = 12f
                setTextColor(p.textSecondary)
                isFocusable = true
                setOnClickListener {
                    descExpanded = !descExpanded
                    renderDetailsSheet()
                }
            })
        }
        detailsContainer.addView(titleCard)

        // Timestamps / Chapters section
        if (timestampsList.isNotEmpty()) {
            val tsHeader = LinearLayout(this).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                setPadding(0, dp(12), 0, dp(6))
            }
            tsHeader.addView(sectionLabel("Timestamps (${timestampsList.size})").apply { setPadding(0, 0, 0, 0) },
                LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
            tsHeader.addView(chipBtn("Go to…") { showTimestampJumpDialog() })
            detailsContainer.addView(tsHeader)

            val chapScroll = HorizontalScrollView(this).apply { isHorizontalScrollBarEnabled = false }
            val chapRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
            for ((title, startSec) in timestampsList) {
                chapRow.addView(chipBtn("${WatchkittyCore.formatDuration(startSec.toLong()).ifEmpty { "0:00" }} · $title") {
                    player?.seekTo((startSec * 1000.0).toLong())
                    showHud("Jumped to ${WatchkittyCore.formatDuration(startSec.toLong()).ifEmpty { "0:00" }}")
                })
                chapRow.addView(spaceW(dp(6)))
            }
            chapScroll.addView(chapRow)
            detailsContainer.addView(chapScroll)
        }

        // Queue | Up next switcher (Comments removed as requested!)
        val tabRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(0, dp(14), 0, dp(8))
        }
        tabRow.addView(chipBtn("Queue (${PlayerHolder.queue.size})", active = showQueueInSheet) {
            showQueueInSheet = true
            renderDetailsSheet()
        })
        tabRow.addView(spaceW(dp(8)))
        tabRow.addView(chipBtn("Up next (${relatedVideos.size})", active = !showQueueInSheet) {
            showQueueInSheet = false
            renderDetailsSheet()
        })
        if (showQueueInSheet && PlayerHolder.queue.isNotEmpty()) {
            tabRow.addView(View(this), LinearLayout.LayoutParams(0, 1, 1f))
            tabRow.addView(chipBtn("Clear") {
                PlayerHolder.queue.clear()
                PlayerHolder.queueIndex = -1
                renderDetailsSheet()
            })
        }
        detailsContainer.addView(tabRow)

        if (showQueueInSheet) {
            if (PlayerHolder.queue.isEmpty()) {
                detailsContainer.addView(TextView(this).apply {
                    text = "Queue is empty. Tap +Q on any video or switch to Up next."
                    textSize = 12f
                    setTextColor(p.textMuted)
                })
            } else {
                for (i in PlayerHolder.queue.indices) {
                    val qv = PlayerHolder.queue[i]
                    val isNow = i == PlayerHolder.queueIndex || qv.optString("id") == videoId
                    val card = LinearLayout(this).apply {
                        orientation = LinearLayout.HORIZONTAL
                        gravity = Gravity.CENTER_VERTICAL
                        background = cardDrawable()
                        setPadding(dp(10), dp(8), dp(8), dp(8))
                    }
                    val info = LinearLayout(this).apply {
                        orientation = LinearLayout.VERTICAL
                        isFocusable = true
                        isClickable = true
                        setOnClickListener {
                            PlayerHolder.queueIndex = i
                            switchToVideo(qv)
                        }
                    }
                    info.addView(TextView(this).apply {
                        text = (if (isNow) "▶ " else "${i + 1}. ") + qv.optString("title", "Video")
                        textSize = 13f
                        setTypeface(null, Typeface.BOLD)
                        setTextColor(if (isNow) (if (WatchkittyCore.isLightTheme) p.frame else p.accent) else p.textPrimary)
                        maxLines = 2
                        ellipsize = TextUtils.TruncateAt.END
                    })
                    info.addView(TextView(this).apply {
                        text = qv.optString("channel_name", "")
                        textSize = 11f
                        setTextColor(p.textSecondary)
                        maxLines = 1
                    })
                    card.addView(info, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
                    card.addView(spaceW(dp(4)))
                    card.addView(chipBtn("▲") { PlayerHolder.moveItem(i, -1); renderDetailsSheet() })
                    card.addView(spaceW(dp(3)))
                    card.addView(chipBtn("▼") { PlayerHolder.moveItem(i, 1); renderDetailsSheet() })
                    card.addView(spaceW(dp(3)))
                    card.addView(chipBtn("×") { PlayerHolder.removeAt(i); renderDetailsSheet() })
                    detailsContainer.addView(card)
                    detailsContainer.addView(spaceH(dp(6)))
                }
            }
        } else {
            for (v in relatedVideos.take(15)) {
                detailsContainer.addView(relatedCard(v))
                detailsContainer.addView(spaceH(dp(8)))
            }
        }
    }

    private fun sectionLabel(textStr: String): TextView = TextView(this).apply {
        text = textStr
        textSize = 14.5f
        setTypeface(null, Typeface.BOLD)
        setTextColor(pal().textPrimary)
        setPadding(0, dp(12), 0, dp(6))
    }

    private fun relatedCard(v: JSONObject): View {
        val p = pal()
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            background = cardDrawable()
            setPadding(dp(8), dp(8), dp(8), dp(8))
            isFocusable = true
            isClickable = true
            setOnClickListener { switchToVideo(v) }
        }
        val thumb = ImageView(this).apply {
            scaleType = ImageView.ScaleType.CENTER_CROP
            setBackgroundColor(p.elevated)
        }
        val url = v.optString("thumbnail_url", "")
        if (url.isNotEmpty() && url != "null") {
            WatchkittyCore.executor.execute {
                val bmp = WatchkittyCore.fetchBitmap(url)
                if (bmp != null) uiHandler.post { thumb.setImageBitmap(bmp) }
            }
        }
        row.addView(thumb, LinearLayout.LayoutParams(dp(120), dp(68)))
        row.addView(spaceW(dp(10)))
        val info = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        info.addView(TextView(this).apply {
            text = v.optString("title", "Video")
            textSize = 13f
            setTypeface(null, Typeface.BOLD)
            setTextColor(p.textPrimary)
            maxLines = 2
            ellipsize = TextUtils.TruncateAt.END
        })
        info.addView(TextView(this).apply {
            val dur = v.optLong("duration_seconds", 0L)
            text = listOfNotNull(
                v.optString("channel_name", "").takeIf { it.isNotEmpty() },
                if (dur > 0) WatchkittyCore.formatDuration(dur) else null
            ).joinToString(" · ")
            textSize = 11.5f
            setTextColor(p.textSecondary)
            maxLines = 1
        })
        row.addView(info, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        row.addView(spaceW(dp(6)))
        row.addView(chipBtn("+Q") {
            Toast.makeText(this, "Queued (${PlayerHolder.addToQueue(v)})", Toast.LENGTH_SHORT).show()
            renderDetailsSheet()
        })
        return row
    }

    private fun showTimestampJumpDialog() {
        val exo = player ?: return
        val curSec = exo.currentPosition / 1000L
        val box = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(16), dp(12), dp(16), dp(8))
        }
        val input = EditText(this).apply {
            hint = "Enter MM:SS, HH:MM:SS, or seconds (e.g. 12:30)"
            setText(WatchkittyCore.formatDuration(curSec).ifEmpty { "0:00" })
            setSelectAllOnFocus(true)
        }
        box.addView(input)

        val quickRow = HorizontalScrollView(this).apply { isHorizontalScrollBarEnabled = false; setPadding(0, dp(8), 0, 0) }
        val qr = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        for (delta in listOf(-60L, -30L, -10L, 10L, 30L, 60L)) {
            val label = if (delta > 0) "+${delta}s" else "${delta}s"
            qr.addView(chipBtn(label) {
                val target = (exo.currentPosition + delta * 1000L).coerceIn(0L, exo.duration.coerceAtLeast(0L))
                exo.seekTo(target)
                showHud("Seek ${WatchkittyCore.formatDuration(target / 1000L)}")
            })
            qr.addView(spaceW(dp(6)))
        }
        quickRow.addView(qr)
        box.addView(quickRow)

        AlertDialog.Builder(this)
            .setTitle("Jump to timestamp")
            .setView(box)
            .setPositiveButton("Go") { _, _ ->
                val sec = WatchkittyCore.parseTimestampInput(input.text.toString())
                if (sec == null) {
                    Toast.makeText(this, "Invalid timestamp format", Toast.LENGTH_SHORT).show()
                } else {
                    val durMs = exo.duration.takeIf { it > 0L } ?: Long.MAX_VALUE
                    exo.seekTo((sec * 1000.0).toLong().coerceIn(0L, durMs))
                    showHud("Jumped to ${WatchkittyCore.formatDuration(sec.toLong()).ifEmpty { "0:00" }}")
                }
            }
            .setNegativeButton("Cancel", null)
            .show()
    }

    private fun showAdvancedControlsDialog() {
        val exo = player ?: return
        val curS = exo.currentPosition / 1000.0
        val items = arrayOf(
            "Loop mode: ${PlayerHolder.loopMode.label} (tap to cycle)",
            "Set A–B loop start (A = ${WatchkittyCore.formatDuration(curS.toLong()).ifEmpty { "0:00" }})",
            "Set A–B loop end (B = ${WatchkittyCore.formatDuration(curS.toLong()).ifEmpty { "0:00" }})",
            "Clear A–B loop",
            "Sleep timer: Off",
            "Sleep timer: 15 minutes",
            "Sleep timer: 30 minutes",
            "Sleep timer: 60 minutes",
            "Sleep timer: End of this video",
            "Jump to timestamp…"
        )
        AlertDialog.Builder(this)
            .setTitle("Advanced Playback Controls")
            .setItems(items) { _, which ->
                when (which) {
                    0 -> PlayerHolder.setLoop(PlayerHolder.loopMode.next())
                    1 -> {
                        PlayerHolder.abLoopStartSec = curS
                        if (PlayerHolder.abLoopEndSec != null && PlayerHolder.abLoopEndSec!! <= curS) {
                            PlayerHolder.abLoopEndSec = null
                        }
                        showHud("A set at ${WatchkittyCore.formatDuration(curS.toLong())}")
                    }
                    2 -> {
                        if (PlayerHolder.abLoopStartSec == null) PlayerHolder.abLoopStartSec = 0.0
                        if (curS > PlayerHolder.abLoopStartSec!!) {
                            PlayerHolder.abLoopEndSec = curS
                            showHud("A–B loop active")
                        } else {
                            Toast.makeText(this, "Point B must be after Point A", Toast.LENGTH_SHORT).show()
                        }
                    }
                    3 -> { PlayerHolder.clearAbLoop(); showHud("A–B loop cleared") }
                    4 -> { PlayerHolder.sleepTimerDeadlineMs = null; PlayerHolder.sleepAtEndOfVideo = false; showHud("Sleep timer off") }
                    5 -> { PlayerHolder.sleepAtEndOfVideo = false; PlayerHolder.sleepTimerDeadlineMs = System.currentTimeMillis() + 15 * 60_000L; showHud("Sleep in 15m") }
                    6 -> { PlayerHolder.sleepAtEndOfVideo = false; PlayerHolder.sleepTimerDeadlineMs = System.currentTimeMillis() + 30 * 60_000L; showHud("Sleep in 30m") }
                    7 -> { PlayerHolder.sleepAtEndOfVideo = false; PlayerHolder.sleepTimerDeadlineMs = System.currentTimeMillis() + 60 * 60_000L; showHud("Sleep in 60m") }
                    8 -> { PlayerHolder.sleepTimerDeadlineMs = null; PlayerHolder.sleepAtEndOfVideo = true; showHud("Sleep at end of video") }
                    9 -> showTimestampJumpDialog()
                }
                renderDetailsSheet()
            }
            .setNegativeButton("Close", null)
            .show()
    }

    private fun showQueueDialog() {
        val titles = if (PlayerHolder.queue.isEmpty()) arrayOf("Queue is empty")
        else PlayerHolder.queue.mapIndexed { i, o ->
            (if (i == PlayerHolder.queueIndex || o.optString("id") == videoId) "▶ " else "${i + 1}. ") + o.optString("title", "Video")
        }.toTypedArray()
        AlertDialog.Builder(this)
            .setTitle("Playback Queue (${PlayerHolder.queue.size})")
            .setItems(titles) { _, idx ->
                val v = PlayerHolder.queue.getOrNull(idx) ?: return@setItems
                PlayerHolder.queueIndex = idx
                switchToVideo(v)
            }
            .setNegativeButton("Close", null)
            .show()
    }

    private fun showQualityDialog() {
        val options = arrayOf("2160p", "1440p", "1080p", "720p", "480p", "360p", "Audio only")
        AlertDialog.Builder(this)
            .setTitle("Select Quality (persists across autoplay/loops)")
            .setItems(options) { _, which ->
                val sel = options[which]
                if (sel == "Audio only") {
                    if (!PlayerHolder.audioOnlyMode) toggleAudioOnlyMode()
                } else {
                    PlayerHolder.audioOnlyMode = false
                    PlayerHolder.sessionQualityOverride = sel
                    updateAudioOnlyUi()
                    renderDetailsSheet()
                    loadStreams(forceRefresh = false, resumeSec = (player?.currentPosition ?: 0L) / 1000.0)
                }
            }
            .setNegativeButton("Cancel", null)
            .show()
    }

    private fun showCaptionsDialog() {
        val caps = currentStreams?.optJSONArray("captions") ?: videoDetails?.optJSONArray("captions") ?: JSONArray()
        val labels = mutableListOf("Off")
        val urls = mutableListOf<String?>(null)
        val langs = mutableListOf<String?>(null)
        for (i in 0 until caps.length()) {
            val c = caps.getJSONObject(i)
            val name = c.optString("name", c.optString("language_code", "Track"))
            val auto = if (c.optBoolean("is_auto_generated", false)) " (auto)" else ""
            labels.add("$name$auto")
            urls.add(c.optString("url", ""))
            langs.add(c.optString("language_code", "en"))
        }
        AlertDialog.Builder(this)
            .setTitle("Captions (CC)")
            .setItems(labels.toTypedArray()) { _, which ->
                selectedCaptionUrl = urls[which]
                selectedCaptionLang = langs[which]
                renderDetailsSheet()
                currentStreams?.let { applyMediaSource(it, (player?.currentPosition ?: 0L) / 1000.0) }
            }
            .setNegativeButton("Cancel", null)
            .show()
    }

    private fun toggleLike() {
        if (!WatchkittyCore.likedIds.remove(videoId)) WatchkittyCore.likedIds.add(videoId)
        renderDetailsSheet()
    }

    private fun shareVideo() {
        val send = Intent(Intent.ACTION_SEND).apply {
            type = "text/plain"
            putExtra(Intent.EXTRA_TEXT, "https://youtu.be/$videoId")
        }
        startActivity(Intent.createChooser(send, "Share video"))
    }

    private fun toggleSubscribe(chId: String, chName: String, subText: String) {
        isSubscribed = !isSubscribed
        renderDetailsSheet()
        WatchkittyCore.executor.execute {
            if (isSubscribed) {
                WatchkittyCore.addSubscription(JSONObject().apply {
                    put("channel_id", chId)
                    put("channel_name", chName)
                    put("subscriber_count_text", subText)
                    put("subscribed_at", "")
                })
            } else {
                WatchkittyCore.removeSubscription(chId)
            }
        }
    }

    @SuppressLint("ClickableViewAccessibility")
    private fun setupGestures() {
        gestureDetector = GestureDetector(this, object : GestureDetector.SimpleOnGestureListener() {
            override fun onSingleTapConfirmed(e: MotionEvent): Boolean {
                if (playerView.isControllerFullyVisible) playerView.hideController()
                else playerView.showController()
                return true
            }

            override fun onDoubleTap(e: MotionEvent): Boolean {
                val gc = prefs.optJSONObject("gesture_config")
                val frac = e.x / playerView.width.coerceAtLeast(1).toFloat()
                val action = when {
                    frac < 0.35f -> gc?.optString("double_tap_left", "SeekBackward") ?: "SeekBackward"
                    frac > 0.65f -> gc?.optString("double_tap_right", "SeekForward") ?: "SeekForward"
                    else -> gc?.optString("double_tap_center", "TogglePause") ?: "TogglePause"
                }
                executeGestureAction(action, isLongPress = false)
                return true
            }

            override fun onLongPress(e: MotionEvent) {
                val gc = prefs.optJSONObject("gesture_config")
                executeGestureAction(gc?.optString("long_press", "SpeedBurst2x") ?: "SpeedBurst2x", isLongPress = true)
            }
        })

        playerView.setOnTouchListener { _, event ->
            if (event.actionMasked == MotionEvent.ACTION_DOWN &&
                playerView.isControllerFullyVisible &&
                event.y > playerView.height - dp(80)
            ) return@setOnTouchListener false

            gestureDetector.onTouchEvent(event)
            val gc = prefs.optJSONObject("gesture_config")
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    downX = event.x; downY = event.y; lastDragX = event.x; lastDragY = event.y
                    dragMode = DragMode.NONE
                    dragSeekTargetMs = player?.currentPosition ?: 0L
                }
                MotionEvent.ACTION_MOVE -> {
                    val dx = event.x - downX; val dy = event.y - downY
                    if (dragMode == DragMode.NONE && (abs(dx) > touchSlop || abs(dy) > touchSlop)) {
                        dragMode = if (abs(dx) > abs(dy)) DragMode.HORIZONTAL
                        else if (downX < playerView.width / 2f) DragMode.VERTICAL_LEFT else DragMode.VERTICAL_RIGHT
                    }
                    val stepDx = event.x - lastDragX; val stepDy = lastDragY - event.y
                    lastDragX = event.x; lastDragY = event.y
                    when (dragMode) {
                        DragMode.HORIZONTAL -> {
                            val exo = player
                            if ((gc?.optString("horizontal_swipe", "Seek") ?: "Seek") == "Seek" && exo != null && exo.duration > 0) {
                                val deltaMs = ((stepDx / playerView.width.coerceAtLeast(1)) * 90_000f).toLong()
                                dragSeekTargetMs = (dragSeekTargetMs + deltaMs).coerceIn(0L, exo.duration)
                                showHud("Seek ${WatchkittyCore.formatDuration(dragSeekTargetMs / 1000L)}")
                            }
                        }
                        DragMode.VERTICAL_LEFT -> applyVerticalGesture(gc?.optString("vertical_swipe_left", "Brightness") ?: "Brightness", stepDy)
                        DragMode.VERTICAL_RIGHT -> applyVerticalGesture(gc?.optString("vertical_swipe_right", "Volume") ?: "Volume", stepDy)
                        DragMode.NONE -> {}
                    }
                }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                    if (isLongPressBurst) {
                        val restore = preBurstSpeed ?: 1.0f
                        preBurstSpeed = null; isLongPressBurst = false; currentSpeed = restore
                        player?.playbackParameters = PlaybackParameters(restore)
                        renderDetailsSheet()
                        showHud("Speed ${restore}x")
                    }
                    if (dragMode == DragMode.HORIZONTAL && (gc?.optString("horizontal_swipe", "Seek") ?: "Seek") == "Seek") {
                        player?.seekTo(dragSeekTargetMs)
                    }
                    dragMode = DragMode.NONE
                }
            }
            true
        }
    }

    private fun applyVerticalGesture(action: String, stepDy: Float) {
        val h = playerView.height.coerceAtLeast(1).toFloat()
        when (action) {
            "Brightness" -> {
                brightnessFrac = (brightnessFrac + stepDy / (h * 0.8f)).coerceIn(0.05f, 1.0f)
                val lp = window.attributes; lp.screenBrightness = brightnessFrac; window.attributes = lp
                showHud("Brightness ${(brightnessFrac * 100).toInt()}%")
            }
            "Volume" -> {
                val am = getSystemService(Context.AUDIO_SERVICE) as AudioManager
                val max = am.getStreamMaxVolume(AudioManager.STREAM_MUSIC).coerceAtLeast(1)
                val cur = am.getStreamVolume(AudioManager.STREAM_MUSIC)
                val threshold = h * 0.04f
                if (abs(stepDy) > 1f) {
                    val delta = (stepDy / threshold).toInt().let { if (it == 0 && abs(stepDy) > 4f) (if (stepDy > 0) 1 else -1) else it }
                    if (delta != 0) {
                        val next = (cur + delta).coerceIn(0, max)
                        am.setStreamVolume(AudioManager.STREAM_MUSIC, next, 0)
                        showHud("Volume ${(next * 100) / max}%")
                    }
                }
            }
        }
    }

    private fun executeGestureAction(action: String, isLongPress: Boolean) {
        val exo = player ?: return
        val stepMs = (prefs.optJSONObject("gesture_config")?.optInt("seek_step_seconds", 10) ?: 10).coerceAtLeast(1) * 1000L
        when (action) {
            "TogglePause" -> { exo.playWhenReady = !exo.playWhenReady; showHud(if (exo.playWhenReady) "Playing" else "Paused") }
            "SeekBackward" -> { exo.seekTo((exo.currentPosition - stepMs).coerceAtLeast(0L)); showHud("-${stepMs / 1000}s") }
            "SeekForward" -> { exo.seekTo((exo.currentPosition + stepMs).coerceAtMost(exo.duration.coerceAtLeast(0L))); showHud("+${stepMs / 1000}s") }
            "ToggleMute" -> {
                if (exo.volume > 0f) { preMuteVolume = exo.volume; exo.volume = 0f; showHud("Muted") }
                else { exo.volume = if (preMuteVolume > 0f) preMuteVolume else 1f; showHud("Unmuted") }
            }
            "ManualSkip" -> { manualSkipCurrent(); showHud("Skipped segment") }
            "ToggleAudioOnly" -> toggleAudioOnlyMode()
            "SpeedBurst2x" -> {
                if (isLongPress) {
                    if (!isLongPressBurst) { preBurstSpeed = currentSpeed; isLongPressBurst = true; currentSpeed = 2.0f; exo.playbackParameters = PlaybackParameters(2.0f); showHud("2.0x speed") }
                } else {
                    val next = if (abs(currentSpeed - 2.0f) < 0.05f) 1.0f else 2.0f
                    currentSpeed = next; exo.playbackParameters = PlaybackParameters(next); renderDetailsSheet(); showHud("Speed ${next}x")
                }
            }
        }
    }

    private fun toggleAutoplay() {
        PlayerHolder.autoplayEnabled = !PlayerHolder.autoplayEnabled
        prefs.put("autoplay_next", PlayerHolder.autoplayEnabled)
        WatchkittyCore.executor.execute { WatchkittyCore.savePreferences(prefs) }
        renderDetailsSheet()
        showHud(if (PlayerHolder.autoplayEnabled) "Autoplay ON" else "Autoplay OFF")
    }

    private fun switchToVideo(next: JSONObject) {
        saveProgressNow()
        videoSummary = next
        videoId = next.optString("id", "")
        if (videoId.isEmpty()) return
        PlayerHolder.currentVideoJson = next
        titleOverlay.text = next.optString("title", "Loading…")
        audioCardTitle.text = next.optString("title", "")
        audioCardSub.text = next.optString("channel_name", "")

        videoDetails = null
        currentStreams = null
        selectedCaptionUrl = null
        selectedCaptionLang = null
        descExpanded = false
        isSaved = false
        isSubscribed = false
        segments = mutableListOf()
        sponsorBar.segments = emptyList()
        sponsorBar.positionSec = 0.0
        sponsorBar.durationSec = 0.0
        sponsorBar.invalidate()
        skippedUuids.clear()
        timestampsList = emptyList()
        relatedVideos = emptyList()
        PlayerHolder.clearAbLoop()
        refreshAttempts = 0
        lastSavedPos = 0.0

        renderDetailsSheet()
        showHud("Up next: ${next.optString("title", "")}")
        // Preserve PlayerHolder.audioOnlyMode & PlayerHolder.sessionQualityOverride across transitions!
        loadVideoData(resumingSame = false)
    }

    private fun playNextAuto() {
        val next = PlayerHolder.nextInQueue(wrap = PlayerHolder.loopMode == PlayerHolder.LoopMode.QUEUE) ?: relatedVideos.firstOrNull()
        if (next != null) switchToVideo(next) else showHud("End of queue")
    }

    private fun playPrev() {
        PlayerHolder.prevInQueue()?.let { switchToVideo(it) }
    }

    private fun updateAudioOnlyUi() {
        audioOnlyCard.visibility = if (PlayerHolder.audioOnlyMode) View.VISIBLE else View.GONE
        audioCardTitle.text = videoSummary.optString("title", "")
        audioCardSub.text = videoSummary.optString("channel_name", "")
        if (PlayerHolder.audioOnlyMode) playerView.showController()
    }

    private fun toggleAudioOnlyMode() {
        val exo = player ?: return
        val resumeSec = exo.currentPosition / 1000.0
        PlayerHolder.audioOnlyMode = !PlayerHolder.audioOnlyMode
        updateAudioOnlyUi()
        renderDetailsSheet()
        updatePipParams()
        showHud(if (PlayerHolder.audioOnlyMode) "Audio-only ON (persists)" else "Video + Audio mode")
        loadStreams(forceRefresh = false, resumeSec = resumeSec)
        startBgServiceSafely()
    }

    private fun showDownloadDialog() {
        val items = arrayOf("Video + Audio (best merged MP4)", "Video only (no audio track)", "Audio only (smallest size)")
        val modes = arrayOf("video_audio", "video_only", "audio_only")
        AlertDialog.Builder(this)
            .setTitle("Download \"${videoSummary.optString("title", "video")}\"")
            .setItems(items) { _, which -> startDownload(modes[which]) }
            .setNegativeButton("Cancel", null)
            .show()
    }

    private fun startDownload(mode: String) {
        val title = videoSummary.optString("title", videoId)
        val channelName = videoSummary.optString("channel_name", "")
        val prefQ = PlayerHolder.sessionQualityOverride ?: prefs.optString("default_quality", "720p")
        val quality = if (mode == "audio_only") "audio" else if (prefQ == "audio") "720p" else prefQ

        Toast.makeText(this, "Downloading ($mode)…", Toast.LENGTH_SHORT).show()
        WatchkittyCore.executor.execute {
            val res = WatchkittyCore.downloadMedia(videoId, title, channelName, mode, quality)
            res.onSuccess { obj ->
                val id = obj.optLong("id")
                val filePath = obj.optString("file_path", "")
                val secondaryPath = if (obj.isNull("secondary_path")) "" else obj.optString("secondary_path", "")
                val outputPath = obj.optString("output_path", filePath)
                if (secondaryPath.isNotEmpty()) {
                    val muxOk = WatchkittyCore.muxVideoAndAudio(filePath, secondaryPath, outputPath)
                    if (muxOk) {
                        val size = try { File(outputPath).length() } catch (_: Exception) { obj.optLong("bytes_downloaded") }
                        WatchkittyCore.markDownloadMuxed(id, outputPath, size)
                        uiHandler.post { Toast.makeText(this, "Downloaded: ${File(outputPath).name}", Toast.LENGTH_LONG).show() }
                    } else {
                        uiHandler.post { Toast.makeText(this, "Downloaded separate video & audio tracks.", Toast.LENGTH_LONG).show() }
                    }
                } else {
                    uiHandler.post { Toast.makeText(this, "Downloaded: ${File(filePath).name}", Toast.LENGTH_LONG).show() }
                }
            }.onFailure { err ->
                uiHandler.post { Toast.makeText(this, "Download failed: ${err.message}", Toast.LENGTH_LONG).show() }
            }
        }
    }

    private fun loadStreams(forceRefresh: Boolean, resumeSec: Double) {
        val targetId = videoId
        val preferred = if (PlayerHolder.audioOnlyMode) "audio" else (PlayerHolder.sessionQualityOverride ?: prefs.optString("default_quality", "720p"))
        setStatus(if (PlayerHolder.audioOnlyMode) "Resolving audio-only stream…" else "Resolving streams…")
        WatchkittyCore.executor.execute {
            val res = WatchkittyCore.resolveStreams(targetId, preferred, forceRefresh)
            uiHandler.post {
                if (videoId != targetId) return@post
                res.onSuccess { streams ->
                    currentStreams = streams
                    applyMediaSource(streams, resumeSec)
                }.onFailure { err ->
                    setStatus("Failed to load stream: ${err.message}")
                }
            }
        }
    }

    private fun applyMediaSource(streams: JSONObject, resumeSec: Double) {
        val exo = player ?: return
        val videoUrl = streams.optString("video_url", "")
        val audioUrl = if (streams.isNull("audio_url")) "" else streams.optString("audio_url", "")
        val hlsUrl = if (streams.isNull("hls_manifest_url")) "" else streams.optString("hls_manifest_url", "")

        // Match exact InnerTube client User-Agent & Referer (omit Referer on Android/AndroidVR/iOS URLs!)
        val ua = streams.optString("user_agent", "").takeIf { it.isNotEmpty() && it != "null" }
            ?: "com.google.android.apps.youtube.vr.oculus/1.60.19 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip"
        val ref = streams.optString("referer", "").takeIf { it.isNotEmpty() && it != "null" }

        val dsf = DefaultHttpDataSource.Factory()
            .setUserAgent(ua)
            .setConnectTimeoutMs(15_000)
            .setReadTimeoutMs(15_000)
            .setAllowCrossProtocolRedirects(true)
        if (ref != null) {
            dsf.setDefaultRequestProperties(mapOf("Referer" to ref))
        }

        var mediaSource = if (PlayerHolder.audioOnlyMode) {
            val aFmt = streams.optJSONObject("audio_format")
            val br = aFmt?.optLong("bitrate", 0L)?.div(1000L) ?: 0L
            val codec = aFmt?.optString("codec", "audio") ?: "audio"
            audioCardInfo.text = "Streaming audio only ($codec${if (br > 0) " · ${br}kbps" else ""}) — video NOT fetched."
            ProgressiveMediaSource.Factory(dsf).createMediaSource(MediaItem.fromUri(Uri.parse(videoUrl)))
        } else if (videoUrl.contains(".m3u8") || (videoUrl.isEmpty() && hlsUrl.isNotEmpty())) {
            HlsMediaSource.Factory(dsf).createMediaSource(MediaItem.fromUri(Uri.parse(if (videoUrl.isNotEmpty()) videoUrl else hlsUrl)))
        } else if (audioUrl.isNotEmpty()) {
            MergingMediaSource(
                ProgressiveMediaSource.Factory(dsf).createMediaSource(MediaItem.fromUri(Uri.parse(videoUrl))),
                ProgressiveMediaSource.Factory(dsf).createMediaSource(MediaItem.fromUri(Uri.parse(audioUrl)))
            )
        } else {
            ProgressiveMediaSource.Factory(dsf).createMediaSource(MediaItem.fromUri(Uri.parse(videoUrl)))
        }

        val subRaw = selectedCaptionUrl
        if (!subRaw.isNullOrEmpty()) {
            val vttUrl = if (subRaw.contains("fmt=")) subRaw else {
                val sep = if (subRaw.contains("?")) "&" else "?"
                "$subRaw${sep}fmt=vtt"
            }
            val subCfg = MediaItem.SubtitleConfiguration.Builder(Uri.parse(vttUrl))
                .setMimeType(MimeTypes.TEXT_VTT)
                .setLanguage(selectedCaptionLang ?: "en")
                .setSelectionFlags(C.SELECTION_FLAG_DEFAULT)
                .build()
            mediaSource = MergingMediaSource(mediaSource, SingleSampleMediaSource.Factory(dsf).createMediaSource(subCfg, C.TIME_UNSET))
        }

        exo.setMediaSource(mediaSource)
        exo.prepare()
        if (resumeSec > 2.0) exo.seekTo((resumeSec * 1000.0).toLong())
        exo.playWhenReady = true
        setStatus("")
        updatePipParams()
        startBgServiceSafely()
    }

    private fun startBgServiceSafely() {
        try { BackgroundPlaybackService.startOrUpdate(this) } catch (_: Exception) {}
    }

    private fun evaluateTick() {
        val exo = player ?: return
        val posSec = exo.currentPosition / 1000.0
        val durSec = (exo.duration.coerceAtLeast(0L)) / 1000.0
        sponsorBar.positionSec = posSec
        if (durSec > 0.0) sponsorBar.durationSec = durSec
        sponsorBar.invalidate()

        // Sleep timer check
        PlayerHolder.sleepTimerDeadlineMs?.let { dl ->
            if (System.currentTimeMillis() >= dl) {
                PlayerHolder.sleepTimerDeadlineMs = null
                exo.playWhenReady = false
                showHud("Sleep timer paused playback")
                renderDetailsSheet()
            }
        }

        // A–B loop check
        val a = PlayerHolder.abLoopStartSec
        val b = PlayerHolder.abLoopEndSec
        if (a != null && b != null && b > a + 0.5 && posSec >= b) {
            exo.seekTo((a * 1000.0).toLong())
        }

        // SponsorBlock auto-skip check
        val sbEnabled = prefs.optBoolean("sponsorblock_enabled", true)
        val autoSkip = prefs.optBoolean("sponsorblock_auto_skip", true)
        val catsObj = sbPrefs.optJSONObject("categories")

        var inSeg: SkipSeg? = null
        if (sbEnabled && exo.isPlaying) {
            for (seg in segments) {
                if (posSec >= seg.start && posSec < seg.end - 0.15) {
                    val catPref = catsObj?.optJSONObject(seg.category)
                    val catEnabled = catPref?.optBoolean("enabled", true) ?: true
                    val catAuto = catPref?.optBoolean("auto_skip", true) ?: true
                    if (!catEnabled) continue
                    if (autoSkip && catAuto && !skippedUuids.contains(seg.uuid)) {
                        skippedUuids.add(seg.uuid)
                        exo.seekTo((seg.end * 1000.0).toLong())
                        Toast.makeText(this, "Auto-skipped ${seg.category}", Toast.LENGTH_SHORT).show()
                        inSeg = null
                        break
                    } else {
                        inSeg = seg
                    }
                }
            }
        }
        if (inSeg != null && !isInPip) {
            skipBtn.text = "Skip ${inSeg.category}"
            skipBtn.visibility = View.VISIBLE
        } else {
            skipBtn.visibility = View.GONE
        }

        if (posSec > 2.0 && abs(posSec - lastSavedPos) > 5.0) {
            lastSavedPos = posSec
            WatchkittyCore.executor.execute { WatchkittyCore.saveProgress(videoId, posSec, durSec) }
        }
    }

    private fun manualSkipCurrent() {
        val exo = player ?: return
        val posSec = exo.currentPosition / 1000.0
        val seg = segments.firstOrNull { posSec >= it.start && posSec < it.end - 0.1 } ?: return
        skippedUuids.add(seg.uuid)
        exo.seekTo((seg.end * 1000.0).toLong())
        skipBtn.visibility = View.GONE
    }

    private fun cycleSpeed() {
        val exo = player ?: return
        val speeds = listOf(0.5f, 0.75f, 1.0f, 1.25f, 1.5f, 1.75f, 2.0f, 2.5f)
        val idx = speeds.indexOfFirst { abs(it - currentSpeed) < 0.05f }
        currentSpeed = speeds[(idx + 1) % speeds.size]
        exo.playbackParameters = PlaybackParameters(currentSpeed)
        renderDetailsSheet()
    }

    private fun toggleSave() {
        isSaved = !isSaved
        renderDetailsSheet()
        WatchkittyCore.executor.execute {
            if (isSaved) WatchkittyCore.saveVideo(videoSummary) else WatchkittyCore.unsaveVideo(videoId)
        }
    }

    private fun saveProgressNow() {
        val exo = player ?: return
        val posSec = exo.currentPosition / 1000.0
        val durSec = if (exo.duration != C.TIME_UNSET) exo.duration / 1000.0 else 0.0
        if (posSec > 1.0) {
            WatchkittyCore.executor.execute { WatchkittyCore.saveProgress(videoId, posSec, durSec) }
        }
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent?): Boolean {
        val exo = player
        if (exo != null) {
            when (keyCode) {
                KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE -> { exo.playWhenReady = !exo.playWhenReady; return true }
                KeyEvent.KEYCODE_MEDIA_FAST_FORWARD, KeyEvent.KEYCODE_DPAD_RIGHT -> {
                    if (isLandscapeNow() && !playerView.isControllerFullyVisible) {
                        exo.seekTo((exo.currentPosition + 10_000L).coerceAtMost(exo.duration.coerceAtLeast(0L))); return true
                    }
                }
                KeyEvent.KEYCODE_MEDIA_REWIND, KeyEvent.KEYCODE_DPAD_LEFT -> {
                    if (isLandscapeNow() && !playerView.isControllerFullyVisible) {
                        exo.seekTo((exo.currentPosition - 10_000L).coerceAtLeast(0L)); return true
                    }
                }
                KeyEvent.KEYCODE_DPAD_CENTER -> {
                    if (isLandscapeNow() && !playerView.isControllerFullyVisible) { playerView.showController(); return true }
                }
            }
        }
        return super.onKeyDown(keyCode, event)
    }

    override fun onPause() {
        super.onPause()
        saveProgressNow()
        if (isInPip || PlayerHolder.floatingMiniActive || PlayerHolder.audioOnlyMode || player?.playWhenReady == true) {
            startBgServiceSafely()
        }
    }

    override fun onDestroy() {
        uiHandler.removeCallbacks(tickRunnable)
        uiHandler.removeCallbacks(hideHudRunnable)
        saveProgressNow()
        try { unregisterReceiver(pipReceiver) } catch (_: Exception) {}
        playerListener?.let { player?.removeListener(it) }
        playerListener = null
        playerView.player = null
        if (closingExplicitly) {
            BackgroundPlaybackService.stop(this)
            PlayerHolder.release()
        }
        player = null
        super.onDestroy()
    }

    private class SponsorSegmentBarView(ctx: Context) : View(ctx) {
        var segments: List<SkipSeg> = emptyList()
        var positionSec: Double = 0.0
        var durationSec: Double = 0.0
        private val paint = Paint()

        override fun onDraw(canvas: Canvas) {
            super.onDraw(canvas)
            if (durationSec <= 0.1) return
            val w = width.toFloat()
            val h = height.toFloat()
            paint.color = Color.parseColor("#44FFFFFF")
            canvas.drawRect(0f, 0f, w, h, paint)

            for (seg in segments) {
                val sx = ((seg.start / durationSec).coerceIn(0.0, 1.0) * w).toFloat()
                val ex = ((seg.end / durationSec).coerceIn(0.0, 1.0) * w).toFloat()
                paint.color = when (seg.category) {
                    "Sponsor" -> Color.parseColor("#00D400")
                    "SelfPromo" -> Color.parseColor("#FFFF00")
                    "Interaction" -> Color.parseColor("#CC00FF")
                    "Intro" -> Color.parseColor("#00FFFF")
                    "Outro" -> Color.parseColor("#2244FF")
                    "Preview" -> Color.parseColor("#008FD6")
                    "Filler" -> Color.parseColor("#7300FF")
                    "MusicOfftopic" -> Color.parseColor("#FF9900")
                    else -> Color.parseColor("#AB503E")
                }
                canvas.drawRect(sx, 0f, ex.coerceAtLeast(sx + 3f), h, paint)
            }
            paint.color = Color.parseColor("#AB503E")
            val px = ((positionSec / durationSec).coerceIn(0.0, 1.0) * w).toFloat()
            canvas.drawRect(px - 2f, 0f, px + 2f, h, paint)
        }
    }
}
