package com.watchkitty.app

import android.app.Activity
import android.graphics.Typeface
import android.graphics.drawable.StateListDrawable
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
    private lateinit var scroll: ScrollView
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
        val p = WatchkittyCore.palette()
        scroll = ScrollView(this).apply { setBackgroundColor(p.bg) }
        body = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val pad = dp(16)
            setPadding(pad, pad, pad, pad)
        }
        scroll.addView(body)
        setContentView(scroll)
        WatchkittyCore.applySystemBarInsets(this, scroll, body, body)
        loadAndRender()
    }

    private fun dp(v: Int): Int = (v * resources.displayMetrics.density).toInt()
    private fun pal() = WatchkittyCore.palette()

    private fun pillBg(active: Boolean = false) = StateListDrawable().apply {
        val p = pal()
        val normal = WatchkittyCore.roundedCardDrawable(
            if (active) p.frame else p.surface,
            if (active) p.frame else p.border,
            dp(14).toFloat(),
            dp(1).coerceAtLeast(1)
        )
        val focused = WatchkittyCore.roundedCardDrawable(
            if (active) p.frame else p.elevated,
            p.accent,
            dp(14).toFloat(),
            dp(2).coerceAtLeast(2)
        )
        addState(intArrayOf(android.R.attr.state_focused), focused)
        addState(intArrayOf(android.R.attr.state_pressed), focused)
        addState(intArrayOf(), normal)
    }

    private fun loadAndRender() {
        WatchkittyCore.executor.execute {
            WatchkittyCore.ensureInit(this)
            val prefs = WatchkittyCore.loadPreferences().getOrNull() ?: JSONObject()
            val sbPrefs = WatchkittyCore.loadSponsorBlockPrefs().getOrNull() ?: JSONObject()
            val lists = WatchkittyCore.listFilterLists().getOrNull() ?: JSONArray()
            val stats = WatchkittyCore.adblockStats().getOrNull() ?: JSONObject()
            WatchkittyCore.isLightTheme = prefs.optString("theme", "dark").equals("light", ignoreCase = true)
            uiHandler.post { render(prefs, sbPrefs, lists, stats) }
        }
    }

    private fun render(prefs: JSONObject, sbPrefs: JSONObject, lists: JSONArray, stats: JSONObject) {
        val p = pal()
        scroll.setBackgroundColor(p.bg)
        body.removeAllViews()
        body.addView(header("Watchkitty Settings"))

        fun savePrefs() { WatchkittyCore.executor.execute { WatchkittyCore.savePreferences(prefs) } }

        // --- Appearance & Playback ---
        body.addView(section("Appearance & Playback"))
        val isLight = prefs.optString("theme", "dark").equals("light", ignoreCase = true)
        body.addView(cycleRow("Theme", if (isLight) "Light (Vintage Cream)" else "Dark (Retro Espresso)") {
            val next = if (prefs.optString("theme", "dark").equals("light", ignoreCase = true)) "dark" else "light"
            prefs.put("theme", next)
            WatchkittyCore.isLightTheme = next == "light"
            savePrefs()
            render(prefs, sbPrefs, lists, stats)
        })
        val qualities = listOf("2160p", "1440p", "1080p", "720p", "480p", "360p", "audio")
        body.addView(cycleRow("Default quality", prefs.optString("default_quality", "720p")) { btn ->
            val cur = prefs.optString("default_quality", "720p")
            val next = qualities[(qualities.indexOf(cur) + 1) % qualities.size]
            prefs.put("default_quality", next)
            btn.text = next
            savePrefs()
        })
        body.addView(CheckBox(this).apply {
            text = "Background play (keep playing with screen off / other apps)"
            setTextColor(p.textPrimary)
            isChecked = prefs.optBoolean("background_play", true)
            isFocusable = true
            setOnCheckedChangeListener { _, checked ->
                prefs.put("background_play", checked)
                PlayerHolder.backgroundPlayEnabled = checked
                savePrefs()
            }
        })
        body.addView(CheckBox(this).apply {
            text = "Default to Audio-only mode (never fetch video stream to save data)"
            setTextColor(p.textPrimary)
            isChecked = prefs.optBoolean("audio_only_mode", false)
            isFocusable = true
            setOnCheckedChangeListener { _, checked ->
                prefs.put("audio_only_mode", checked)
                savePrefs()
            }
        })

        // --- Customizable Player Gestures ---
        body.addView(section("Customizable Player Gestures"))
        val gc = prefs.optJSONObject("gesture_config") ?: JSONObject().also {
            prefs.put("gesture_config", it)
        }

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
            setTextColor(p.textPrimary)
            isChecked = prefs.optBoolean("sponsorblock_enabled", true)
            isFocusable = true
            setOnCheckedChangeListener { _, checked ->
                prefs.put("sponsorblock_enabled", checked)
                savePrefs()
            }
        })
        body.addView(CheckBox(this).apply {
            text = "Auto-skip enabled categories"
            setTextColor(p.textPrimary)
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
                setTextColor(p.textPrimary)
                isChecked = catObj?.optBoolean("enabled", true) ?: true
                isFocusable = true
            }
            val cbAuto = CheckBox(this).apply {
                text = "Auto-skip"
                setTextColor(p.textSecondary)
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
            setTextColor(p.warning)
            textSize = 12f
            setPadding(0, dp(4), 0, dp(8))
        })
        body.addView(TextView(this).apply {
            text = "Loaded: ${stats.optInt("loaded_lists")} lists · ${stats.optInt("loaded_rules")} rules · Blocked: ${stats.optLong("blocked_requests")}"
            setTextColor(if (WatchkittyCore.isLightTheme) p.frame else p.accent)
            textSize = 12f
        })
        body.addView(CheckBox(this).apply {
            text = "Enable network filtering"
            setTextColor(p.textPrimary)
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
                setTextColor(p.textPrimary)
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
                    background = pillBg()
                    setTextColor(p.textPrimary)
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
            setTextColor(p.textPrimary)
            setHintTextColor(p.textMuted)
            background = WatchkittyCore.roundedCardDrawable(p.surface, p.border, dp(10).toFloat(), dp(1).coerceAtLeast(1))
            setPadding(dp(12), dp(8), dp(12), dp(8))
        }
        val urlInput = EditText(this).apply {
            hint = "https://example.com/list.txt"
            setTextColor(p.textPrimary)
            setHintTextColor(p.textMuted)
            background = WatchkittyCore.roundedCardDrawable(p.surface, p.border, dp(10).toFloat(), dp(1).coerceAtLeast(1))
            setPadding(dp(12), dp(8), dp(12), dp(8))
        }
        val addBtn = Button(this).apply {
            text = "Add subscription"
            isAllCaps = false
            isFocusable = true
            background = pillBg(active = true)
            setTextColor(p.frameText)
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
        val lpSp = LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply {
            bottomMargin = dp(8)
        }
        body.addView(nameInput, lpSp)
        body.addView(urlInput, LinearLayout.LayoutParams(lpSp))
        body.addView(addBtn)
    }

    private fun cycleRow(label: String, value: String, onCycle: (Button) -> Unit): LinearLayout {
        val p = pal()
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(0, dp(4), 0, dp(4))
        }
        row.addView(
            TextView(this).apply {
                text = label
                setTextColor(p.textSecondary)
                textSize = 13f
            },
            LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f)
        )
        val btn = Button(this).apply {
            text = value
            isAllCaps = false
            isFocusable = true
            background = pillBg()
            setTextColor(p.textPrimary)
            setPadding(dp(12), dp(6), dp(12), dp(6))
            setOnClickListener { onCycle(this) }
        }
        row.addView(btn)
        return row
    }

    private fun header(s: String): TextView {
        val p = pal()
        return TextView(this).apply {
            text = s
            textSize = 22f
            setTypeface(null, Typeface.BOLD)
            setTextColor(if (WatchkittyCore.isLightTheme) p.textPrimary else p.accent)
            setPadding(0, 0, 0, dp(8))
        }
    }

    private fun section(s: String): TextView = TextView(this).apply {
        text = s
        textSize = 16f
        setTypeface(null, Typeface.BOLD)
        setTextColor(pal().textPrimary)
        setPadding(0, dp(16), 0, dp(6))
    }
}
