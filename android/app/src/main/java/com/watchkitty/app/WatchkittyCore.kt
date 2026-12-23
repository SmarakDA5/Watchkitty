package com.watchkitty.app

import android.app.UiModeManager
import android.content.Context
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaMuxer
import android.os.Environment
import android.util.LruCache
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.nio.ByteBuffer
import java.util.concurrent.Executors

/**
 * Thread-safe Kotlin bridge to the shared Rust `watchkitty-core` engine (`libwatchkitty_core.so`).
 * All network, download, and SQLite operations must run off the UI thread via `executor`.
 */
object WatchkittyCore {
    init {
        System.loadLibrary("watchkitty_core")
    }

    val executor = Executors.newFixedThreadPool(4)
    private val bitmapCache = object : LruCache<String, Bitmap>(16 * 1024 * 1024) {
        override fun sizeOf(key: String, value: Bitmap): Int = value.byteCount
    }

    @Volatile
    private var initialized = false
    @Volatile
    var isLightTheme = false
    val likedIds: MutableSet<String> = mutableSetOf()

    data class RetroPalette(
        val bg: Int,
        val surface: Int,
        val elevated: Int,
        val border: Int,
        val textPrimary: Int,
        val textSecondary: Int,
        val textMuted: Int,
        val accent: Int,
        val frame: Int,
        val frameText: Int,
        val danger: Int,
        val warning: Int
    )

    fun palette(): RetroPalette = if (isLightTheme) {
        RetroPalette(
            bg = android.graphics.Color.parseColor("#F4EEE2"),
            surface = android.graphics.Color.parseColor("#FAF5EA"),
            elevated = android.graphics.Color.parseColor("#ECE3D2"),
            border = android.graphics.Color.parseColor("#B7725E"),
            textPrimary = android.graphics.Color.parseColor("#261A14"),
            textSecondary = android.graphics.Color.parseColor("#5A4437"),
            textMuted = android.graphics.Color.parseColor("#7E695A"),
            accent = android.graphics.Color.parseColor("#3F8574"),
            frame = android.graphics.Color.parseColor("#AB503E"),
            frameText = android.graphics.Color.parseColor("#FAF5EA"),
            danger = android.graphics.Color.parseColor("#B03326"),
            warning = android.graphics.Color.parseColor("#B8782A")
        )
    } else {
        RetroPalette(
            bg = android.graphics.Color.parseColor("#131210"),
            surface = android.graphics.Color.parseColor("#1A1815"),
            elevated = android.graphics.Color.parseColor("#231F1B"),
            border = android.graphics.Color.parseColor("#5C362C"),
            textPrimary = android.graphics.Color.parseColor("#F0E8DA"),
            textSecondary = android.graphics.Color.parseColor("#B8AC99"),
            textMuted = android.graphics.Color.parseColor("#8D867C"),
            accent = android.graphics.Color.parseColor("#7CBBB3"),
            frame = android.graphics.Color.parseColor("#AB503E"),
            frameText = android.graphics.Color.parseColor("#FAF5EA"),
            danger = android.graphics.Color.parseColor("#D2503F"),
            warning = android.graphics.Color.parseColor("#D9A05B")
        )
    }

    fun roundedCardDrawable(fillColor: Int, strokeColor: Int, radiusPx: Float, strokePx: Int = 2): android.graphics.drawable.GradientDrawable =
        android.graphics.drawable.GradientDrawable().apply {
            shape = android.graphics.drawable.GradientDrawable.RECTANGLE
            cornerRadius = radiusPx
            setColor(fillColor)
            if (strokePx > 0) setStroke(strokePx, strokeColor)
        }

