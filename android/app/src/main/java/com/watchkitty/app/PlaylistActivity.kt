package com.watchkitty.app

import android.app.Activity
import android.content.Intent
import android.graphics.Typeface
import android.graphics.drawable.StateListDrawable
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import org.json.JSONArray
import org.json.JSONObject

class PlaylistActivity : Activity() {
    private val uiHandler = Handler(Looper.getMainLooper())
    private lateinit var body: LinearLayout

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val p = WatchkittyCore.palette()
        val pid = intent.getStringExtra("playlist_id") ?: ""
        val scroll = ScrollView(this).apply { setBackgroundColor(p.bg) }
        body = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val pad = dp(16)
            setPadding(pad, pad, pad, pad)
        }
        scroll.addView(body)
        setContentView(scroll)
        WatchkittyCore.applySystemBarInsets(this, scroll, body, body)
        body.addView(TextView(this).apply {
            text = "Loading playlist…"
            setTextColor(p.textSecondary)
        })

        WatchkittyCore.executor.execute {
            WatchkittyCore.ensureInit(this)
            val res = WatchkittyCore.getPlaylistDetails(pid)
            uiHandler.post {
                body.removeAllViews()
                res.onSuccess { pl -> renderPlaylist(pl) }
                    .onFailure { err ->
                        body.addView(TextView(this).apply {
                            text = "Playlist load failed: ${err.message}"
                            setTextColor(p.danger)
                        })
                    }
            }
        }
    }

    private fun dp(v: Int): Int = (v * resources.displayMetrics.density).toInt()
    private fun cardBg() = StateListDrawable().apply {
        val p = WatchkittyCore.palette()
        addState(intArrayOf(android.R.attr.state_focused), WatchkittyCore.roundedCardDrawable(p.elevated, p.accent, dp(12).toFloat(), dp(2).coerceAtLeast(2)))
        addState(intArrayOf(android.R.attr.state_pressed), WatchkittyCore.roundedCardDrawable(p.elevated, p.accent, dp(12).toFloat(), dp(2).coerceAtLeast(2)))
        addState(intArrayOf(), WatchkittyCore.roundedCardDrawable(p.surface, p.border, dp(12).toFloat(), dp(1).coerceAtLeast(1)))
    }

    private fun renderPlaylist(pl: JSONObject) {
        val p = WatchkittyCore.palette()
        body.addView(TextView(this).apply {
            text = pl.optString("title", "Playlist")
            textSize = 21f
            setTypeface(null, Typeface.BOLD)
            setTextColor(p.textPrimary)
        })
        val videos = pl.optJSONArray("videos") ?: JSONArray()
        body.addView(TextView(this).apply {
            text = "${videos.length()} videos"
            setTextColor(p.textSecondary)
            setPadding(0, dp(4), 0, dp(12))
        })
        for (i in 0 until videos.length()) {
            val v = videos.getJSONObject(i)
            val card = LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                background = cardBg()
                setPadding(dp(12), dp(10), dp(12), dp(10))
                isFocusable = true
                isClickable = true
                setOnClickListener {
                    startActivity(Intent(this@PlaylistActivity, PlayerActivity::class.java).putExtra("video_json", v.toString()))
                }
            }
            card.addView(TextView(this).apply {
                text = "${i + 1}. ${v.optString("title")}"
                setTextColor(p.textPrimary)
                textSize = 14f
                setTypeface(null, Typeface.BOLD)
            })
            card.addView(TextView(this).apply {
                text = v.optString("channel_name", "")
                setTextColor(p.textSecondary)
                textSize = 12f
            })
            val lp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
            lp.bottomMargin = dp(8)
            body.addView(card, lp)
        }
    }
}
