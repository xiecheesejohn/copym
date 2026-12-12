package io.github.xiecheesejohn.copym

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.PersistableBundle
import android.widget.Toast
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.TextButton
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

private const val MAX_PREVIEW_SIDE = 2048
/** Sharper decode for the full-screen viewer. */
private const val MAX_ZOOM_SIDE = 4096
private const val MAX_ZOOM = 8f

/** Type-aware preview of one entry with its actions (long-press on an item). */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
fun PreviewSheet(
    item: Item,
    onDismiss: () -> Unit,
    onCopy: () -> Unit,
    onPin: () -> Unit,
    onShare: () -> Unit,
    onDelete: () -> Unit,
    onNote: (String) -> Unit,
    onEdit: (text: String, copy: Boolean) -> Unit,
    onSelect: () -> Unit,
) {
    val ctx = LocalContext.current
    var editNote by remember { mutableStateOf(false) }
    var editText by remember { mutableStateOf(false) }
    val maxBody = (LocalConfiguration.current.screenHeightDp * 0.62f).dp
    val detail by produceState<Detail?>(null, item.id) {
        value = withContext(Dispatchers.IO) { runCatching { parseDetail(Native.detail(item.id)) }.getOrNull() }
    }
    val image by produceState<ImageBitmap?>(null, item.id) {
        if (!item.isImage) return@produceState
        value = withContext(Dispatchers.IO) { runCatching { Native.image(item.id)?.let(::decodeScaled) }.getOrNull() }
    }
    val scheme = MaterialTheme.colorScheme

    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 20.dp).navigationBarsPadding().padding(bottom = 12.dp)) {
            // header: type chip + facts
            Row(verticalAlignment = Alignment.CenterVertically) {
                val tint = typeTint(item.type)
                Box(Modifier.clip(RoundedCornerShape(8.dp)).background(tint.copy(alpha = 0.16f)).padding(horizontal = 10.dp, vertical = 3.dp)) {
                    Text(item.label, color = tint, style = MaterialTheme.typography.labelLarge)
                }
                Spacer(Modifier.width(10.dp))
                Text(
                    listOfNotNull(
                        if (item.isImage) "${item.width} × ${item.height}" else tr("${item.chars} 字符 · ${item.lines} 行", "${item.chars} ${plural(item.chars, "char")} · ${item.lines} ${plural(item.lines, "line")}"),
                        humanSize(item.bytes),
                        item.source?.let { tr("来自 $it", "from $it") },
                        relativeTime(item.created),
                    ).joinToString(" · "),
                    style = MaterialTheme.typography.labelMedium,
                    color = scheme.onSurfaceVariant,
                )
            }
            item.note?.let { note ->
                Spacer(Modifier.height(10.dp))
                Text(
                    note,
                    color = scheme.onTertiaryContainer,
                    style = MaterialTheme.typography.bodyMedium,
                    modifier = Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).background(scheme.tertiaryContainer)
                        .clickable { editNote = true }.padding(horizontal = 12.dp, vertical = 8.dp),
                )
            }
            Spacer(Modifier.height(14.dp))

            Box(Modifier.fillMaxWidth().heightIn(min = 60.dp, max = maxBody)) {
                val d = detail
                when {
                    item.isImage -> ImagePreview(image, item)
                    d == null -> Text(tr("加载中…", "Loading…"), color = scheme.onSurfaceVariant)
                    d.type == "color" && d.colorArgb != null -> ColorPreview(d)
                    d.type == "url" -> UrlPreview(d.text.trim())
                    d.type == "json" || d.type == "code" -> FindableText(d.pretty ?: d.text, mono = true)
                    d.type == "path" || d.type == "email" -> SelectionContainer {
                        Text(d.text.trim(), fontFamily = FontFamily.Monospace, fontSize = 15.sp)
                    }
                    else -> FindableText(d.text, mono = false)
                }
            }
            Spacer(Modifier.height(16.dp))

            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Button(onClick = onCopy) { Text(tr("复制", "Copy")) }
                val d = detail
                if (d?.type == "url") {
                    FilledTonalButton(onClick = { open(ctx, Intent(Intent.ACTION_VIEW, Uri.parse(d.text.trim()))) }) { Text(tr("在浏览器打开", "Open in browser")) }
                }
                if (d?.type == "email") {
                    FilledTonalButton(onClick = { open(ctx, Intent(Intent.ACTION_SENDTO, Uri.parse("mailto:" + d.text.trim()))) }) { Text(tr("写邮件", "Write email")) }
                }
                OutlinedButton(onClick = onPin) { Text(if (item.pinned) tr("取消固定", "Unpin") else tr("固定", "Pin")) }
                if (!item.isImage) {
                    OutlinedButton(onClick = {
                        if (item.bytes > MAX_EDIT_BYTES) Toast.makeText(ctx, tr("文本超过 1 MB，无法编辑", "Texts over 1 MB cannot be edited"), Toast.LENGTH_SHORT).show() else editText = true
                    }) { Text(tr("编辑内容", "Edit text")) }
                }
                OutlinedButton(onClick = { editNote = true }) { Text(if (item.note == null) tr("添加备注", "Add note") else tr("编辑备注", "Edit note")) }
                OutlinedButton(onClick = onSelect) { Text(tr("多选", "Select")) }
                OutlinedButton(onClick = onShare) { Text(tr("分享", "Share")) }
                OutlinedButton(onClick = onDelete) { Text(tr("删除", "Delete"), color = scheme.error) }
            }
        }
    }
    if (editText) {
        EditTextDialog(item, onDismiss = { editText = false }) { text, copy ->
            editText = false
            onEdit(text, copy)
        }
    }
    if (editNote) {
        NoteDialog(item.note ?: "", onDismiss = { editNote = false }) {
            editNote = false
            onNote(it)
        }
    }
}

