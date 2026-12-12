package io.github.xiecheesejohn.copym

import android.content.Context
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import org.json.JSONArray
import org.json.JSONObject
import java.util.TimeZone

/**
 * Snippets: a pinned text with `{{date}}`, `{{clipboard}}`, `{{input:name}}` …
 * is filled in when it is copied (same rules as the desktop popup). The
 * result goes on the clipboard but not into the history.
 */
object Snippets {
    /** (name, default) of each `{{input:…}}`; null = not a snippet. */
    fun fields(text: String): List<Pair<String, String>>? {
        val json = Native.templateFields(text) ?: return null
        val a = JSONArray(json)
        return (0 until a.length()).map { a.getJSONArray(it).let { f -> f.getString(0) to f.getString(1) } }
    }

    fun expand(ctx: Context, text: String, inputs: Map<String, String>): String {
        val clip = if (text.contains("{{clipboard}}")) Clip.currentText(ctx) else ""
        val offset = TimeZone.getDefault().getOffset(System.currentTimeMillis()) / 1000L
        return Native.templateExpand(text, JSONObject(inputs).toString(), offset, clip)
    }
}

/** Ask for the `{{input:…}}` fields of a snippet, with a live preview. */
@Composable
fun FillDialog(ctx: Context, text: String, fields: List<Pair<String, String>>, onDismiss: () -> Unit, onDone: (String) -> Unit) {
    val values = remember(text) { mutableStateListOf(*fields.map { it.second }.toTypedArray()) }
    val inputs = fields.indices.associate { fields[it].first to values[it] }
    val preview = remember(text, inputs) { runCatching { Snippets.expand(ctx, text, inputs) }.getOrDefault(text) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(tr("填写片段", "Fill in the snippet")) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                fields.forEachIndexed { i, (name, _) ->
                    OutlinedTextField(
                        value = values[i],
                        onValueChange = { values[i] = it },
                        label = { Text(name) },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Spacer(Modifier.height(6.dp))
                }
                Text(tr("预览", "Preview"), style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Spacer(Modifier.height(4.dp))
                Text(preview, fontFamily = FontFamily.Monospace, fontSize = 13.sp, modifier = Modifier.heightIn(max = 220.dp).verticalScroll(rememberScrollState()))
                Spacer(Modifier.height(6.dp))
                Text(tr("填好的内容不进历史", "The result is not added to the history"), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        },
        confirmButton = { TextButton(onClick = { onDone(Snippets.expand(ctx, text, inputs)) }) { Text(tr("复制", "Copy")) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text(tr("取消", "Cancel")) } },
    )
}
