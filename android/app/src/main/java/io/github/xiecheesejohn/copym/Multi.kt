package io.github.xiecheesejohn.copym

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** Separators of the merge dialog: (label, text). */
private fun separators() = listOf(
    tr("换行", "Newline") to "\n",
    tr("空行", "Blank line") to "\n\n",
    tr("空格", "Space") to " ",
    tr("逗号", "Comma") to ", ",
    tr("无", "Nothing") to "",
)

/** Merge the texts of the selected items into one, with a separator of your choice. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun MergeDialog(texts: List<String>, onDismiss: () -> Unit, onCopy: (String) -> Unit) {
    var sep by remember { mutableIntStateOf(0) }
    var reverse by remember { mutableStateOf(false) }
    val joined = (if (reverse) texts.reversed() else texts).joinToString(separators()[sep].second)
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(tr("合并 ${texts.size} 条", "Merge ${texts.size} items")) },
        text = {
            Column {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    separators().forEachIndexed { i, (label, _) ->
                        FilterChip(selected = sep == i, onClick = { sep = i }, label = { Text(label) })
                    }
                }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Checkbox(checked = reverse, onCheckedChange = { reverse = it })
                    Text(tr("倒序", "Reverse order"))
                }
                Text(joined, fontFamily = FontFamily.Monospace, fontSize = 13.sp, modifier = Modifier.heightIn(max = 240.dp).verticalScroll(rememberScrollState()))
                Spacer(Modifier.height(6.dp))
                Text(tr("合并结果会加入历史", "The result is added to the history"), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        },
        confirmButton = { TextButton(onClick = { onCopy(joined) }) { Text(tr("复制", "Copy")) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text(tr("取消", "Cancel")) } },
    )
}