/** Edit the note of an item; empty removes it. */
@Composable
fun NoteDialog(initial: String, onDismiss: () -> Unit, onSave: (String) -> Unit) {
    var text by remember { mutableStateOf(initial) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(tr("备注", "Note")) },
        text = {
            Column {
                OutlinedTextField(
                    value = text,
                    onValueChange = { text = it },
                    modifier = Modifier.fillMaxWidth(),
                    placeholder = { Text(tr("例如：生产服务器、客户 A 的地址…", "e.g. prod server, client A's address…")) },
                    minLines = 2,
                    maxLines = 6,
                )
                Spacer(Modifier.height(6.dp))
                Text(tr("搜索时会一并搜索备注 · 留空即删除 · 会同步到已配对设备", "Search finds notes too · empty removes it · synced to paired devices"), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        },
        confirmButton = { TextButton(onClick = { onSave(text.trim()) }) { Text(tr("保存", "Save")) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text(tr("取消", "Cancel")) } },
    )
}

private fun open(ctx: android.content.Context, intent: Intent) {
    try {
        ctx.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    } catch (_: Exception) {
        Toast.makeText(ctx, tr("没有可以打开它的应用", "No app can open it"), Toast.LENGTH_SHORT).show()
    }
}

/** Decode with subsampling so huge screenshots don't blow up memory. */
private fun decodeScaled(bytes: ByteArray, maxSide: Int = MAX_PREVIEW_SIDE): ImageBitmap? {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
    var sample = 1
    while (maxOf(bounds.outWidth, bounds.outHeight) / sample > maxSide) sample *= 2
    return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, BitmapFactory.Options().apply { inSampleSize = sample })?.asImageBitmap()
}

