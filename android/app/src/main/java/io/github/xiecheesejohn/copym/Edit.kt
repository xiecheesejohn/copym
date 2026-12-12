package io.github.xiecheesejohn.copym

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Texts longer than this are not edited here. */
const val MAX_EDIT_BYTES = 1L shl 20

/**
 * Full-screen editor for the text of an item. Saving keeps the item's place,
 * pin and note; "save and copy" also puts it on the clipboard.
 */
@Composable
fun EditTextDialog(item: Item, onDismiss: () -> Unit, onSave: (text: String, copy: Boolean) -> Unit) {
    val original by produceState<String?>(null, item.id) {
        value = withContext(Dispatchers.IO) { runCatching { Native.text(item.id) }.getOrNull() }
    }
    var text by remember(original) { mutableStateOf(original ?: "") }
    var confirmDiscard by remember { mutableStateOf(false) }
    val changed = original != null && text != original
    val leave = { if (changed) confirmDiscard = true else onDismiss() }
    val scheme = MaterialTheme.colorScheme
    // a size that leaves room for the buttons (and the keyboard)
    val maxField = (LocalConfiguration.current.screenHeightDp * 0.55f).dp

    Dialog(onDismissRequest = leave, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.fillMaxWidth().padding(12.dp), color = scheme.surface, shape = RoundedCornerShape(20.dp), tonalElevation = 2.dp) {
            Column(Modifier.fillMaxWidth().imePadding().padding(16.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(tr("编辑内容", "Edit text"), style = MaterialTheme.typography.titleLarge)
                    Spacer(Modifier.weight(1f))
                    Text(
                        tr("${text.lines().size} 行 · ${text.length} 字", "${text.lines().size} ${plural(text.lines().size, "line")} · ${text.length} ${plural(text.length, "char")}") + if (changed) tr(" · 已修改", " · modified") else "",
                        style = MaterialTheme.typography.labelMedium,
                        color = if (changed) scheme.primary else scheme.onSurfaceVariant,
                    )
                }
                Spacer(Modifier.height(10.dp))
                OutlinedTextField(
                    value = text,
                    onValueChange = { text = it },
                    enabled = original != null,
                    placeholder = { if (original == null) Text(tr("加载中…", "Loading…")) },
                    modifier = Modifier.fillMaxWidth().heightIn(min = 160.dp, max = maxField),
                    textStyle = MaterialTheme.typography.bodyMedium.copy(fontFamily = FontFamily.Monospace, fontSize = 14.sp),
                )
                Spacer(Modifier.height(6.dp))
                Text(
                    tr("保存后条目留在原位，固定和备注不变 · 原内容不再保留", "The item keeps its place, pin and note · the old text is not kept"),
                    style = MaterialTheme.typography.labelSmall,
                    color = scheme.onSurfaceVariant,
                )
                Spacer(Modifier.height(10.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    TextButton(onClick = leave) { Text(tr("取消", "Cancel")) }
                    Spacer(Modifier.weight(1f))
                    FilledTonalButton(onClick = { onSave(text, true) }, enabled = original != null && text.isNotEmpty()) { Text(tr("保存并复制", "Save and copy")) }
                    Button(onClick = { onSave(text, false) }, enabled = changed && text.isNotEmpty()) { Text(tr("保存", "Save")) }
                }
            }
        }
    }
    if (confirmDiscard) {
        AlertDialog(
            onDismissRequest = { confirmDiscard = false },
            title = { Text(tr("放弃修改？", "Discard changes?")) },
            text = { Text(tr("修改还没有保存。", "Your changes are not saved.")) },
            confirmButton = { TextButton(onClick = { confirmDiscard = false; onDismiss() }) { Text(tr("放弃", "Discard"), color = scheme.error) } },
            dismissButton = { TextButton(onClick = { confirmDiscard = false }) { Text(tr("继续编辑", "Keep editing")) } },
        )
    }
}
