package io.github.xiecheesejohn.copym

import android.content.Context
import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.URL

/** Update check: the latest GitHub Release, like the desktop app. Only tells; the user installs. */
object Updates {
    private const val LATEST = "https://api.github.com/repos/xiecheesejohn/copym/releases/latest"
    private const val PAGE = "https://github.com/xiecheesejohn/copym/releases/latest"
    private const val DAY_MS = 24 * 3600 * 1000L

    data class Info(val version: String, val url: String)

    fun current(ctx: Context): String =
        runCatching { ctx.packageManager.getPackageInfo(ctx.packageName, 0).versionName }.getOrNull() ?: "0"

    /** The latest release if it is newer than this build (blocking; call off the main thread). */
    fun check(ctx: Context): Info? {
        val conn = URL(LATEST).openConnection() as HttpURLConnection
        try {
            conn.connectTimeout = 15_000
            conn.readTimeout = 20_000
            conn.setRequestProperty("Accept", "application/vnd.github+json")
            conn.setRequestProperty("User-Agent", "copym-android/" + current(ctx))
            when (val code = conn.responseCode) {
                200 -> {}
                404 -> throw RuntimeException(tr("没有找到已发布的版本", "No published release found"))
                else -> throw RuntimeException(tr("服务器返回 $code", "The server returned $code"))
            }
            val o = JSONObject(conn.inputStream.bufferedReader().use { it.readText() })
            val version = o.getString("tag_name").removePrefix("v")
            Prefs(ctx).lastUpdateCheck = System.currentTimeMillis()
            return if (newer(version, current(ctx))) Info(version, o.optString("html_url", PAGE)) else null
        } finally {
            conn.disconnect()
        }
    }

    /** Due for the daily automatic check. */
    fun due(ctx: Context): Boolean {
        val p = Prefs(ctx)
        return p.checkUpdates && System.currentTimeMillis() - p.lastUpdateCheck > DAY_MS
    }

    /** `a` > `b` for "x.y.z" (a "-rc1" style suffix is ignored). */
    fun newer(a: String, b: String): Boolean {
        fun nums(v: String) = v.split('-', '+').first().split('.').map { it.toLongOrNull() ?: 0L }
        val (x, y) = nums(a) to nums(b)
        for (i in 0 until maxOf(x.size, y.size)) {
            val (p, q) = x.getOrElse(i) { 0L } to y.getOrElse(i) { 0L }
            if (p != q) return p > q
        }
        return false
    }
}
