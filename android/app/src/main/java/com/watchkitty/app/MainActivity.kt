package com.watchkitty.app

import android.annotation.SuppressLint
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.ColorFilter
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PixelFormat
import android.graphics.RectF
import android.graphics.Typeface
import android.graphics.drawable.Drawable
import android.graphics.drawable.StateListDrawable
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.speech.RecognizerIntent
import android.text.Editable
import android.text.InputType
import android.text.TextUtils
import android.text.TextWatcher
import android.view.Gravity
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import androidx.annotation.OptIn
import androidx.media3.common.MediaItem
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
import kotlin.math.roundToInt

@OptIn(UnstableApi::class)
class MainActivity : Activity() {
    private val uiHandler = Handler(Looper.getMainLooper())
    private var isTv = false
    private var coreReady = false
    private var appliedLightTheme = false
    private var activeTab = "home"
    private var activeLibrarySubTab = "history"
    private var activeTopic = "All"
    private var searchExpanded = false
    private var searchGen = 0L
    private var suggestGen = 0L
    private var lastSearchQuery = ""
    private var lastSuggestions: List<String> = emptyList()
    private val VOICE_SEARCH_REQ = 402

    private lateinit var rootFrame: FrameLayout
    private lateinit var headerWrap: LinearLayout
    private lateinit var bottomNavBar: LinearLayout
    private lateinit var contentContainer: LinearLayout
    private lateinit var statusText: TextView
    private lateinit var searchBarRow: LinearLayout
    private lateinit var searchInput: EditText
    private lateinit var suggestionsScroll: HorizontalScrollView
    private lateinit var suggestionsRow: LinearLayout

    // Compact docked Audio-only mini-bar
    private lateinit var audioMiniBar: LinearLayout
    private lateinit var miniThumb: ImageView
    private lateinit var miniTitle: TextView
    private lateinit var miniSub: TextView
    private lateinit var miniPlayBtn: TextView

    // Draggable in-app Floating Video Miniplayer
    private lateinit var floatingCard: FrameLayout
    private lateinit var floatingPlayerView: PlayerView
    private lateinit var floatingPlayBtn: TextView
    private lateinit var floatingProgressFill: View
    private lateinit var floatingProgressTrack: View

    private val navTabViews = mutableMapOf<String, Pair<ImageView, TextView>>()
    private var pendingSuggestRunnable: Runnable? = null
    private var lastMiniThumbUrl = ""

    private val discoveryTopics = listOf(
        "All",
        "Rust programming",
        "Linux desktop",
        "Open source software",
        "Computer science lectures",
        "Blender animation",
        "Hardware engineering",
        "Documentaries 4K"
    )

