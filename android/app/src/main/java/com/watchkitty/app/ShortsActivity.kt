package com.watchkitty.app

import android.annotation.SuppressLint
import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.graphics.Color
import android.graphics.Typeface
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.text.TextUtils
import android.view.GestureDetector
import android.view.Gravity
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import androidx.annotation.OptIn
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.exoplayer.DefaultLoadControl
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.MergingMediaSource
import androidx.media3.exoplayer.source.ProgressiveMediaSource
import androidx.media3.ui.PlayerView
import org.json.JSONArray
import org.json.JSONObject
import kotlin.math.abs

/**
 * Vertical full-screen Shorts player for mobile & Android TV.
 * Supports swipe up/down (touch), D-pad Up/Down (TV remote), looping playback,
 * Like/Save/+Queue/Share/Comments/Open Full Player, and Audio-only mode.
 */
@OptIn(UnstableApi::class)
class ShortsActivity : Activity() {
    private val uiHandler = Handler(Looper.getMainLooper())
    private var exo: ExoPlayer? = null
    private lateinit var playerView: PlayerView
    private lateinit var titleTv: TextView
    private lateinit var channelTv: TextView
    private lateinit var indexTv: TextView
    private lateinit var statusPill: TextView
    private lateinit var likeBtn: Button
    private lateinit var saveBtn: Button

