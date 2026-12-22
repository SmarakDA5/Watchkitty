package com.watchkitty.app

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.app.AlertDialog
import android.content.Context
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Typeface
import android.graphics.drawable.Drawable
import android.graphics.drawable.StateListDrawable
import android.media.AudioManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.text.TextUtils
import android.view.GestureDetector
import android.view.Gravity
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.WindowManager
import android.widget.Button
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
 * Native Watchkitty Android / Android TV player powered by Media3 ExoPlayer (minSdk 21).
 * - Supports BOTH Portrait (16:9 video + scrollable info, chapters, comments, related) and Landscape (fullscreen)
 * - Clean buffering/status pill (View.GONE when empty + SHOW_BUFFERING_NEVER) — no black square over Play button!
 * - Quality picker, Captions (CC) picker, Speed, Like, Share, +Queue, Save, Channel Subscribe, Chapters, Comments
 * - Background playback, Audio-only data-saver mode, 3-mode Downloads (MediaMuxer), Gestures, SponsorBlock, TV D-pad
 */
@OptIn(UnstableApi::class)
class PlayerActivity : Activity() {
    private val uiHandler = Handler(Looper.getMainLooper())
    private var player: ExoPlayer? = null
    private var playerListener: Player.Listener? = null
    private var isTv = false

    private lateinit var rootLayout: LinearLayout
    private lateinit var videoFrame: FrameLayout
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

    private lateinit var videoSummary: JSONObject
    private var videoDetails: JSONObject? = null
    private var currentStreams: JSONObject? = null
    private var videoId: String = ""
    private var selectedQualityOverride: String? = null
    private var selectedCaptionUrl: String? = null
    private var selectedCaptionLang: String? = null
    private var descExpanded = false
    private var isSubscribed = false

    private var prefs: JSONObject = JSONObject()
    private var sbPrefs: JSONObject = JSONObject()
    private var segments: MutableList<SkipSeg> = mutableListOf()
    private val skippedUuids = mutableSetOf<String>()
    private var relatedVideos: List<JSONObject> = emptyList()
    private var commentsList: List<JSONObject> = emptyList()
    private var chaptersList: List<Pair<String, Double>> = emptyList()

    private var currentSpeed = 1.0f
    private var preBurstSpeed: Float? = null
    private var preMuteVolume = 1.0f
    private var refreshAttempted = false
    private var lastSavedPos = 0.0
    private var isSaved = false
    private var audioOnlyMode = false
    private var backgroundPlayEnabled = true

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

    private val hideHudRunnable = Runnable { gestureHud.visibility = View.GONE }

    private val tickRunnable = object : Runnable {
        override fun run() {
            evaluateSponsorBlockAndProgress()
            uiHandler.postDelayed(this, 250L)
        }
    }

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

        setContentView(buildUi())
        applyOrientationLayout()
        setupGestures()

        if (videoId.isEmpty()) {
            setStatus("Invalid video ID")
            return
        }

