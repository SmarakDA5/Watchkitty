package com.watchkitty.app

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
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.StateListDrawable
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
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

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

    private lateinit var contentContainer: LinearLayout
    private lateinit var statusText: TextView
    private lateinit var searchBarRow: LinearLayout
    private lateinit var searchInput: EditText
    private lateinit var suggestionsScroll: HorizontalScrollView
    private lateinit var suggestionsRow: LinearLayout
    private lateinit var miniPlayerBar: LinearLayout
    private lateinit var miniThumb: ImageView
    private lateinit var miniTitle: TextView
    private lateinit var miniSub: TextView
    private lateinit var miniPlayBtn: TextView
    private val navTabViews = mutableMapOf<String, Pair<ImageView, TextView>>()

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
            refreshMiniPlayer()
            uiHandler.postDelayed(this, 800L)
        }
    }

    private var pendingSuggestRunnable: Runnable? = null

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
                    statusText.text = "libwatchkitty_core · $modeLabel"
                    renderActiveTab()
                }
            }
        }
    }

    override fun onResume() {
        super.onResume()
        if (appliedLightTheme != WatchkittyCore.isLightTheme) {
            rebuildUiPreservingState()
        } else {
            refreshMiniPlayer()
            if (coreReady && activeTab != "search") {
                renderActiveTab()
            }
        }
        uiHandler.removeCallbacks(miniBarTick)
        uiHandler.postDelayed(miniBarTick, 800L)
    }

    override fun onPause() {
        uiHandler.removeCallbacks(miniBarTick)
        pendingSuggestRunnable?.let { uiHandler.removeCallbacks(it) }
        super.onPause()
    }

    private fun rebuildUiPreservingState() {
        val prevQuery = if (::searchInput.isInitialized) searchInput.text.toString() else lastSearchQuery
        appliedLightTheme = WatchkittyCore.isLightTheme
        navTabViews.clear()
        setContentView(buildRootLayout())
        if (prevQuery.isNotEmpty()) {
            searchInput.setText(prevQuery)
        }
        renderSuggestions(lastSuggestions)
        updateNavSelection()
        refreshMiniPlayer()
        if (coreReady) {
            val modeLabel = if (isTv) "Android TV mode" else "mobile mode"
            statusText.text = "libwatchkitty_core · $modeLabel"
            if (activeTab == "search" && prevQuery.isNotBlank()) {
                runSearch(prevQuery)
            } else {
                renderActiveTab()
            }
        }
    }

    private fun dp(value: Int): Int =
        (value * resources.displayMetrics.density).toInt()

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
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(p.bg)
        }

        // Top Header (matches mockups 1 & 2)
        val headerWrap = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(p.surface)
            setPadding(padH, if (isTv) dp(16) else dp(10), padH, dp(8))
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
        })
        statusText = TextView(this).apply {
            text = "libwatchkitty_core · ${if (isTv) "TV mode" else "mobile mode"}"
            textSize = 11f
            setTextColor(if (WatchkittyCore.isLightTheme) p.frame else p.textMuted)
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        }
        brandCol.addView(statusText)
        header.addView(brandCol, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))

        val micBtn = iconActionButton(IconKind.MIC, active = true) { startVoiceSearch() }
        val searchIconBtn = iconActionButton(IconKind.SEARCH, active = searchExpanded) {
            toggleSearchBarAndShowKeyboard()
        }
        val themeBtn = iconActionButton(if (WatchkittyCore.isLightTheme) IconKind.MOON else IconKind.SUN, active = false) {
            toggleTheme()
        }
        val settingsBtn = iconActionButton(IconKind.SETTINGS, active = false) {
            startActivity(Intent(this, SettingsActivity::class.java))
        }

        header.addView(micBtn)
        header.addView(spacerW(dp(6)))
        header.addView(searchIconBtn)
        header.addView(spacerW(dp(6)))
        header.addView(themeBtn)
        header.addView(spacerW(dp(6)))
        header.addView(settingsBtn)
        headerWrap.addView(header)

        // Collapsible / focusable Search bar with explicit IME keyboard trigger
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
            setOnFocusChangeListener { v, hasFocus ->
                if (hasFocus) showKeyboardFor(v)
            }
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
                override fun afterTextChanged(s: Editable?) {
                    scheduleSuggestions(s?.toString().orEmpty())
                }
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
            if (q.isEmpty()) {
                showKeyboardFor(searchInput)
            } else {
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

        // Live autocomplete suggestions strip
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

        // Main scrollable content area
        val scroll = ScrollView(this).apply {
            isFillViewport = true
            setBackgroundColor(p.bg)
        }
        contentContainer = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(padH, dp(10), padH, dp(18))
        }
        scroll.addView(contentContainer)
        root.addView(scroll, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f))

        // Docked Mini-Player Bar (above bottom nav)
        miniPlayerBar = buildMiniPlayerBar()
        miniPlayerBar.visibility = View.GONE
        val miniWrap = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(padH, dp(4), padH, dp(4))
            setBackgroundColor(p.bg)
        }
        miniWrap.addView(miniPlayerBar)
        root.addView(miniWrap)

        // Bottom Navigation Bar (5 tabs matching Mockups 1 & 2, with Shorts!)
        root.addView(divider(p.border))
        root.addView(buildBottomNavBar())
        updateNavSelection()
        return root
    }

    private fun toggleSearchBarAndShowKeyboard() {
        searchExpanded = true
        searchBarRow.visibility = View.VISIBLE
        if (searchInput.text.toString().isNotEmpty() && activeTab == "search") {
            // Focus and keep editing so user can refine query
            showKeyboardFor(searchInput)
        } else {
            showKeyboardFor(searchInput)
        }
    }

    private fun showKeyboardFor(target: View) {
        target.isFocusable = true
        target.isFocusableInTouchMode = true
        target.requestFocus()
        val show = Runnable {
            try {
                val imm = getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager
                val shown = imm.showSoftInput(target, InputMethodManager.SHOW_IMPLICIT)
                if (!shown) {
                    imm.showSoftInput(target, InputMethodManager.SHOW_FORCED)
                }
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

    private fun buildBottomNavBar(): LinearLayout {
        val p = pal()
        val bar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setBackgroundColor(p.surface)
            setPadding(dp(4), dp(6), dp(4), dp(8))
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
                gravity = Gravity.CENTER
                isFocusable = true
                isClickable = true
                setPadding(dp(4), dp(4), dp(4), dp(4))
                background = cardDrawable(Color.TRANSPARENT, Color.TRANSPARENT, 10)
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
            val iv = ImageView(this).apply {
                setImageDrawable(NavIconDrawable(icon, p.textMuted))
            }
            val tv = TextView(this).apply {
                text = label
                textSize = if (isTv) 12f else 10.5f
                setTextColor(p.textMuted)
                setPadding(0, dp(3), 0, 0)
            }
            tab.addView(iv, LinearLayout.LayoutParams(dp(22), dp(22)))
            tab.addView(tv)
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

    private fun buildMiniPlayerBar(): LinearLayout {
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
            setOnClickListener {
                val cur = PlayerHolder.currentVideoJson ?: return@setOnClickListener
                openPlayer(cur)
            }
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

        val prevBtn = smallPillBtn("|<", active = false) {
            val prev = PlayerHolder.prevInQueue() ?: return@smallPillBtn
            openPlayer(prev)
        }
        miniPlayBtn = smallPillBtn("||", active = true) {
            val exo = PlayerHolder.player ?: return@smallPillBtn
            exo.playWhenReady = !exo.playWhenReady
            refreshMiniPlayer()
            if (PlayerHolder.backgroundPlayEnabled) {
                try { BackgroundPlaybackService.startOrUpdate(this) } catch (_: Exception) {}
            }
        }
        val nextBtn = smallPillBtn(">|", active = false) {
            val next = PlayerHolder.nextInQueue() ?: return@smallPillBtn
            openPlayer(next)
        }
        val stopBtn = smallPillBtn("×", active = false) {
            BackgroundPlaybackService.stop(this)
            PlayerHolder.release()
            refreshMiniPlayer()
        }

        bar.addView(miniThumb, LinearLayout.LayoutParams(dp(40), dp(40)))
        bar.addView(spacerW(dp(8)))
        bar.addView(infoCol, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        bar.addView(spacerW(dp(6)))
        bar.addView(prevBtn)
        bar.addView(spacerW(dp(4)))
        bar.addView(miniPlayBtn)
        bar.addView(spacerW(dp(4)))
        bar.addView(nextBtn)
        bar.addView(spacerW(dp(4)))
        bar.addView(stopBtn)
        return bar
    }

    private var lastMiniThumbUrl = ""
    private fun refreshMiniPlayer() {
        val exo = PlayerHolder.player
        val cur = PlayerHolder.currentVideoJson
        if (exo == null || cur == null) {
            miniPlayerBar.visibility = View.GONE
            return
        }
        miniPlayerBar.visibility = View.VISIBLE
        miniTitle.text = cur.optString("title", "Now playing")
        val pos = WatchkittyCore.formatDuration((exo.currentPosition / 1000L).coerceAtLeast(0L)).ifEmpty { "0:00" }
        val dur = if (exo.duration > 0L) WatchkittyCore.formatDuration(exo.duration / 1000L) else ""
        val mode = if (PlayerHolder.audioOnlyMode) "Audio-only · " else ""
        miniSub.text = if (dur.isNotEmpty()) "$mode$pos / $dur" else "$mode$pos"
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

        // Topic chips row (mockups 1 & 2)
        val topicScroll = HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
            setPadding(0, dp(2), 0, dp(8))
        }
        val topicRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        for (topic in discoveryTopics) {
            val isActive = topic == activeTopic
            topicRow.addView(smallPillBtn(topic, active = isActive) {
                activeTopic = topic
                if (topic == "All") {
                    renderHome()
                } else {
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

        // Subtle local-first Shorts launch card
        val shortsRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            background = cardDrawable(p.surface, p.border, 12)
            setPadding(dp(12), dp(10), dp(12), dp(10))
            isFocusable = true
            isClickable = true
            setOnClickListener {
                startActivity(Intent(this@MainActivity, ShortsActivity::class.java))
            }
        }
        val sIcon = ImageView(this).apply {
            setImageDrawable(NavIconDrawable(IconKind.SHORTS, p.frame))
        }
        shortsRow.addView(sIcon, LinearLayout.LayoutParams(dp(22), dp(22)))
        shortsRow.addView(spacerW(dp(10)))
        val sInfo = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        sInfo.addView(TextView(this).apply {
            text = "Watch Shorts"
            textSize = 14f
            setTypeface(null, Typeface.BOLD)
            setTextColor(p.textPrimary)
        })
        sInfo.addView(TextView(this).apply {
            text = "Vertical short-form feed · swipe or D-pad up/down"
            textSize = 11f
            setTextColor(p.textMuted)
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
                    val viewAll = TextView(this).apply {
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
                    }
                    headerRow.addView(viewAll)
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
                        val s = saved.getJSONObject(i)
                        contentContainer.addView(videoCard(savedToVideoSummary(s), null, 0f))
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
        val subs = listOf(
            "history" to "History",
            "subs" to "Subscriptions",
            "downloads" to "Downloads"
        )
        for ((k, label) in subs) {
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
                if (hist.length() == 0) {
                    contentContainer.addView(mutedLabel("Watch history is empty."))
                } else {
                    for (i in 0 until hist.length()) {
                        val h = hist.getJSONObject(i)
                        val pos = h.optDouble("position_seconds", 0.0)
                        val dur = h.optDouble("duration_seconds", 0.0)
                        val frac = if (dur > 1.0) (pos / dur).toFloat().coerceIn(0f, 1f) else 0f
                        contentContainer.addView(
                            videoCard(
                                historyToVideoSummary(h),
                                if (pos > 2.0) "Progress ${WatchkittyCore.formatDuration(pos.toLong())}" else null,
                                frac
                            )
                        )
                        contentContainer.addView(spacerH(dp(8)))
                    }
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
                if (saved.length() == 0) {
                    contentContainer.addView(mutedLabel("No saved videos yet."))
                } else {
                    for (i in 0 until saved.length()) {
                        contentContainer.addView(videoCard(savedToVideoSummary(saved.getJSONObject(i)), null, 0f))
                        contentContainer.addView(spacerH(dp(8)))
                    }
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
                if (subs.length() == 0) {
                    contentContainer.addView(mutedLabel("No subscriptions yet. Search for channels and subscribe locally in SQLite."))
                } else {
                    for (i in 0 until subs.length()) {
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
    }

    private fun renderDownloadsInto() {
        contentContainer.addView(sectionHeader("Downloads"))
        contentContainer.addView(mutedLabel(WatchkittyCore.downloadsDir(this).absolutePath))
        contentContainer.addView(spacerH(dp(6)))
        WatchkittyCore.executor.execute {
            val list = WatchkittyCore.listDownloads().getOrNull() ?: JSONArray()
            uiHandler.post {
                if (activeTab != "library" || activeLibrarySubTab != "downloads") return@post
                if (list.length() == 0) {
                    contentContainer.addView(
                        mutedLabel("No downloads yet. Open any video and tap Download for Video + Audio, Video only, or Audio only.")
                    )
                } else {
                    for (i in 0 until list.length()) {
                        contentContainer.addView(downloadCard(list.getJSONObject(i)))
                        contentContainer.addView(spacerH(dp(8)))
                    }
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
        topRow.addView(spacerW(dp(8)))
        topRow.addView(smallPillBtn("Clear queue", active = false) {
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
        if (filePath.isNotEmpty()) {
            info.addView(TextView(this).apply {
                text = filePath
                textSize = 11f
                setTextColor(p.textMuted)
                maxLines = 2
                ellipsize = TextUtils.TruncateAt.MIDDLE
            })
        }
        if (err.isNotEmpty()) {
            info.addView(TextView(this).apply {
                text = err
                textSize = 11f
                setTextColor(p.danger)
            })
        }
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

        // Thumbnail frame with duration badge + terracotta resume progress bar (matches mockups 1 & 2!)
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
            val lp = FrameLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM or Gravity.END).apply {
                rightMargin = dp(4)
                bottomMargin = if (progressFrac > 0.01f) dp(6) else dp(4)
            }
            thumbFrame.addView(badge, lp)
        }
        if (progressFrac > 0.01f) {
            val progBg = View(this).apply { setBackgroundColor(Color.parseColor("#66000000")) }
            thumbFrame.addView(progBg, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(4), Gravity.BOTTOM))
            val progFill = View(this).apply { setBackgroundColor(p.frame) }
            val fillW = (tw * progressFrac.coerceIn(0.03f, 1f)).toInt()
            thumbFrame.addView(progFill, FrameLayout.LayoutParams(fillW, dp(4), Gravity.BOTTOM or Gravity.START))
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
        val metaParts = mutableListOf<String>()
        val chName = video.optString("channel_name", "")
        if (chName.isNotEmpty() && chName != "null") metaParts.add(chName)
        val views = video.optString("view_count_text", "")
        if (views.isNotEmpty() && views != "null") metaParts.add(views)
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
            val count = PlayerHolder.addToQueue(video)
            Toast.makeText(this, "Added to queue ($count)", Toast.LENGTH_SHORT).show()
        })
        return row
    }

    private fun channelCard(ch: JSONObject): View {
        val p = pal()
        val id = ch.optString("id", "")
        val card = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = cardDrawable(p.surface, p.border, 12)
            setPadding(dp(14), dp(12), dp(14), dp(12))
            isFocusable = true
            isClickable = true
            setOnClickListener {
                startActivity(Intent(this@MainActivity, ChannelActivity::class.java).putExtra("channel_id", id))
            }
        }
        card.addView(TextView(this).apply {
            text = ch.optString("name", "Channel")
            textSize = if (isTv) 17f else 15f
            setTypeface(null, Typeface.BOLD)
            setTextColor(p.textPrimary)
        })
        val sub = ch.optString("subscriber_count_text", "")
        if (sub.isNotEmpty() && sub != "null") card.addView(mutedLabel(sub))
        return card
    }

    private fun playlistCard(pl: JSONObject): View {
        val p = pal()
        val id = pl.optString("id", "")
        val card = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = cardDrawable(p.surface, p.border, 12)
            setPadding(dp(14), dp(12), dp(14), dp(12))
            isFocusable = true
            isClickable = true
            setOnClickListener {
                startActivity(Intent(this@MainActivity, PlaylistActivity::class.java).putExtra("playlist_id", id))
            }
        }
        card.addView(TextView(this).apply {
            text = "Playlist · ${pl.optString("title", "Playlist")}"
            textSize = if (isTv) 16f else 14f
            setTypeface(null, Typeface.BOLD)
            setTextColor(if (WatchkittyCore.isLightTheme) p.frame else p.accent)
        })
        val count = pl.optString("video_count_text", "")
        if (count.isNotEmpty() && count != "null") card.addView(mutedLabel(count))
        return card
    }

    private fun iconActionButton(kind: IconKind, active: Boolean, onClick: () -> Unit): View {
        val p = pal()
        val sz = if (isTv) dp(40) else dp(36)
        val wrap = FrameLayout(this).apply {
            background = pillDrawable(active = false, radiusDp = 12).let {
                val fill = if (active) p.elevated else p.surface
                val stroke = if (active) p.frame else p.border
                val normal = WatchkittyCore.roundedCardDrawable(fill, stroke, dp(10).toFloat(), dp(1).coerceAtLeast(1))
                val focused = WatchkittyCore.roundedCardDrawable(p.elevated, p.accent, dp(10).toFloat(), dp(2).coerceAtLeast(2))
                StateListDrawable().apply {
                    addState(intArrayOf(android.R.attr.state_focused), focused)
                    addState(intArrayOf(android.R.attr.state_pressed), focused)
                    addState(intArrayOf(), normal)
                }
            }
            isFocusable = true
            isClickable = true
            layoutParams = LinearLayout.LayoutParams(sz, sz)
            setOnClickListener { onClick() }
        }
        val iv = ImageView(this).apply {
            setImageDrawable(NavIconDrawable(kind, if (active) p.frame else p.textPrimary))
        }
        val iconSz = dp(18)
        wrap.addView(iv, FrameLayout.LayoutParams(iconSz, iconSz, Gravity.CENTER))
        return wrap
    }

    private fun smallPillBtn(label: String, active: Boolean, onClick: () -> Unit): TextView =
        TextView(this).apply {
            val p = pal()
            text = label
            textSize = if (isTv) 13.5f else 12f
            setTypeface(null, if (active) Typeface.BOLD else Typeface.NORMAL)
            setTextColor(if (active) p.frameText else p.textPrimary)
            background = pillDrawable(active, 16)
            setPadding(dp(12), dp(6), dp(12), dp(6))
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

    private fun spacerW(px: Int): View = View(this).apply {
        layoutParams = LinearLayout.LayoutParams(px, 1)
    }

    private fun spacerH(px: Int): View = View(this).apply {
        layoutParams = LinearLayout.LayoutParams(1, px)
    }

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
            Toast.makeText(
                this,
                "No speech recognition service installed on this device.",
                Toast.LENGTH_LONG
            ).show()
        }
    }

    @Deprecated("Deprecated in Java")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == VOICE_SEARCH_REQ && resultCode == RESULT_OK) {
            val matches = data?.getStringArrayListExtra(RecognizerIntent.EXTRA_RESULTS)
            val transcript = matches?.firstOrNull()?.trim().orEmpty()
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
        startActivity(
            Intent(this, PlayerActivity::class.java)
                .putExtra("video_json", video.toString())
        )
    }

    private enum class IconKind { HOME, SHORTS, QUEUE, SAVED, LIBRARY, MIC, SEARCH, SETTINGS, SUN, MOON }

    /** Minimal vector-sharp Canvas drawable working identically from Android API 21 through API 36. */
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
            val w = b.width().toFloat()
            val h = b.height().toFloat()
            if (w <= 0f || h <= 0f) return
            val s = minOf(w, h)
            val ox = b.left + (w - s) / 2f
            val oy = b.top + (h - s) / 2f
            strokePaint.strokeWidth = (s * 0.095f).coerceAtLeast(1.8f)

            fun x(f: Float) = ox + s * f
            fun y(f: Float) = oy + s * f

            when (kind) {
                IconKind.HOME -> {
                    val p = Path().apply {
                        moveTo(x(0.15f), y(0.48f))
                        lineTo(x(0.50f), y(0.16f))
                        lineTo(x(0.85f), y(0.48f))
                        lineTo(x(0.76f), y(0.48f))
                        lineTo(x(0.76f), y(0.84f))
                        lineTo(x(0.58f), y(0.84f))
                        lineTo(x(0.58f), y(0.60f))
                        lineTo(x(0.42f), y(0.60f))
                        lineTo(x(0.42f), y(0.84f))
                        lineTo(x(0.24f), y(0.84f))
                        lineTo(x(0.24f), y(0.48f))
                        close()
                    }
                    canvas.drawPath(p, strokePaint)
                }
                IconKind.SHORTS -> {
                    val p = Path().apply {
                        moveTo(x(0.58f), y(0.12f))
                        lineTo(x(0.24f), y(0.54f))
                        lineTo(x(0.50f), y(0.54f))
                        lineTo(x(0.42f), y(0.88f))
                        lineTo(x(0.76f), y(0.46f))
                        lineTo(x(0.50f), y(0.46f))
                        close()
                    }
                    canvas.drawPath(p, strokePaint)
                }
                IconKind.QUEUE -> {
                    canvas.drawLine(x(0.16f), y(0.28f), x(0.68f), y(0.28f), strokePaint)
                    canvas.drawLine(x(0.16f), y(0.50f), x(0.68f), y(0.50f), strokePaint)
                    canvas.drawLine(x(0.16f), y(0.72f), x(0.52f), y(0.72f), strokePaint)
                    val tri = Path().apply {
                        moveTo(x(0.66f), y(0.60f))
                        lineTo(x(0.88f), y(0.72f))
                        lineTo(x(0.66f), y(0.84f))
                        close()
                    }
                    canvas.drawPath(tri, fillPaint)
                }
                IconKind.SAVED -> {
                    val p = Path().apply {
                        moveTo(x(0.26f), y(0.16f))
                        lineTo(x(0.74f), y(0.16f))
                        lineTo(x(0.74f), y(0.84f))
                        lineTo(x(0.50f), y(0.66f))
                        lineTo(x(0.26f), y(0.84f))
                        close()
                    }
                    canvas.drawPath(p, strokePaint)
                }
                IconKind.LIBRARY -> {
                    canvas.drawRoundRect(RectF(x(0.18f), y(0.28f), x(0.82f), y(0.82f)), s * 0.08f, s * 0.08f, strokePaint)
                    canvas.drawLine(x(0.28f), y(0.16f), x(0.72f), y(0.16f), strokePaint)
                    val tri = Path().apply {
                        moveTo(x(0.43f), y(0.44f))
                        lineTo(x(0.63f), y(0.55f))
                        lineTo(x(0.43f), y(0.66f))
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
                    canvas.drawCircle(x(0.50f), y(0.50f), s * 0.16f, strokePaint)
                    for (i in 0 until 8) {
                        val a = Math.toRadians((i * 45).toDouble())
                        val r1 = s * 0.27f
                        val r2 = s * 0.39f
                        canvas.drawLine(
                            x(0.5f) + (Math.cos(a) * r1).toFloat(),
                            y(0.5f) + (Math.sin(a) * r1).toFloat(),
                            x(0.5f) + (Math.cos(a) * r2).toFloat(),
                            y(0.5f) + (Math.sin(a) * r2).toFloat(),
                            strokePaint
                        )
                    }
                }
                IconKind.SUN -> {
                    canvas.drawCircle(x(0.50f), y(0.50f), s * 0.18f, strokePaint)
                    for (i in 0 until 8) {
                        val a = Math.toRadians((i * 45).toDouble())
                        val r1 = s * 0.29f
                        val r2 = s * 0.40f
                        canvas.drawLine(
                            x(0.5f) + (Math.cos(a) * r1).toFloat(),
                            y(0.5f) + (Math.sin(a) * r1).toFloat(),
                            x(0.5f) + (Math.cos(a) * r2).toFloat(),
                            y(0.5f) + (Math.sin(a) * r2).toFloat(),
                            strokePaint
                        )
                    }
                }
                IconKind.MOON -> {
                    val p = Path().apply {
                        addCircle(x(0.48f), y(0.50f), s * 0.30f, Path.Direction.CW)
                    }
                    val cut = Path().apply {
                        addCircle(x(0.62f), y(0.40f), s * 0.24f, Path.Direction.CW)
                    }
                    p.op(cut, Path.Op.DIFFERENCE)
                    canvas.drawPath(p, fillPaint)
                }
            }
        }

        override fun setAlpha(alpha: Int) {
            strokePaint.alpha = alpha
            fillPaint.alpha = alpha
        }

        override fun setColorFilter(colorFilter: ColorFilter?) {
            strokePaint.colorFilter = colorFilter
            fillPaint.colorFilter = colorFilter
        }

        @Deprecated("Deprecated in Java")
        override fun getOpacity(): Int = PixelFormat.TRANSLUCENT
    }
}