    private val shorts = mutableListOf<JSONObject>()
    private var currentIndex = 0
    private val savedIds = mutableSetOf<String>()
    private lateinit var gestureDetector: GestureDetector
    private var downY = 0f

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)

        val loadControl = DefaultLoadControl.Builder()
            .setBufferDurationsMs(10_000, 45_000, 1_000, 2_500)
            .setPrioritizeTimeOverSizeThresholds(true)
            .build()
        val audioAttrs = AudioAttributes.Builder()
            .setUsage(C.USAGE_MEDIA)
            .setContentType(C.AUDIO_CONTENT_TYPE_MOVIE)
            .build()
        exo = ExoPlayer.Builder(this)
            .setLoadControl(loadControl)
            .setAudioAttributes(audioAttrs, true)
            .build().apply {
                repeatMode = Player.REPEAT_MODE_ONE
            }

        setContentView(buildUi())
        playerView.player = exo
        setupTouch()

        exo?.addListener(object : Player.Listener {
            override fun onPlaybackStateChanged(state: Int) {
                when (state) {
                    Player.STATE_BUFFERING -> showStatus("Buffering…")
                    Player.STATE_READY -> hideStatus()
                    else -> {}
                }
            }

            override fun onPlayerError(error: PlaybackException) {
                showStatus("Playback error — swipe for next Short")
            }
        })

        showStatus("Loading Shorts…")
        WatchkittyCore.executor.execute {
            WatchkittyCore.ensureInit(this)
            val saved = WatchkittyCore.listSavedVideos().getOrNull() ?: JSONArray()
            for (i in 0 until saved.length()) {
                savedIds.add(saved.getJSONObject(i).optString("video_id"))
            }
            val res = WatchkittyCore.getShortsFeed()
            uiHandler.post {
                res.onSuccess { arr ->
                    shorts.clear()
                    for (i in 0 until arr.length()) shorts.add(arr.getJSONObject(i))
                    if (shorts.isEmpty()) {
                        showStatus("No Shorts found. Pull again later.")
                    } else {
                        playShortAt(0)
                    }
                }.onFailure { err ->
                    showStatus("Failed loading Shorts: ${err.message}")
                }
            }
        }
    }

    private fun dp(v: Int): Int = (v * resources.displayMetrics.density).toInt()

    private fun showStatus(msg: String) {
        statusPill.text = msg
        statusPill.visibility = View.VISIBLE
    }

    private fun hideStatus() {
        statusPill.visibility = View.GONE
    }

    private fun buildUi(): View {
        val frame = FrameLayout(this).apply { setBackgroundColor(Color.BLACK) }

        playerView = PlayerView(this).apply {
            useController = false
            setShowBuffering(PlayerView.SHOW_BUFFERING_NEVER)
        }
        frame.addView(playerView, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))

        // Top bar
        val topBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(12), dp(12), dp(12), dp(8))
            setBackgroundColor(Color.parseColor("#66000000"))
        }
        val backBtn = pillBtn("Back") { finish() }
        indexTv = TextView(this).apply {
            text = "Shorts"
            textSize = 15f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.parseColor("#F0E8DA"))
            setPadding(dp(12), 0, 0, 0)
        }
        topBar.addView(backBtn)
        topBar.addView(indexTv, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        topBar.addView(pillBtn("▲") { prevShort() })
        topBar.addView(View(this).apply { layoutParams = LinearLayout.LayoutParams(dp(6), 1) })
        topBar.addView(pillBtn("▼") { nextShort() })
        frame.addView(topBar, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.TOP))

        // Clean status pill (GONE when playing so no black square ever appears!)
        statusPill = TextView(this).apply {
            textSize = 13f
            setTextColor(Color.parseColor("#F0E8DA"))
            background = WatchkittyCore.roundedCardDrawable(Color.parseColor("#CC1A1815"), Color.parseColor("#AB503E"), dp(12).toFloat())
            setPadding(dp(14), dp(8), dp(14), dp(8))
            visibility = View.GONE
        }
        frame.addView(statusPill, FrameLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.CENTER))

        // Right-side vertical action bar
        val rightCol = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER_HORIZONTAL
            setPadding(dp(6), dp(6), dp(12), dp(24))
        }
        likeBtn = pillBtn("Like") { toggleLike() }
        saveBtn = pillBtn("Save") { toggleSave() }
        val qBtn = pillBtn("+Q") {
            val cur = shorts.getOrNull(currentIndex) ?: return@pillBtn
            val c = PlayerHolder.addToQueue(cur)
            Toast.makeText(this, "Queued ($c)", Toast.LENGTH_SHORT).show()
        }
        val commentsBtn = pillBtn("Comments") { openCommentsDialog() }
        val shareBtn = pillBtn("Share") {
            val cur = shorts.getOrNull(currentIndex) ?: return@pillBtn
            val send = Intent(Intent.ACTION_SEND).apply {
                type = "text/plain"
                putExtra(Intent.EXTRA_TEXT, "https://youtube.com/shorts/${cur.optString("id")}")
            }
            startActivity(Intent.createChooser(send, "Share Short"))
        }
        val fullBtn = pillBtn("Full") {
            val cur = shorts.getOrNull(currentIndex) ?: return@pillBtn
            exo?.pause()
            startActivity(Intent(this, PlayerActivity::class.java).putExtra("video_json", cur.toString()))
        }
        for (b in listOf(likeBtn, saveBtn, qBtn, commentsBtn, shareBtn, fullBtn)) {
            rightCol.addView(b)
            rightCol.addView(View(this).apply { layoutParams = LinearLayout.LayoutParams(1, dp(8)) })
        }
        frame.addView(rightCol, FrameLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM or Gravity.END))

        // Bottom info overlay
        val bottomInfo = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(14), dp(12), dp(96), dp(24))
            setBackgroundColor(Color.parseColor("#55000000"))
        }
        titleTv = TextView(this).apply {
            textSize = 15f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.parseColor("#F0E8DA"))
            maxLines = 2
            ellipsize = TextUtils.TruncateAt.END
        }
        channelTv = TextView(this).apply {
            textSize = 13f
            setTextColor(Color.parseColor("#7CBBB3"))
            setPadding(0, dp(4), 0, 0)
        }
        bottomInfo.addView(titleTv)
        bottomInfo.addView(channelTv)
        frame.addView(bottomInfo, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM))

        return frame
    }

    private fun pillBtn(label: String, onClick: () -> Unit): Button = Button(this).apply {
        text = label
        isAllCaps = false
        textSize = 11f
        setTextColor(Color.parseColor("#F0E8DA"))
        background = WatchkittyCore.roundedCardDrawable(Color.parseColor("#BB1A1815"), Color.parseColor("#AB503E"), dp(16).toFloat())
        setPadding(dp(10), dp(6), dp(10), dp(6))
        isFocusable = true
        setOnClickListener { onClick() }
    }

    @SuppressLint("ClickableViewAccessibility")
    private fun setupTouch() {
        gestureDetector = GestureDetector(this, object : GestureDetector.SimpleOnGestureListener() {
            override fun onSingleTapConfirmed(e: MotionEvent): Boolean {
                val p = exo ?: return false
                p.playWhenReady = !p.playWhenReady
                if (p.playWhenReady) hideStatus() else showStatus("Paused")
                return true
            }
        })
        playerView.setOnTouchListener { _, ev ->
            gestureDetector.onTouchEvent(ev)
            when (ev.actionMasked) {
                MotionEvent.ACTION_DOWN -> downY = ev.y
                MotionEvent.ACTION_UP -> {
                    val dy = ev.y - downY
                    if (abs(dy) > dp(72)) {
                        if (dy < 0) nextShort() else prevShort()
                    }
                }
            }
            true
        }
    }

    private fun playShortAt(idx: Int) {
        if (shorts.isEmpty()) return
        currentIndex = ((idx % shorts.size) + shorts.size) % shorts.size
        val cur = shorts[currentIndex]
        val vid = cur.optString("id", "")
        indexTv.text = "Shorts · ${currentIndex + 1}/${shorts.size}"
        titleTv.text = cur.optString("title", "Short")
        channelTv.text = cur.optString("channel_name", "")
        likeBtn.text = if (WatchkittyCore.likedIds.contains(vid)) "Liked" else "Like"
        saveBtn.text = if (savedIds.contains(vid)) "Saved" else "Save"
        showStatus("Loading…")

        WatchkittyCore.executor.execute {
            val res = WatchkittyCore.resolveStreams(vid, "720p", false)
            uiHandler.post {
                if (shorts.getOrNull(currentIndex)?.optString("id") != vid) return@post
                res.onSuccess { streams ->
                    val p = exo ?: return@post
                    val vUrl = streams.optString("video_url", "")
                    val aUrl = if (streams.isNull("audio_url")) "" else streams.optString("audio_url", "")
                    val dsf = DefaultHttpDataSource.Factory()
                        .setUserAgent("Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15")
                        .setDefaultRequestProperties(mapOf("Referer" to "https://www.youtube.com/"))
                        .setConnectTimeoutMs(15_000)
                        .setReadTimeoutMs(15_000)
                        .setAllowCrossProtocolRedirects(true)
                    val src = if (aUrl.isNotEmpty()) {
                        MergingMediaSource(
                            ProgressiveMediaSource.Factory(dsf).createMediaSource(MediaItem.fromUri(Uri.parse(vUrl))),
                            ProgressiveMediaSource.Factory(dsf).createMediaSource(MediaItem.fromUri(Uri.parse(aUrl)))
                        )
                    } else {
                        ProgressiveMediaSource.Factory(dsf).createMediaSource(MediaItem.fromUri(Uri.parse(vUrl)))
                    }
                    p.setMediaSource(src)
                    p.prepare()
                    p.playWhenReady = true
                    hideStatus()
                }.onFailure { err ->
                    showStatus("Error: ${err.message}")
                }
            }
        }
    }

    private fun nextShort() = playShortAt(currentIndex + 1)
    private fun prevShort() = playShortAt(currentIndex - 1)

    private fun toggleLike() {
        val vid = shorts.getOrNull(currentIndex)?.optString("id") ?: return
        if (!WatchkittyCore.likedIds.remove(vid)) WatchkittyCore.likedIds.add(vid)
        likeBtn.text = if (WatchkittyCore.likedIds.contains(vid)) "Liked" else "Like"
    }

    private fun toggleSave() {
        val cur = shorts.getOrNull(currentIndex) ?: return
        val vid = cur.optString("id")
        val nowSaved = !savedIds.contains(vid)
        if (nowSaved) savedIds.add(vid) else savedIds.remove(vid)
        saveBtn.text = if (nowSaved) "Saved" else "Save"
        WatchkittyCore.executor.execute {
            if (nowSaved) WatchkittyCore.saveVideo(cur) else WatchkittyCore.unsaveVideo(vid)
        }
    }

    private fun openCommentsDialog() {
        val vid = shorts.getOrNull(currentIndex)?.optString("id") ?: return
        Toast.makeText(this, "Loading comments…", Toast.LENGTH_SHORT).show()
        WatchkittyCore.executor.execute {
            val arr = WatchkittyCore.getComments(vid).getOrNull() ?: JSONArray()
            uiHandler.post {
                val pal = WatchkittyCore.palette()
                val sv = ScrollView(this)
                val col = LinearLayout(this).apply {
                    orientation = LinearLayout.VERTICAL
                    setPadding(dp(16), dp(12), dp(16), dp(12))
                }
                if (arr.length() == 0) {
                    col.addView(TextView(this).apply { text = "No comments available."; setTextColor(pal.textSecondary) })
                } else {
                    for (i in 0 until arr.length()) {
                        val c = arr.getJSONObject(i)
                        col.addView(TextView(this).apply {
                            text = "${c.optString("author_name")} · ${c.optString("published_text", "")}"
                            textSize = 12f
                            setTypeface(null, Typeface.BOLD)
                            setTextColor(pal.accent)
                        })
                        col.addView(TextView(this).apply {
                            text = c.optString("text", "")
                            textSize = 13f
                            setTextColor(pal.textPrimary)
                            setPadding(0, dp(2), 0, dp(10))
                        })
                    }
                }
                sv.addView(col)
                AlertDialog.Builder(this)
                    .setTitle("Comments (${arr.length()})")
                    .setView(sv)
                    .setPositiveButton("Close", null)
                    .show()
            }
        }
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent?): Boolean {
        return when (keyCode) {
            KeyEvent.KEYCODE_DPAD_DOWN -> { nextShort(); true }
            KeyEvent.KEYCODE_DPAD_UP -> { prevShort(); true }
            KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE, KeyEvent.KEYCODE_DPAD_CENTER -> {
                exo?.let { it.playWhenReady = !it.playWhenReady }
                true
            }
            else -> super.onKeyDown(keyCode, event)
        }
    }

    override fun onPause() {
        exo?.pause()
        super.onPause()
    }

    override fun onDestroy() {
        exo?.release()
        exo = null
        super.onDestroy()
    }
}