    /**
     * Android 15+ (targetSdk 35) forces edge-to-edge layout. Apply real status-bar / cutout /
     * navigation-bar / IME insets safely on API 21–36 without double-padding on repeated dispatches.
     */
    @Suppress("DEPRECATION")
    fun applySystemBarInsets(
        activity: android.app.Activity,
        root: android.view.View,
        topView: android.view.View?,
        bottomView: android.view.View?,
        forceDarkBars: Boolean = false
    ) {
        val pal = palette()
        val lightBars = !forceDarkBars && isLightTheme
        val win = activity.window
        try {
            if (android.os.Build.VERSION.SDK_INT >= 21) {
                win.statusBarColor = if (forceDarkBars) android.graphics.Color.BLACK else pal.surface
                win.navigationBarColor = if (forceDarkBars) android.graphics.Color.BLACK else pal.surface
            }
            if (android.os.Build.VERSION.SDK_INT >= 30) {
                val ctrl = win.insetsController
                val mask = android.view.WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or
                    android.view.WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
                ctrl?.setSystemBarsAppearance(if (lightBars) mask else 0, mask)
            } else if (android.os.Build.VERSION.SDK_INT >= 23) {
                var flags = win.decorView.systemUiVisibility
                flags = if (lightBars) {
                    flags or android.view.View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR
                } else {
                    flags and android.view.View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR.inv()
                }
                if (android.os.Build.VERSION.SDK_INT >= 26) {
                    flags = if (lightBars) {
                        flags or android.view.View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR
                    } else {
                        flags and android.view.View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR.inv()
                    }
                }
                win.decorView.systemUiVisibility = flags
            }
        } catch (_: Exception) {}

        val topBaseL = topView?.paddingLeft ?: 0
        val topBaseT = topView?.paddingTop ?: 0
        val topBaseR = topView?.paddingRight ?: 0
        val topBaseB = topView?.paddingBottom ?: 0

        val botBaseL = bottomView?.paddingLeft ?: 0
        val botBaseT = bottomView?.paddingTop ?: 0
        val botBaseR = bottomView?.paddingRight ?: 0
        val botBaseB = bottomView?.paddingBottom ?: 0

        root.setOnApplyWindowInsetsListener { _, insets ->
            val topInset: Int
            val botInset: Int
            val leftInset: Int
            val rightInset: Int
            if (android.os.Build.VERSION.SDK_INT >= 30) {
                val bars = insets.getInsets(
                    android.view.WindowInsets.Type.statusBars() or
                        android.view.WindowInsets.Type.displayCutout()
                )
                val nav = insets.getInsets(
                    android.view.WindowInsets.Type.navigationBars() or
                        android.view.WindowInsets.Type.ime()
                )
                topInset = bars.top
                botInset = nav.bottom
                leftInset = maxOf(bars.left, nav.left)
                rightInset = maxOf(bars.right, nav.right)
            } else {
                topInset = insets.systemWindowInsetTop
                botInset = insets.systemWindowInsetBottom
                leftInset = insets.systemWindowInsetLeft
                rightInset = insets.systemWindowInsetRight
            }
            if (topView != null && topView.tag == "status_spacer") {
                val lp = topView.layoutParams
                if (lp != null && lp.height != topInset) {
                    lp.height = topInset
                    topView.layoutParams = lp
                }
                bottomView?.setPadding(botBaseL + leftInset, botBaseT, botBaseR + rightInset, botBaseB + botInset)
            } else if (topView != null && topView === bottomView) {
                topView.setPadding(
                    topBaseL + leftInset,
                    topBaseT + topInset,
                    topBaseR + rightInset,
                    botBaseB + botInset
                )
            } else {
                topView?.setPadding(topBaseL + leftInset, topBaseT + topInset, topBaseR + rightInset, topBaseB)
                bottomView?.setPadding(botBaseL + leftInset, botBaseT, botBaseR + rightInset, botBaseB + botInset)
            }
            if (topView == null && bottomView == null) {
                root.setPadding(leftInset, topInset, rightInset, botInset)
            }
            insets
        }
        root.requestApplyInsets()
    }

    /** Parse user input like "90", "1:35", or "1:02:03" into seconds. */
    fun parseTimestampInput(raw: String): Double? {
        val t = raw.trim()
        if (t.isEmpty()) return null
        if (!t.contains(':')) {
            return t.toDoubleOrNull()?.takeIf { it >= 0.0 }
        }
        val parts = t.split(':')
        if (parts.size !in 2..3) return null
        var secs = 0L
        for (i in parts.indices) {
            val v = parts[i].trim().toLongOrNull() ?: return null
            if (v < 0 || (i > 0 && v >= 60)) return null
            secs = secs * 60 + v
        }
        return secs.toDouble()
    }

