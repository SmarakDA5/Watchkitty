package com.watchkitty.app

import android.app.Activity
import android.content.Intent
import android.graphics.Color
import android.graphics.Typeface
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.ViewGroup
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import org.json.JSONArray
import org.json.JSONObject

class ChannelActivity : Activity() {
    private val uiHandler = Handler(Looper.getMainLooper())
    private lateinit var body: LinearLayout
    private var isSubscribed = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val cid = intent.getStringExtra("channel_id") ?: ""
        val scroll = ScrollView(this).apply { setBackgroundColor(Color.parseColor("#0E1116")) }
        body = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val p = (16 * resources.displayMetrics.density).toInt()
            setPadding(p, p, p, p)
        }
        scroll.addView(body)
        setContentView(scroll)
        body.addView(TextView(this).apply {
            text = "Loading channel…"
            setTextColor(Color.parseColor("#ADBACC"))
        })

        WatchkittyCore.executor.execute {
            WatchkittyCore.ensureInit(this)
            val subs = WatchkittyCore.listSubscriptions().getOrNull() ?: JSONArray()
            for (i in 0 until subs.length()) {
                if (subs.getJSONObject(i).optString("channel_id") == cid) {
                    isSubscribed = true
                    break
                }
            }
            val res = WatchkittyCore.getChannelDetails(cid)
            uiHandler.post {
                body.removeAllViews()
                res.onSuccess { ch -> renderChannel(ch) }
                    .onFailure { err ->
                        body.addView(TextView(this).apply {
                            text = "Channel load failed: ${err.message}"
                            setTextColor(Color.parseColor("#E55959"))
                        })
                    }
            }
        }
    }

    private fun dp(v: Int): Int = (v * resources.displayMetrics.density).toInt()

    private fun renderChannel(ch: JSONObject) {
        val cid = ch.optString("id")
        val name = ch.optString("name")
        body.addView(TextView(this).apply {
            text = name
            textSize = 22f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.parseColor("#ECF1F7"))
        })
        body.addView(TextView(this).apply {
            text = listOfNotNull(
                ch.optString("handle").takeIf { it.isNotEmpty() && it != "null" },
                ch.optString("subscriber_count_text").takeIf { it.isNotEmpty() && it != "null" }
            ).joinToString(" · ")
            setTextColor(Color.parseColor("#ADBACC"))
            setPadding(0, dp(4), 0, dp(10))
        })

        val subBtn = Button(this).apply {
            text = if (isSubscribed) "Subscribed" else "Subscribe locally"
            isAllCaps = false
            isFocusable = true
            setBackgroundResource(R.drawable.focus_btn_bg)
            setTextColor(Color.parseColor("#ECF1F7"))
            setOnClickListener {
                isSubscribed = !isSubscribed
                text = if (isSubscribed) "Subscribed" else "Subscribe locally"
                WatchkittyCore.executor.execute {
                    if (isSubscribed) {
                        WatchkittyCore.addSubscription(JSONObject().apply {
                            put("channel_id", cid)
                            put("channel_name", name)
                            put("handle", ch.opt("handle"))
                            put("avatar_url", ch.opt("avatar_url"))
                            put("subscriber_count_text", ch.opt("subscriber_count_text"))
                            put("subscribed_at", "")
                        })
                    } else {
                        WatchkittyCore.removeSubscription(cid)
                    }
                }
            }
        }
        body.addView(subBtn)

        val videos = ch.optJSONArray("videos") ?: JSONArray()
        body.addView(TextView(this).apply {
            text = "Videos (${videos.length()})"
            textSize = 16f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.parseColor("#ECF1F7"))
            setPadding(0, dp(16), 0, dp(8))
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
                    startActivity(Intent(this@ChannelActivity, PlayerActivity::class.java).putExtra("video_json", v.toString()))
                }
            }
            card.addView(TextView(this).apply {
                text = v.optString("title")
                setTextColor(Color.parseColor("#ECF1F7"))
                textSize = 14f
            })
            card.addView(TextView(this).apply {
                text = v.optString("duration_text", "")
                setTextColor(Color.parseColor("#ADBACC"))
                textSize = 12f
            })
            val lp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
            lp.bottomMargin = dp(8)
            body.addView(card, lp)
        }
    }
}
