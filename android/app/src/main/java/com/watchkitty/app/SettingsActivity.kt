package com.watchkitty.app

import android.app.Activity
import android.graphics.Color
import android.graphics.Typeface
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.widget.Button
import android.widget.CheckBox
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import org.json.JSONArray
import org.json.JSONObject

class SettingsActivity : Activity() {
    private val uiHandler = Handler(Looper.getMainLooper())
    private lateinit var body: LinearLayout

    private val categories = listOf(
        Triple("sponsor", "Sponsor", "Sponsor"),
        Triple("selfpromo", "SelfPromo", "Self-promotion"),
        Triple("interaction", "Interaction", "Interaction reminder"),
        Triple("intro", "Intro", "Intro / Intermission"),
        Triple("outro", "Outro", "Outro / Endcards"),
        Triple("preview", "Preview", "Preview / Recap"),
        Triple("filler", "Filler", "Filler / Tangent"),
        Triple("music_offtopic", "MusicOfftopic", "Non-music section")
    )

    private val gestureActions = listOf(
        "TogglePause", "SeekBackward", "SeekForward", "ToggleMute",
        "ManualSkip", "ToggleAudioOnly", "SpeedBurst2x", "None"
    )
    private val verticalActions = listOf("Volume", "Brightness", "None")
    private val seekSteps = listOf(5, 10, 15, 30)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val scroll = ScrollView(this).apply { setBackgroundColor(Color.parseColor("#151B19")) }
        body = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val p = (16 * resources.displayMetrics.density).toInt()
            setPadding(p, p, p, p)
        }
        scroll.addView(body)
        setContentView(scroll)
        loadAndRender()
    }

    private fun dp(v: Int): Int = (v * resources.displayMetrics.density).toInt()

    private fun loadAndRender() {
        WatchkittyCore.executor.execute {
            WatchkittyCore.ensureInit(this)
            val prefs = WatchkittyCore.loadPreferences().getOrNull() ?: JSONObject()
            val sbPrefs = WatchkittyCore.loadSponsorBlockPrefs().getOrNull() ?: JSONObject()
            val lists = WatchkittyCore.listFilterLists().getOrNull() ?: JSONArray()
            val stats = WatchkittyCore.adblockStats().getOrNull() ?: JSONObject()
            uiHandler.post { render(prefs, sbPrefs, lists, stats) }
        }
    }

    private fun render(prefs: JSONObject, sbPrefs: JSONObject, lists: JSONArray, stats: JSONObject) {
        body.removeAllViews()
        body.addView(header("Watchkitty Settings"))

        // --- Playback ---
        body.addView(section("Playback"))
        body.addView(CheckBox(this).apply {
            text = "Background play (keep playing with screen off / other apps)"
            setTextColor(Color.parseColor("#EFE7D8"))
            isChecked = prefs.optBoolean("background_play", true)
            isFocusable = true
            setOnCheckedChangeListener { _, checked ->
                prefs.put("background_play", checked)
                PlayerHolder.backgroundPlayEnabled = checked
                WatchkittyCore.executor.execute { WatchkittyCore.savePreferences(prefs) }
            }
        })
        body.addView(CheckBox(this).apply {
            text = "Default to Audio-only mode (never fetch video stream to save data)"
            setTextColor(Color.parseColor("#EFE7D8"))
            isChecked = prefs.optBoolean("audio_only_mode", false)
            isFocusable = true
            setOnCheckedChangeListener { _, checked ->
                prefs.put("audio_only_mode", checked)
                WatchkittyCore.executor.execute { WatchkittyCore.savePreferences(prefs) }
            }
        })

        // --- Customizable Player Gestures ---
        body.addView(section("Customizable Player Gestures"))
        val gc = prefs.optJSONObject("gesture_config") ?: JSONObject().also {
            prefs.put("gesture_config", it)
        }
        fun savePrefs() { WatchkittyCore.executor.execute { WatchkittyCore.savePreferences(prefs) } }

        body.addView(cycleRow("Seek step (s)", "${gc.optInt("seek_step_seconds", 10)}s") { btn ->
            val cur = gc.optInt("seek_step_seconds", 10)
            val next = seekSteps[(seekSteps.indexOf(cur) + 1) % seekSteps.size]
            gc.put("seek_step_seconds", next)
            btn.text = "${next}s"
            savePrefs()
        })
        body.addView(cycleRow("Double-tap Left", gc.optString("double_tap_left", "SeekBackward")) { btn ->
            val cur = gc.optString("double_tap_left", "SeekBackward")
            val next = gestureActions[(gestureActions.indexOf(cur) + 1) % gestureActions.size]
            gc.put("double_tap_left", next)
            btn.text = next
            savePrefs()
        })
        body.addView(cycleRow("Double-tap Center", gc.optString("double_tap_center", "TogglePause")) { btn ->
            val cur = gc.optString("double_tap_center", "TogglePause")
            val next = gestureActions[(gestureActions.indexOf(cur) + 1) % gestureActions.size]
            gc.put("double_tap_center", next)
            btn.text = next
            savePrefs()
        })
        body.addView(cycleRow("Double-tap Right", gc.optString("double_tap_right", "SeekForward")) { btn ->
            val cur = gc.optString("double_tap_right", "SeekForward")
            val next = gestureActions[(gestureActions.indexOf(cur) + 1) % gestureActions.size]
            gc.put("double_tap_right", next)
            btn.text = next
            savePrefs()
        })
        body.addView(cycleRow("Long-press", gc.optString("long_press", "SpeedBurst2x")) { btn ->
            val cur = gc.optString("long_press", "SpeedBurst2x")
            val next = gestureActions[(gestureActions.indexOf(cur) + 1) % gestureActions.size]
            gc.put("long_press", next)
            btn.text = next
            savePrefs()
        })
        body.addView(cycleRow("Swipe vertical Left", gc.optString("vertical_swipe_left", "Brightness")) { btn ->
            val cur = gc.optString("vertical_swipe_left", "Brightness")
            val next = verticalActions[(verticalActions.indexOf(cur) + 1) % verticalActions.size]
            gc.put("vertical_swipe_left", next)
            btn.text = next
            savePrefs()
        })
        body.addView(cycleRow("Swipe vertical Right", gc.optString("vertical_swipe_right", "Volume")) { btn ->
            val cur = gc.optString("vertical_swipe_right", "Volume")
            val next = verticalActions[(verticalActions.indexOf(cur) + 1) % verticalActions.size]
            gc.put("vertical_swipe_right", next)
            btn.text = next
            savePrefs()
        })
        body.addView(cycleRow("Swipe horizontal", gc.optString("horizontal_swipe", "Seek")) { btn ->
            val cur = gc.optString("horizontal_swipe", "Seek")
            val next = if (cur == "Seek") "None" else "Seek"
            gc.put("horizontal_swipe", next)
            btn.text = next
            savePrefs()
        })

        // --- SponsorBlock ---
        body.addView(section("SponsorBlock"))
        body.addView(CheckBox(this).apply {
            text = "Enable SponsorBlock"
            setTextColor(Color.parseColor("#EFE7D8"))
            isChecked = prefs.optBoolean("sponsorblock_enabled", true)
            isFocusable = true
            setOnCheckedChangeListener { _, checked ->
                prefs.put("sponsorblock_enabled", checked)
                savePrefs()
            }
        })
        body.addView(CheckBox(this).apply {
            text = "Auto-skip enabled categories"
            setTextColor(Color.parseColor("#EFE7D8"))
            isChecked = prefs.optBoolean("sponsorblock_auto_skip", true)
            isFocusable = true
            setOnCheckedChangeListener { _, checked ->
                prefs.put("sponsorblock_auto_skip", checked)
                savePrefs()
            }
        })

        val catsObj = sbPrefs.optJSONObject("categories") ?: JSONObject()
        for ((apiName, serdeKey, label) in categories) {
            val catObj = catsObj.optJSONObject(serdeKey)
            val row = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
            val cbEn = CheckBox(this).apply {
                text = label
                setTextColor(Color.parseColor("#EFE7D8"))
                isChecked = catObj?.optBoolean("enabled", true) ?: true
                isFocusable = true
            }
            val cbAuto = CheckBox(this).apply {
                text = "Auto-skip"
                setTextColor(Color.parseColor("#C3B8A4"))
                isChecked = catObj?.optBoolean("auto_skip", true) ?: true
                isFocusable = true
            }
            val listener = {
                WatchkittyCore.executor.execute {
                    WatchkittyCore.saveSponsorBlockCategory(apiName, cbEn.isChecked, cbAuto.isChecked)
                }
            }
            cbEn.setOnCheckedChangeListener { _, _ -> listener() }
            cbAuto.setOnCheckedChangeListener { _, _ -> listener() }
            row.addView(cbEn, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
            row.addView(cbAuto)
            body.addView(row)
        }

        // --- Adblock ---
        body.addView(section("Ad & Privacy Filtering (adblock-rust)"))
        body.addView(TextView(this).apply {
            text = "Note: Network filtering blocks ad servers and trackers (EasyList/EasyPrivacy/custom rules), not ads embedded inside video streams. Use SponsorBlock to skip creator-embedded segments."
            setTextColor(Color.parseColor("#D9A05B"))
            textSize = 12f
            setPadding(0, dp(4), 0, dp(8))
        })
        body.addView(TextView(this).apply {
            text = "Loaded: ${stats.optInt("loaded_lists")} lists · ${stats.optInt("loaded_rules")} rules · Blocked: ${stats.optLong("blocked_requests")}"
            setTextColor(Color.parseColor("#7CBBB3"))
            textSize = 12f
        })
        body.addView(CheckBox(this).apply {
            text = "Enable network filtering"
            setTextColor(Color.parseColor("#EFE7D8"))
            isChecked = prefs.optBoolean("adblock_enabled", true)
            isFocusable = true
            setOnCheckedChangeListener { _, checked ->
                prefs.put("adblock_enabled", checked)
                savePrefs()
            }
        })

        for (i in 0 until lists.length()) {
            val l = lists.getJSONObject(i)
            val id = l.optLong("id")
            val name = l.optString("name")
            val url = l.optString("url", "")
            val row = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
            val cb = CheckBox(this).apply {
                text = "$name (${l.optInt("rule_count")} rules)"
                setTextColor(Color.parseColor("#EFE7D8"))
                isChecked = l.optBoolean("enabled", true)
                isFocusable = true
                setOnCheckedChangeListener { _, checked ->
                    WatchkittyCore.executor.execute { WatchkittyCore.setFilterListEnabled(id, checked) }
                }
            }
            row.addView(cb, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
            if (url.isNotEmpty() && url != "null") {
                val upd = Button(this).apply {
                    text = "Update"
                    isAllCaps = false
                    isFocusable = true
                    setBackgroundResource(R.drawable.focus_btn_bg)
                    setTextColor(Color.WHITE)
                    setOnClickListener {
                        Toast.makeText(this@SettingsActivity, "Updating $name…", Toast.LENGTH_SHORT).show()
                        WatchkittyCore.executor.execute {
                            val res = WatchkittyCore.refreshFilterList(id, name, url)
                            uiHandler.post {
                                if (res.isSuccess) loadAndRender()
                                else Toast.makeText(this@SettingsActivity, "Failed: ${res.exceptionOrNull()?.message}", Toast.LENGTH_SHORT).show()
                            }
                        }
                    }
                }
                row.addView(upd)
            }
            body.addView(row)
        }

        body.addView(section("Add custom filter-list URL"))
        val nameInput = EditText(this).apply {
            hint = "List name"
            setTextColor(Color.WHITE)
            setHintTextColor(Color.parseColor("#8F9E96"))
        }
        val urlInput = EditText(this).apply {
            hint = "https://example.com/list.txt"
            setTextColor(Color.WHITE)
            setHintTextColor(Color.parseColor("#8F9E96"))
        }
        val addBtn = Button(this).apply {
            text = "Add subscription"
            isAllCaps = false
            isFocusable = true
            setBackgroundResource(R.drawable.focus_btn_bg)
            setTextColor(Color.WHITE)
            setOnClickListener {
                val n = nameInput.text.toString().trim()
                val u = urlInput.text.toString().trim()
                if (n.isNotEmpty() && u.isNotEmpty()) {
                    WatchkittyCore.executor.execute {
                        WatchkittyCore.addFilterList(n, u)
                        uiHandler.post { loadAndRender() }
                    }
                }
            }
        }
        body.addView(nameInput)
        body.addView(urlInput)
        body.addView(addBtn)
    }

    private fun cycleRow(label: String, value: String, onCycle: (Button) -> Unit): LinearLayout {
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(0, dp(3), 0, dp(3))
        }
        row.addView(
            TextView(this).apply {
                text = label
                setTextColor(Color.parseColor("#C3B8A4"))
                textSize = 13f
            },
            LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f)
        )
        val btn = Button(this).apply {
            text = value
            isAllCaps = false
            isFocusable = true
            setBackgroundResource(R.drawable.focus_btn_bg)
            setTextColor(Color.WHITE)
            setPadding(dp(12), dp(6), dp(12), dp(6))
            setOnClickListener { onCycle(this) }
        }
        row.addView(btn)
        return row
    }

    private fun header(s: String): TextView = TextView(this).apply {
        text = s
        textSize = 22f
        setTypeface(null, Typeface.BOLD)
        setTextColor(Color.parseColor("#7CBBB3"))
        setPadding(0, 0, 0, dp(8))
    }

    private fun section(s: String): TextView = TextView(this).apply {
        text = s
        textSize = 16f
        setTypeface(null, Typeface.BOLD)
        setTextColor(Color.parseColor("#EFE7D8"))
        setPadding(0, dp(16), 0, dp(6))
    }
}