    /** Extract clickable timestamps both from chapter lines AND inline occurrences in description. */
    fun extractTimestamps(description: String, durationSec: Double): List<Pair<String, Double>> {
        val chapters = parseChapters(description, durationSec)
        if (chapters.isNotEmpty()) return chapters
        val maxS = if (durationSec > 0) durationSec else Double.MAX_VALUE
        val regex = Regex("""\b(\d{1,2}:[0-5]\d(?::[0-5]\d)?)\b""")
        val out = mutableListOf<Pair<String, Double>>()
        for (rawLine in description.lines()) {
            val line = rawLine.trim()
            if (line.isEmpty()) continue
            val m = regex.find(line) ?: continue
            val secs = parseTimestampInput(m.groupValues[1]) ?: continue
            if (secs > maxS) continue
            if (out.any { kotlin.math.abs(it.second - secs) < 1.0 }) continue
            val cleaned = line.replace(m.value, "").trim('(', ')', '[', ']', '-', '–', '—', ':', '|', ' ')
            out.add((cleaned.ifEmpty { "Jump" }.take(38)) to secs)
            if (out.size >= 30) break
        }
        return out.sortedBy { it.second }
    }

    fun isTelevision(context: Context): Boolean {
        if (BuildConfig.FORCE_TV_MODE) return true
        val uiMode = context.getSystemService(Context.UI_MODE_SERVICE) as? UiModeManager
        return uiMode?.currentModeType == Configuration.UI_MODE_TYPE_TELEVISION
    }

