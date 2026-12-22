package com.watchkitty.app

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.app.AlertDialog
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Typeface
import android.media.AudioManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.GestureDetector
import android.view.Gravity
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.view.WindowManager
import android.widget.Button
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.PlaybackParameters
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.hls.HlsMediaSource
import androidx.media3.exoplayer.source.MergingMediaSource
import androidx.media3.exoplayer.source.ProgressiveMediaSource
import androidx.media3.ui.PlayerView
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import kotlin.math.abs

/**
 * Native Watchkitty Android / Android TV player powered by Media3 ExoPlayer (minSdk 21).
 * Features:
 * - Background playback via PlayerHolder + BackgroundPlaybackService foreground notification
 * - True Audio-only data-saver mode (fetches ONLY the audio stream; video stream is never loaded)
 * - Download options: Video + Audio (native MediaMuxer merge), Video only, Audio only
 * - Customizable touch gestures (double-tap left/center/right, long-press, vertical brightness/volume, horizontal seek)
 * - SponsorBlock auto-skip, manual skip button, and seekbar segment overlay
 * - Expired URL recovery and full Android TV D-pad / remote media key support
 */
@OptIn(UnstableApi::class)
class PlayerActivity : Activity() {
    private val uiHandler = Handler(Looper.getMainLooper())
    private var player: ExoPlayer? = null
    private var playerListener: Player.Listener? = null
    private lateinit var playerView: PlayerView
    private lateinit var audioOnlyCard: LinearLayout
    private lateinit var audioCardTitle: TextView
    private lateinit var audioCardSub: TextView
    private lateinit var audioCardInfo: TextView
    private lateinit var titleOverlay: TextView
    private lateinit var statusOverlay: TextView
    private lateinit var gestureHud: TextView
    private lateinit var sponsorBar: SponsorSegmentBarView
    private lateinit var skipBtn: Button
    private lateinit var audioBtn: Button
    private lateinit var dlBtn: Button
    private lateinit var autoplayBtn: Button
    private lateinit var speedBtn: Button
    private lateinit var saveBtn: Button
    private var relatedVideos: List<JSONObject> = emptyList()

    private lateinit var videoSummary: JSONObject
    private var videoId: String = ""
    private var prefs: JSONObject = JSONObject()
    private var sbPrefs: JSONObject = JSONObject()
    private var segments: MutableList<SkipSeg> = mutableListOf()
    private val skippedUuids = mutableSetOf<String>()
    private var currentSpeed = 1.0f
    private var preBurstSpeed: Float? = null
    private var preMuteVolume = 1.0f
    private var refreshAttempted = false
    private var lastSavedPos = 0.0
    private var isSaved = false
    private var audioOnlyMode = false
    private var backgroundPlayEnabled = true

    // Gesture tracking state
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
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        touchSlop = ViewConfiguration.get(this).scaledTouchSlop

        val raw = intent.getStringExtra("video_json") ?: "{}"
        videoSummary = JSONObject(raw)
        videoId = videoSummary.optString("id", "")

        val curAttr = window.attributes.screenBrightness
        brightnessFrac = if (curAttr in 0f..1f) curAttr else 0.6f

        setContentView(buildUi())
        setupGestures()

