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