@Composable
private fun ImagePreview(image: ImageBitmap?, item: Item) {
    var zoom by remember { mutableStateOf(false) }
    if (zoom) ImageViewer(item, preview = image, onDismiss = { zoom = false })
    Column(Modifier.verticalScroll(rememberScrollState())) {
        Box(
            Modifier.fillMaxWidth().heightIn(min = 120.dp, max = 360.dp).clip(RoundedCornerShape(12.dp)).background(MaterialTheme.colorScheme.surfaceVariant),
            contentAlignment = Alignment.Center,
        ) {
            if (image != null) {
                Image(
                    image,
                    tr("点击放大", "Tap to zoom"),
                    contentScale = ContentScale.Fit,
                    modifier = Modifier.fillMaxWidth().heightIn(max = 360.dp).clickable { zoom = true },
                )
            } else {
                Text(tr("加载中…", "Loading…"), color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        item.ocr?.takeIf { it.isNotBlank() }?.let {
            Spacer(Modifier.height(10.dp))
            Text(tr("图中文字", "Text in the image"), style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
            SelectionContainer { Text(it, style = MaterialTheme.typography.bodyMedium) }
        }
    }
}

@Composable
private fun ColorPreview(d: Detail) {
    val ctx = LocalContext.current
    val shape = RoundedCornerShape(14.dp)
    Column {
        Box(
            Modifier.fillMaxWidth().height(120.dp).clip(shape).background(Color(d.colorArgb!!)).border(1.dp, MaterialTheme.colorScheme.outlineVariant, shape),
        )
        Spacer(Modifier.height(12.dp))
        d.colorValues.forEach { (k, v) ->
            Row(
                Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).clickable { copyPlain(ctx, v) }.padding(vertical = 8.dp, horizontal = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(k, modifier = Modifier.width(48.dp), color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.labelLarge)
                Text(v, fontFamily = FontFamily.Monospace, fontSize = 15.sp, modifier = Modifier.weight(1f))
                Text(tr("复制", "Copy"), color = MaterialTheme.colorScheme.primary, style = MaterialTheme.typography.labelMedium)
            }
        }
    }
}

@Composable
private fun UrlPreview(url: String) {
    val (host, path) = splitUrl(url)
    Column(Modifier.verticalScroll(rememberScrollState())) {
        Text(host, fontSize = 22.sp, fontWeight = FontWeight.SemiBold)
        if (path.length > 1) {
            Spacer(Modifier.height(4.dp))
            Text(path, fontFamily = FontFamily.Monospace, fontSize = 13.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Spacer(Modifier.height(10.dp))
        SelectionContainer { Text(url, fontFamily = FontFamily.Monospace, fontSize = 12.sp, color = MaterialTheme.colorScheme.outline) }
    }
}

/** Copy a derived value (e.g. a color notation) without recording it again. */
private fun copyPlain(ctx: android.content.Context, text: String) {
    val cm = ctx.getSystemService(ClipboardManager::class.java) ?: return
    val clip = ClipData.newPlainText("copym", text)
    clip.description.extras = PersistableBundle().apply { putBoolean("io.github.xiecheesejohn.copym.OWN", true) }
    cm.setPrimaryClip(clip)
    Toast.makeText(ctx, tr("已复制 $text", "Copied $text"), Toast.LENGTH_SHORT).show()
}

/**
 * Full-screen image: pinch to zoom, drag to move, double-tap to zoom in / back
 * to fit; back, ✕ or a tap (when not zoomed) closes it.
 */
@Composable
private fun ImageViewer(item: Item, preview: ImageBitmap?, onDismiss: () -> Unit) {
    // the preview is capped for the sheet; load a sharper one for zooming
    val sharp by produceState<ImageBitmap?>(null, item.id) {
        value = withContext(Dispatchers.IO) { runCatching { Native.image(item.id)?.let { decodeScaled(it, MAX_ZOOM_SIDE) } }.getOrNull() }
    }
    val image = sharp ?: preview
    var scale by remember { mutableFloatStateOf(1f) }
    var offset by remember { mutableStateOf(Offset.Zero) }
    var box by remember { mutableStateOf(IntSize.Zero) }
    // keep the (scaled) image over the screen: no panning past its edges
    fun clamp(o: Offset, s: Float): Offset {
        val img = image ?: return Offset.Zero
        val fit = minOf(box.width / img.width.toFloat(), box.height / img.height.toFloat())
        val maxX = ((img.width * fit * s - box.width) / 2f).coerceAtLeast(0f)
        val maxY = ((img.height * fit * s - box.height) / 2f).coerceAtLeast(0f)
        return Offset(o.x.coerceIn(-maxX, maxX), o.y.coerceIn(-maxY, maxY))
    }
    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Box(
            Modifier
                .fillMaxSize()
                .background(Color.Black)
                .onSizeChanged { box = it }
                .pointerInput(image) {
                    detectTransformGestures { centroid, pan, zoom, _ ->
                        val to = (scale * zoom).coerceIn(1f, MAX_ZOOM)
                        // zoom around the fingers
                        val center = Offset(size.width / 2f, size.height / 2f)
                        val rel = centroid - center - offset
                        offset = clamp(offset + rel - rel * (to / scale) + pan, to)
                        scale = to
                    }
                }
                .pointerInput(image) {
                    detectTapGestures(
                        onDoubleTap = { pos ->
                            if (scale > 1.01f) {
                                scale = 1f
                                offset = Offset.Zero
                            } else {
                                val to = 3f
                                val rel = pos - Offset(size.width / 2f, size.height / 2f)
                                offset = clamp(rel - rel * to, to)
                                scale = to
                            }
                        },
                        onTap = { if (scale <= 1.01f) onDismiss() },
                    )
                },
            contentAlignment = Alignment.Center,
        ) {
            if (image != null) {
                Image(
                    image,
                    null,
                    contentScale = ContentScale.Fit,
                    modifier = Modifier.fillMaxSize().graphicsLayer {
                        scaleX = scale
                        scaleY = scale
                        translationX = offset.x
                        translationY = offset.y
                    },
                )
            } else {
                Text(tr("加载中…", "Loading…"), color = Color.White)
            }
            Text(
                "${item.width} × ${item.height} · ${(scale * 100).toInt()}%",
                color = Color.White.copy(alpha = 0.8f),
                style = MaterialTheme.typography.labelMedium,
                modifier = Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(bottom = 16.dp)
                    .clip(RoundedCornerShape(8.dp)).background(Color.Black.copy(alpha = 0.5f)).padding(horizontal = 10.dp, vertical = 4.dp),
            )
            IconButton(onClick = onDismiss, modifier = Modifier.align(Alignment.TopEnd).statusBarsPadding().padding(8.dp)) {
                Icon(Icons.Default.Close, tr("关闭", "Close"), tint = Color.White)
            }
        }
    }
}