    private val miniBarTick = object : Runnable {
        override fun run() {
            refreshMiniPlayers()
            uiHandler.postDelayed(this, 600L)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        isTv = WatchkittyCore.isTelevision(this)
        appliedLightTheme = WatchkittyCore.isLightTheme
        searchExpanded = isTv
        setContentView(buildRootLayout())

        statusText.text = "Initializing native Rust core…"
        WatchkittyCore.executor.execute {
            val initRes = WatchkittyCore.ensureInit(this)
            uiHandler.post {
                if (initRes.isFailure) {
                    statusText.text = "Core init failed: ${initRes.exceptionOrNull()?.message}"
                    statusText.setTextColor(WatchkittyCore.palette().danger)
                } else {
                    coreReady = true
                    val prefs = WatchkittyCore.loadPreferences().getOrNull()
                    if (prefs != null) {
                        PlayerHolder.backgroundPlayEnabled = prefs.optBoolean("background_play", true)
                        PlayerHolder.autoplayEnabled = prefs.optBoolean("autoplay_next", true)
                        val prefLight = prefs.optString("theme", "dark").equals("light", ignoreCase = true)
                        WatchkittyCore.isLightTheme = prefLight
                        if (prefLight != appliedLightTheme) {
                            rebuildUiPreservingState()
                            return@post
                        }
                    }
                    val modeLabel = if (isTv) "Android TV mode" else "mobile mode"
                    statusText.text = modeLabel
                    renderActiveTab()
                }
            }
        }
    }

    override fun onResume() {
        super.onResume()
        PlayerHolder.onRemoteStateChanged = {
            uiHandler.post { refreshMiniPlayers() }
        }
        PlayerHolder.onRemoteSwitchVideo = { next ->
            uiHandler.post {
                PlayerHolder.currentVideoJson = next
                switchMiniplayerStream(next, audioOnly = PlayerHolder.audioOnlyMode)
            }
        }
        PlayerHolder.onRemoteSwitchAudioOnly = {
            uiHandler.post { switchActivePlayerToAudioOnly() }
        }

        if (appliedLightTheme != WatchkittyCore.isLightTheme) {
            rebuildUiPreservingState()
        } else {
            WatchkittyCore.applySystemBarInsets(this, rootFrame, headerWrap, bottomNavBar)
            refreshMiniPlayers()
            if (coreReady && activeTab != "search") {
                renderActiveTab()
            }
        }
        uiHandler.removeCallbacks(miniBarTick)
        uiHandler.postDelayed(miniBarTick, 500L)
    }

    override fun onPause() {
        uiHandler.removeCallbacks(miniBarTick)
        pendingSuggestRunnable?.let { uiHandler.removeCallbacks(it) }
        // Detach video surface while another Activity (e.g. PlayerActivity) takes ownership
        if (::floatingPlayerView.isInitialized) {
            floatingPlayerView.player = null
        }
        super.onPause()
    }

    override fun onDestroy() {
        if (::floatingPlayerView.isInitialized) {
            floatingPlayerView.player = null
        }
        super.onDestroy()
    }

    private fun rebuildUiPreservingState() {
        val prevQuery = if (::searchInput.isInitialized) searchInput.text.toString() else lastSearchQuery
        appliedLightTheme = WatchkittyCore.isLightTheme
        navTabViews.clear()
        if (::floatingPlayerView.isInitialized) floatingPlayerView.player = null
        setContentView(buildRootLayout())
        if (prevQuery.isNotEmpty()) searchInput.setText(prevQuery)
        renderSuggestions(lastSuggestions)
        updateNavSelection()
        refreshMiniPlayers()
        if (coreReady) {
            val modeLabel = if (isTv) "Android TV mode" else "mobile mode"
            statusText.text = "libwatchkitty_core · $modeLabel"
            if (activeTab == "search" && prevQuery.isNotBlank()) runSearch(prevQuery)
            else renderActiveTab()
        }
    }

    private fun dp(value: Int): Int =
        (value * resources.displayMetrics.density).roundToInt()

    private fun pal(): WatchkittyCore.RetroPalette = WatchkittyCore.palette()

    private fun cardDrawable(fill: Int? = null, stroke: Int? = null, radiusDp: Int = 14): Drawable {
        val p = pal()
        val normal = WatchkittyCore.roundedCardDrawable(fill ?: p.surface, stroke ?: p.border, dp(radiusDp).toFloat(), dp(1).coerceAtLeast(1))
        val focused = WatchkittyCore.roundedCardDrawable(p.elevated, p.accent, dp(radiusDp).toFloat(), dp(2).coerceAtLeast(2))
        return StateListDrawable().apply {
            addState(intArrayOf(android.R.attr.state_focused), focused)
            addState(intArrayOf(android.R.attr.state_pressed), focused)
            addState(intArrayOf(), normal)
        }
    }

    private fun pillDrawable(active: Boolean, radiusDp: Int = 18): Drawable {
        val p = pal()
        val fill = if (active) p.frame else p.surface
        val stroke = if (active) p.frame else p.border
        val normal = WatchkittyCore.roundedCardDrawable(fill, stroke, dp(radiusDp).toFloat(), dp(1).coerceAtLeast(1))
        val focused = WatchkittyCore.roundedCardDrawable(if (active) p.frame else p.elevated, p.accent, dp(radiusDp).toFloat(), dp(2).coerceAtLeast(2))
        return StateListDrawable().apply {
            addState(intArrayOf(android.R.attr.state_focused), focused)
            addState(intArrayOf(android.R.attr.state_pressed), focused)
            addState(intArrayOf(), normal)
        }
    }

    private fun buildRootLayout(): View {
        val p = pal()
        val padH = if (isTv) dp(24) else dp(12)

        rootFrame = FrameLayout(this).apply {
            setBackgroundColor(p.bg)
        }

        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(p.bg)
        }

        // Top Header (padded dynamically below system status bar & display cutout!)
        headerWrap = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(p.surface)
            setPadding(padH, if (isTv) dp(14) else dp(10), padH, dp(8))
        }
        val header = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }

        val logoFrame = FrameLayout(this).apply {
            background = WatchkittyCore.roundedCardDrawable(p.elevated, p.frame, dp(10).toFloat(), dp(2).coerceAtLeast(1))
            val pad = dp(2)
            setPadding(pad, pad, pad, pad)
        }
        val logoIcon = ImageView(this).apply {
            setImageResource(R.drawable.ic_launcher)
            scaleType = ImageView.ScaleType.CENTER_CROP
        }
        logoFrame.addView(logoIcon, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        val logoSz = if (isTv) dp(42) else dp(38)
        header.addView(logoFrame, LinearLayout.LayoutParams(logoSz, logoSz))
        header.addView(spacerW(dp(10)))

        val brandCol = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            isFocusable = true
            isClickable = true
            setOnClickListener {
                activeTab = "home"
                activeTopic = "All"
                updateNavSelection()
                renderHome()
            }
        }
        brandCol.addView(TextView(this).apply {
            text = "Watchkitty"
            textSize = if (isTv) 22f else 19f
            setTypeface(null, Typeface.BOLD)
            setTextColor(if (WatchkittyCore.isLightTheme) p.textPrimary else p.accent)
            maxLines = 1
        })
        statusText = TextView(this).apply {
            text = if (isTv) "TV mode" else "mobile mode"
            textSize = 11f
            setTextColor(if (WatchkittyCore.isLightTheme) p.frame else p.textMuted)
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        }
        brandCol.addView(statusText)
        header.addView(brandCol, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))

        header.addView(iconActionButton(IconKind.MIC, active = true) { startVoiceSearch() })
        header.addView(spacerW(dp(6)))
        header.addView(iconActionButton(IconKind.SEARCH, active = searchExpanded) {
            toggleSearchBarAndShowKeyboard()
        })
        header.addView(spacerW(dp(6)))
        header.addView(iconActionButton(if (WatchkittyCore.isLightTheme) IconKind.MOON else IconKind.SUN, active = false) {
            toggleTheme()
        })
        header.addView(spacerW(dp(6)))
        header.addView(iconActionButton(IconKind.SETTINGS, active = false) {
            startActivity(Intent(this, SettingsActivity::class.java))
        })
        headerWrap.addView(header)

        // Collapsible / focusable Search bar
        searchBarRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(0, dp(8), 0, 0)
            visibility = if (searchExpanded || activeTab == "search") View.VISIBLE else View.GONE
        }
        searchInput = EditText(this).apply {
            hint = "Search videos, channels, playlists…"
            setHintTextColor(p.textMuted)
            setTextColor(p.textPrimary)
            background = cardDrawable(p.bg, p.border, 12)
            setPadding(dp(12), dp(9), dp(12), dp(9))
            textSize = if (isTv) 16f else 14f
            isSingleLine = true
            isFocusable = true
            isFocusableInTouchMode = true
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            imeOptions = EditorInfo.IME_ACTION_SEARCH
            setOnClickListener { showKeyboardFor(this) }
            setOnFocusChangeListener { v, hasFocus -> if (hasFocus) showKeyboardFor(v) }
            setOnEditorActionListener { _, actionId, event ->
                if (actionId == EditorInfo.IME_ACTION_SEARCH ||
                    (event != null && event.keyCode == KeyEvent.KEYCODE_ENTER && event.action == KeyEvent.ACTION_DOWN)
                ) {
                    hideKeyboard()
                    runSearch(text.toString())
                    true
                } else false
            }
            addTextChangedListener(object : TextWatcher {
                override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
                override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
                override fun afterTextChanged(s: Editable?) { scheduleSuggestions(s?.toString().orEmpty()) }
            })
        }
        val clearBtn = smallPillBtn("×", active = false) {
            searchInput.setText("")
            lastSuggestions = emptyList()
            renderSuggestions(emptyList())
            showKeyboardFor(searchInput)
        }
        val goBtn = smallPillBtn("Search", active = true) {
            val q = searchInput.text.toString().trim()
            if (q.isEmpty()) showKeyboardFor(searchInput)
            else {
                hideKeyboard()
                runSearch(q)
            }
        }
        searchBarRow.addView(searchInput, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        searchBarRow.addView(spacerW(dp(6)))
        searchBarRow.addView(clearBtn)
        searchBarRow.addView(spacerW(dp(6)))
        searchBarRow.addView(goBtn)
        headerWrap.addView(searchBarRow)

        suggestionsScroll = HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
            visibility = View.GONE
            setPadding(0, dp(6), 0, 0)
        }
        suggestionsRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        suggestionsScroll.addView(suggestionsRow)
        headerWrap.addView(suggestionsScroll)

        root.addView(headerWrap)
        root.addView(divider(p.border))

        val scroll = ScrollView(this).apply {
            isFillViewport = true
            setBackgroundColor(p.bg)
        }
        contentContainer = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(padH, dp(10), padH, dp(132))
        }
        scroll.addView(contentContainer)
        root.addView(scroll, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f))

        // Compact Docked Audio-Only Mini-Bar (shown when audio-only playback is active)
        audioMiniBar = buildAudioMiniBar()
        audioMiniBar.visibility = View.GONE
        val miniWrap = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(padH, dp(4), padH, dp(4))
            setBackgroundColor(p.bg)
        }
        miniWrap.addView(audioMiniBar)
        root.addView(miniWrap)

        root.addView(divider(p.border))
        bottomNavBar = buildBottomNavBar()
        root.addView(bottomNavBar)

        rootFrame.addView(root, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))

        // Draggable Floating Video Miniplayer Card (shown when returning from video playback!)
        floatingCard = buildFloatingVideoMiniplayer()
        floatingCard.visibility = View.GONE
        val fw = if (isTv) dp(264) else dp(216)
        val fh = if (isTv) dp(148) else dp(122)
        val flp = FrameLayout.LayoutParams(fw, fh, Gravity.BOTTOM or Gravity.END).apply {
            rightMargin = dp(12)
            bottomMargin = dp(76)
        }
        rootFrame.addView(floatingCard, flp)

        WatchkittyCore.applySystemBarInsets(this, rootFrame, headerWrap, bottomNavBar)
        updateNavSelection()
        return rootFrame
    }

    @SuppressLint("ClickableViewAccessibility")
    private fun buildFloatingVideoMiniplayer(): FrameLayout {
        val p = pal()
        val card = FrameLayout(this).apply {
            background = WatchkittyCore.roundedCardDrawable(Color.BLACK, p.frame, dp(12).toFloat(), dp(2).coerceAtLeast(2))
            clipChildren = true
            elevation = dp(10).toFloat()
            val pad = dp(2)
            setPadding(pad, pad, pad, pad)
        }
        floatingPlayerView = PlayerView(this).apply {
            useController = false
            setShowBuffering(PlayerView.SHOW_BUFFERING_NEVER)
            setShutterBackgroundColor(Color.BLACK)
        }
        card.addView(floatingPlayerView, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))

        // Top controls row inside floating miniplayer: [Audio]  ...  [Play/Pause] [×]
        val topControls = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setBackgroundColor(Color.parseColor("#88131210"))
            setPadding(dp(5), dp(4), dp(5), dp(4))
        }
        val audioBtn = TextView(this).apply {
            text = "Audio"
            textSize = 10.5f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.parseColor("#FAF5EA"))
            background = WatchkittyCore.roundedCardDrawable(p.frame, 0, dp(10).toFloat(), 0)
            setPadding(dp(8), dp(3), dp(8), dp(3))
            isClickable = true
            isFocusable = true
            setOnClickListener { switchActivePlayerToAudioOnly() }
        }
        floatingPlayBtn = TextView(this).apply {
            text = "||"
            textSize = 10.5f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.parseColor("#FAF5EA"))
            background = WatchkittyCore.roundedCardDrawable(Color.parseColor("#AA1A1815"), Color.parseColor("#7CBBB3"), dp(10).toFloat(), 1)
            setPadding(dp(8), dp(3), dp(8), dp(3))
            isClickable = true
            isFocusable = true
            setOnClickListener {
                val exo = PlayerHolder.player ?: return@setOnClickListener
                exo.playWhenReady = !exo.playWhenReady
                refreshMiniPlayers()
                try { BackgroundPlaybackService.startOrUpdate(this@MainActivity) } catch (_: Exception) {}
            }
        }
        val closeBtn = TextView(this).apply {
            text = "×"
            textSize = 12f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.parseColor("#FAF5EA"))
            background = WatchkittyCore.roundedCardDrawable(Color.parseColor("#AA1A1815"), Color.parseColor("#AB503E"), dp(10).toFloat(), 1)
            setPadding(dp(8), dp(2), dp(8), dp(2))
            isClickable = true
            isFocusable = true
            setOnClickListener { closeMiniplayerAndStop() }
        }
        topControls.addView(audioBtn)
        topControls.addView(View(this), LinearLayout.LayoutParams(0, 1, 1f))
        topControls.addView(floatingPlayBtn)
        topControls.addView(spacerW(dp(4)))
        topControls.addView(closeBtn)
        card.addView(topControls, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.TOP))

        floatingProgressTrack = View(this).apply { setBackgroundColor(Color.parseColor("#66000000")) }
        card.addView(floatingProgressTrack, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(3), Gravity.BOTTOM))
        floatingProgressFill = View(this).apply { setBackgroundColor(p.frame) }
        card.addView(floatingProgressFill, FrameLayout.LayoutParams(0, dp(3), Gravity.BOTTOM or Gravity.START))

        // Drag to reposition, tap to expand back into full PlayerActivity
        val touchSlop = ViewConfiguration.get(this).scaledTouchSlop
        var startRawX = 0f
        var startRawY = 0f
        var startTransX = 0f
        var startTransY = 0f
        var moved = false
        floatingPlayerView.setOnTouchListener { _, ev ->
            when (ev.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    startRawX = ev.rawX
                    startRawY = ev.rawY
                    startTransX = card.translationX
                    startTransY = card.translationY
                    moved = false
                    true
                }
                MotionEvent.ACTION_MOVE -> {
                    val dx = ev.rawX - startRawX
                    val dy = ev.rawY - startRawY
                    if (!moved && (abs(dx) > touchSlop || abs(dy) > touchSlop)) moved = true
                    if (moved) {
                        val minX = -(rootFrame.width - card.width - dp(16)).coerceAtLeast(0).toFloat()
                        val minY = -(rootFrame.height - card.height - dp(180)).coerceAtLeast(0).toFloat()
                        card.translationX = (startTransX + dx).coerceIn(minX, 0f)
                        card.translationY = (startTransY + dy).coerceIn(minY, dp(12).toFloat())
                    }
                    true
                }
                MotionEvent.ACTION_UP -> {
                    if (!moved) {
                        PlayerHolder.currentVideoJson?.let { openPlayer(it) }
                    }
                    true
                }
                else -> false
            }
        }
        return card
    }

    private fun switchActivePlayerToAudioOnly() {
        val cur = PlayerHolder.currentVideoJson ?: return
        PlayerHolder.audioOnlyMode = true
        PlayerHolder.floatingMiniActive = false
        if (::floatingPlayerView.isInitialized) floatingPlayerView.player = null
        floatingCard.visibility = View.GONE
        switchMiniplayerStream(cur, audioOnly = true)
        refreshMiniPlayers()
        Toast.makeText(this, "Switched to Audio-only (video miniplayer closed)", Toast.LENGTH_SHORT).show()
    }

    private fun switchActivePlayerToVideo() {
        val cur = PlayerHolder.currentVideoJson ?: return
        PlayerHolder.audioOnlyMode = false
        PlayerHolder.floatingMiniActive = true
        switchMiniplayerStream(cur, audioOnly = false)
        refreshMiniPlayers()
    }

    private fun switchMiniplayerStream(video: JSONObject, audioOnly: Boolean) {
        val vid = video.optString("id", "")
        if (vid.isEmpty()) return
        val exo = PlayerHolder.player ?: return
        val resumeMs = exo.currentPosition.coerceAtLeast(0L)
        val quality = if (audioOnly) "audio" else (PlayerHolder.sessionQualityOverride ?: "720p")
        WatchkittyCore.executor.execute {
            val res = WatchkittyCore.resolveStreams(vid, quality, false)
            uiHandler.post {
                res.onSuccess { streams ->
                    val p = PlayerHolder.player ?: return@post
                    val vUrl = streams.optString("video_url", "")
                    val aUrl = if (streams.isNull("audio_url")) "" else streams.optString("audio_url", "")
                    val hlsUrl = if (streams.isNull("hls_manifest_url")) "" else streams.optString("hls_manifest_url", "")
                    val ua = streams.optString("user_agent", "").takeIf { it.isNotEmpty() && it != "null" }
                        ?: "com.google.android.apps.youtube.vr.oculus/1.60.19 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip"
                    val ref = streams.optString("referer", "").takeIf { it.isNotEmpty() && it != "null" }
                    val dsf = DefaultHttpDataSource.Factory()
                        .setUserAgent(ua)
                        .setConnectTimeoutMs(15_000)
                        .setReadTimeoutMs(15_000)
                        .setAllowCrossProtocolRedirects(true)
                    if (ref != null) dsf.setDefaultRequestProperties(mapOf("Referer" to ref))

                    val src = if (audioOnly) {
                        ProgressiveMediaSource.Factory(dsf).createMediaSource(MediaItem.fromUri(Uri.parse(vUrl)))
                    } else if (vUrl.contains(".m3u8") || (vUrl.isEmpty() && hlsUrl.isNotEmpty())) {
                        HlsMediaSource.Factory(dsf).createMediaSource(MediaItem.fromUri(Uri.parse(if (vUrl.isNotEmpty()) vUrl else hlsUrl)))
                    } else if (aUrl.isNotEmpty()) {
                        MergingMediaSource(
                            ProgressiveMediaSource.Factory(dsf).createMediaSource(MediaItem.fromUri(Uri.parse(vUrl))),
                            ProgressiveMediaSource.Factory(dsf).createMediaSource(MediaItem.fromUri(Uri.parse(aUrl)))
                        )
                    } else {
                        ProgressiveMediaSource.Factory(dsf).createMediaSource(MediaItem.fromUri(Uri.parse(vUrl)))
                    }
                    p.setMediaSource(src)
                    p.prepare()
                    if (resumeMs > 1500L) p.seekTo(resumeMs)
                    p.playWhenReady = true
                    try { BackgroundPlaybackService.startOrUpdate(this) } catch (_: Exception) {}
                    refreshMiniPlayers()
                }.onFailure { err ->
                    Toast.makeText(this, "Stream switch failed: ${err.message}", Toast.LENGTH_SHORT).show()
                }
            }
        }
    }

    private fun closeMiniplayerAndStop() {
        if (::floatingPlayerView.isInitialized) floatingPlayerView.player = null
        floatingCard.visibility = View.GONE
        audioMiniBar.visibility = View.GONE
        BackgroundPlaybackService.stop(this)
        PlayerHolder.release()
    }

    private fun buildAudioMiniBar(): LinearLayout {
        val p = pal()
        val bar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            background = cardDrawable(p.surface, p.frame, 14)
            setPadding(dp(10), dp(8), dp(10), dp(8))
        }
        miniThumb = ImageView(this).apply {
            setImageResource(R.drawable.ic_launcher)
            scaleType = ImageView.ScaleType.CENTER_CROP
            background = WatchkittyCore.roundedCardDrawable(p.elevated, p.border, dp(8).toFloat(), 0)
        }
        val infoCol = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            isFocusable = true
            isClickable = true
            setOnClickListener { PlayerHolder.currentVideoJson?.let { openPlayer(it) } }
        }
        miniTitle = TextView(this).apply {
            textSize = if (isTv) 14f else 12.5f
            setTypeface(null, Typeface.BOLD)
            setTextColor(p.textPrimary)
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        }
        miniSub = TextView(this).apply {
            textSize = 11f
            setTextColor(if (WatchkittyCore.isLightTheme) p.frame else p.accent)
            maxLines = 1
        }
        infoCol.addView(miniTitle)
        infoCol.addView(miniSub)

        val videoBtn = smallPillBtn("Video", active = false) { switchActivePlayerToVideo() }
        val prevBtn = smallPillBtn("|<", active = false) {
            PlayerHolder.prevInQueue()?.let {
                PlayerHolder.currentVideoJson = it
                switchMiniplayerStream(it, audioOnly = PlayerHolder.audioOnlyMode)
            }
        }
        miniPlayBtn = smallPillBtn("||", active = true) {
            val exo = PlayerHolder.player ?: return@smallPillBtn
            exo.playWhenReady = !exo.playWhenReady
            refreshMiniPlayers()
            try { BackgroundPlaybackService.startOrUpdate(this) } catch (_: Exception) {}
        }
        val nextBtn = smallPillBtn(">|", active = false) {
            PlayerHolder.nextInQueue(wrap = PlayerHolder.loopMode == PlayerHolder.LoopMode.QUEUE)?.let {
                PlayerHolder.currentVideoJson = it
                switchMiniplayerStream(it, audioOnly = PlayerHolder.audioOnlyMode)
            }
        }
        val stopBtn = smallPillBtn("×", active = false) { closeMiniplayerAndStop() }

        bar.addView(miniThumb, LinearLayout.LayoutParams(dp(38), dp(38)))
        bar.addView(spacerW(dp(8)))
        bar.addView(infoCol, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        bar.addView(spacerW(dp(4)))
        bar.addView(videoBtn)
        bar.addView(spacerW(dp(3)))
        bar.addView(prevBtn)
        bar.addView(spacerW(dp(3)))
        bar.addView(miniPlayBtn)
        bar.addView(spacerW(dp(3)))
        bar.addView(nextBtn)
        bar.addView(spacerW(dp(3)))
        bar.addView(stopBtn)
        return bar
    }

    private fun refreshMiniPlayers() {
        val exo = PlayerHolder.player
        val cur = PlayerHolder.currentVideoJson
        if (exo == null || cur == null) {
            floatingPlayerView.player = null
            floatingCard.visibility = View.GONE
            audioMiniBar.visibility = View.GONE
            return
        }
        val posMs = exo.currentPosition.coerceAtLeast(0L)
        val durMs = exo.duration.coerceAtLeast(0L)
        val frac = if (durMs > 0L) (posMs.toFloat() / durMs.toFloat()).coerceIn(0f, 1f) else 0f

        if (!PlayerHolder.audioOnlyMode && PlayerHolder.floatingMiniActive) {
            // Show draggable in-app floating video miniplayer!
            audioMiniBar.visibility = View.GONE
            floatingCard.visibility = View.VISIBLE
            if (floatingPlayerView.player !== exo) {
                floatingPlayerView.player = exo
            }
            floatingPlayBtn.text = if (exo.playWhenReady) "||" else "Play"
            val trackW = floatingCard.width.coerceAtLeast(dp(200))
            val lp = floatingProgressFill.layoutParams
            lp.width = (trackW * frac).roundToInt()
            floatingProgressFill.layoutParams = lp
        } else {
            // Compact docked audio-only / non-floating mini bar
            floatingPlayerView.player = null
            floatingCard.visibility = View.GONE
            audioMiniBar.visibility = View.VISIBLE
            miniTitle.text = cur.optString("title", "Now playing")
            val pos = WatchkittyCore.formatDuration(posMs / 1000L).ifEmpty { "0:00" }
            val dur = if (durMs > 0L) WatchkittyCore.formatDuration(durMs / 1000L) else ""
            val tag = if (PlayerHolder.audioOnlyMode) "Audio-only · " else ""
            miniSub.text = if (dur.isNotEmpty()) "$tag$pos / $dur" else "$tag$pos"
            miniPlayBtn.text = if (exo.playWhenReady) "||" else "Play"
            val url = cur.optString("thumbnail_url", "")
            if (url.isNotEmpty() && url != lastMiniThumbUrl) {
                lastMiniThumbUrl = url
                WatchkittyCore.executor.execute {
                    val bmp = WatchkittyCore.fetchBitmap(url)
                    if (bmp != null) uiHandler.post { miniThumb.setImageBitmap(bmp) }
                }
            }
        }
    }

    /** Pixel-centered Bottom Navigation Bar with zero icon/label offset. */
    private fun buildBottomNavBar(): LinearLayout {
        val p = pal()
        val bar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setBackgroundColor(p.surface)
            setPadding(0, dp(6), 0, dp(8))
        }
        val items = listOf(
            Triple("home", "Home", IconKind.HOME),
            Triple("shorts", "Shorts", IconKind.SHORTS),
            Triple("queue", "Queue", IconKind.QUEUE),
            Triple("saved", "Saved", IconKind.SAVED),
            Triple("library", "Library", IconKind.LIBRARY)
        )
        for ((key, label, icon) in items) {
            val tab = LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                gravity = Gravity.CENTER_HORIZONTAL or Gravity.CENTER_VERTICAL
                isFocusable = true
                isClickable = true
                setPadding(0, dp(4), 0, dp(4))
                val focusedBg = WatchkittyCore.roundedCardDrawable(p.elevated, p.accent, dp(10).toFloat(), dp(1).coerceAtLeast(1))
                background = StateListDrawable().apply {
                    addState(intArrayOf(android.R.attr.state_focused), focusedBg)
                    addState(intArrayOf(android.R.attr.state_pressed), focusedBg)
                    addState(intArrayOf(), null)
                }
                setOnClickListener {
                    if (key == "shorts") {
                        startActivity(Intent(this@MainActivity, ShortsActivity::class.java))
                    } else {
                        activeTab = key
                        updateNavSelection()
                        renderActiveTab()
                    }
                }
            }
            val iconSz = dp(22)
            val iv = ImageView(this).apply {
                scaleType = ImageView.ScaleType.FIT_CENTER
                setImageDrawable(NavIconDrawable(icon, p.textMuted))
            }
            val ivLp = LinearLayout.LayoutParams(iconSz, iconSz).apply {
                gravity = Gravity.CENTER_HORIZONTAL
            }
            val tv = TextView(this).apply {
                text = label
                textSize = if (isTv) 12f else 11f
                includeFontPadding = false
                maxLines = 1
                gravity = Gravity.CENTER_HORIZONTAL
                setTextColor(p.textMuted)
                setPadding(0, dp(4), 0, 0)
            }
            val tvLp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                gravity = Gravity.CENTER_HORIZONTAL
            }
            tab.addView(iv, ivLp)
            tab.addView(tv, tvLp)
            navTabViews[key] = iv to tv
            bar.addView(tab, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        }
        return bar
    }

    private fun updateNavSelection() {
        val p = pal()
        for ((key, pair) in navTabViews) {
            val selected = (key == activeTab) ||
                (activeTab in setOf("history", "subs", "downloads") && key == "library")
            val tint = if (selected) p.frame else p.textMuted
            (pair.first.drawable as? NavIconDrawable)?.setColor(tint)
            pair.second.setTextColor(tint)
            pair.second.setTypeface(null, if (selected) Typeface.BOLD else Typeface.NORMAL)
        }
    }

    private fun toggleSearchBarAndShowKeyboard() {
        searchExpanded = true
        searchBarRow.visibility = View.VISIBLE
        showKeyboardFor(searchInput)
    }

    private fun showKeyboardFor(target: View) {
        target.isFocusable = true
        target.isFocusableInTouchMode = true
        target.requestFocus()
        val show = Runnable {
            try {
                val imm = getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager
                imm.showSoftInput(target, InputMethodManager.SHOW_IMPLICIT)
            } catch (_: Exception) {}
        }
        target.post(show)
        uiHandler.postDelayed(show, 140L)
    }

    private fun hideKeyboard() {
        try {
            val imm = getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager
            imm.hideSoftInputFromWindow(searchInput.windowToken, 0)
        } catch (_: Exception) {}
    }

    private fun scheduleSuggestions(raw: String) {
        pendingSuggestRunnable?.let { uiHandler.removeCallbacks(it) }
        val q = raw.trim()
        if (q.length < 2 || !coreReady) {
            lastSuggestions = emptyList()
            renderSuggestions(emptyList())
            return
        }
        val myGen = ++suggestGen
        val r = Runnable {
            WatchkittyCore.executor.execute {
                val arr = WatchkittyCore.getSearchSuggestions(q).getOrNull() ?: JSONArray()
                val items = mutableListOf<String>()
                for (i in 0 until arr.length()) {
                    val s = arr.optString(i, "").trim()
                    if (s.isNotEmpty()) items.add(s)
                }
                uiHandler.post {
                    if (myGen != suggestGen) return@post
                    lastSuggestions = items
                    renderSuggestions(items)
                }
            }
        }
        pendingSuggestRunnable = r
        uiHandler.postDelayed(r, 320L)
    }

    private fun renderSuggestions(items: List<String>) {
        if (!::suggestionsRow.isInitialized) return
        suggestionsRow.removeAllViews()
        if (items.isEmpty() || searchBarRow.visibility != View.VISIBLE) {
            suggestionsScroll.visibility = View.GONE
            return
        }
        suggestionsScroll.visibility = View.VISIBLE
        for (s in items) {
            suggestionsRow.addView(smallPillBtn(s, active = false) {
                searchInput.setText(s)
                searchInput.setSelection(s.length)
                lastSuggestions = emptyList()
                suggestionsScroll.visibility = View.GONE
                hideKeyboard()
                runSearch(s)
            })
            suggestionsRow.addView(spacerW(dp(6)))
        }
    }

    private fun toggleTheme() {
        val nextLight = !WatchkittyCore.isLightTheme
        WatchkittyCore.isLightTheme = nextLight
        WatchkittyCore.executor.execute {
            val prefs = WatchkittyCore.loadPreferences().getOrNull() ?: JSONObject()
            prefs.put("theme", if (nextLight) "light" else "dark")
            WatchkittyCore.savePreferences(prefs)
        }
        rebuildUiPreservingState()
    }

    private fun renderActiveTab() {
        updateNavSelection()
        when (activeTab) {
            "home" -> renderHome()
            "queue" -> renderQueue()
            "saved" -> renderSaved()
            "library" -> renderLibrary()
            "history" -> { activeLibrarySubTab = "history"; renderLibrary() }
            "subs" -> { activeLibrarySubTab = "subs"; renderLibrary() }
            "downloads" -> { activeLibrarySubTab = "downloads"; renderLibrary() }
            "search" -> if (lastSearchQuery.isNotEmpty()) runSearch(lastSearchQuery) else renderHome()
        }
    }

    private fun renderHome() {
        val p = pal()
        contentContainer.removeAllViews()

        val topicScroll = HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
            setPadding(0, dp(2), 0, dp(8))
        }
        val topicRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        for (topic in discoveryTopics) {
            topicRow.addView(smallPillBtn(topic, active = topic == activeTopic) {
                activeTopic = topic
                if (topic == "All") renderHome()
                else {
                    searchExpanded = true
                    searchBarRow.visibility = View.VISIBLE
                    searchInput.setText(topic)
                    runSearch(topic)
                }
            })
            topicRow.addView(spacerW(dp(8)))
        }
        topicScroll.addView(topicRow)
        contentContainer.addView(topicScroll)

        val shortsRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            background = cardDrawable(p.surface, p.border, 12)
            setPadding(dp(12), dp(10), dp(12), dp(10))
            isFocusable = true
            isClickable = true
            setOnClickListener { startActivity(Intent(this@MainActivity, ShortsActivity::class.java)) }
        }
        shortsRow.addView(ImageView(this).apply {
            setImageDrawable(NavIconDrawable(IconKind.SHORTS, p.frame))
        }, LinearLayout.LayoutParams(dp(22), dp(22)))
        shortsRow.addView(spacerW(dp(10)))
        val sInfo = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        sInfo.addView(TextView(this).apply {
            text = "Watch Shorts"
            textSize = 14f
            setTypeface(null, Typeface.BOLD)
            setTextColor(p.textPrimary)
        })
        sInfo.addView(TextView(this).apply {
            text = if (isTv) "Vertical feed · D-pad up/down" else "Vertical feed · swipe up/down"
            textSize = 11f
            setTextColor(p.textMuted)
            maxLines = 1
        })
        shortsRow.addView(sInfo, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        shortsRow.addView(smallPillBtn("Open", active = true) {
            startActivity(Intent(this@MainActivity, ShortsActivity::class.java))
        })
        contentContainer.addView(shortsRow)
        contentContainer.addView(spacerH(dp(6)))

        WatchkittyCore.executor.execute {
            val hist = WatchkittyCore.listHistory(10).getOrNull() ?: JSONArray()
            val saved = WatchkittyCore.listSavedVideos().getOrNull() ?: JSONArray()
            uiHandler.post {
                if (activeTab != "home") return@post
                val headerRow = LinearLayout(this).apply {
                    orientation = LinearLayout.HORIZONTAL
                    gravity = Gravity.CENTER_VERTICAL
                    setPadding(0, dp(10), 0, dp(6))
                }
                headerRow.addView(sectionHeader("Continue watching").apply { setPadding(0, 0, 0, 0) },
                    LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
                if (hist.length() > 0) {
                    headerRow.addView(TextView(this).apply {
                        text = "View all"
                        textSize = 12f
                        setTypeface(null, Typeface.BOLD)
                        setTextColor(p.frame)
                        setPadding(dp(8), dp(4), dp(4), dp(4))
                        isFocusable = true
                        setOnClickListener {
                            activeTab = "library"
                            activeLibrarySubTab = "history"
                            updateNavSelection()
                            renderLibrary()
                        }
                    })
                }
                contentContainer.addView(headerRow)

                if (hist.length() == 0) {
                    contentContainer.addView(mutedLabel("No watch history yet. Tap the Search icon or a topic pill above."))
                } else {
                    for (i in 0 until hist.length()) {
                        val h = hist.getJSONObject(i)
                        val pos = h.optDouble("position_seconds", 0.0)
                        val dur = h.optDouble("duration_seconds", 0.0)
                        val frac = if (dur > 1.0) (pos / dur).toFloat().coerceIn(0f, 1f) else 0f
                        val tag = if (pos >= 2.0) "Resume at ${WatchkittyCore.formatDuration(pos.toLong())}" else null
                        contentContainer.addView(videoCard(historyToVideoSummary(h), tag, frac))
                        contentContainer.addView(spacerH(dp(8)))
                    }
                }
                if (saved.length() > 0) {
                    contentContainer.addView(sectionHeader("Saved for later"))
                    for (i in 0 until minOf(saved.length(), 6)) {
                        contentContainer.addView(videoCard(savedToVideoSummary(saved.getJSONObject(i)), null, 0f))
                        contentContainer.addView(spacerH(dp(8)))
                    }
                }
            }
        }
    }

    private fun runSearch(rawQuery: String) {
        val q = rawQuery.trim()
        if (q.isEmpty()) return
        lastSearchQuery = q
        activeTab = "search"
        searchExpanded = true
        searchBarRow.visibility = View.VISIBLE
        suggestionsScroll.visibility = View.GONE
        updateNavSelection()

        val myGen = ++searchGen
        statusText.text = "Searching \"$q\"…"
        contentContainer.removeAllViews()
        contentContainer.addView(mutedLabel("Loading results from InnerTube…"))

        WatchkittyCore.executor.execute {
            val res = WatchkittyCore.search(q)
            uiHandler.post {
                if (myGen != searchGen) return@post
                contentContainer.removeAllViews()
                res.onSuccess { obj ->
                    val videos = obj.optJSONArray("videos") ?: JSONArray()
                    val channels = obj.optJSONArray("channels") ?: JSONArray()
                    val playlists = obj.optJSONArray("playlists") ?: JSONArray()
                    statusText.text = "${videos.length()} videos · ${channels.length()} channels · ${playlists.length()} playlists"
                    if (channels.length() > 0) {
                        contentContainer.addView(sectionHeader("Channels"))
                        for (i in 0 until channels.length()) {
                            contentContainer.addView(channelCard(channels.getJSONObject(i)))
                            contentContainer.addView(spacerH(dp(8)))
                        }
                    }
                    if (playlists.length() > 0) {
                        contentContainer.addView(sectionHeader("Playlists"))
                        for (i in 0 until playlists.length()) {
                            contentContainer.addView(playlistCard(playlists.getJSONObject(i)))
                            contentContainer.addView(spacerH(dp(8)))
                        }
                    }
                    if (videos.length() > 0) {
                        contentContainer.addView(sectionHeader("Videos"))
                        for (i in 0 until videos.length()) {
                            contentContainer.addView(videoCard(videos.getJSONObject(i), null, 0f))
                            contentContainer.addView(spacerH(dp(8)))
                        }
                    }
                    if (videos.length() == 0 && channels.length() == 0 && playlists.length() == 0) {
                        contentContainer.addView(mutedLabel("No results found for \"$q\"."))
                    }
                }.onFailure { err ->
                    statusText.text = "Search failed"
                    contentContainer.addView(TextView(this).apply {
                        text = "Error: ${err.message}"
                        setTextColor(pal().danger)
                    })
                }
            }
        }
    }

    private fun renderLibrary() {
        contentContainer.removeAllViews()
        val subRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(0, dp(2), 0, dp(10))
        }
        for ((k, label) in listOf("history" to "History", "subs" to "Subscriptions", "downloads" to "Downloads")) {
            subRow.addView(smallPillBtn(label, active = activeLibrarySubTab == k) {
                activeLibrarySubTab = k
                renderLibrary()
            })
            subRow.addView(spacerW(dp(8)))
        }
        subRow.addView(smallPillBtn("Settings", active = false) {
            startActivity(Intent(this, SettingsActivity::class.java))
        })
        contentContainer.addView(subRow)
        when (activeLibrarySubTab) {
            "subs" -> renderSubscriptionsInto()
            "downloads" -> renderDownloadsInto()
            else -> renderHistoryInto()
        }
    }

    private fun renderHistoryInto() {
        val header = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(0, 0, 0, dp(8))
        }
        header.addView(sectionHeader("Watch history").apply { setPadding(0, 0, 0, 0) },
            LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        header.addView(smallPillBtn("Clear all", active = false) {
            WatchkittyCore.executor.execute {
                WatchkittyCore.clearHistory()
                uiHandler.post { renderLibrary() }
            }
        })
        contentContainer.addView(header)
        WatchkittyCore.executor.execute {
            val hist = WatchkittyCore.listHistory(100).getOrNull() ?: JSONArray()
            uiHandler.post {
                if (activeTab != "library" || activeLibrarySubTab != "history") return@post
                if (hist.length() == 0) contentContainer.addView(mutedLabel("Watch history is empty."))
                else for (i in 0 until hist.length()) {
                    val h = hist.getJSONObject(i)
                    val pos = h.optDouble("position_seconds", 0.0)
                    val dur = h.optDouble("duration_seconds", 0.0)
                    val frac = if (dur > 1.0) (pos / dur).toFloat().coerceIn(0f, 1f) else 0f
                    contentContainer.addView(videoCard(historyToVideoSummary(h), if (pos > 2.0) "Progress ${WatchkittyCore.formatDuration(pos.toLong())}" else null, frac))
                    contentContainer.addView(spacerH(dp(8)))
                }
            }
        }
    }

    private fun renderSaved() {
        contentContainer.removeAllViews()
        contentContainer.addView(sectionHeader("Saved videos"))
        WatchkittyCore.executor.execute {
            val saved = WatchkittyCore.listSavedVideos().getOrNull() ?: JSONArray()
            uiHandler.post {
                if (activeTab != "saved") return@post
                if (saved.length() == 0) contentContainer.addView(mutedLabel("No saved videos yet."))
                else for (i in 0 until saved.length()) {
                    contentContainer.addView(videoCard(savedToVideoSummary(saved.getJSONObject(i)), null, 0f))
                    contentContainer.addView(spacerH(dp(8)))
                }
            }
        }
    }

    private fun renderSubscriptionsInto() {
        contentContainer.addView(sectionHeader("Local subscriptions"))
        WatchkittyCore.executor.execute {
            val subs = WatchkittyCore.listSubscriptions().getOrNull() ?: JSONArray()
            uiHandler.post {
                if (activeTab != "library" || activeLibrarySubTab != "subs") return@post
                if (subs.length() == 0) contentContainer.addView(mutedLabel("No subscriptions yet."))
                else for (i in 0 until subs.length()) {
                    val s = subs.getJSONObject(i)
                    val fakeChannel = JSONObject().apply {
                        put("id", s.optString("channel_id"))
                        put("name", s.optString("channel_name"))
                        put("subscriber_count_text", s.optString("subscriber_count_text"))
                    }
                    contentContainer.addView(channelCard(fakeChannel))
                    contentContainer.addView(spacerH(dp(8)))
                }
            }
        }
    }

    private fun renderDownloadsInto() {
        contentContainer.addView(sectionHeader("Downloads"))
        contentContainer.addView(mutedLabel(WatchkittyCore.downloadsDir(this).absolutePath))
        contentContainer.addView(spacerH(dp(6)))
        WatchkittyCore.executor.execute {
            val list = WatchkittyCore.listDownloads().getOrNull() ?: JSONArray()
            uiHandler.post {
                if (activeTab != "library" || activeLibrarySubTab != "downloads") return@post
                if (list.length() == 0) contentContainer.addView(mutedLabel("No downloads yet."))
                else for (i in 0 until list.length()) {
                    contentContainer.addView(downloadCard(list.getJSONObject(i)))
                    contentContainer.addView(spacerH(dp(8)))
                }
            }
        }
    }

    private fun renderQueue() {
        val p = pal()
        contentContainer.removeAllViews()
        contentContainer.addView(sectionHeader("Playback Queue (${PlayerHolder.queue.size})"))
        val topRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        topRow.addView(smallPillBtn(if (PlayerHolder.autoplayEnabled) "Autoplay: ON" else "Autoplay: OFF", active = PlayerHolder.autoplayEnabled) {
            PlayerHolder.autoplayEnabled = !PlayerHolder.autoplayEnabled
            WatchkittyCore.executor.execute {
                val pr = WatchkittyCore.loadPreferences().getOrNull() ?: JSONObject()
                pr.put("autoplay_next", PlayerHolder.autoplayEnabled)
                WatchkittyCore.savePreferences(pr)
            }
            renderQueue()
        })
        topRow.addView(spacerW(dp(6)))
        topRow.addView(smallPillBtn(PlayerHolder.loopMode.label, active = PlayerHolder.loopMode != PlayerHolder.LoopMode.OFF) {
            PlayerHolder.setLoop(PlayerHolder.loopMode.next())
            renderQueue()
        })
        topRow.addView(spacerW(dp(6)))
        topRow.addView(smallPillBtn("Clear", active = false) {
            PlayerHolder.queue.clear()
            PlayerHolder.queueIndex = -1
            renderQueue()
        })
        contentContainer.addView(topRow)
        contentContainer.addView(spacerH(dp(10)))

        if (PlayerHolder.queue.isEmpty()) {
            contentContainer.addView(mutedLabel("Queue is empty. Tap +Q on any video to line it up next."))
            return
        }
        for (i in PlayerHolder.queue.indices) {
            val v = PlayerHolder.queue[i]
            val isNow = i == PlayerHolder.queueIndex
            val card = LinearLayout(this).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                background = cardDrawable(p.surface, if (isNow) p.frame else p.border, 12)
                setPadding(dp(12), dp(10), dp(10), dp(10))
            }
            val info = LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                isFocusable = true
                isClickable = true
                setOnClickListener {
                    PlayerHolder.queueIndex = i
                    openPlayer(v)
                }
            }
            info.addView(TextView(this).apply {
                text = (if (isNow) "▶ " else "${i + 1}. ") + v.optString("title", "Video")
                textSize = 14f
                setTypeface(null, Typeface.BOLD)
                setTextColor(if (isNow) (if (WatchkittyCore.isLightTheme) p.frame else p.accent) else p.textPrimary)
                maxLines = 2
                ellipsize = TextUtils.TruncateAt.END
            })
            info.addView(mutedLabel(v.optString("channel_name", "")))
            card.addView(info, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
            card.addView(spacerW(dp(4)))
            card.addView(smallPillBtn("▲", false) { PlayerHolder.moveItem(i, -1); renderQueue() })
            card.addView(spacerW(dp(4)))
            card.addView(smallPillBtn("▼", false) { PlayerHolder.moveItem(i, 1); renderQueue() })
            card.addView(spacerW(dp(4)))
            card.addView(smallPillBtn("×", false) { PlayerHolder.removeAt(i); renderQueue() })
            contentContainer.addView(card)
            contentContainer.addView(spacerH(dp(8)))
        }
    }

    private fun downloadCard(d: JSONObject): View {
        val p = pal()
        val id = d.optLong("id")
        val filePath = d.optString("file_path", "")
        val secondaryPath = if (d.isNull("secondary_path")) "" else d.optString("secondary_path", "")
        val bytes = d.optLong("bytes_downloaded", 0L)
        val mb = String.format("%.2f MB", bytes / (1024.0 * 1024.0))
        val mode = d.optString("mode", "VideoAndAudio")
        val modeLabel = when (mode) {
            "VideoOnly", "video_only" -> "Video only"
            "AudioOnly", "audio_only" -> "Audio only"
            else -> "Video + Audio"
        }
        val status = d.optString("status", "")
        val err = if (d.isNull("error_message")) "" else d.optString("error_message", "")

        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            background = cardDrawable(p.surface, p.border, 12)
            setPadding(dp(12), dp(10), dp(12), dp(10))
        }
        val info = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        info.addView(TextView(this).apply {
            text = d.optString("title", "Download")
            textSize = if (isTv) 16f else 14f
            setTypeface(null, Typeface.BOLD)
            setTextColor(p.textPrimary)
            maxLines = 2
            ellipsize = TextUtils.TruncateAt.END
        })
        info.addView(TextView(this).apply {
            text = "$modeLabel · $status · $mb"
            textSize = 12f
            setTextColor(if (status == "failed") p.danger else p.accent)
        })
        if (filePath.isNotEmpty()) info.addView(TextView(this).apply {
            text = filePath
            textSize = 11f
            setTextColor(p.textMuted)
            maxLines = 2
            ellipsize = TextUtils.TruncateAt.MIDDLE
        })
        if (err.isNotEmpty()) info.addView(TextView(this).apply {
            text = err
            textSize = 11f
            setTextColor(p.danger)
        })
        row.addView(info, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        row.addView(spacerW(dp(8)))
        row.addView(smallPillBtn("Delete", active = false) {
            WatchkittyCore.executor.execute {
                try { if (filePath.isNotEmpty()) File(filePath).delete() } catch (_: Exception) {}
                try { if (secondaryPath.isNotEmpty()) File(secondaryPath).delete() } catch (_: Exception) {}
                WatchkittyCore.deleteDownload(id)
                uiHandler.post { renderLibrary() }
            }
        })
        return row
    }

    private fun videoCard(video: JSONObject, extraTag: String?, progressFrac: Float): View {
        val p = pal()
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            background = cardDrawable(p.surface, p.border, 14)
            setPadding(dp(10), dp(10), dp(10), dp(10))
            isFocusable = true
            isClickable = true
            setOnClickListener { openPlayer(video) }
        }
        val tw = if (isTv) dp(192) else dp(138)
        val th = if (isTv) dp(108) else dp(78)
        val thumbFrame = FrameLayout(this).apply {
            background = WatchkittyCore.roundedCardDrawable(p.elevated, p.border, dp(10).toFloat(), 0)
        }
        val thumb = ImageView(this).apply {
            scaleType = ImageView.ScaleType.CENTER_CROP
            setBackgroundColor(p.elevated)
        }
        thumbFrame.addView(thumb, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))

        val durSecs = video.optLong("duration_seconds", 0L)
        val durLabel = if (durSecs > 0L) WatchkittyCore.formatDuration(durSecs)
        else video.optString("duration_text", "").takeIf { it != "null" }.orEmpty()
        if (durLabel.isNotEmpty()) {
            val badge = TextView(this).apply {
                text = durLabel
                textSize = 10f
                setTypeface(null, Typeface.BOLD)
                setTextColor(Color.parseColor("#FAF5EA"))
                background = WatchkittyCore.roundedCardDrawable(Color.parseColor("#CC131210"), 0, dp(4).toFloat(), 0)
                setPadding(dp(5), dp(2), dp(5), dp(2))
            }
            thumbFrame.addView(badge, FrameLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM or Gravity.END).apply {
                rightMargin = dp(4)
                bottomMargin = if (progressFrac > 0.01f) dp(6) else dp(4)
            })
        }
        if (progressFrac > 0.01f) {
            thumbFrame.addView(View(this).apply { setBackgroundColor(Color.parseColor("#66000000")) },
                FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(4), Gravity.BOTTOM))
            thumbFrame.addView(View(this).apply { setBackgroundColor(p.frame) },
                FrameLayout.LayoutParams((tw * progressFrac.coerceIn(0.03f, 1f)).toInt(), dp(4), Gravity.BOTTOM or Gravity.START))
        }
        val thumbUrl = video.optString("thumbnail_url", "")
        if (thumbUrl.isNotEmpty() && thumbUrl != "null") {
            WatchkittyCore.executor.execute {
                val bmp = WatchkittyCore.fetchBitmap(thumbUrl)
                if (bmp != null) uiHandler.post { thumb.setImageBitmap(bmp) }
            }
        }
        row.addView(thumbFrame, LinearLayout.LayoutParams(tw, th))
        row.addView(spacerW(dp(10)))

        val info = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        info.addView(TextView(this).apply {
            text = video.optString("title", "Untitled")
            textSize = if (isTv) 16f else 13.5f
            setTypeface(null, Typeface.BOLD)
            setTextColor(p.textPrimary)
            maxLines = 2
            ellipsize = TextUtils.TruncateAt.END
        })
        val metaParts = listOfNotNull(
            video.optString("channel_name", "").takeIf { it.isNotEmpty() && it != "null" },
            video.optString("view_count_text", "").takeIf { it.isNotEmpty() && it != "null" }
        )
        if (metaParts.isNotEmpty()) {
            info.addView(spacerH(dp(3)))
            info.addView(TextView(this).apply {
                text = metaParts.joinToString(" · ")
                textSize = if (isTv) 12.5f else 11.5f
                setTextColor(p.textSecondary)
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
            })
        }
        if (!extraTag.isNullOrBlank()) {
            info.addView(spacerH(dp(2)))
            info.addView(TextView(this).apply {
                text = extraTag
                textSize = 11f
                setTextColor(if (WatchkittyCore.isLightTheme) p.frame else p.accent)
            })
        }
        row.addView(info, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        row.addView(spacerW(dp(6)))
        row.addView(smallPillBtn("+Q", active = false) {
            Toast.makeText(this, "Added to queue (${PlayerHolder.addToQueue(video)})", Toast.LENGTH_SHORT).show()
        })
        return row
    }

    private fun channelCard(ch: JSONObject): View {
        val p = pal()
        val id = ch.optString("id", "")
        return LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = cardDrawable(p.surface, p.border, 12)
            setPadding(dp(14), dp(12), dp(14), dp(12))
            isFocusable = true
            isClickable = true
            setOnClickListener { startActivity(Intent(this@MainActivity, ChannelActivity::class.java).putExtra("channel_id", id)) }
            addView(TextView(this@MainActivity).apply {
                text = ch.optString("name", "Channel")
                textSize = if (isTv) 17f else 15f
                setTypeface(null, Typeface.BOLD)
                setTextColor(p.textPrimary)
            })
            val sub = ch.optString("subscriber_count_text", "")
            if (sub.isNotEmpty() && sub != "null") addView(mutedLabel(sub))
        }
    }

    private fun playlistCard(pl: JSONObject): View {
        val p = pal()
        val id = pl.optString("id", "")
        return LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = cardDrawable(p.surface, p.border, 12)
            setPadding(dp(14), dp(12), dp(14), dp(12))
            isFocusable = true
            isClickable = true
            setOnClickListener { startActivity(Intent(this@MainActivity, PlaylistActivity::class.java).putExtra("playlist_id", id)) }
            addView(TextView(this@MainActivity).apply {
                text = "Playlist · ${pl.optString("title", "Playlist")}"
                textSize = if (isTv) 16f else 14f
                setTypeface(null, Typeface.BOLD)
                setTextColor(if (WatchkittyCore.isLightTheme) p.frame else p.accent)
            })
            val count = pl.optString("video_count_text", "")
            if (count.isNotEmpty() && count != "null") addView(mutedLabel(count))
        }
    }

    private fun iconActionButton(kind: IconKind, active: Boolean, onClick: () -> Unit): View {
        val p = pal()
        val sz = if (isTv) dp(40) else dp(36)
        return FrameLayout(this).apply {
            val fill = if (active) p.elevated else p.surface
            val stroke = if (active) p.frame else p.border
            background = StateListDrawable().apply {
                addState(intArrayOf(android.R.attr.state_focused), WatchkittyCore.roundedCardDrawable(p.elevated, p.accent, dp(10).toFloat(), dp(2).coerceAtLeast(2)))
                addState(intArrayOf(android.R.attr.state_pressed), WatchkittyCore.roundedCardDrawable(p.elevated, p.accent, dp(10).toFloat(), dp(2).coerceAtLeast(2)))
                addState(intArrayOf(), WatchkittyCore.roundedCardDrawable(fill, stroke, dp(10).toFloat(), dp(1).coerceAtLeast(1)))
            }
            isFocusable = true
            isClickable = true
            layoutParams = LinearLayout.LayoutParams(sz, sz)
            setOnClickListener { onClick() }
            addView(ImageView(this@MainActivity).apply {
                setImageDrawable(NavIconDrawable(kind, if (active) p.frame else p.textPrimary))
            }, FrameLayout.LayoutParams(dp(18), dp(18), Gravity.CENTER))
        }
    }

    private fun smallPillBtn(label: String, active: Boolean, onClick: () -> Unit): TextView =
        TextView(this).apply {
            val p = pal()
            text = label
            textSize = if (isTv) 13f else 11.5f
            setTypeface(null, if (active) Typeface.BOLD else Typeface.NORMAL)
            setTextColor(if (active) p.frameText else p.textPrimary)
            background = pillDrawable(active, 16)
            setPadding(dp(10), dp(6), dp(10), dp(6))
            gravity = Gravity.CENTER
            isFocusable = true
            isClickable = true
            setOnClickListener { onClick() }
        }

    private fun sectionHeader(textStr: String): TextView = TextView(this).apply {
        text = textStr
        textSize = if (isTv) 19f else 16f
        setTypeface(null, Typeface.BOLD)
        setTextColor(pal().textPrimary)
        setPadding(0, dp(10), 0, dp(8))
    }

    private fun mutedLabel(msg: String): TextView = TextView(this).apply {
        text = msg
        textSize = if (isTv) 13.5f else 12f
        setTextColor(pal().textSecondary)
        setPadding(0, dp(4), 0, dp(4))
    }

    private fun divider(color: Int): View = View(this).apply {
        setBackgroundColor(color)
        layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(1).coerceAtLeast(1))
    }

    private fun spacerW(px: Int): View = View(this).apply { layoutParams = LinearLayout.LayoutParams(px, 1) }
    private fun spacerH(px: Int): View = View(this).apply { layoutParams = LinearLayout.LayoutParams(1, px) }

    private fun historyToVideoSummary(h: JSONObject): JSONObject = JSONObject().apply {
        put("id", h.optString("video_id"))
        put("title", h.optString("title"))
        put("channel_id", h.opt("channel_id"))
        put("channel_name", h.optString("channel_name"))
        put("thumbnail_url", h.opt("thumbnail_url"))
        put("duration_seconds", h.opt("duration_seconds"))
    }

    private fun savedToVideoSummary(s: JSONObject): JSONObject = JSONObject().apply {
        put("id", s.optString("video_id"))
        put("title", s.optString("title"))
        put("channel_id", s.opt("channel_id"))
        put("channel_name", s.optString("channel_name"))
        put("thumbnail_url", s.opt("thumbnail_url"))
        put("duration_seconds", s.opt("duration_seconds"))
    }

    private fun startVoiceSearch() {
        val intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).apply {
            putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
            putExtra(RecognizerIntent.EXTRA_PROMPT, "Speak to search Watchkitty…")
        }
        try {
            @Suppress("DEPRECATION")
            startActivityForResult(intent, VOICE_SEARCH_REQ)
        } catch (_: ActivityNotFoundException) {
            Toast.makeText(this, "No speech recognition service installed.", Toast.LENGTH_LONG).show()
        }
    }

    @Deprecated("Deprecated in Java")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == VOICE_SEARCH_REQ && resultCode == RESULT_OK) {
            val transcript = data?.getStringArrayListExtra(RecognizerIntent.EXTRA_RESULTS)?.firstOrNull()?.trim().orEmpty()
            if (transcript.isNotEmpty()) {
                searchExpanded = true
                searchBarRow.visibility = View.VISIBLE
                searchInput.setText(transcript)
                runSearch(transcript)
            }
        }
    }

    private fun openPlayer(video: JSONObject) {
        if (video.optString("id").isEmpty()) {
            Toast.makeText(this, "Missing video ID", Toast.LENGTH_SHORT).show()
            return
        }
        if (::floatingPlayerView.isInitialized) floatingPlayerView.player = null
        PlayerHolder.floatingMiniActive = false
        startActivity(Intent(this, PlayerActivity::class.java).putExtra("video_json", video.toString()))
    }

    private enum class IconKind { HOME, SHORTS, QUEUE, SAVED, LIBRARY, MIC, SEARCH, SETTINGS, SUN, MOON }

    /** Symmetrical integer-centered Canvas vector icons (API 21–36) — zero horizontal/vertical offset. */
    private class NavIconDrawable(private val kind: IconKind, private var tintColor: Int) : Drawable() {
        private val strokePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            style = Paint.Style.STROKE
            strokeCap = Paint.Cap.ROUND
            strokeJoin = Paint.Join.ROUND
            color = tintColor
        }
        private val fillPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            style = Paint.Style.FILL
            color = tintColor
        }

        fun setColor(color: Int) {
            tintColor = color
            strokePaint.color = color
            fillPaint.color = color
            invalidateSelf()
        }

        override fun draw(canvas: Canvas) {
            val b = bounds
            if (b.width() <= 0 || b.height() <= 0) return
            val s = minOf(b.width(), b.height()).toFloat()
            val cx = b.exactCenterX()
            val cy = b.exactCenterY()
            val ox = cx - s / 2f
            val oy = cy - s / 2f
            strokePaint.strokeWidth = (s * 0.088f).coerceAtLeast(1.8f)

            fun x(f: Float) = ox + s * f
            fun y(f: Float) = oy + s * f

            when (kind) {
                IconKind.HOME -> {
                    val p = Path().apply {
                        moveTo(x(0.14f), y(0.49f))
                        lineTo(x(0.50f), y(0.16f))
                        lineTo(x(0.86f), y(0.49f))
                        lineTo(x(0.76f), y(0.49f))
                        lineTo(x(0.76f), y(0.84f))
                        lineTo(x(0.58f), y(0.84f))
                        lineTo(x(0.58f), y(0.60f))
                        lineTo(x(0.42f), y(0.60f))
                        lineTo(x(0.42f), y(0.84f))
                        lineTo(x(0.24f), y(0.84f))
                        lineTo(x(0.24f), y(0.49f))
                        close()
                    }
                    canvas.drawPath(p, strokePaint)
                }
                IconKind.SHORTS -> {
                    val p = Path().apply {
                        moveTo(x(0.56f), y(0.14f))
                        lineTo(x(0.25f), y(0.54f))
                        lineTo(x(0.49f), y(0.54f))
                        lineTo(x(0.44f), y(0.86f))
                        lineTo(x(0.75f), y(0.46f))
                        lineTo(x(0.51f), y(0.46f))
                        close()
                    }
                    canvas.drawPath(p, strokePaint)
                }
                IconKind.QUEUE -> {
                    canvas.drawLine(x(0.14f), y(0.28f), x(0.68f), y(0.28f), strokePaint)
                    canvas.drawLine(x(0.14f), y(0.50f), x(0.68f), y(0.50f), strokePaint)
                    canvas.drawLine(x(0.14f), y(0.72f), x(0.52f), y(0.72f), strokePaint)
                    val tri = Path().apply {
                        moveTo(x(0.66f), y(0.59f))
                        lineTo(x(0.87f), y(0.72f))
                        lineTo(x(0.66f), y(0.85f))
                        close()
                    }
                    canvas.drawPath(tri, fillPaint)
                }
                IconKind.SAVED -> {
                    val p = Path().apply {
                        moveTo(x(0.25f), y(0.16f))
                        lineTo(x(0.75f), y(0.16f))
                        lineTo(x(0.75f), y(0.84f))
                        lineTo(x(0.50f), y(0.66f))
                        lineTo(x(0.25f), y(0.84f))
                        close()
                    }
                    canvas.drawPath(p, strokePaint)
                }
                IconKind.LIBRARY -> {
                    canvas.drawRoundRect(RectF(x(0.18f), y(0.29f), x(0.82f), y(0.83f)), s * 0.08f, s * 0.08f, strokePaint)
                    canvas.drawLine(x(0.28f), y(0.17f), x(0.72f), y(0.17f), strokePaint)
                    val tri = Path().apply {
                        moveTo(x(0.43f), y(0.45f))
                        lineTo(x(0.63f), y(0.56f))
                        lineTo(x(0.43f), y(0.67f))
                        close()
                    }
                    canvas.drawPath(tri, fillPaint)
                }
                IconKind.MIC -> {
                    canvas.drawRoundRect(RectF(x(0.36f), y(0.14f), x(0.64f), y(0.58f)), s * 0.14f, s * 0.14f, strokePaint)
                    canvas.drawArc(RectF(x(0.22f), y(0.26f), x(0.78f), y(0.70f)), 0f, 180f, false, strokePaint)
                    canvas.drawLine(x(0.50f), y(0.70f), x(0.50f), y(0.86f), strokePaint)
                    canvas.drawLine(x(0.34f), y(0.86f), x(0.66f), y(0.86f), strokePaint)
                }
                IconKind.SEARCH -> {
                    canvas.drawCircle(x(0.44f), y(0.44f), s * 0.26f, strokePaint)
                    canvas.drawLine(x(0.63f), y(0.63f), x(0.84f), y(0.84f), strokePaint)
                }
                IconKind.SETTINGS -> {
                    // Distinct notched hexagon-nut gear silhouette (won't look like the Sun icon!)
                    val outer = Path()
                    val teeth = 6
                    for (i in 0 until teeth * 2) {
                        val angle = Math.toRadians((i * 30 - 90).toDouble())
                        val r = if (i % 2 == 0) s * 0.40f else s * 0.30f
                        val px = x(0.5f) + (Math.cos(angle) * r).toFloat()
                        val py = y(0.5f) + (Math.sin(angle) * r).toFloat()
                        if (i == 0) outer.moveTo(px, py) else outer.lineTo(px, py)
                    }
                    outer.close()
                    canvas.drawPath(outer, strokePaint)
                    canvas.drawCircle(x(0.50f), y(0.50f), s * 0.14f, strokePaint)
                }
                IconKind.SUN -> {
                    canvas.drawCircle(x(0.50f), y(0.50f), s * 0.17f, strokePaint)
                    for (i in 0 until 8) {
                        val a = Math.toRadians((i * 45).toDouble())
                        canvas.drawLine(
                            x(0.5f) + (Math.cos(a) * s * 0.28f).toFloat(),
                            y(0.5f) + (Math.sin(a) * s * 0.28f).toFloat(),
                            x(0.5f) + (Math.cos(a) * s * 0.39f).toFloat(),
                            y(0.5f) + (Math.sin(a) * s * 0.39f).toFloat(),
                            strokePaint
                        )
                    }
                }
                IconKind.MOON -> {
                    val p = Path().apply { addCircle(x(0.48f), y(0.50f), s * 0.30f, Path.Direction.CW) }
                    val cut = Path().apply { addCircle(x(0.62f), y(0.40f), s * 0.24f, Path.Direction.CW) }
                    p.op(cut, Path.Op.DIFFERENCE)
                    canvas.drawPath(p, fillPaint)
                }
            }
        }

        override fun setAlpha(alpha: Int) { strokePaint.alpha = alpha; fillPaint.alpha = alpha }
        override fun setColorFilter(colorFilter: ColorFilter?) {
            strokePaint.colorFilter = colorFilter
            fillPaint.colorFilter = colorFilter
        }
        @Deprecated("Deprecated in Java")
        override fun getOpacity(): Int = PixelFormat.TRANSLUCENT
    }
}
