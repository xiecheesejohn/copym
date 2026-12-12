package io.github.xiecheesejohn.copym

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Clear
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material.icons.filled.Search
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Text shown at once; a longer text is shown in a chunk around the current match. */
private const val CHUNK = 60_000
private const val MAX_MATCHES = 10_000

/** Case-insensitive positions of [needle] in [hay]. */
internal fun findAll(hay: String, needle: String): List<Int> {
    if (needle.isEmpty()) return emptyList()
    val out = ArrayList<Int>()
    var i = hay.indexOf(needle, 0, ignoreCase = true)
    while (i >= 0 && out.size < MAX_MATCHES) {
        out.add(i)
        i = hay.indexOf(needle, i + needle.length, ignoreCase = true)
    }
    return out
}

/**
 * The full text of an item: scrolls, and finds inside it (like the desktop
 * detail pane's `/`, `n`, `N`): every match highlighted, the current one
 * scrolled into view. Enter / ⇧Enter (or the arrows) jump between matches.
 */
@Composable
fun FindableText(text: String, mono: Boolean, modifier: Modifier = Modifier) {
    val scheme = MaterialTheme.colorScheme
    var find by remember(text) { mutableStateOf("") }
    var current by remember(text) { mutableIntStateOf(0) }
    // the matches with the word they belong to (computed off the main thread,
    // so they can lag one keystroke behind `find`)
    val found by produceState("" to emptyList<Int>(), text, find) {
        val needle = find
        value = needle to withContext(Dispatchers.Default) { findAll(text, needle) }
    }
    val (needle, matches) = found
    LaunchedEffect(matches) { current = 0 }
    val vScroll = rememberScrollState()
    val hScroll = rememberScrollState()
    var layout by remember { mutableStateOf<TextLayoutResult?>(null) }
    val density = LocalDensity.current
    val findFocus = remember { FocusRequester() }

    val cur = matches.getOrNull(current)
    // a long text: only a chunk is laid out, the one with the current match
    val start = if (text.length <= CHUNK || cur == null) 0 else (cur - CHUNK / 4).coerceIn(0, text.length - CHUNK).let { s ->
        text.lastIndexOf('\n', s).let { if (it < 0 || s - it > 4096) s else it + 1 }
    }
    val end = minOf(text.length, start + CHUNK)
    val hit = SpanStyle(background = scheme.tertiaryContainer, color = scheme.onTertiaryContainer)
    val curHit = SpanStyle(background = scheme.tertiary, color = scheme.onTertiary)
    val shown = remember(text, start, end, needle, matches, current) {
        buildAnnotatedString {
            var at = start
            for ((n, m) in matches.withIndex()) {
                if (m < at || m + needle.length > end) continue
                append(text, at, m)
                withStyle(if (n == current) curHit else hit) { append(text, m, m + needle.length) }
                at = m + needle.length
            }
            append(text, at, end)
        }
    }
    // bring the current match into view
    LaunchedEffect(cur, layout, start) {
        val l = layout ?: return@LaunchedEffect
        val c = cur ?: return@LaunchedEffect
        val local = (c - start).coerceIn(0, maxOf(0, l.layoutInput.text.length - 1))
        val box = l.getBoundingBox(local)
        vScroll.animateScrollTo(maxOf(0, (box.top - with(density) { 80.dp.toPx() }).toInt()))
        if (mono) hScroll.animateScrollTo(maxOf(0, (box.left - with(density) { 40.dp.toPx() }).toInt()))
    }

    fun step(d: Int) {
        if (matches.isNotEmpty()) current = (current + d).mod(matches.size)
    }

    Column(
        modifier.onPreviewKeyEvent { ev ->
            if (ev.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
            when (ev.key) {
                Key.Enter, Key.NumPadEnter -> { step(if (ev.isShiftPressed) -1 else 1); find.isNotEmpty() }
                else -> false
            }
        },
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            OutlinedTextField(
                value = find,
                onValueChange = { find = it },
                modifier = Modifier.weight(1f).focusRequester(findFocus),
                placeholder = { Text(tr("在内容中查找", "Find in text")) },
                leadingIcon = { Icon(Icons.Default.Search, null) },
                trailingIcon = {
                    if (find.isNotEmpty()) IconButton(onClick = { find = "" }) { Icon(Icons.Default.Clear, tr("清除", "Clear")) }
                },
                singleLine = true,
                shape = RoundedCornerShape(24.dp),
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                keyboardActions = KeyboardActions(onSearch = { step(1) }),
                textStyle = MaterialTheme.typography.bodyMedium,
            )
            if (find.isNotEmpty()) {
                Spacer(Modifier.width(6.dp))
                Text(
                    if (matches.isEmpty()) tr("无匹配", "No match") else "${current + 1}/${matches.size}",
                    style = MaterialTheme.typography.labelMedium,
                    color = if (matches.isEmpty()) scheme.error else scheme.onSurfaceVariant,
                )
                IconButton(onClick = { step(-1) }, enabled = matches.isNotEmpty()) { Icon(Icons.Default.KeyboardArrowUp, tr("上一个", "Previous")) }
                IconButton(onClick = { step(1) }, enabled = matches.isNotEmpty()) { Icon(Icons.Default.KeyboardArrowDown, tr("下一个", "Next")) }
            }
        }
        if (start > 0 || end < text.length) {
            Text(
                tr("长文本：显示第 ${start / 1000}k–${end / 1000}k 字，共 ${text.length / 1000}k（查找覆盖全文）", "Long text: showing ${start / 1000}k–${end / 1000}k of ${text.length / 1000}k chars (find covers all of it)"),
                style = MaterialTheme.typography.labelSmall,
                color = scheme.onSurfaceVariant,
                modifier = Modifier.padding(top = 4.dp),
            )
        }
        Spacer(Modifier.height(8.dp))
        val box = Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).let {
            if (mono) it.background(scheme.surfaceContainerHighest) else it
        }
        Box(box.verticalScroll(vScroll).let { if (mono) it.horizontalScroll(hScroll) else it }.padding(if (mono) 12.dp else 0.dp)) {
            SelectionContainer {
                Text(
                    shown,
                    style = if (mono) MaterialTheme.typography.bodyMedium.copy(fontFamily = FontFamily.Monospace, fontSize = 13.sp) else MaterialTheme.typography.bodyLarge,
                    softWrap = !mono,
                    onTextLayout = { layout = it },
                )
            }
        }
    }
}
