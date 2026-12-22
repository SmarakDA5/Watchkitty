package com.watchkitty.app

import android.app.Activity
import android.content.Intent
import android.graphics.Color
import android.graphics.Typeface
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
        val pid = intent.getStringExtra("playlist_id") ?: ""
        val scroll = ScrollView(this).apply { setBackgroundColor(Color.parseColor("#151B19")) }
        body = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val p = (16 * resources.displayMetrics.density).toInt()
            setPadding(p, p, p, p)
        }
        scroll.addView(body)
        setContentView(scroll)
        body.addView(TextView(this).apply {
            text = "Loading playlist…"
            setTextColor(Color.parseColor("#C3B8A4"))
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
                            setTextColor(Color.parseColor("#C9523F"))
                        })
                    }
            }
        }
    }

    private fun dp(v: Int): Int = (v * resources.displayMetrics.density).toInt()

    private fun renderPlaylist(pl: JSONObject) {
        body.addView(TextView(this).apply {
            text = pl.optString("title", "Playlist")
            textSize = 21f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.parseColor("#EFE7D8"))
        })
        val videos = pl.optJSONArray("videos") ?: JSONArray()
        body.addView(TextView(this).apply {
            text = "${videos.length()} videos"
            setTextColor(Color.parseColor("#C3B8A4"))
            setPadding(0, dp(4), 0, dp(12))
        })
        for (i in 0 until videos.length()) {
            val v = videos.getJSONObject(i)
            val card = LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                setBackgroundResource(R.drawable.focus_card_bg)
                setPadding(dp(12), dp(10), dp(12), dp(10))
                isFocusable = true
                isClickable = true
                setOnClickListener {
                    startActivity(Intent(this@PlaylistActivity, PlayerActivity::class.java).putExtra("video_json", v.toString()))
                }
            }
            card.addView(TextView(this).apply {
                text = "${i + 1}. ${v.optString("title")}"
                setTextColor(Color.parseColor("#EFE7D8"))
                textSize = 14f
            })
            card.addView(TextView(this).apply {
                text = v.optString("channel_name", "")
                setTextColor(Color.parseColor("#C3B8A4"))
                textSize = 12f
            })
            val lp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
            lp.bottomMargin = dp(8)
            body.addView(card, lp)
        }
    }
}