        if (videoId.isEmpty()) {
            statusOverlay.text = "Invalid video ID"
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
                    statusOverlay.text = "Stream URL expired — refreshing…"
                    loadStreams(forceRefresh = true, resumeSec = exo.currentPosition / 1000.0)
                } else {
                    statusOverlay.text = "Playback error: $msg"
                }
            }

            override fun onPlaybackStateChanged(state: Int) {
                if (state == Player.STATE_BUFFERING) {
                    statusOverlay.text = "Buffering…"
                } else if (state == Player.STATE_READY) {
                    statusOverlay.text = ""
                    sponsorBar.durationSec = (exo.duration.coerceAtLeast(0L)) / 1000.0
                    sponsorBar.invalidate()
                } else if (state == Player.STATE_ENDED) {
                    saveProgressNow()
                    if (PlayerHolder.autoplayEnabled) {
                        playNextAuto()
                    }
                }
                if (backgroundPlayEnabled && state != Player.STATE_IDLE) {
                    startBgServiceSafely()
                }
            }
        }
        playerListener = listener
        exo.addListener(listener)

        WatchkittyCore.executor.execute {
            WatchkittyCore.ensureInit(this)
            prefs = WatchkittyCore.loadPreferences().getOrNull() ?: JSONObject()
            sbPrefs = WatchkittyCore.loadSponsorBlockPrefs().getOrNull() ?: JSONObject()
            backgroundPlayEnabled = prefs.optBoolean("background_play", true)
            PlayerHolder.backgroundPlayEnabled = backgroundPlayEnabled
            PlayerHolder.autoplayEnabled = prefs.optBoolean("autoplay_next", true)
            audioOnlyMode = if (resumingSame) {
                PlayerHolder.audioOnlyMode
            } else {
                prefs.optBoolean("audio_only_mode", false)
            }
            PlayerHolder.audioOnlyMode = audioOnlyMode

            val savedList = WatchkittyCore.listSavedVideos().getOrNull() ?: JSONArray()
            for (i in 0 until savedList.length()) {
                if (savedList.getJSONObject(i).optString("video_id") == videoId) {
                    isSaved = true
                    break
                }
            }
            WatchkittyCore.recordWatch(videoSummary, 0.0)
            val resumeSec = if (!resumingSame && prefs.optBoolean("resume_playback", true)) {
                WatchkittyCore.getProgress(videoId).getOrNull()?.optDouble("position_seconds", 0.0) ?: 0.0
            } else 0.0

            val segArr = if (prefs.optBoolean("sponsorblock_enabled", true)) {
                WatchkittyCore.fetchSponsorSegments(videoId).getOrNull() ?: JSONArray()
            } else JSONArray()

            val parsed = mutableListOf<SkipSeg>()
            for (i in 0 until segArr.length()) {
                val o = segArr.getJSONObject(i)
                parsed.add(
                    SkipSeg(
                        uuid = o.optString("uuid"),
                        start = o.optDouble("start", 0.0),
                        end = o.optDouble("end", 0.0),
                        category = o.optString("category", "Sponsor")
                    )
                )
            }

            val detailsObj = WatchkittyCore.getVideoDetails(videoId).getOrNull()
            val relArr = detailsObj?.optJSONArray("related_videos")
            val relList = mutableListOf<JSONObject>()
            if (relArr != null) {
                for (i in 0 until relArr.length()) {
                    relList.add(relArr.getJSONObject(i))
                }
            }

            uiHandler.post {
                relatedVideos = relList
                segments = parsed
                sponsorBar.segments = parsed
                sponsorBar.invalidate()
                saveBtn.text = if (isSaved) "Saved" else "Save"
                autoplayBtn.text = if (PlayerHolder.autoplayEnabled) "Autoplay: ON" else "Autoplay: OFF"
                speedBtn.text = "${currentSpeed}x"
                updateAudioOnlyUi()
                PlayerHolder.currentVideoJson = videoSummary
                if (resumingSame) {
                    statusOverlay.text = ""
                    if (backgroundPlayEnabled) startBgServiceSafely()
                } else {
                    loadStreams(forceRefresh = false, resumeSec = resumeSec)
                }
            }
        }
        uiHandler.postDelayed(tickRunnable, 400L)
    }

    private fun dp(v: Int): Int = (v * resources.displayMetrics.density).toInt()

    private fun buildUi(): View {
        val frame = FrameLayout(this).apply {
            setBackgroundColor(Color.BLACK)
        }
        playerView = PlayerView(this).apply {
            useController = true
            setShowBuffering(PlayerView.SHOW_BUFFERING_WHEN_PLAYING)
        }
        frame.addView(playerView, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))

        // Audio-only data saver card shown when video stream is NOT fetched
        audioOnlyCard = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER
            setBackgroundColor(Color.parseColor("#151B19"))
            setPadding(dp(28), dp(28), dp(28), dp(28))
            visibility = View.GONE
        }
        audioOnlyCard.addView(TextView(this).apply {
            text = "AUDIO-ONLY DATA SAVER"
            textSize = 12f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.parseColor("#7CBBB3"))
            gravity = Gravity.CENTER
        })
        audioCardTitle = TextView(this).apply {
            text = videoSummary.optString("title", "")
            textSize = 20f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.parseColor("#EFE7D8"))
            gravity = Gravity.CENTER
            setPadding(0, dp(10), 0, dp(6))
        }
        audioCardSub = TextView(this).apply {
            text = videoSummary.optString("channel_name", "")
            textSize = 14f
            setTextColor(Color.parseColor("#C3B8A4"))
            gravity = Gravity.CENTER
        }
        audioCardInfo = TextView(this).apply {
            text = "Only the audio stream is fetched. Zero video data downloaded."
            textSize = 12f
            setTextColor(Color.parseColor("#8F9E96"))
            gravity = Gravity.CENTER
            setPadding(0, dp(10), 0, 0)
        }
        audioOnlyCard.addView(audioCardTitle)
        audioOnlyCard.addView(audioCardSub)
        audioOnlyCard.addView(audioCardInfo)
        frame.addView(audioOnlyCard, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))

        // Top overlay bar (scrollable horizontally for narrow old phones)
        val topScroll = HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
            setBackgroundColor(Color.parseColor("#88000000"))
        }
        val topBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(10), dp(6), dp(10), dp(6))
        }
        titleOverlay = TextView(this).apply {
            text = videoSummary.optString("title", "Loading…")
            textSize = 14f
            setTextColor(Color.WHITE)
            maxLines = 1
            maxWidth = dp(280)
            setPadding(0, 0, dp(10), 0)
        }
        val prevBtn = miniBtn("Prev") { playPrev() }
        val nextBtn = miniBtn("Next") { playNextAuto() }
        autoplayBtn = miniBtn("Autoplay") { toggleAutoplay() }
        audioBtn = miniBtn("Audio only") { toggleAudioOnlyMode() }
        dlBtn = miniBtn("Download") { showDownloadDialog() }
        speedBtn = miniBtn("1.0x") { cycleSpeed() }
        saveBtn = miniBtn("Save") { toggleSave() }
        val backBtn = miniBtn("Back") { finish() }

        topBar.addView(titleOverlay)
        topBar.addView(prevBtn)
        topBar.addView(spaceW(dp(5)))
        topBar.addView(nextBtn)
        topBar.addView(spaceW(dp(5)))
        topBar.addView(autoplayBtn)
        topBar.addView(spaceW(dp(5)))
        topBar.addView(audioBtn)
        topBar.addView(spaceW(dp(5)))
        topBar.addView(dlBtn)
        topBar.addView(spaceW(dp(5)))
        topBar.addView(speedBtn)
        topBar.addView(spaceW(dp(5)))
        topBar.addView(saveBtn)
        topBar.addView(spaceW(dp(5)))
        topBar.addView(backBtn)
        topScroll.addView(topBar)
        frame.addView(topScroll, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.TOP))

        statusOverlay = TextView(this).apply {
            text = "Resolving streams via Rust InnerTube core…"
            textSize = 13f
            setTextColor(Color.parseColor("#7CBBB3"))
            setBackgroundColor(Color.parseColor("#AA0E1116"))
            setPadding(dp(12), dp(6), dp(12), dp(6))
        }
        frame.addView(statusOverlay, FrameLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.CENTER))

        gestureHud = TextView(this).apply {
            textSize = 15f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.WHITE)
            setBackgroundColor(Color.parseColor("#CC0E1116"))
            setPadding(dp(16), dp(10), dp(16), dp(10))
            visibility = View.GONE
        }
        val hudLp = FrameLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.CENTER).apply {
            bottomMargin = dp(48)
        }
        frame.addView(gestureHud, hudLp)

        skipBtn = Button(this).apply {
            text = "Skip segment"
            isAllCaps = false
            visibility = View.GONE
            setTextColor(Color.parseColor("#151B19"))
            setBackgroundColor(Color.parseColor("#7CBBB3"))
            setPadding(dp(16), dp(8), dp(16), dp(8))
            isFocusable = true
            setOnClickListener { manualSkipCurrent() }
        }
        val skipLp = FrameLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM or Gravity.END).apply {
            bottomMargin = dp(76)
            rightMargin = dp(18)
        }
        frame.addView(skipBtn, skipLp)

        sponsorBar = SponsorSegmentBarView(this)
        val barLp = FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(6), Gravity.BOTTOM).apply {
            bottomMargin = dp(2)
        }
        frame.addView(sponsorBar, barLp)
        return frame
    }

    private fun spaceW(px: Int): View = View(this).apply {
        layoutParams = LinearLayout.LayoutParams(px, 1)
    }

    private fun miniBtn(label: String, onClick: () -> Unit): Button = Button(this).apply {
        text = label
        isAllCaps = false
        textSize = 12f
        setTextColor(Color.WHITE)
        setBackgroundResource(R.drawable.focus_btn_bg)
        setPadding(dp(9), dp(4), dp(9), dp(4))
        isFocusable = true
        setOnClickListener { onClick() }
    }

    private fun showHud(msg: String) {
        gestureHud.text = msg
        gestureHud.visibility = View.VISIBLE
        uiHandler.removeCallbacks(hideHudRunnable)
        uiHandler.postDelayed(hideHudRunnable, 900L)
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
            // Leave bottom scrub/controller area untouched when controller is visible
            if (event.actionMasked == MotionEvent.ACTION_DOWN &&
                playerView.isControllerFullyVisible &&
                event.y > playerView.height - dp(96)
            ) {
                return@setOnTouchListener false
            }

            gestureDetector.onTouchEvent(event)

            val gc = prefs.optJSONObject("gesture_config")
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    downX = event.x
                    downY = event.y
                    lastDragX = event.x
                    lastDragY = event.y
                    dragMode = DragMode.NONE
                    dragSeekTargetMs = player?.currentPosition ?: 0L
                }
                MotionEvent.ACTION_MOVE -> {
                    val dx = event.x - downX
                    val dy = event.y - downY
                    if (dragMode == DragMode.NONE && (abs(dx) > touchSlop || abs(dy) > touchSlop)) {
                        dragMode = if (abs(dx) > abs(dy)) {
                            DragMode.HORIZONTAL
                        } else if (downX < playerView.width / 2f) {
                            DragMode.VERTICAL_LEFT
                        } else {
                            DragMode.VERTICAL_RIGHT
                        }
                    }

                    val stepDx = event.x - lastDragX
                    val stepDy = lastDragY - event.y // positive = swipe up
                    lastDragX = event.x
                    lastDragY = event.y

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
                        DragMode.VERTICAL_LEFT -> {
                            val vAction = gc?.optString("vertical_swipe_left", "Brightness") ?: "Brightness"
                            applyVerticalGesture(vAction, stepDy)
                        }
                        DragMode.VERTICAL_RIGHT -> {
                            val vAction = gc?.optString("vertical_swipe_right", "Volume") ?: "Volume"
                            applyVerticalGesture(vAction, stepDy)
                        }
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
                        speedBtn.text = "${restore}x"
                        showHud("Speed ${restore}x")
                    }
                    if (dragMode == DragMode.HORIZONTAL) {
                        val hAction = gc?.optString("horizontal_swipe", "Seek") ?: "Seek"
                        if (hAction == "Seek") {
                            player?.seekTo(dragSeekTargetMs)
                        }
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
                val target = (exo.currentPosition - stepMs).coerceAtLeast(0L)
                exo.seekTo(target)
                showHud("-${stepMs / 1000}s")
            }
            "SeekForward" -> {
                val target = (exo.currentPosition + stepMs).coerceAtMost(exo.duration.coerceAtLeast(0L))
                exo.seekTo(target)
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
                        speedBtn.text = "2.0x"
                        showHud("2.0x speed")
                    }
                } else {
                    val next = if (abs(currentSpeed - 2.0f) < 0.05f) 1.0f else 2.0f
                    currentSpeed = next
                    exo.playbackParameters = PlaybackParameters(next)
                    speedBtn.text = "${next}x"
                    showHud("Speed ${next}x")
                }
            }
        }
    }

    private fun toggleAutoplay() {
        PlayerHolder.autoplayEnabled = !PlayerHolder.autoplayEnabled
        autoplayBtn.text = if (PlayerHolder.autoplayEnabled) "Autoplay: ON" else "Autoplay: OFF"
        prefs.put("autoplay_next", PlayerHolder.autoplayEnabled)
        WatchkittyCore.executor.execute { WatchkittyCore.savePreferences(prefs) }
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
        skippedUuids.clear()
        refreshAttempted = false
        lastSavedPos = 0.0
        showHud("Up next: ${next.optString("title", "")}")
        loadStreams(forceRefresh = false, resumeSec = 0.0)
        WatchkittyCore.executor.execute {
            WatchkittyCore.recordWatch(next, 0.0)
            val detailsObj = WatchkittyCore.getVideoDetails(videoId).getOrNull()
            val relArr = detailsObj?.optJSONArray("related_videos")
            val relList = mutableListOf<JSONObject>()
            if (relArr != null) {
                for (i in 0 until relArr.length()) relList.add(relArr.getJSONObject(i))
            }
            uiHandler.post { relatedVideos = relList }
        }
    }

    private fun playNextAuto() {
        val next = PlayerHolder.nextInQueue() ?: relatedVideos.firstOrNull()
        if (next != null) {
            switchToVideo(next)
        } else {
            showHud("End of queue")
        }
    }

    private fun playPrev() {
        val prev = PlayerHolder.prevInQueue()
        if (prev != null) {
            switchToVideo(prev)
        }
    }

    private fun updateAudioOnlyUi() {
        audioBtn.text = if (audioOnlyMode) "Audio ON" else "Audio only"
        audioOnlyCard.visibility = if (audioOnlyMode) View.VISIBLE else View.GONE
        audioCardTitle.text = videoSummary.optString("title", "")
        audioCardSub.text = videoSummary.optString("channel_name", "")
        if (audioOnlyMode) {
            playerView.showController()
        }
    }

    private fun toggleAudioOnlyMode() {
        val exo = player ?: return
        val resumeSec = exo.currentPosition / 1000.0
        audioOnlyMode = !audioOnlyMode
        PlayerHolder.audioOnlyMode = audioOnlyMode
        updateAudioOnlyUi()
        showHud(if (audioOnlyMode) "Audio-only ON (no video fetched)" else "Video + Audio mode")
        loadStreams(forceRefresh = false, resumeSec = resumeSec)
        if (backgroundPlayEnabled) startBgServiceSafely()
    }

    private fun showDownloadDialog() {
        val items = arrayOf(
            "Video + Audio (best merged MP4)",
            "Video only (no audio track)",
            "Audio only (smallest size)"
        )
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
        val prefQ = prefs.optString("default_quality", "720p")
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
                        uiHandler.post {
                            Toast.makeText(this, "Downloaded: ${File(outputPath).name}", Toast.LENGTH_LONG).show()
                        }
                    } else {
                        uiHandler.post {
                            Toast.makeText(
                                this,
                                "Downloaded separate video & audio tracks (MediaMuxer unsupported for codec).",
                                Toast.LENGTH_LONG
                            ).show()
                        }
                    }
                } else {
                    uiHandler.post {
                        Toast.makeText(this, "Downloaded: ${File(filePath).name}", Toast.LENGTH_LONG).show()
                    }
                }
            }.onFailure { err ->
                uiHandler.post {
                    Toast.makeText(this, "Download failed: ${err.message}", Toast.LENGTH_LONG).show()
                }
            }
        }
    }

    private fun loadStreams(forceRefresh: Boolean, resumeSec: Double) {
        val preferred = if (audioOnlyMode) "audio" else prefs.optString("default_quality", "720p")
        statusOverlay.text = if (audioOnlyMode) "Resolving audio-only stream…" else "Resolving streams via Rust InnerTube core…"
        WatchkittyCore.executor.execute {
            val res = WatchkittyCore.resolveStreams(videoId, preferred, forceRefresh)
            uiHandler.post {
                res.onSuccess { streams ->
                    val exo = player ?: return@post
                    val videoUrl = streams.optString("video_url", "")
                    val audioUrl = if (streams.isNull("audio_url")) "" else streams.optString("audio_url", "")
                    val hlsUrl = if (streams.isNull("hls_manifest_url")) "" else streams.optString("hls_manifest_url", "")

                    val dataSourceFactory = DefaultHttpDataSource.Factory()
                        .setUserAgent("Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15")
                        .setDefaultRequestProperties(mapOf("Referer" to "https://www.youtube.com/"))
                        .setAllowCrossProtocolRedirects(true)

                    val mediaSource = if (audioOnlyMode) {
                        // In audio-only mode, `select_best_pair` places the audio-only URL in `video_url`
                        // and leaves `audio_url` null — zero video stream is requested or downloaded!
                        val aFmt = streams.optJSONObject("audio_format")
                        val br = aFmt?.optLong("bitrate", 0L)?.div(1000L) ?: 0L
                        val codec = aFmt?.optString("codec", "audio") ?: "audio"
                        audioCardInfo.text = "Streaming audio only ($codec${if (br > 0) " · ${br}kbps" else ""}) — video stream NOT fetched."
                        ProgressiveMediaSource.Factory(dataSourceFactory)
                            .createMediaSource(MediaItem.fromUri(Uri.parse(videoUrl)))
                    } else if (videoUrl.contains(".m3u8") || (videoUrl.isEmpty() && hlsUrl.isNotEmpty())) {
                        HlsMediaSource.Factory(dataSourceFactory)
                            .createMediaSource(MediaItem.fromUri(Uri.parse(if (videoUrl.isNotEmpty()) videoUrl else hlsUrl)))
                    } else if (audioUrl.isNotEmpty()) {
                        val vSrc = ProgressiveMediaSource.Factory(dataSourceFactory)
                            .createMediaSource(MediaItem.fromUri(Uri.parse(videoUrl)))
                        val aSrc = ProgressiveMediaSource.Factory(dataSourceFactory)
                            .createMediaSource(MediaItem.fromUri(Uri.parse(audioUrl)))
                        MergingMediaSource(vSrc, aSrc)
                    } else {
                        ProgressiveMediaSource.Factory(dataSourceFactory)
                            .createMediaSource(MediaItem.fromUri(Uri.parse(videoUrl)))
                    }

                    exo.setMediaSource(mediaSource)
                    exo.prepare()
                    if (resumeSec > 2.0) {
                        exo.seekTo((resumeSec * 1000.0).toLong())
                    }
                    exo.playWhenReady = true
                    statusOverlay.text = ""
                    if (backgroundPlayEnabled) startBgServiceSafely()
                }.onFailure { err ->
                    statusOverlay.text = "Failed to load stream: ${err.message}"
                }
            }
        }
    }

    private fun startBgServiceSafely() {
        try {
            BackgroundPlaybackService.startOrUpdate(this)
        } catch (_: Exception) {}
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
            WatchkittyCore.executor.execute {
                WatchkittyCore.saveProgress(videoId, posSec, durSec)
            }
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
        speedBtn.text = "${currentSpeed}x"
    }

    private fun toggleSave() {
        isSaved = !isSaved
        saveBtn.text = if (isSaved) "Saved" else "Save"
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

    // Full Android TV remote & hardware media key support
    override fun onKeyDown(keyCode: Int, event: KeyEvent?): Boolean {
        val exo = player
        if (exo != null) {
            when (keyCode) {
                KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE -> {
                    exo.playWhenReady = !exo.playWhenReady
                    return true
                }
                KeyEvent.KEYCODE_MEDIA_FAST_FORWARD, KeyEvent.KEYCODE_DPAD_RIGHT -> {
                    if (!playerView.isControllerFullyVisible) {
                        exo.seekTo((exo.currentPosition + 10_000L).coerceAtMost(exo.duration.coerceAtLeast(0L)))
                        return true
                    }
                }
                KeyEvent.KEYCODE_MEDIA_REWIND, KeyEvent.KEYCODE_DPAD_LEFT -> {
                    if (!playerView.isControllerFullyVisible) {
                        exo.seekTo((exo.currentPosition - 10_000L).coerceAtLeast(0L))
                        return true
                    }
                }
                KeyEvent.KEYCODE_DPAD_CENTER -> {
                    if (!playerView.isControllerFullyVisible) {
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

    /** Thin custom View drawing SponsorBlock segments and current playback progress. */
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
                    else -> Color.parseColor("#7CBBB3")
                }
                canvas.drawRect(sx, 0f, ex.coerceAtLeast(sx + 3f), h, paint)
            }

            paint.color = Color.parseColor("#7CBBB3")
            val px = ((positionSec / durationSec).coerceIn(0.0, 1.0) * w).toFloat()
            canvas.drawRect(px - 2f, 0f, px + 2f, h, paint)
        }
    }
}