        if (Build.VERSION.SDK_INT >= 33) {
            if (checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
                requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 101)
            }
        }

        val resumingSame = PlayerHolder.player != null &&
            PlayerHolder.currentVideoJson?.optString("id") == videoId

        val exo = PlayerHolder.getOrCreate(this)
        player = exo
        playerView.player = exo
        currentSpeed = exo.playbackParameters.speed

        val listener = object : Player.Listener {
            override fun onPlayerError(error: PlaybackException) {
                val msg = error.message ?: error.errorCodeName
                if (!refreshAttempted && (msg.contains("403") || msg.contains("410") || msg.contains("Response code"))) {
                    refreshAttempted = true
                    setStatus("Stream URL expired — refreshing…")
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
                    }
                    Player.STATE_ENDED -> {
                        saveProgressNow()
                        if (PlayerHolder.autoplayEnabled) {
                            playNextAuto()
                        }
                    }
                    else -> {}
                }
                if (backgroundPlayEnabled && state != Player.STATE_IDLE) {
                    startBgServiceSafely()
                }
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

    override fun onResume() {
        super.onResume()
        val p = pal()
        rootLayout.setBackgroundColor(p.bg)
        detailsScroll.setBackgroundColor(p.bg)
        renderDetailsSheet()
    }

    private fun dp(v: Int): Int = (v * resources.displayMetrics.density).toInt()
    private fun pal(): WatchkittyCore.RetroPalette = WatchkittyCore.palette()

    /** Crucial fix: hide statusOverlay completely when empty so NO black square ever appears over Play. */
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
        val land = isLandscapeNow()
        if (land) {
            videoFrame.layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                0,
                1f
            )
            detailsScroll.visibility = View.GONE
            fsOverlayBtn.text = "Exit FS"
            setSystemBarsHidden(true)
        } else {
            val dm = resources.displayMetrics
            val videoH = (dm.widthPixels * 9 / 16).coerceAtLeast(dp(200)).coerceAtMost((dm.heightPixels * 0.42f).toInt())
            videoFrame.layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                videoH
            )
            detailsScroll.visibility = View.VISIBLE
            fsOverlayBtn.text = "Full"
            setSystemBarsHidden(false)
        }
        rootLayout.requestLayout()
    }

    private fun setSystemBarsHidden(hidden: Boolean) {
        try {
            if (Build.VERSION.SDK_INT >= 30) {
                val ctrl = window.insetsController
                if (hidden) {
                    ctrl?.hide(WindowInsets.Type.statusBars() or WindowInsets.Type.navigationBars())
                } else {
                    ctrl?.show(WindowInsets.Type.statusBars() or WindowInsets.Type.navigationBars())
                }
            } else {
                @Suppress("DEPRECATION")
                window.decorView.systemUiVisibility = if (hidden) {
                    (View.SYSTEM_UI_FLAG_FULLSCREEN or
                        View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or
                        View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY)
                } else {
                    View.SYSTEM_UI_FLAG_VISIBLE
                }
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
        // Release the lock after a few seconds so auto-rotate continues working naturally.
        uiHandler.postDelayed({
            if (!isFinishing) {
                requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_FULL_USER
            }
        }, 3500L)
    }

    private fun buildUi(): View {
        val p = pal()
        rootLayout = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(p.bg)
        }

        videoFrame = FrameLayout(this).apply {
            setBackgroundColor(Color.BLACK)
        }
        playerView = PlayerView(this).apply {
            useController = true
            // Crucial fix: never draw Media3's translucent buffering square over the center Play button.
            setShowBuffering(PlayerView.SHOW_BUFFERING_NEVER)
            setShutterBackgroundColor(Color.BLACK)
        }
        videoFrame.addView(playerView, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))

        // Audio-only data saver card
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
            text = "Only the audio stream is fetched. Zero video data downloaded."
            textSize = 11f
            setTextColor(Color.parseColor("#8D867C"))
            gravity = Gravity.CENTER
            setPadding(0, dp(8), 0, 0)
        }
        audioOnlyCard.addView(audioCardTitle)
        audioOnlyCard.addView(audioCardSub)
        audioOnlyCard.addView(audioCardInfo)
        videoFrame.addView(audioOnlyCard, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))

        // Slim top overlay bar over video
        val topBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setBackgroundColor(Color.parseColor("#77000000"))
            setPadding(dp(8), dp(6), dp(8), dp(6))
        }
        val backBtn = overlayBtn("Back") { finish() }
        titleOverlay = TextView(this).apply {
            text = videoSummary.optString("title", "Loading…")
            textSize = 12.5f
            setTextColor(Color.parseColor("#F0E8DA"))
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
            setPadding(dp(8), 0, dp(8), 0)
        }
        val ccBtn = overlayBtn("CC") { showCaptionsDialog() }
        val qBtn = overlayBtn("Quality") { showQualityDialog() }
        fsOverlayBtn = overlayBtn("Full") { toggleOrientationFullscreen() }

        topBar.addView(backBtn)
        topBar.addView(titleOverlay, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        topBar.addView(ccBtn)
        topBar.addView(spaceW(dp(4)))
        topBar.addView(qBtn)
        if (!isTv) {
            topBar.addView(spaceW(dp(4)))
            topBar.addView(fsOverlayBtn)
        }
        videoFrame.addView(topBar, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.TOP))

        // Clean status pill positioned above center controls & hidden whenever blank!
        statusOverlay = TextView(this).apply {
            text = "Resolving streams…"
            textSize = 12f
            setTextColor(Color.parseColor("#F0E8DA"))
            background = WatchkittyCore.roundedCardDrawable(Color.parseColor("#CC1A1815"), Color.parseColor("#AB503E"), dp(12).toFloat(), dp(1).coerceAtLeast(1))
            setPadding(dp(12), dp(6), dp(12), dp(6))
            visibility = View.VISIBLE
        }
        val statusLp = FrameLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.TOP or Gravity.CENTER_HORIZONTAL).apply {
            topMargin = dp(48)
        }
        videoFrame.addView(statusOverlay, statusLp)

        gestureHud = TextView(this).apply {
            textSize = 14f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.WHITE)
            background = WatchkittyCore.roundedCardDrawable(Color.parseColor("#CC131210"), Color.parseColor("#7CBBB3"), dp(10).toFloat(), dp(1).coerceAtLeast(1))
            setPadding(dp(14), dp(8), dp(14), dp(8))
            visibility = View.GONE
        }
        val hudLp = FrameLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.CENTER).apply {
            bottomMargin = dp(32)
        }
        videoFrame.addView(gestureHud, hudLp)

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
        val skipLp = FrameLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM or Gravity.END).apply {
            bottomMargin = dp(52)
            rightMargin = dp(12)
        }
        videoFrame.addView(skipBtn, skipLp)

        sponsorBar = SponsorSegmentBarView(this)
        val barLp = FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(5), Gravity.BOTTOM).apply {
            bottomMargin = dp(1)
        }
        videoFrame.addView(sponsorBar, barLp)

        rootLayout.addView(videoFrame)

        // Portrait YouTube-style scrollable details sheet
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
        textSize = 11.5f
        setTextColor(Color.parseColor("#F0E8DA"))
        background = WatchkittyCore.roundedCardDrawable(Color.parseColor("#AA1A1815"), Color.parseColor("#88AB503E"), dp(12).toFloat(), dp(1).coerceAtLeast(1))
        setPadding(dp(9), dp(5), dp(9), dp(5))
        isFocusable = true
        isClickable = true
        setOnClickListener { onClick() }
    }

    private fun chipBtn(label: String, active: Boolean = false, onClick: () -> Unit): TextView = TextView(this).apply {
        val p = pal()
        text = label
        textSize = 12f
        setTypeface(null, if (active) Typeface.BOLD else Typeface.NORMAL)
        setTextColor(if (active) p.frameText else p.textPrimary)
        val normal = WatchkittyCore.roundedCardDrawable(if (active) p.frame else p.surface, if (active) p.frame else p.border, dp(16).toFloat(), dp(1).coerceAtLeast(1))
        val focused = WatchkittyCore.roundedCardDrawable(if (active) p.frame else p.elevated, p.accent, dp(16).toFloat(), dp(2).coerceAtLeast(2))
        background = StateListDrawable().apply {
            addState(intArrayOf(android.R.attr.state_focused), focused)
            addState(intArrayOf(android.R.attr.state_pressed), focused)
            addState(intArrayOf(), normal)
        }
        setPadding(dp(11), dp(6), dp(11), dp(6))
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
            backgroundPlayEnabled = prefs.optBoolean("background_play", true)
            PlayerHolder.backgroundPlayEnabled = backgroundPlayEnabled
            PlayerHolder.autoplayEnabled = prefs.optBoolean("autoplay_next", true)
            audioOnlyMode = if (resumingSame) PlayerHolder.audioOnlyMode else prefs.optBoolean("audio_only_mode", false)
            PlayerHolder.audioOnlyMode = audioOnlyMode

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
            val chaps = if (desc.isNotEmpty()) WatchkittyCore.parseChapters(desc, durS) else emptyList()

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

            val cmtsArr = WatchkittyCore.getComments(targetId).getOrNull() ?: JSONArray()
            val cmtsList = mutableListOf<JSONObject>()
            for (i in 0 until cmtsArr.length()) cmtsList.add(cmtsArr.getJSONObject(i))

            uiHandler.post {
                if (videoId != targetId) return@post
                isSaved = savedFound
                isSubscribed = subbed
                videoDetails = detailsObj
                relatedVideos = relList
                commentsList = cmtsList
                chaptersList = chaps
                segments = parsedSegs
                sponsorBar.segments = parsedSegs
                sponsorBar.invalidate()
                updateAudioOnlyUi()
                PlayerHolder.currentVideoJson = videoSummary
                renderDetailsSheet()
                if (resumingSame) {
                    setStatus("")
                    if (backgroundPlayEnabled) startBgServiceSafely()
                } else {
                    loadStreams(forceRefresh = false, resumeSec = resumeSec)
                }
            }
        }
    }

    private fun renderDetailsSheet() {
        val p = pal()
        detailsContainer.removeAllViews()

        // Action bar (matches Mockups 1 & 2)
        val actScroll = HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
            setPadding(0, 0, 0, dp(10))
        }
        val actRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        val liked = WatchkittyCore.likedIds.contains(videoId)
        val chips: List<Triple<String, Boolean, () -> Unit>> = listOf(
            Triple("Prev", false) { playPrev() },
            Triple("Next", false) { playNextAuto() },
            Triple(if (PlayerHolder.autoplayEnabled) "Autoplay: ON" else "Autoplay: OFF", PlayerHolder.autoplayEnabled) { toggleAutoplay() },
            Triple(if (audioOnlyMode) "Audio ON" else "Audio only", audioOnlyMode) { toggleAudioOnlyMode() },
            Triple("Download", false) { showDownloadDialog() },
            Triple("${currentSpeed}x", abs(currentSpeed - 1.0f) > 0.05f) { cycleSpeed() },
            Triple(selectedQualityOverride ?: prefs.optString("default_quality", "720p"), false) { showQualityDialog() },
            Triple(if (selectedCaptionLang != null) "CC: $selectedCaptionLang" else "CC", selectedCaptionUrl != null) { showCaptionsDialog() },
            Triple(if (liked) "Liked" else "Like", liked) { toggleLike() },
            Triple("Share", false) { shareVideo() },
            Triple("+Q", false) {
                val c = PlayerHolder.addToQueue(videoSummary)
                Toast.makeText(this, "Added to queue ($c)", Toast.LENGTH_SHORT).show()
            },
            Triple(if (isSaved) "Saved" else "Save", isSaved) { toggleSave() }
        )
        for ((label, active, fn) in chips) {
            actRow.addView(chipBtn(label, active, fn))
            actRow.addView(spaceW(dp(6)))
        }
        actScroll.addView(actRow)
        detailsContainer.addView(actScroll)

        // Title + meta card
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
        val metaParts = mutableListOf<String>()
        val views = videoDetails?.optString("view_count_text").takeUnless { it.isNullOrEmpty() || it == "null" }
            ?: videoSummary.optString("view_count_text").takeUnless { it.isEmpty() || it == "null" }
        val pub = videoDetails?.optString("published_text").takeUnless { it.isNullOrEmpty() || it == "null" }
            ?: videoSummary.optString("published_text").takeUnless { it.isEmpty() || it == "null" }
        val likeCnt = videoDetails?.optString("like_count_text").takeUnless { it.isNullOrEmpty() || it == "null" }
        if (views != null) metaParts.add(views)
        if (pub != null) metaParts.add(pub)
        if (likeCnt != null) metaParts.add("$likeCnt likes")
        if (metaParts.isNotEmpty()) {
            titleCard.addView(spaceH(dp(4)))
            titleCard.addView(TextView(this).apply {
                text = metaParts.joinToString(" · ")
                textSize = 12f
                setTextColor(p.textSecondary)
            })
        }

        // Channel row + Subscribe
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
                    if (chId.isNotEmpty()) {
                        startActivity(Intent(this@PlayerActivity, ChannelActivity::class.java).putExtra("channel_id", chId))
                    }
                }
            }
            chInfo.addView(TextView(this).apply {
                text = chName
                textSize = 13.5f
                setTypeface(null, Typeface.BOLD)
                setTextColor(if (WatchkittyCore.isLightTheme) p.frame else p.accent)
            })
            if (subText.isNotEmpty()) {
                chInfo.addView(TextView(this).apply {
                    text = subText
                    textSize = 11f
                    setTextColor(p.textMuted)
                })
            }
            chRow.addView(chInfo, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
            if (chId.isNotEmpty()) {
                chRow.addView(chipBtn(if (isSubscribed) "Subscribed" else "Subscribe", active = !isSubscribed) {
                    toggleSubscribe(chId, chName, subText)
                })
            }
            titleCard.addView(chRow)
        }

        // Expandable description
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

        // Chapters section
        if (chaptersList.isNotEmpty()) {
            detailsContainer.addView(sectionLabel("Chapters (${chaptersList.size})"))
            val chapScroll = HorizontalScrollView(this).apply { isHorizontalScrollBarEnabled = false }
            val chapRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
            for ((title, startSec) in chaptersList) {
                chapRow.addView(chipBtn("${WatchkittyCore.formatDuration(startSec.toLong()).ifEmpty { "0:00" }} · $title") {
                    player?.seekTo((startSec * 1000.0).toLong())
                    showHud(title)
                })
                chapRow.addView(spaceW(dp(6)))
            }
            chapScroll.addView(chapRow)
            detailsContainer.addView(chapScroll)
        }

        // Comments section
        detailsContainer.addView(sectionLabel("Comments (${commentsList.size})"))
        if (commentsList.isEmpty()) {
            detailsContainer.addView(TextView(this).apply {
                text = "No comments loaded."
                textSize = 12f
                setTextColor(p.textMuted)
                setPadding(0, 0, 0, dp(8))
            })
        } else {
            val cmtBox = LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                background = cardDrawable()
                setPadding(dp(12), dp(8), dp(12), dp(8))
            }
            val limit = minOf(commentsList.size, 15)
            for (i in 0 until limit) {
                val c = commentsList[i]
                cmtBox.addView(TextView(this).apply {
                    val pubT = c.optString("published_text", "").takeIf { it != "null" }.orEmpty()
                    val lk = c.optString("like_count_text", "").takeIf { it != "null" }.orEmpty()
                    text = listOfNotNull(c.optString("author_name"), pubT.ifEmpty { null }, lk.ifEmpty { null }?.let { "$it likes" }).joinToString(" · ")
                    textSize = 11.5f
                    setTypeface(null, Typeface.BOLD)
                    setTextColor(if (WatchkittyCore.isLightTheme) p.frame else p.accent)
                })
                cmtBox.addView(TextView(this).apply {
                    text = c.optString("text", "")
                    textSize = 12.5f
                    setTextColor(p.textPrimary)
                    setPadding(0, dp(2), 0, dp(8))
                })
            }
            detailsContainer.addView(cmtBox)
        }

        // Up next / Related section
        if (relatedVideos.isNotEmpty()) {
            detailsContainer.addView(sectionLabel("Up next"))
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
        setPadding(0, dp(14), 0, dp(6))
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
        val tw = dp(122)
        val th = dp(68)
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
        row.addView(thumb, LinearLayout.LayoutParams(tw, th))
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
            val c = PlayerHolder.addToQueue(v)
            Toast.makeText(this, "Queued ($c)", Toast.LENGTH_SHORT).show()
        })
        return row
    }

    private fun showQualityDialog() {
        val options = mutableListOf("2160p", "1440p", "1080p", "720p", "480p", "360p", "Audio only")
        AlertDialog.Builder(this)
            .setTitle("Select Quality")
            .setItems(options.toTypedArray()) { _, which ->
                val sel = options[which]
                if (sel == "Audio only") {
                    if (!audioOnlyMode) toggleAudioOnlyMode()
                } else {
                    audioOnlyMode = false
                    PlayerHolder.audioOnlyMode = false
                    selectedQualityOverride = sel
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
                currentStreams?.let {
                    applyMediaSource(it, (player?.currentPosition ?: 0L) / 1000.0)
                }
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
                val w = playerView.width.coerceAtLeast(1).toFloat()
                val frac = e.x / w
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
                val action = gc?.optString("long_press", "SpeedBurst2x") ?: "SpeedBurst2x"
                executeGestureAction(action, isLongPress = true)
            }
        })

        playerView.setOnTouchListener { _, event ->
            if (event.actionMasked == MotionEvent.ACTION_DOWN &&
                playerView.isControllerFullyVisible &&
                event.y > playerView.height - dp(80)
            ) {
                return@setOnTouchListener false
            }

            gestureDetector.onTouchEvent(event)
            val gc = prefs.optJSONObject("gesture_config")
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    downX = event.x; downY = event.y
                    lastDragX = event.x; lastDragY = event.y
                    dragMode = DragMode.NONE
                    dragSeekTargetMs = player?.currentPosition ?: 0L
                }
                MotionEvent.ACTION_MOVE -> {
                    val dx = event.x - downX
                    val dy = event.y - downY
                    if (dragMode == DragMode.NONE && (abs(dx) > touchSlop || abs(dy) > touchSlop)) {
                        dragMode = if (abs(dx) > abs(dy)) DragMode.HORIZONTAL
                        else if (downX < playerView.width / 2f) DragMode.VERTICAL_LEFT
                        else DragMode.VERTICAL_RIGHT
                    }
                    val stepDx = event.x - lastDragX
                    val stepDy = lastDragY - event.y
                    lastDragX = event.x; lastDragY = event.y
                    when (dragMode) {
                        DragMode.HORIZONTAL -> {
                            val hAction = gc?.optString("horizontal_swipe", "Seek") ?: "Seek"
                            val exo = player
                            if (hAction == "Seek" && exo != null && exo.duration > 0) {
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
                        preBurstSpeed = null
                        isLongPressBurst = false
                        currentSpeed = restore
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
                val lp = window.attributes
                lp.screenBrightness = brightnessFrac
                window.attributes = lp
                showHud("Brightness ${(brightnessFrac * 100).toInt()}%")
            }
            "Volume" -> {
                val am = getSystemService(Context.AUDIO_SERVICE) as AudioManager
                val max = am.getStreamMaxVolume(AudioManager.STREAM_MUSIC).coerceAtLeast(1)
                val cur = am.getStreamVolume(AudioManager.STREAM_MUSIC)
                val threshold = h * 0.04f
                if (abs(stepDy) > 1f) {
                    val delta = (stepDy / threshold).toInt().let {
                        if (it == 0 && abs(stepDy) > 4f) (if (stepDy > 0) 1 else -1) else it
                    }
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
        val gc = prefs.optJSONObject("gesture_config")
        val stepMs = (gc?.optInt("seek_step_seconds", 10) ?: 10).coerceAtLeast(1) * 1000L
        when (action) {
            "TogglePause" -> {
                exo.playWhenReady = !exo.playWhenReady
                showHud(if (exo.playWhenReady) "Playing" else "Paused")
            }
            "SeekBackward" -> {
                exo.seekTo((exo.currentPosition - stepMs).coerceAtLeast(0L))
                showHud("-${stepMs / 1000}s")
            }
            "SeekForward" -> {
                exo.seekTo((exo.currentPosition + stepMs).coerceAtMost(exo.duration.coerceAtLeast(0L)))
                showHud("+${stepMs / 1000}s")
            }
            "ToggleMute" -> {
                if (exo.volume > 0f) {
                    preMuteVolume = exo.volume
                    exo.volume = 0f
                    showHud("Muted")
                } else {
                    exo.volume = if (preMuteVolume > 0f) preMuteVolume else 1f
                    showHud("Unmuted")
                }
            }
            "ManualSkip" -> {
                manualSkipCurrent()
                showHud("Skipped segment")
            }
            "ToggleAudioOnly" -> toggleAudioOnlyMode()
            "SpeedBurst2x" -> {
                if (isLongPress) {
                    if (!isLongPressBurst) {
                        preBurstSpeed = currentSpeed
                        isLongPressBurst = true
                        currentSpeed = 2.0f
                        exo.playbackParameters = PlaybackParameters(2.0f)
                        showHud("2.0x speed")
                    }
                } else {
                    val next = if (abs(currentSpeed - 2.0f) < 0.05f) 1.0f else 2.0f
                    currentSpeed = next
                    exo.playbackParameters = PlaybackParameters(next)
                    renderDetailsSheet()
                    showHud("Speed ${next}x")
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

    /** Audit bug fix: reset SponsorBlock segments, saved state, chapters, comments & captions when switching video! */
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
        commentsList = emptyList()
        chaptersList = emptyList()
        relatedVideos = emptyList()
        refreshAttempted = false
        lastSavedPos = 0.0

        renderDetailsSheet()
        showHud("Up next: ${next.optString("title", "")}")
        loadVideoData(resumingSame = false)
    }

    private fun playNextAuto() {
        val next = PlayerHolder.nextInQueue() ?: relatedVideos.firstOrNull()
        if (next != null) switchToVideo(next) else showHud("End of queue")
    }

    private fun playPrev() {
        val prev = PlayerHolder.prevInQueue()
        if (prev != null) switchToVideo(prev)
    }

    private fun updateAudioOnlyUi() {
        audioOnlyCard.visibility = if (audioOnlyMode) View.VISIBLE else View.GONE
        audioCardTitle.text = videoSummary.optString("title", "")
        audioCardSub.text = videoSummary.optString("channel_name", "")
        if (audioOnlyMode) playerView.showController()
    }

    private fun toggleAudioOnlyMode() {
        val exo = player ?: return
        val resumeSec = exo.currentPosition / 1000.0
        audioOnlyMode = !audioOnlyMode
        PlayerHolder.audioOnlyMode = audioOnlyMode
        updateAudioOnlyUi()
        renderDetailsSheet()
        showHud(if (audioOnlyMode) "Audio-only ON (no video fetched)" else "Video + Audio mode")
        loadStreams(forceRefresh = false, resumeSec = resumeSec)
        if (backgroundPlayEnabled) startBgServiceSafely()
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
        val prefQ = selectedQualityOverride ?: prefs.optString("default_quality", "720p")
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
        val preferred = if (audioOnlyMode) "audio" else (selectedQualityOverride ?: prefs.optString("default_quality", "720p"))
        setStatus(if (audioOnlyMode) "Resolving audio-only stream…" else "Resolving streams…")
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

        val dsf = DefaultHttpDataSource.Factory()
            .setUserAgent("Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15")
            .setDefaultRequestProperties(mapOf("Referer" to "https://www.youtube.com/"))
            .setConnectTimeoutMs(15_000)
            .setReadTimeoutMs(15_000)
            .setAllowCrossProtocolRedirects(true)

        var mediaSource = if (audioOnlyMode) {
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

        // Optional external YouTube captions (`timedtext`) merged cleanly via SingleSampleMediaSource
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
            val subSrc = SingleSampleMediaSource.Factory(dsf).createMediaSource(subCfg, C.TIME_UNSET)
            mediaSource = MergingMediaSource(mediaSource, subSrc)
        }

        exo.setMediaSource(mediaSource)
        exo.prepare()
        if (resumeSec > 2.0) exo.seekTo((resumeSec * 1000.0).toLong())
        exo.playWhenReady = true
        setStatus("")
        if (backgroundPlayEnabled) startBgServiceSafely()
    }

    private fun startBgServiceSafely() {
        try { BackgroundPlaybackService.startOrUpdate(this) } catch (_: Exception) {}
    }

    private fun evaluateSponsorBlockAndProgress() {
        val exo = player ?: return
        val posSec = exo.currentPosition / 1000.0
        val durSec = (exo.duration.coerceAtLeast(0L)) / 1000.0
        sponsorBar.positionSec = posSec
        if (durSec > 0.0) sponsorBar.durationSec = durSec
        sponsorBar.invalidate()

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
        if (inSeg != null) {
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
        val speeds = listOf(0.75f, 1.0f, 1.25f, 1.5f, 1.75f, 2.0f)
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
                KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE -> {
                    exo.playWhenReady = !exo.playWhenReady
                    return true
                }
                KeyEvent.KEYCODE_MEDIA_FAST_FORWARD, KeyEvent.KEYCODE_DPAD_RIGHT -> {
                    if (isLandscapeNow() && !playerView.isControllerFullyVisible) {
                        exo.seekTo((exo.currentPosition + 10_000L).coerceAtMost(exo.duration.coerceAtLeast(0L)))
                        return true
                    }
                }
                KeyEvent.KEYCODE_MEDIA_REWIND, KeyEvent.KEYCODE_DPAD_LEFT -> {
                    if (isLandscapeNow() && !playerView.isControllerFullyVisible) {
                        exo.seekTo((exo.currentPosition - 10_000L).coerceAtLeast(0L))
                        return true
                    }
                }
                KeyEvent.KEYCODE_DPAD_CENTER -> {
                    if (isLandscapeNow() && !playerView.isControllerFullyVisible) {
                        playerView.showController()
                        return true
                    }
                }
            }
        }
        return super.onKeyDown(keyCode, event)
    }

    override fun onPause() {
        super.onPause()
        saveProgressNow()
        if (backgroundPlayEnabled && player?.playWhenReady == true) {
            startBgServiceSafely()
        } else if (!backgroundPlayEnabled) {
            player?.pause()
        }
    }

    override fun onDestroy() {
        uiHandler.removeCallbacks(tickRunnable)
        uiHandler.removeCallbacks(hideHudRunnable)
        saveProgressNow()
        playerListener?.let { player?.removeListener(it) }
        playerListener = null
        playerView.player = null
        if (!backgroundPlayEnabled && isFinishing) {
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
