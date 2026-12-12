package io.github.xiecheesejohn.copym

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material3.Checkbox
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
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
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

/**
 * Full-screen editor for the groups (same rules as the desktop app).
 * [onSave] returns an error message, or null on success.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun GroupEditor(initial: Groups, startAt: Int?, onSave: (Groups) -> String?, onDismiss: () -> Unit) {
    var draft by remember { mutableStateOf(initial) }
    var editing by remember { mutableStateOf(startAt?.takeIf { it in initial.list.indices }) }
    var error by remember { mutableStateOf<String?>(null) }

    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Scaffold(
            topBar = {
                TopAppBar(
                    title = { Text(if (editing == null) tr("管理分组", "Manage groups") else tr("编辑分组", "Edit group")) },
                    navigationIcon = {
                        if (editing == null) {
                            IconButton(onClick = onDismiss) { Icon(Icons.Default.Close, tr("关闭", "Close")) }
                        } else {
                            IconButton(onClick = { editing = null }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, tr("返回", "Back")) }
                        }
                    },
                    actions = {
                        TextButton(onClick = { error = onSave(draft) }) { Text(tr("保存", "Save")) }
                    },
                )
            },
        ) { padding ->
            Column(Modifier.padding(padding).fillMaxSize().imePadding()) {
                error?.let {
                    Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
                }
                val idx = editing
                if (idx == null || idx !in draft.list.indices) {
                    GroupList(
                        groups = draft,
                        onEdit = { editing = it },
                        onChange = { draft = it; error = null },
                    )
                } else {
                    GroupForm(
                        groups = draft,
                        index = idx,
                        onChange = { draft = it; error = null },
                    )
                }
            }
        }
    }
}

@Composable
private fun GroupList(groups: Groups, onEdit: (Int) -> Unit, onChange: (Groups) -> Unit) {
    LazyColumn(Modifier.fillMaxSize()) {
        item {
            Text(
                tr("分组按顺序显示在顶部（外接键盘时对应 Ctrl+1…9）。一个条目可以同时属于多个分组。", "Groups are shown at the top in this order (Ctrl+1…9 with a keyboard). An item can be in several groups."),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(16.dp),
            )
        }
        itemsIndexed(groups.list) { i, g ->
            Row(
                Modifier.fillMaxWidth().clickable { onEdit(i) }.padding(start = 16.dp, end = 4.dp, top = 6.dp, bottom = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f)) {
                    Text(
                        g.name + if (groups.default == g.name) tr("  · 默认", "  · default") else "",
                        style = MaterialTheme.typography.titleMedium,
                    )
                    Text(
                        describe(g),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                    )
                }
                IconButton(enabled = i > 0, onClick = { onChange(groups.copy(list = groups.list.swap(i, i - 1))) }) {
                    Icon(Icons.Default.KeyboardArrowUp, tr("上移", "Move up"))
                }
                IconButton(enabled = i < groups.list.size - 1, onClick = { onChange(groups.copy(list = groups.list.swap(i, i + 1))) }) {
                    Icon(Icons.Default.KeyboardArrowDown, tr("下移", "Move down"))
                }
                IconButton(enabled = groups.list.size > 1, onClick = { onChange(groups.copy(list = groups.list.filterIndexed { j, _ -> j != i })) }) {
                    Icon(Icons.Default.Delete, tr("删除", "Delete"))
                }
            }
            HorizontalDivider()
        }
        item {
            Row(Modifier.padding(16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(onClick = {
                    val g = groups.copy(list = groups.list + GroupDef(name = tr("分组 ${groups.list.size + 1}", "Group ${groups.list.size + 1}")))
                    onChange(g)
                    onEdit(g.list.size - 1)
                }) {
                    Icon(Icons.Default.Add, null)
                    Spacer(Modifier.width(6.dp))
                    Text(tr("新建分组", "New group"))
                }
                TextButton(onClick = { onChange(DEFAULT_GROUPS) }) { Text(tr("恢复默认", "Restore defaults")) }
            }
        }
    }
}

@Composable
private fun GroupForm(groups: Groups, index: Int, onChange: (Groups) -> Unit) {
    val g = groups.list[index]
    // multi-line text fields keep their own text (blank lines allowed while typing)
    var patterns by remember(index) { mutableStateOf(g.patterns.joinToString("\n")) }
    var apps by remember(index) { mutableStateOf(g.apps.joinToString("\n")) }
    fun update(n: GroupDef, default: String = if (groups.default == g.name) n.name else groups.default) {
        onChange(groups.copy(default = default, list = groups.list.mapIndexed { i, o -> if (i == index) n else o }))
    }
    fun lines(s: String) = s.lines().map { it.trim() }.filter { it.isNotEmpty() }

    // live count (with a short debounce); -1 = invalid regex
    val count by produceState<Int?>(null, groups, index) {
        delay(250)
        value = withContext(Dispatchers.IO) { runCatching { Native.draftCount(groups.toJson(), index) }.getOrNull() }
    }

    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        OutlinedTextField(value = g.name, onValueChange = { update(g.copy(name = it)) }, label = { Text(tr("名称", "Name")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
        Text(tr("内容类型", "Content type"), style = MaterialTheme.typography.labelLarge)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for ((v, l) in listOf("" to tr("全部", "All"), "text" to tr("文本", "Text"), "image" to tr("图片", "Image"))) {
                FilterChip(selected = g.kind == v, onClick = { update(g.copy(kind = v)) }, label = { Text(l) })
            }
        }
        SwitchRow(tr("只包含固定的条目", "Only pinned items"), g.pinned) { update(g.copy(pinned = it)) }
        SwitchRow(tr("“其他”分组：不属于任何带规则分组的条目", "“Other” group: items in no group with rules"), g.rest) { update(g.copy(rest = it)) }
        OutlinedTextField(
            value = patterns,
            onValueChange = { patterns = it; update(g.copy(patterns = lines(it))) },
            label = { Text(tr("内容正则（每行一条，匹配任意一条）", "Content regexes (one per line, any may match)")) },
            placeholder = { Text(tr("例：(验证码|code)\\D{0,12}\\d{4,8}", "e.g. (code|otp)\\D{0,12}\\d{4,8}")) },
            textStyle = MaterialTheme.typography.bodyMedium.copy(fontFamily = FontFamily.Monospace),
            minLines = 2,
            modifier = Modifier.fillMaxWidth(),
        )
        OutlinedTextField(
            value = apps,
            onValueChange = { apps = it; update(g.copy(apps = lines(it))) },
            label = { Text(tr("来源正则（同步设备名或电脑上的来源应用）", "Source regexes (synced device name or source app on a computer)")) },
            placeholder = { Text(tr("例：(?i)macbook|fedora", "e.g. (?i)macbook|fedora")) },
            textStyle = MaterialTheme.typography.bodyMedium.copy(fontFamily = FontFamily.Monospace),
            minLines = 1,
            modifier = Modifier.fillMaxWidth(),
        )
        Row(verticalAlignment = Alignment.CenterVertically) {
            Checkbox(checked = groups.default == g.name, onCheckedChange = { if (it) update(g, default = g.name) })
            Text(tr("打开 App 时默认显示这个分组", "Show this group when the app opens"))
        }
        Text(
            when (count) {
                null -> ""
                -1 -> tr("正则表达式无效", "Invalid regular expression")
                else -> tr("当前历史中有 $count 条属于这个分组", "$count items in the history are in this group")
            },
            color = if (count == -1) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.primary,
            style = MaterialTheme.typography.bodyMedium,
        )
        Text(
            tr("正则开头加 (?i) 忽略大小写。规则与电脑版相同，可以把电脑上 groups.toml 里的规则直接抄过来。", "Start a regex with (?i) to ignore case. The rules are the same as on the computer: you can copy them from groups.toml."),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Spacer(Modifier.height(24.dp))
    }
}

@Composable
private fun SwitchRow(label: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth().clickable { onChange(!checked) }, verticalAlignment = Alignment.CenterVertically) {
        Text(label, Modifier.weight(1f))
        Switch(checked = checked, onCheckedChange = onChange)
    }
}

private fun describe(g: GroupDef): String {
    val parts = mutableListOf<String>()
    when (g.kind) {
        "text" -> parts += tr("文本", "Text")
        "image" -> parts += tr("图片", "Image")
    }
    if (g.pinned) parts += tr("固定", "Pin")
    if (g.rest) parts += tr("其他", "Other")
    if (g.patterns.isNotEmpty()) parts += tr("内容：", "content: ") + g.patterns.joinToString(" | ")
    if (g.apps.isNotEmpty()) parts += tr("来源：", "source: ") + g.apps.joinToString(" | ")
    return parts.joinToString(" · ").ifEmpty { tr("全部条目", "All items") }
}

private fun <T> List<T>.swap(a: Int, b: Int): List<T> = toMutableList().also { val t = it[a]; it[a] = it[b]; it[b] = t }

private val DEFAULT_GROUPS = Groups(
    default = tr("全部", "All"),
    list = listOf(
        GroupDef(tr("全部", "All")),
        GroupDef(tr("文本", "Text"), kind = "text"),
        GroupDef(tr("图片", "Image"), kind = "image"),
        GroupDef(tr("链接", "Links"), patterns = listOf("(?i)^\\s*(https?|ftp)://\\S+\\s*$")),
        GroupDef(tr("固定", "Pin"), pinned = true),
    ),
)