    fun downloadsDir(context: Context): File {
        val ext = context.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS)
        val dir = File(ext ?: context.filesDir, "Watchkitty")
        dir.mkdirs()
        return dir
    }

    fun ensureInit(context: Context): Result<Unit> {
        if (initialized) return Result.success(Unit)
        synchronized(this) {
            if (initialized) return Result.success(Unit)
            val appCtx = context.applicationContext
            val dataDir = appCtx.filesDir.absolutePath
            val cacheDir = appCtx.cacheDir.absolutePath
            val dlDir = downloadsDir(appCtx).absolutePath
            val res = parseEnvelope(nativeInit(dataDir, cacheDir, dlDir))
            if (res.isSuccess) initialized = true
            return res.map { }
        }
    }

    fun fetchBitmap(url: String): Bitmap? {
        if (url.isEmpty()) return null
        bitmapCache.get(url)?.let { return it }
        val bytes = nativeFetchImageBytes(url) ?: return null
        val bmp = BitmapFactory.decodeByteArray(bytes, 0, bytes.size) ?: return null
        bitmapCache.put(url, bmp)
        return bmp
    }

    /**
     * Natively mux adaptive MP4 video + M4A audio into a single MP4 using Android's MediaMuxer (API 18+).
     * Zero ffmpeg binary needed on old or new Android devices!
     */
    fun muxVideoAndAudio(videoPath: String, audioPath: String, outputPath: String): Boolean {
        val vExtractor = MediaExtractor()
        val aExtractor = MediaExtractor()
        var muxer: MediaMuxer? = null
        return try {
            vExtractor.setDataSource(videoPath)
            aExtractor.setDataSource(audioPath)
            muxer = MediaMuxer(outputPath, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)

            var vTrackIdx = -1
            var vSrcIdx = -1
            for (i in 0 until vExtractor.trackCount) {
                val fmt = vExtractor.getTrackFormat(i)
                if (fmt.getString(android.media.MediaFormat.KEY_MIME)?.startsWith("video/") == true) {
                    vExtractor.selectTrack(i)
                    vSrcIdx = i
                    vTrackIdx = muxer.addTrack(fmt)
                    break
                }
            }

            var aTrackIdx = -1
            var aSrcIdx = -1
            for (i in 0 until aExtractor.trackCount) {
                val fmt = aExtractor.getTrackFormat(i)
                if (fmt.getString(android.media.MediaFormat.KEY_MIME)?.startsWith("audio/") == true) {
                    aExtractor.selectTrack(i)
                    aSrcIdx = i
                    aTrackIdx = muxer.addTrack(fmt)
                    break
                }
            }

            if (vTrackIdx < 0 || aTrackIdx < 0) return false
            muxer.start()

            val buffer = ByteBuffer.allocate(2 * 1024 * 1024)
            val info = MediaCodec.BufferInfo()

            fun copyTrack(extractor: MediaExtractor, outTrack: Int) {
                while (true) {
                    val sampleSize = extractor.readSampleData(buffer, 0)
                    if (sampleSize < 0) break
                    info.offset = 0
                    info.size = sampleSize
                    info.presentationTimeUs = extractor.sampleTime
                    info.flags = extractor.sampleFlags
                    muxer.writeSampleData(outTrack, buffer, info)
                    extractor.advance()
                }
            }

            if (vSrcIdx >= 0) copyTrack(vExtractor, vTrackIdx)
            if (aSrcIdx >= 0) copyTrack(aExtractor, aTrackIdx)
            muxer.stop()
            File(videoPath).delete()
            File(audioPath).delete()
            true
        } catch (_: Exception) {
            File(outputPath).delete()
            false
        } finally {
            try { muxer?.release() } catch (_: Exception) {}
            try { vExtractor.release() } catch (_: Exception) {}
            try { aExtractor.release() } catch (_: Exception) {}
        }
    }

    fun search(query: String): Result<JSONObject> = parseObject(nativeSearch(query))
    fun cancelSearch() = nativeCancelSearch()
    fun getVideoDetails(videoId: String): Result<JSONObject> = parseObject(nativeGetVideoDetails(videoId))
    fun resolveStreams(videoId: String, quality: String, forceRefresh: Boolean): Result<JSONObject> =
        parseObject(nativeResolveStreams(videoId, quality, if (forceRefresh) 1 else 0))

    fun downloadMedia(videoId: String, title: String, channelName: String, mode: String, quality: String): Result<JSONObject> =
        parseObject(nativeDownloadMedia(videoId, title, channelName, mode, quality))

    fun markDownloadMuxed(id: Long, outputPath: String, bytes: Long): Result<Unit> =
        parseEnvelope(nativeMarkDownloadMuxed(id, outputPath, bytes)).map { }

    fun listDownloads(): Result<JSONArray> = parseArray(nativeListDownloads())
    fun deleteDownload(id: Long): Result<Unit> = parseEnvelope(nativeDeleteDownload(id)).map { }

    fun getChannelDetails(channelId: String): Result<JSONObject> = parseObject(nativeGetChannelDetails(channelId))
    fun getPlaylistDetails(playlistId: String): Result<JSONObject> = parseObject(nativeGetPlaylistDetails(playlistId))
    fun getComments(videoId: String): Result<JSONArray> = parseArray(nativeGetComments(videoId))
    fun getSearchSuggestions(query: String): Result<JSONArray> = parseArray(nativeGetSearchSuggestions(query))
    fun getShortsFeed(): Result<JSONArray> = parseArray(nativeGetShortsFeed())
    fun fetchSponsorSegments(videoId: String): Result<JSONArray> = parseArray(nativeFetchSponsorSegments(videoId))
    fun submitSponsorSegment(videoId: String, startSec: Double, endSec: Double, category: String): Result<String> =
        parseEnvelope(nativeSubmitSponsorSegment(videoId, startSec, endSec, category)).map { it.optString("data", "ok") }

    fun recordWatch(videoJson: JSONObject, positionSec: Double): Result<Unit> =
        parseEnvelope(nativeRecordWatch(videoJson.toString(), positionSec)).map { }

    fun listHistory(limit: Long = 100): Result<JSONArray> = parseArray(nativeListHistory(limit))
    fun removeHistoryItem(videoId: String): Result<Unit> = parseEnvelope(nativeRemoveHistoryItem(videoId)).map { }
    fun clearHistory(): Result<Unit> = parseEnvelope(nativeClearHistory()).map { }

    fun saveVideo(videoJson: JSONObject): Result<Unit> = parseEnvelope(nativeSaveVideo(videoJson.toString())).map { }
    fun unsaveVideo(videoId: String): Result<Unit> = parseEnvelope(nativeUnsaveVideo(videoId)).map { }
    fun listSavedVideos(): Result<JSONArray> = parseArray(nativeListSavedVideos())

    fun addSubscription(subJson: JSONObject): Result<Unit> = parseEnvelope(nativeAddSubscription(subJson.toString())).map { }
    fun removeSubscription(channelId: String): Result<Unit> = parseEnvelope(nativeRemoveSubscription(channelId)).map { }
    fun listSubscriptions(): Result<JSONArray> = parseArray(nativeListSubscriptions())

    fun saveProgress(videoId: String, posSec: Double, durSec: Double): Result<Unit> =
        parseEnvelope(nativeSaveProgress(videoId, posSec, durSec)).map { }

    fun getProgress(videoId: String): Result<JSONObject?> =
        parseEnvelope(nativeGetProgress(videoId)).map { env ->
            if (env.isNull("data")) null else env.optJSONObject("data")
        }

    fun loadPreferences(): Result<JSONObject> = parseObject(nativeLoadPreferences())
    fun savePreferences(prefs: JSONObject): Result<Unit> = parseEnvelope(nativeSavePreferences(prefs.toString())).map { }
    fun loadSponsorBlockPrefs(): Result<JSONObject> = parseObject(nativeLoadSponsorBlockPrefs())
    fun saveSponsorBlockCategory(cat: String, enabled: Boolean, autoSkip: Boolean): Result<Unit> =
        parseEnvelope(nativeSaveSponsorBlockCategory(cat, if (enabled) 1 else 0, if (autoSkip) 1 else 0)).map { }

    fun listFilterLists(): Result<JSONArray> = parseArray(nativeListFilterLists())
    fun setFilterListEnabled(id: Long, enabled: Boolean): Result<JSONArray> =
        parseArray(nativeSetFilterListEnabled(id, if (enabled) 1 else 0))

    fun addFilterList(name: String, url: String): Result<JSONArray> = parseArray(nativeAddFilterList(name, url))
    fun updateFilterListRules(id: Long, rulesText: String): Result<JSONArray> =
        parseArray(nativeUpdateFilterListRules(id, rulesText))

    fun deleteFilterList(id: Long): Result<JSONArray> = parseArray(nativeDeleteFilterList(id))
    fun refreshFilterList(id: Long, name: String, url: String): Result<JSONArray> =
        parseArray(nativeRefreshFilterList(id, name, url))

    fun adblockStats(): Result<JSONObject> = parseObject(nativeAdblockStats())

    fun parseChapters(description: String, durationSec: Double): List<Pair<String, Double>> {
        val out = mutableListOf<Pair<String, Double>>()
        val maxS = if (durationSec > 0) durationSec else Double.MAX_VALUE
        for (rawLine in description.lines()) {
            val line = rawLine.trim().trimStart('(', '[', '-', '•', '*').trimStart()
            var splitAt = -1
            for (i in line.indices) {
                val c = line[i]
                if (!c.isDigit() && c != ':') {
                    splitAt = i
                    break
                }
            }
            if (splitAt <= 0) continue
            val ts = line.substring(0, splitAt)
            if (!ts.contains(':')) continue
            val parts = ts.split(':')
            if (parts.size !in 2..3) continue
            var secs = 0L
            var ok = true
            for (i in parts.indices) {
                val v = parts[i].toLongOrNull()
                if (v == null || (i > 0 && v >= 60)) {
                    ok = false
                    break
                }
                secs = secs * 60 + v
            }
            if (!ok || secs.toDouble() > maxS) continue
            val title = line.substring(splitAt).trimStart(')', ']', '-', '–', '—', ':', '|', ' ').trim()
            if (title.isEmpty()) continue
            if (out.isNotEmpty() && kotlin.math.abs(out.last().second - secs.toDouble()) < 0.5) continue
            out.add(title to secs.toDouble())
        }
        return if (out.size >= 2 && out[0].second < 15.0) out.sortedBy { it.second } else emptyList()
    }

    fun formatDuration(seconds: Long): String {
        if (seconds <= 0L) return ""
        val h = seconds / 3600
        val m = (seconds % 3600) / 60
        val s = seconds % 60
        return if (h > 0) String.format("%d:%02d:%02d", h, m, s)
        else String.format("%d:%02d", m, s)
    }

    private fun parseEnvelope(raw: String): Result<JSONObject> = try {
        val obj = JSONObject(raw)
        if (obj.optBoolean("ok", false)) Result.success(obj)
        else Result.failure(IllegalStateException(obj.optString("error", "Unknown core error")))
    } catch (e: Exception) {
        Result.failure(e)
    }

    private fun parseObject(raw: String): Result<JSONObject> = parseEnvelope(raw).mapCatching { it.getJSONObject("data") }
    private fun parseArray(raw: String): Result<JSONArray> = parseEnvelope(raw).mapCatching { it.getJSONArray("data") }

    private external fun nativeInit(dataDir: String, cacheDir: String, downloadsDir: String): String
    private external fun nativeSearch(query: String): String
    private external fun nativeCancelSearch()
    private external fun nativeGetVideoDetails(videoId: String): String
    private external fun nativeResolveStreams(videoId: String, quality: String, forceRefresh: Byte): String
    private external fun nativeDownloadMedia(videoId: String, title: String, channelName: String, mode: String, quality: String): String
    private external fun nativeMarkDownloadMuxed(id: Long, outputPath: String, bytes: Long): String
    private external fun nativeListDownloads(): String
    private external fun nativeDeleteDownload(id: Long): String
    private external fun nativeGetChannelDetails(channelId: String): String
    private external fun nativeGetPlaylistDetails(playlistId: String): String
    private external fun nativeGetComments(videoId: String): String
    private external fun nativeGetSearchSuggestions(query: String): String
    private external fun nativeGetShortsFeed(): String
    private external fun nativeFetchSponsorSegments(videoId: String): String
    private external fun nativeSubmitSponsorSegment(videoId: String, startSec: Double, endSec: Double, category: String): String
    private external fun nativeRecordWatch(videoJson: String, positionSec: Double): String
    private external fun nativeListHistory(limit: Long): String
    private external fun nativeRemoveHistoryItem(videoId: String): String
    private external fun nativeClearHistory(): String
    private external fun nativeSaveVideo(videoJson: String): String
    private external fun nativeUnsaveVideo(videoId: String): String
    private external fun nativeListSavedVideos(): String
    private external fun nativeAddSubscription(subJson: String): String
    private external fun nativeRemoveSubscription(channelId: String): String
    private external fun nativeListSubscriptions(): String
    private external fun nativeSaveProgress(videoId: String, positionSec: Double, durationSec: Double): String
    private external fun nativeGetProgress(videoId: String): String
    private external fun nativeLoadPreferences(): String
    private external fun nativeSavePreferences(prefsJson: String): String
    private external fun nativeLoadSponsorBlockPrefs(): String
    private external fun nativeSaveSponsorBlockCategory(category: String, enabled: Byte, autoSkip: Byte): String
    private external fun nativeListFilterLists(): String
    private external fun nativeSetFilterListEnabled(id: Long, enabled: Byte): String
    private external fun nativeAddFilterList(name: String, url: String): String
    private external fun nativeUpdateFilterListRules(id: Long, rulesText: String): String
    private external fun nativeDeleteFilterList(id: Long): String
    private external fun nativeRefreshFilterList(id: Long, name: String, url: String): String
    private external fun nativeAdblockStats(): String
    private external fun nativeCheckNetworkRequest(url: String, sourceUrl: String, resourceType: String): String
    private external fun nativeFetchImageBytes(url: String): ByteArray?
}
