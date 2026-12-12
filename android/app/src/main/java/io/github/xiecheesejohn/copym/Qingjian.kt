package io.github.xiecheesejohn.copym

import android.content.Context
import android.provider.Settings
import android.widget.Toast
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

/** Package of the Qingjian input method (https://gitlab.com/qingjian-team/qingjian). */
private const val QINGJIAN = "app.qingjian.inputmethod"

private class QjPeer(val id: String, val name: String, val address: String?, val status: String, val lastSeen: Long?)

private class QjNearby(val name: String, val model: String, val address: String)

private class QjStatus(
    val port: Int,
    val pairing: String,
    val pairedName: String?,
    val lastReceived: Long?,
    val received: Long,
    val sent: Long,
    val send: Boolean,
    val peers: List<QjPeer>,
    val lan: Boolean,
    val nearby: List<QjNearby>,
    val error: String?,
)

private fun parseQj(json: String): QjStatus {
    val o = JSONObject(json)
    val peers = o.optJSONArray("peers")
    return QjStatus(
        port = o.optInt("port"),
        pairing = o.optString("pairing", "idle"),
        pairedName = o.optString("pairedName").takeIf { !o.isNull("pairedName") && it.isNotEmpty() },
        lastReceived = if (o.isNull("lastReceived")) null else o.optLong("lastReceived"),
        received = o.optLong("received"),
        sent = o.optLong("sent"),
        send = o.optBoolean("send"),
        peers = (0 until (peers?.length() ?: 0)).map { i ->
            val p = peers!!.getJSONObject(i)
            QjPeer(
                p.getString("id"),
                p.optString("name"),
                p.optString("address").takeIf { !p.isNull("address") },
                p.optString("status"),
                if (p.isNull("lastSeen")) null else p.optLong("lastSeen"),
            )
        },
        lan = o.optBoolean("lan"),
        nearby = o.optJSONArray("nearby").let { a ->
            (0 until (a?.length() ?: 0)).map { i -> a!!.getJSONObject(i).let { QjNearby(it.optString("name"), it.optString("model"), it.optString("address")) } }
        },
        error = o.optString("error").takeIf { it.isNotEmpty() },
    )
}

private fun qingjianInstalled(ctx: Context) =
    runCatching { ctx.packageManager.getPackageInfo(QINGJIAN, 0) }.isSuccess

private fun qingjianIsKeyboard(ctx: Context) =
    Settings.Secure.getString(ctx.contentResolver, Settings.Secure.DEFAULT_INPUT_METHOD)?.startsWith("$QINGJIAN/") == true

/**
 * Pairing with the Qingjian input method on this phone. Android lets only
 * the keyboard read the clipboard in the background; Qingjian does, and
 * pushes every copy to copym over loopback through its LAN sync.
 */
