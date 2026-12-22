package com.watchkitty.app

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.speech.RecognizerIntent
import android.graphics.Color
import android.graphics.Typeface
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.text.TextUtils
import android.view.Gravity
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.widget.Button
import android.widget.EditText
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
    private lateinit var contentContainer: LinearLayout
    private lateinit var statusText: TextView
    private lateinit var searchInput: EditText
    private lateinit var miniPlayerBar: LinearLayout
    private lateinit var miniTitle: TextView
    private lateinit var miniSub: TextView
    private lateinit var miniPlayBtn: Button
    private val VOICE_SEARCH_REQ = 402
    private var activeTab = "home"
    private var searchGen = 0L

    private val discoveryTopics = listOf(
        "Rust programming",
        "Linux desktop",
        "Open source software",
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

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        isTv = WatchkittyCore.isTelevision(this)
        setContentView(buildRootLayout())

        statusText.text = "Initializing native Rust core…"
        WatchkittyCore.executor.execute {
            val initRes = WatchkittyCore.ensureInit(this)
            uiHandler.post {
                if (initRes.isFailure) {
                    statusText.text = "Core init failed: ${initRes.exceptionOrNull()?.message}"
                    statusText.setTextColor(Color.parseColor("#C9523F"))
                } else {
                    coreReady = true
                    val prefs = WatchkittyCore.loadPreferences().getOrNull()
                    if (prefs != null) {
                        PlayerHolder.backgroundPlayEnabled = prefs.optBoolean("background_play", true)
                    }
                    val modeLabel = if (isTv) "Android TV mode" else "Mobile mode"
                    statusText.text = "Watchkitty ready · $modeLabel · libwatchkitty_core active"
                    renderActiveTab()
                }
            }
        }
    }

    override fun onResume() {
        super.onResume()
        refreshMiniPlayer()
        uiHandler.removeCallbacks(miniBarTick)
        uiHandler.postDelayed(miniBarTick, 800L)
        if (coreReady && activeTab != "search") {
            renderActiveTab()
        }
    }

    override fun onPause() {
        uiHandler.removeCallbacks(miniBarTick)
        super.onPause()
    }

    private fun renderActiveTab() {
        when (activeTab) {
            "home" -> renderHome()
            "history" -> renderHistory()
            "saved" -> renderSaved()
            "subs" -> renderSubscriptions()
            "downloads" -> renderDownloads()
            "queue" -> renderQueue()
        }
    }

    private fun dp(value: Int): Int =
        (value * resources.displayMetrics.density).toInt()

    private fun buildRootLayout(): View {
        val pad = if (isTv) dp(28) else dp(12)
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(Color.parseColor("#151B19"))
            setPadding(pad, if (isTv) dp(20) else dp(10), pad, dp(10))
        }

        // Top bar: Kitty icon + Title + Search + Mic + Settings
        val header = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        val logoIcon = ImageView(this).apply {
            setImageResource(R.drawable.ic_launcher)
            scaleType = ImageView.ScaleType.CENTER_CROP
            setPadding(0, 0, dp(8), 0)
        }
        val title = TextView(this).apply {
            text = "Watchkitty"
            textSize = if (isTv) 26f else 20f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.parseColor("#7CBBB3"))
            setPadding(0, 0, dp(10), 0)
        }
        searchInput = EditText(this).apply {
            hint = "Search videos, channels, playlists…"
            setHintTextColor(Color.parseColor("#8F9E96"))
            setTextColor(Color.parseColor("#EFE7D8"))
            setBackgroundResource(R.drawable.focus_card_bg)
            setPadding(dp(12), dp(8), dp(12), dp(8))
            textSize = if (isTv) 16f else 14f
            isSingleLine = true
            imeOptions = EditorInfo.IME_ACTION_SEARCH
            setOnEditorActionListener { _, actionId, event ->
                if (actionId == EditorInfo.IME_ACTION_SEARCH ||
                    (event != null && event.keyCode == KeyEvent.KEYCODE_ENTER && event.action == KeyEvent.ACTION_DOWN)
                ) {
                    runSearch(text.toString())
                    true
                } else false
            }
        }
        val voiceBtn = styledButton("Mic") { startVoiceSearch() }
        val searchBtn = styledButton("Search") { runSearch(searchInput.text.toString()) }
        val settingsBtn = styledButton("Settings") {
            startActivity(Intent(this, SettingsActivity::class.java))
        }
        header.addView(logoIcon, LinearLayout.LayoutParams(if (isTv) dp(42) else dp(32), if (isTv) dp(42) else dp(32)))
        header.addView(title)
        header.addView(searchInput, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        header.addView(spacerW(dp(6)))
        header.addView(voiceBtn)
        header.addView(spacerW(dp(6)))
        header.addView(searchBtn)
        header.addView(spacerW(dp(6)))
        header.addView(settingsBtn)
        root.addView(header)

        // Navigation strip (fully D-pad focusable)
        val navScroll = HorizontalScrollView(this).apply { isHorizontalScrollBarEnabled = false }
        val navRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(0, dp(10), 0, dp(8))
        }
        val tabs = listOf(
            "Home" to { activeTab = "home"; renderHome() },
            "History" to { activeTab = "history"; renderHistory() },
            "Saved" to { activeTab = "saved"; renderSaved() },
            "Subscriptions" to { activeTab = "subs"; renderSubscriptions() },
            "Queue" to { activeTab = "queue"; renderQueue() },
            "Downloads" to { activeTab = "downloads"; renderDownloads() }
        )
        for ((label, action) in tabs) {
            navRow.addView(styledButton(label) { action() })
            navRow.addView(spacerW(dp(8)))
        }
        navScroll.addView(navRow)
        root.addView(navScroll)

        statusText = TextView(this).apply {
            textSize = if (isTv) 13f else 11f
            setTextColor(Color.parseColor("#8F9E96"))
            setPadding(0, 0, 0, dp(8))
        }
        root.addView(statusText)

        val scroll = ScrollView(this).apply { isFillViewport = true }
        contentContainer = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(0, 0, 0, dp(24))
        }
        scroll.addView(contentContainer)
        root.addView(scroll, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f))

        // Persistent bottom mini-player bar for active background playback
        miniPlayerBar = buildMiniPlayerBar()
        miniPlayerBar.visibility = View.GONE
        root.addView(miniPlayerBar, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        return root
    }

    private fun buildMiniPlayerBar(): LinearLayout {
        val bar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setBackgroundResource(R.drawable.focus_card_bg)
            setPadding(dp(12), dp(8), dp(12), dp(8))
        }
        val infoCol = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            isFocusable = true
            isClickable = true
            setOnClickListener {
                val cur = PlayerHolder.currentVideoJson ?: return@setOnClickListener
                startActivity(
                    Intent(this@MainActivity, PlayerActivity::class.java)
                        .putExtra("video_json", cur.toString())
                )
            }
        }
        miniTitle = TextView(this).apply {
            textSize = if (isTv) 15f else 13f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.parseColor("#EFE7D8"))
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        }
        miniSub = TextView(this).apply {
            textSize = 11f
            setTextColor(Color.parseColor("#7CBBB3"))
            maxLines = 1
        }
        infoCol.addView(miniTitle)
        infoCol.addView(miniSub)

        miniPlayBtn = styledButton("Pause") {
            val exo = PlayerHolder.player ?: return@styledButton
            exo.playWhenReady = !exo.playWhenReady
            refreshMiniPlayer()
            if (PlayerHolder.backgroundPlayEnabled) {
                try { BackgroundPlaybackService.startOrUpdate(this) } catch (_: Exception) {}
            }
        }
        val openBtn = styledButton("Open") {
            val cur = PlayerHolder.currentVideoJson ?: return@styledButton
            startActivity(
                Intent(this@MainActivity, PlayerActivity::class.java)
                    .putExtra("video_json", cur.toString())
            )
        }
        val stopBtn = styledButton("Stop") {
            BackgroundPlaybackService.stop(this)
            PlayerHolder.release()
            refreshMiniPlayer()
        }

        bar.addView(infoCol, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        bar.addView(spacerW(dp(6)))
        bar.addView(miniPlayBtn)
        bar.addView(spacerW(dp(6)))
        bar.addView(openBtn)
        bar.addView(spacerW(dp(6)))
        bar.addView(stopBtn)
        return bar
    }

    private fun refreshMiniPlayer() {
        val exo = PlayerHolder.player
        val cur = PlayerHolder.currentVideoJson
        if (exo == null || cur == null) {
            miniPlayerBar.visibility = View.GONE
            return
        }
        miniPlayerBar.visibility = View.VISIBLE
        miniTitle.text = cur.optString("title", "Now playing")
        val mode = if (PlayerHolder.audioOnlyMode) "Audio-only (data saver)" else "Background playback"
        val pos = WatchkittyCore.formatDuration((exo.currentPosition / 1000L).coerceAtLeast(0L))
        miniSub.text = if (pos.isNotEmpty()) "$mode · $pos" else mode
        miniPlayBtn.text = if (exo.playWhenReady) "Pause" else "Play"
    }

    private fun styledButton(label: String, onClick: () -> Unit): Button =
        Button(this).apply {
            text = label
            isAllCaps = false
            textSize = if (isTv) 15f else 13f
            setTextColor(Color.parseColor("#EFE7D8"))
            setBackgroundResource(R.drawable.focus_btn_bg)
            setPadding(dp(12), dp(7), dp(12), dp(7))
            isFocusable = true
            isFocusableInTouchMode = false
            setOnClickListener { onClick() }
        }

    private fun spacerW(px: Int): View = View(this).apply {
        layoutParams = LinearLayout.LayoutParams(px, 1)
    }

    private fun spacerH(px: Int): View = View(this).apply {
        layoutParams = LinearLayout.LayoutParams(1, px)
    }

    private fun sectionHeader(textStr: String): TextView = TextView(this).apply {
        text = textStr
        textSize = if (isTv) 20f else 16f
        setTypeface(null, Typeface.BOLD)
        setTextColor(Color.parseColor("#EFE7D8"))
        setPadding(0, dp(10), 0, dp(8))
    }

    private fun renderHome() {
        contentContainer.removeAllViews()
        contentContainer.addView(sectionHeader("Explore topics"))
        val topicScroll = HorizontalScrollView(this).apply { isHorizontalScrollBarEnabled = false }
        val topicRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        for (topic in discoveryTopics) {
            topicRow.addView(styledButton(topic) {
                searchInput.setText(topic)
                runSearch(topic)
            })
            topicRow.addView(spacerW(dp(8)))
        }
        topicScroll.addView(topicRow)
        contentContainer.addView(topicScroll)

        WatchkittyCore.executor.execute {
            val hist = WatchkittyCore.listHistory(10).getOrNull() ?: JSONArray()
            val saved = WatchkittyCore.listSavedVideos().getOrNull() ?: JSONArray()
            uiHandler.post {
                if (activeTab != "home") return@post
                contentContainer.addView(sectionHeader("Continue watching"))
                if (hist.length() == 0) {
                    contentContainer.addView(mutedLabel("No watch history yet. Search or tap a topic above."))
                } else {
                    for (i in 0 until hist.length()) {
                        val h = hist.getJSONObject(i)
                        val v = historyToVideoSummary(h)
                        contentContainer.addView(videoCard(v, "Resume ${WatchkittyCore.formatDuration(h.optDouble("position_seconds", 0.0).toLong())}"))
                        contentContainer.addView(spacerH(dp(8)))
                    }
                }
                if (saved.length() > 0) {
                    contentContainer.addView(sectionHeader("Saved videos"))
                    for (i in 0 until minOf(saved.length(), 6)) {
                        val s = saved.getJSONObject(i)
                        contentContainer.addView(videoCard(savedToVideoSummary(s), null))
                        contentContainer.addView(spacerH(dp(8)))
                    }
                }
            }
        }
    }

    private fun runSearch(rawQuery: String) {
        val q = rawQuery.trim()
        if (q.isEmpty()) return
        activeTab = "search"
        val myGen = ++searchGen
        statusText.text = "Searching InnerTube for \"$q\"…"
        contentContainer.removeAllViews()
        contentContainer.addView(mutedLabel("Loading results…"))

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
                            val ch = channels.getJSONObject(i)
                            contentContainer.addView(channelCard(ch))
                            contentContainer.addView(spacerH(dp(8)))
                        }
                    }
                    if (playlists.length() > 0) {
                        contentContainer.addView(sectionHeader("Playlists"))
                        for (i in 0 until playlists.length()) {
                            val pl = playlists.getJSONObject(i)
                            contentContainer.addView(playlistCard(pl))
                            contentContainer.addView(spacerH(dp(8)))
                        }
                    }
                    if (videos.length() > 0) {
                        contentContainer.addView(sectionHeader("Videos"))
                        for (i in 0 until videos.length()) {
                            val v = videos.getJSONObject(i)
                            contentContainer.addView(videoCard(v, null))
                            contentContainer.addView(spacerH(dp(8)))
                        }
                    }
                    if (videos.length() == 0 && channels.length() == 0 && playlists.length() == 0) {
                        contentContainer.addView(mutedLabel("No results found for \"$q\"."))
                    }
                }.onFailure { err ->
                    statusText.text = "Search failed"
                    contentContainer.addView(mutedLabel("Error: ${err.message}"))
                }
            }
        }
    }

    private fun renderHistory() {
        contentContainer.removeAllViews()
        contentContainer.addView(sectionHeader("Watch history"))
        val clearBtn = styledButton("Clear all history") {
            WatchkittyCore.executor.execute {
                WatchkittyCore.clearHistory()
                uiHandler.post { renderHistory() }
            }
        }
        contentContainer.addView(clearBtn)
        contentContainer.addView(spacerH(dp(10)))
        WatchkittyCore.executor.execute {
            val hist = WatchkittyCore.listHistory(100).getOrNull() ?: JSONArray()
            uiHandler.post {
                if (activeTab != "history") return@post
                if (hist.length() == 0) {
                    contentContainer.addView(mutedLabel("Watch history is empty."))
                } else {
                    for (i in 0 until hist.length()) {
                        val h = hist.getJSONObject(i)
                        contentContainer.addView(
                            videoCard(
                                historyToVideoSummary(h),
                                "Progress ${WatchkittyCore.formatDuration(h.optDouble("position_seconds", 0.0).toLong())}"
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
                        contentContainer.addView(videoCard(savedToVideoSummary(saved.getJSONObject(i)), null))
                        contentContainer.addView(spacerH(dp(8)))
                    }
                }
            }
        }
    }

    private fun renderSubscriptions() {
        contentContainer.removeAllViews()
        contentContainer.addView(sectionHeader("Local subscriptions"))
        WatchkittyCore.executor.execute {
            val subs = WatchkittyCore.listSubscriptions().getOrNull() ?: JSONArray()
            uiHandler.post {
                if (activeTab != "subs") return@post
                if (subs.length() == 0) {
                    contentContainer.addView(mutedLabel("No subscriptions yet. Search for channels to subscribe locally."))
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

    private fun renderDownloads() {
        contentContainer.removeAllViews()
        contentContainer.addView(sectionHeader("Downloads (${WatchkittyCore.downloadsDir(this).absolutePath})"))
        WatchkittyCore.executor.execute {
            val list = WatchkittyCore.listDownloads().getOrNull() ?: JSONArray()
            uiHandler.post {
                if (activeTab != "downloads") return@post
                if (list.length() == 0) {
                    contentContainer.addView(
                        mutedLabel("No downloads yet. Open any video and tap Download for Video + Audio, Video only, or Audio only.")
                    )
                } else {
                    for (i in 0 until list.length()) {
                        val d = list.getJSONObject(i)
                        contentContainer.addView(downloadCard(d))
                        contentContainer.addView(spacerH(dp(8)))
                    }
                }
            }
        }
    }

    private fun downloadCard(d: JSONObject): View {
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
            setBackgroundResource(R.drawable.focus_card_bg)
            setPadding(dp(12), dp(10), dp(12), dp(10))
        }
        val info = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        info.addView(TextView(this).apply {
            text = d.optString("title", "Download")
            textSize = if (isTv) 16f else 14f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.parseColor("#EFE7D8"))
            maxLines = 2
            ellipsize = TextUtils.TruncateAt.END
        })
        info.addView(TextView(this).apply {
            text = "$modeLabel · $status · $mb"
            textSize = 12f
            setTextColor(if (status == "failed") Color.parseColor("#C9523F") else Color.parseColor("#7CBBB3"))
        })
        if (filePath.isNotEmpty()) {
            info.addView(TextView(this).apply {
                text = filePath
                textSize = 11f
                setTextColor(Color.parseColor("#8F9E96"))
                maxLines = 2
                ellipsize = TextUtils.TruncateAt.MIDDLE
            })
        }
        if (err.isNotEmpty()) {
            info.addView(TextView(this).apply {
                text = err
                textSize = 11f
                setTextColor(Color.parseColor("#C9523F"))
            })
        }

        val delBtn = styledButton("Delete") {
            WatchkittyCore.executor.execute {
                try { if (filePath.isNotEmpty()) File(filePath).delete() } catch (_: Exception) {}
                try { if (secondaryPath.isNotEmpty()) File(secondaryPath).delete() } catch (_: Exception) {}
                WatchkittyCore.deleteDownload(id)
                uiHandler.post { renderDownloads() }
            }
        }
        row.addView(info, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        row.addView(spacerW(dp(8)))
        row.addView(delBtn)
        return row
    }

    private fun videoCard(video: JSONObject, extraTag: String?): View {
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setBackgroundResource(R.drawable.focus_card_bg)
            setPadding(dp(10), dp(10), dp(12), dp(10))
            isFocusable = true
            isClickable = true
            setOnClickListener { openPlayer(video) }
        }
        val tw = if (isTv) dp(192) else dp(136)
        val th = if (isTv) dp(108) else dp(76)
        val thumb = ImageView(this).apply {
            scaleType = ImageView.ScaleType.CENTER_CROP
            setBackgroundColor(Color.parseColor("#293430"))
        }
        val thumbUrl = video.optString("thumbnail_url", "")
        if (thumbUrl.isNotEmpty()) {
            WatchkittyCore.executor.execute {
                val bmp = WatchkittyCore.fetchBitmap(thumbUrl)
                if (bmp != null) uiHandler.post { thumb.setImageBitmap(bmp) }
            }
        }
        row.addView(thumb, LinearLayout.LayoutParams(tw, th))
        row.addView(spacerW(dp(12)))

        val info = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        val titleTv = TextView(this).apply {
            text = video.optString("title", "Untitled")
            textSize = if (isTv) 17f else 14f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.parseColor("#EFE7D8"))
            maxLines = 2
            ellipsize = TextUtils.TruncateAt.END
        }
        val durSecs = video.optLong("duration_seconds", 0L)
        val metaParts = mutableListOf<String>()
        val chName = video.optString("channel_name", "")
        if (chName.isNotEmpty()) metaParts.add(chName)
        if (durSecs > 0L) metaParts.add(WatchkittyCore.formatDuration(durSecs))
        val views = video.optString("view_count_text", "")
        if (views.isNotEmpty() && views != "null") metaParts.add(views)
        val metaTv = TextView(this).apply {
            text = metaParts.joinToString(" · ")
            textSize = if (isTv) 13f else 12f
            setTextColor(Color.parseColor("#C3B8A4"))
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        }
        info.addView(titleTv)
        info.addView(spacerH(dp(4)))
        info.addView(metaTv)
        if (!extraTag.isNullOrBlank()) {
            info.addView(TextView(this).apply {
                text = extraTag
                textSize = 11f
                setTextColor(Color.parseColor("#7CBBB3"))
            })
        }
        row.addView(info, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        row.addView(spacerW(dp(6)))
        val qBtn = styledButton("+Q") {
            val count = PlayerHolder.addToQueue(video)
            Toast.makeText(this, "Added to queue ($count)", Toast.LENGTH_SHORT).show()
        }
        row.addView(qBtn)
        return row
    }

    private fun renderQueue() {
        contentContainer.removeAllViews()
        contentContainer.addView(sectionHeader("Playback Queue (${PlayerHolder.queue.size})"))
        val topRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        val apBtn = styledButton(if (PlayerHolder.autoplayEnabled) "Autoplay: ON" else "Autoplay: OFF") {
            PlayerHolder.autoplayEnabled = !PlayerHolder.autoplayEnabled
            WatchkittyCore.executor.execute {
                val p = WatchkittyCore.loadPreferences().getOrNull() ?: JSONObject()
                p.put("autoplay_next", PlayerHolder.autoplayEnabled)
                WatchkittyCore.savePreferences(p)
            }
            renderQueue()
        }
        val clearBtn = styledButton("Clear queue") {
            PlayerHolder.queue.clear()
            PlayerHolder.queueIndex = -1
            renderQueue()
        }
        topRow.addView(apBtn)
        topRow.addView(spacerW(dp(8)))
        topRow.addView(clearBtn)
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
                setBackgroundResource(R.drawable.focus_card_bg)
                setPadding(dp(10), dp(8), dp(10), dp(8))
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
                text = (if (isNow) "â–¶ " else "${i + 1}. ") + v.optString("title", "Video")
                textSize = 14f
                setTypeface(null, Typeface.BOLD)
                setTextColor(if (isNow) Color.parseColor("#7CBBB3") else Color.parseColor("#EFE7D8"))
                maxLines = 2
                ellipsize = TextUtils.TruncateAt.END
            })
            info.addView(mutedLabel(v.optString("channel_name", "")))
            card.addView(info, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
            card.addView(spacerW(dp(4)))
            card.addView(styledButton("â†‘") { PlayerHolder.moveItem(i, -1); renderQueue() })
            card.addView(spacerW(dp(4)))
            card.addView(styledButton("â†“") { PlayerHolder.moveItem(i, 1); renderQueue() })
            card.addView(spacerW(dp(4)))
            card.addView(styledButton("X") { PlayerHolder.removeAt(i); renderQueue() })
            contentContainer.addView(card)
            contentContainer.addView(spacerH(dp(8)))
        }
    }

    private fun channelCard(ch: JSONObject): View {
        val id = ch.optString("id", "")
        val card = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundResource(R.drawable.focus_card_bg)
            setPadding(dp(14), dp(12), dp(14), dp(12))
            isFocusable = true
            isClickable = true
            setOnClickListener {
                startActivity(Intent(this@MainActivity, ChannelActivity::class.java).putExtra("channel_id", id))
            }
        }
        card.addView(TextView(this).apply {
            text = ch.optString("name", "Channel")
            textSize = if (isTv) 18f else 15f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.parseColor("#EFE7D8"))
        })
        val sub = ch.optString("subscriber_count_text", "")
        if (sub.isNotEmpty() && sub != "null") {
            card.addView(mutedLabel(sub))
        }
        return card
    }

    private fun playlistCard(pl: JSONObject): View {
        val id = pl.optString("id", "")
        val card = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundResource(R.drawable.focus_card_bg)
            setPadding(dp(14), dp(12), dp(14), dp(12))
            isFocusable = true
            isClickable = true
            setOnClickListener {
                startActivity(Intent(this@MainActivity, PlaylistActivity::class.java).putExtra("playlist_id", id))
            }
        }
        card.addView(TextView(this).apply {
            text = "[Playlist] ${pl.optString("title", "Playlist")}"
            textSize = if (isTv) 17f else 14f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.parseColor("#7CBBB3"))
        })
        val count = pl.optString("video_count_text", "")
        if (count.isNotEmpty() && count != "null") card.addView(mutedLabel(count))
        return card
    }

    private fun mutedLabel(msg: String): TextView = TextView(this).apply {
        text = msg
        textSize = if (isTv) 14f else 12f
        setTextColor(Color.parseColor("#C3B8A4"))
        setPadding(0, dp(4), 0, dp(4))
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
}