@Composable
internal fun QingjianSection(backgroundSync: Boolean) {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    var status by remember { mutableStateOf<QjStatus?>(null) }
    var unpair by remember { mutableStateOf<QjPeer?>(null) }
    var lan by remember { mutableStateOf(Prefs(ctx).qingjianLan) }
    var send by remember { mutableStateOf(Prefs(ctx).qingjianSend) }
    var shownCode by remember { mutableStateOf<String?>(null) }
    var joining by remember { mutableStateOf<QjNearby?>(null) }
    LaunchedEffect(Unit) {
        while (true) {
            status = withContext(Dispatchers.IO) { runCatching { parseQj(Native.qingjianStatus()) }.getOrNull() }
            delay(1000)
        }
    }
    val st = status ?: return

    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(tr("青简输入法（后台记录剪贴板）", "Qingjian keyboard (records the clipboard in the background)"), style = MaterialTheme.typography.titleSmall)
        if (st.error != null) {
            Text(st.error, color = MaterialTheme.colorScheme.error)
            return@Column
        }
        // copym shows the code and Qingjian dials in: Qingjian drops its own
        // code as soon as its page goes to the background, so the other way
        // round cannot be done on one phone
        val codeArea: @Composable (String) -> Unit = { hint ->
            val shown = shownCode?.takeIf { st.pairing == "showing" }
            if (shown != null) {
                Text(hint, style = MaterialTheme.typography.bodyMedium)
                Text(shown, style = MaterialTheme.typography.displaySmall, fontFamily = FontFamily.Monospace)
                Text(tr("2 分钟内有效，输错一次就作废", "Valid for 2 minutes; a wrong guess voids it"), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                TextButton(onClick = {
                    shownCode = null
                    scope.launch(Dispatchers.IO) { runCatching { Native.qingjianCancelPairing() } }
                }) { Text(tr("取消", "Cancel")) }
            } else {
                Button(onClick = {
                    scope.launch {
                        shownCode = withContext(Dispatchers.IO) { runCatching { Native.qingjianBeginPairing() }.getOrNull() }
                    }
                }) { Text(tr("生成配对码", "Show a pairing code")) }
            }
        }
        if (st.peers.isEmpty()) {
            val address = "127.0.0.1:${st.port}"
            Text(
                tr(
                    "安卓只允许当前输入法在后台读剪贴板。用青简作输入法时，可以让它把复制的内容转给 copym：\n1. 点「生成配对码」\n2. 打开青简 › 剪贴板 › 局域网同步，打开同步，点「手动输入地址」，填 $address\n3. 再填 copym 显示的配对码",
                    "Android lets only the keyboard read the clipboard in the background. With Qingjian as your keyboard, it can pass your copies on to copym:\n1. Tap \"Show a pairing code\"\n2. Open Qingjian › Clipboard › LAN sync, turn sync on, tap \"Enter address\" and enter $address\n3. Then enter the code copym shows",
                ),
                style = MaterialTheme.typography.bodyMedium,
            )
            codeArea(tr("在青简里先填地址 $address，再填：", "In Qingjian enter the address $address, then:"))
            if (!qingjianInstalled(ctx)) {
                Text(tr("没有找到青简输入法（gitlab.com/qingjian-team/qingjian）", "Qingjian is not installed (gitlab.com/qingjian-team/qingjian)"), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
            } else {
                OutlinedButton(onClick = {
                    val launch = ctx.packageManager.getLaunchIntentForPackage(QINGJIAN)
                    if (launch != null) ctx.startActivity(launch) else Toast.makeText(ctx, tr("无法打开青简", "Cannot open Qingjian"), Toast.LENGTH_SHORT).show()
                }) { Text(tr("打开青简", "Open Qingjian")) }
            }
        } else {
            st.peers.forEach { p ->
                val (color, label) = when (p.status) {
                    "connected" -> Color(0xFF43A047) to tr("已连接", "connected")
                    "connecting" -> Color(0xFFFFA000) to tr("正在连接…", "connecting…")
                    else -> MaterialTheme.colorScheme.error to tr("连不上", "unreachable")
                }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.size(8.dp).clip(RoundedCornerShape(4.dp)).background(color))
                    Spacer(Modifier.width(8.dp))
                    Column(Modifier.weight(1f)) {
                        Text(p.name)
                        Text(
                            listOfNotNull(label, p.lastSeen?.let { tr("上次同步 ${relativeTime(it)}", "last sync ${relativeTime(it)}") }).joinToString(" · "),
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    TextButton(onClick = { scope.launch(Dispatchers.IO) { runCatching { Native.qingjianSync() } } }) { Text(tr("立即同步", "Sync now")) }
                    TextButton(onClick = { unpair = p }) { Text(tr("解除", "Unpair"), color = MaterialTheme.colorScheme.error) }
                }
            }
            if (st.received + st.sent > 0) {
                Text(tr("本次运行收到 ${st.received} 条，发出 ${st.sent} 条", "Since copym started: ${st.received} received, ${st.sent} sent"), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            if (!qingjianIsKeyboard(ctx)) {
                Text(tr("青简不是当前输入法：它只有作为输入法时才能在后台读到剪贴板", "Qingjian is not the current keyboard: it can read the clipboard in the background only as the keyboard"), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
            }
            if (!backgroundSync) {
                Text(
                    tr("打开「后台同步」后 copym 常驻后台，复制的内容随时进来；否则在下次打开 copym 时补上", "With \"Background sync\" on, copym stays running and copies arrive at once; otherwise they arrive the next time you open copym"),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }

        // two-way: copym's items (e.g. from the computer) show up in Qingjian
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(tr("发送到青简", "Send to Qingjian"))
                Text(
                    tr("copym 里的新内容（比如电脑上复制的）也出现在青简的剪贴板里；两边删除互不影响", "New items in copym (like copies from the computer) show up in Qingjian's clipboard too; deleting on one side does not delete on the other"),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            Switch(checked = send, onCheckedChange = { on ->
                send = on
                Prefs(ctx).qingjianSend = on
                scope.launch(Dispatchers.IO) {
                    runCatching { Native.qingjianSetSend(on) }.onFailure { e ->
                        withContext(Dispatchers.Main) { Toast.makeText(ctx, e.message, Toast.LENGTH_SHORT).show() }
                    }
                }
            })
        }

        when (st.pairing) {
            "pairing" -> Text(tr("正在配对…", "Pairing…"), style = MaterialTheme.typography.bodySmall)
            "failed" -> Text(
                tr("配对失败：确认青简里打开了同步、配对码还在有效期内（输错一次就要重新生成）", "Pairing failed: check that sync is on in Qingjian and the code is still valid (a wrong code needs a new one)"),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.error,
            )
        }

        // LAN mode: other Qingjian devices (e.g. on a computer) can pair with copym
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(tr("在局域网中公开", "Visible on the LAN"))
                Text(
                    tr("让电脑等其他设备上的青简也能找到并连上 copym；关着时只和本机的青简连", "Lets Qingjian on other devices (like a computer) find and reach copym; off: only the Qingjian on this phone"),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            Switch(checked = lan, onCheckedChange = { on ->
                lan = on
                shownCode = null
                Prefs(ctx).qingjianLan = on
                QingjianNsd.stop()
                scope.launch(Dispatchers.IO) {
                    runCatching { Native.qingjianSetLan(on) }.onFailure { e ->
                        withContext(Dispatchers.Main) { Toast.makeText(ctx, e.message, Toast.LENGTH_SHORT).show() }
                    }
                    if (on) QingjianNsd.start(ctx)
                }
            })
        }
        if (lan && st.lan) {
            if (st.peers.isNotEmpty()) {
                codeArea(tr("在另一台设备的青简里，从「附近的设备」点 copym，输入：", "In Qingjian on the other device, tap copym under \"Nearby devices\" and enter:"))
            }
            if (st.nearby.isNotEmpty()) {
                Text(tr("附近的青简设备", "Qingjian devices nearby"), style = MaterialTheme.typography.labelLarge)
                st.nearby.forEach { n ->
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text(n.name)
                            Text(listOf(n.model, n.address).filter { it.isNotEmpty() }.joinToString(" · "), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        TextButton(onClick = { joining = n }) { Text(tr("配对", "Pair")) }
                    }
                }
            }
        }
    }

    joining?.let { n ->
        var c by remember(n) { mutableStateOf("") }
        AlertDialog(
            onDismissRequest = { joining = null },
            title = { Text(tr("与 ${n.name} 配对", "Pair with ${n.name}")) },
            text = {
                Column {
                    Text(tr("在那台设备的青简里点「显示配对码」，把 6 位数字填在这里：", "Tap \"Show pairing code\" in Qingjian on that device and enter the 6 digits here:"))
                    OutlinedTextField(value = c, onValueChange = { c = it.take(12) }, singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number))
                }
            },
            confirmButton = {
                TextButton(enabled = c.count { it.isDigit() } == 6, onClick = {
                    joining = null
                    scope.launch(Dispatchers.IO) {
                        runCatching { Native.qingjianPair("$c@${n.address}") }.onFailure { e ->
                            withContext(Dispatchers.Main) { Toast.makeText(ctx, e.message, Toast.LENGTH_SHORT).show() }
                        }
                    }
                }) { Text(tr("配对", "Pair")) }
            },
            dismissButton = { TextButton(onClick = { joining = null }) { Text(tr("取消", "Cancel")) } },
        )
    }

    unpair?.let { p ->
        AlertDialog(
            onDismissRequest = { unpair = null },
            title = { Text(tr("解除与 ${p.name} 的配对？", "Unpair from ${p.name}?")) },
            text = { Text(tr("之后青简复制的内容不再转给 copym。已收到的历史会保留。", "Qingjian stops passing copies to copym. The history received so far is kept.")) },
            confirmButton = {
                TextButton(onClick = {
                    unpair = null
                    scope.launch(Dispatchers.IO) { runCatching { Native.qingjianUnpair(p.id) } }
                }) { Text(tr("解除", "Unpair")) }
            },
            dismissButton = { TextButton(onClick = { unpair = null }) { Text(tr("取消", "Cancel")) } },
        )
    }
}

/**
 * LAN mode: announce copym as a Qingjian sync device and find Qingjian
 * devices, with the system's NsdManager (Rust's mdns-sd sees no usable
 * interface on Android 11+). Service type and TXT keys must match Qingjian's
 * (crates/qingjian-clipboard-sync/src/discovery/mod.rs); adapted from
 * Qingjian's NsdDiscovery.kt (GPL-3.0-or-later).
 */
object QingjianNsd {
    private const val SERVICE_TYPE = "_qjclip._tcp"
    private const val INSTANCE_LENGTH = 32
    private const val PROTOCOL_VERSION = "1"

    private val main = android.os.Handler(android.os.Looper.getMainLooper())
    private var manager: android.net.nsd.NsdManager? = null
    private var ownId = ""
    private var running = false
    /** One resolve at a time (a limit before Android 14). */
    private val pending = ArrayDeque<android.net.nsd.NsdServiceInfo>()
    private var resolving = false
    /** Service name to device id: "lost" only carries the name. */
    private val known = HashMap<String, String>()

    private val registration = object : android.net.nsd.NsdManager.RegistrationListener {
        override fun onRegistrationFailed(info: android.net.nsd.NsdServiceInfo, error: Int) = Unit
        override fun onUnregistrationFailed(info: android.net.nsd.NsdServiceInfo, error: Int) = Unit
        override fun onServiceRegistered(info: android.net.nsd.NsdServiceInfo) = Unit
        override fun onServiceUnregistered(info: android.net.nsd.NsdServiceInfo) = Unit
    }

    private val browsing = object : android.net.nsd.NsdManager.DiscoveryListener {
        override fun onStartDiscoveryFailed(type: String, error: Int) = Unit
        override fun onStopDiscoveryFailed(type: String, error: Int) = Unit
        override fun onDiscoveryStarted(type: String) = Unit
        override fun onDiscoveryStopped(type: String) = Unit
        override fun onServiceFound(info: android.net.nsd.NsdServiceInfo) {
            main.post {
                pending.addLast(info)
                resolveNext()
            }
        }
        override fun onServiceLost(info: android.net.nsd.NsdServiceInfo) {
            main.post { known.remove(info.serviceName)?.let { id -> runCatching { Native.qingjianGone(id) } } }
        }
    }

    fun start(ctx: Context) {
        main.post { startNow(ctx) }
    }

    private fun startNow(ctx: Context) {
        if (running) return
        val st = runCatching { JSONObject(Native.qingjianStatus()) }.getOrNull() ?: return
        if (!st.optBoolean("lan")) return
        val nsd = ctx.applicationContext.getSystemService(android.net.nsd.NsdManager::class.java) ?: return
        manager = nsd
        ownId = st.getString("id")
        running = true
        val info = android.net.nsd.NsdServiceInfo().apply {
            serviceName = ownId.take(INSTANCE_LENGTH)
            serviceType = SERVICE_TYPE
            port = st.getInt("port")
            setAttribute("id", ownId)
            setAttribute("name", "copym · ${Core.deviceName(ctx)}".take(60))
            setAttribute("model", "copym")
            setAttribute("v", PROTOCOL_VERSION)
        }
        runCatching { nsd.registerService(info, android.net.nsd.NsdManager.PROTOCOL_DNS_SD, registration) }
        runCatching { nsd.discoverServices(SERVICE_TYPE, android.net.nsd.NsdManager.PROTOCOL_DNS_SD, browsing) }
    }

    fun stop() {
        main.post { stopNow() }
    }

    private fun stopNow() {
        if (!running) return
        running = false
        pending.clear()
        known.clear()
        runCatching { manager?.unregisterService(registration) }
        runCatching { manager?.stopServiceDiscovery(browsing) }
    }

    @Suppress("DEPRECATION")
    private fun resolveNext() {
        if (resolving || !running) return
        val info = pending.removeFirstOrNull() ?: return
        resolving = true
        val done = runCatching {
            manager?.resolveService(info, object : android.net.nsd.NsdManager.ResolveListener {
                override fun onResolveFailed(info: android.net.nsd.NsdServiceInfo, error: Int) = finished()
                override fun onServiceResolved(info: android.net.nsd.NsdServiceInfo) {
                    report(info)
                    finished()
                }
            })
        }
        if (done.isFailure) finished()
    }

    private fun finished() {
        main.post {
            resolving = false
            resolveNext()
        }
    }

    @Suppress("DEPRECATION")
    private fun report(info: android.net.nsd.NsdServiceInfo) {
        fun attribute(key: String) = info.attributes[key]?.toString(Charsets.UTF_8).orEmpty()
        if (attribute("v") != PROTOCOL_VERSION) return
        val id = attribute("id")
        if (id.isEmpty() || id == ownId) return
        val host = info.host as? java.net.Inet4Address ?: return
        val address = "${host.hostAddress}:${info.port}"
        main.post {
            if (!running) return@post
            known[info.serviceName] = id
            runCatching { Native.qingjianFound(id, attribute("name"), attribute("model"), address) }
        }
    }
}
