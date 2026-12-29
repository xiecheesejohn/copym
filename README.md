# copym

[中文](#中文) · [English](#english)

---

## 中文

copym 是一个剪贴板历史管理器，支持 Linux、Windows、macOS 和安卓。它会记住你复制过的所有文字和图片；按一下快捷键就能找到它们，再粘贴到当前窗口。

### 适合什么场景

- **找回刚才复制过的东西**：复制了新内容，把之前的覆盖了，打开 copym 往下翻就能找到。
- **反复粘贴常用内容**：常用回复、地址、命令、服务器信息等可以放进**固定分组**，不会被清理，随时一键粘贴。
- **搜索很久以前复制的内容**：支持中英文任意片段搜索和正则搜索，截图里的文字也能搜到（自动识别图片文字）。
- **在多台设备之间传内容**：电脑之间、电脑和手机之间，在同一局域网内加密同步。
- **安全**：密码管理器（Bitwarden、1Password、KeePassXC 等）复制的密码不会被记录。

### 安装

从 [Releases](https://github.com/xiecheesejohn/copym/releases/latest) 下载对应平台的文件：

| 平台 | 文件 | 安装方法 |
|---|---|---|
| macOS（Apple 芯片） | `copym-*-macos-aarch64.dmg` | 拖进「应用程序」。第一次打开如果提示无法验证开发者，到「系统设置 › 隐私与安全性」底部点「仍要打开」 |
| Windows | `copym-*-windows-x86_64.zip` | 把 `copym.exe` 解压到固定目录（如 `%LOCALAPPDATA%\Programs\copym\`）运行一次，之后可在开始菜单搜索 copym |
| Linux | `copym-*-linux-x86_64.tar.gz` | 把 `copym` 放到 `~/.local/bin` 运行一次 |
| 安卓 | `copym-*-android-arm64-v8a.apk` | 直接安装（老手机选 `armeabi-v7a`，不确定选 `universal`） |

桌面端登录时自动启动：在弹窗中按 `Space` 再按 `a`，打开开关后按 `Ctrl+S` 或 `ZZ` 保存。也可运行 `copym autostart on`（关闭用 `off`）。macOS 请先将 copym.app 拖入「应用程序」并从那里打开。Linux 使用 XDG 自启，若窗口管理器不支持，请在其配置中启动 `copym daemon`（如 Hyprland 的 `exec-once = copym daemon`）。

### 基本用法

1. 正常复制，copym 在后台自动记录。
2. 按 **`Alt+C`**（macOS：**`Option+C`**）打开弹窗。
3. 用 `↑` `↓` 或 `j` `k` 选择，按 `/` 搜索。
4. 按 **`Enter`** 粘贴到之前的窗口；按 `Shift+Enter` 只复制、不粘贴。

**首次使用注意**：
- **macOS**：自动粘贴需要在「系统设置 › 隐私与安全性 › 辅助功能」里允许 copym，第一次按回车时会弹出提示。
- **Linux Wayland**：GNOME、Hyprland 等桌面需要在系统设置里把命令 `copym show` 绑定到快捷键（KDE 会自动注册）。自动粘贴需要 `/dev/uinput` 写权限，或者装 `wtype` / `ydotool`。

### 常用按键

| 按键 | 作用 |
|---|---|
| `j` `k` / `↓` `↑` | 上下选择（可加次数，如 `5j`） |
| `/` | 搜索；点 `.*` 或按 `Alt+R` 切换正则 |
| `Enter` / `Shift+Enter` | 粘贴 / 只复制 |
| `Alt+1…9` | 直接粘贴第 1…9 条 |
| `dd` | 删除 |
| `m0` | 固定 / 取消固定 |
| `m` + 字母 | 放进对应的固定分组 |
| `'` + 字母、`Tab`、`Ctrl+1…9` | 切换分组 |
| `o` | 打开链接或文件路径 |
| `l` / `→` | 进入文本详情或图片文字详情，图片无文字时放大 |
| `t` / `T` | 在列表或放大视图中查看 / 复制完整图中文字，点击文字也能进入详情 |
| `z` / 点击图片 | 放大图片，滚轮或 `+` `-` 缩放，拖动或 `hjkl` 移动，`0` 适应窗口，`1` 原始大小，双击切换，`q`/`Esc` 关闭（安卓支持双指缩放和双击放大） |
| `[` / `]`，`K` / `J` | 详情或放大视图中切换上 / 下一张图片，或上 / 下一条任意内容。翻图也可用 `Alt+↑/↓`、`Ctrl+PageUp/PageDown`，放大时可直接用 `PageUp/PageDown` |
| 详情 `j k`、`d u`、`f b` | 按行、半页、整页移动，支持计数。`gg` / `G` / `12G` 跳行，`/` 查找，`n` / `N` 跳转 |
| 详情 `v` / `V` / `Ctrl+A` | 按字符、整行或全选，也可拖选或 Shift+点击。`h l` 逐字，`0 ^ $` 定位行首、首个非空字符、行尾，`w b e` 按词移动。非字符选择时行首的 `b` 和行选时的 `b` 向上翻页，`Ctrl+B` 始终向上翻页 |
| 详情 `y` / `Ctrl+C`、`yy`、`Y` | 复制选区、当前行、全文到剪贴板历史，留在详情。`p` 或回车复制并粘贴选区（未选择时粘贴全文）后关闭弹窗。`Esc` 先取消选择，再返回列表 |
| `e` | 编辑备注（搜索时也会搜备注） |
| `E` | 编辑内容：保存后条目留在原位，固定和备注不变；⇧⏎ 保存并复制 |
| `Space` | 操作菜单。按 `a` 打开自启设置。选中图片时，`t` / `T` 查看 / 复制图中文字，`A` 切换外观。其他条目用 `t` 切换外观 |
| `Ctrl+,` | 打开设置 |
| `:` | 命令，如 `:restart`、`:set bg=dark`、`:set lang=en` |
| `?` | 查看全部按键和命令 |
| `Esc` / `q` | 关闭弹窗 |

macOS 上把 `Alt` 换成 `⌥`，`Ctrl` 换成 `⌘`。右下角的电源按钮可以选择关闭弹窗、重启或退出 copym。

### 分组

搜索框右边的下拉菜单是分组，默认有：全部、文本、图片、链接、固定。在「管理分组…」里可以新建，按内容正则、来源应用或类型自动归类，例如：

```toml
[[group]]
name = "验证码"
patterns = ['(验证码|code)\D{0,12}\d{4,8}']
```

**固定分组**可以建多个（如“常用回复”“服务器”），每个分组配一个字母和一个可选的全局快捷键：

```toml
[[group]]
name = "常用回复"
board = 2
key = "r"               # 弹窗里按 mr 放进来，按 'r 跳过来
hotkey = "Ctrl+Alt+R"   # 在任何地方复制后按它，直接把这条放进来
```

固定的内容不会因为历史条数超出上限而被删除。

### 局域网同步

1. 在一台设备上：弹窗里按 `Space` 打开菜单 ›「局域网同步…」›「添加设备」（或输入 `:sync`，或运行 `copym sync pair`），得到 8 位配对码。
2. 在另一台设备上：同一个界面里选「加入另一台设备」输入配对码，或运行 `copym sync join 1234-5678`。安卓端在右上角菜单里。

之后同一局域网内的设备会自动连接，新复制的内容实时同步（端到端加密，同步来的内容只进历史，不会改动你当前的剪贴板）。需要放行 TCP 47800 和 UDP 5353 端口。

### 安卓

要在重启或更新应用后恢复同步，在右上角菜单里先打开「后台保持同步」，再打开「开机自启」（默认关闭）。Android 15 及以上需在重启后点通知恢复同步。若未允许通知，直接打开 copym 即可。

安卓系统不允许应用在后台读取剪贴板，所以手机上的用法是：
- **电脑 → 手机**：配对后电脑上复制的内容自动出现在手机上，点一下就复制。
- **手机 → 电脑**：复制后打开 copym 自动保存；或者在任意 App 里「分享 › 保存到 copym」；或者用通知栏快捷开关「保存剪贴板」。

**用[青简输入法](https://gitlab.com/qingjian-team/qingjian)时可以在后台自动记录**：安卓只允许当前输入法在后台读剪贴板，青简读到后会通过它的局域网同步转给 copym。
1. copym：「同步 › 青简输入法」点「生成配对码」。
2. 青简：「剪贴板 › 局域网同步」打开同步，点「手动输入地址」，填 `127.0.0.1:53329`，再填 copym 显示的配对码。
3. 在 copym 的菜单里打开「后台同步」，copym 常驻后台，复制的内容几秒内就进来。不开的话系统会冻结后台的 copym，内容在下次打开 copym 时补上。

双向互通：copym 里的新内容（比如电脑上复制的）也会出现在青简的剪贴板里，不想要可以关掉「发送到青简」。两边删除互不影响。打开「在局域网中公开」后，电脑等其他设备上的青简也能找到 copym 并配对。

**电脑上的 copym 也能和青简互通**（手机上的青简复制的内容直接进电脑的历史，电脑上复制的也出现在手机青简的剪贴板里，手机上不用装 copym）：
1. 设置 › 同步 打开「与青简输入法互通」，重启 copym（或在 config.toml 写 `qingjian_sync = true`）。
2. 打开同步面板（`:sync`）点「生成配对码」，或运行 `copym qingjian code`。
3. 手机上的青简：「剪贴板 › 局域网同步 › 附近的设备」点「copym · 电脑名」，输入配对码；找不到时点「手动输入地址」，填 copym 显示的地址。

只想接收就在设置里关掉「发送到青简」（`qingjian_send = false`）。也可以由 copym 去配对：面板里「附近的青简设备」点「配对」，填对方青简显示的配对码（命令行 `copym qingjian pair 码@IP:端口`）。电脑上监听 53329 端口（`qingjian_port`），防火墙需要放行；同时装了电脑版青简也不冲突（它用 53319）。

### 命令行

```sh
copym                    # 打开 / 关闭弹窗
copym search 发票        # 搜索（-r 为正则）
copym pin-current 常用回复   # 把当前剪贴板放进固定分组
copym restart | copym quit   # 重启 / 退出
copym config             # 显示配置文件位置
```

### JSON 查询与 MCP

先启动 `copym daemon`，在「设置 › 隐私」打开「允许 Agent 访问」（`agent_access = true`）。新增筛选、`--json`、`get` 和 MCP 共用守护进程的权限检查。原有本地命令和弹窗仍按原方式访问历史。只给可信客户端配置以下 stdio 服务，如有需要将 `copym` 换成可执行文件的绝对路径。

```json
{"mcpServers":{"copym":{"command":"copym","args":["mcp"]}}}
```

```sh
copym list 5 --json --type text --since 1h --source Code
copym search -r '发票|收据' --json --type image --since 7d --limit 10
copym list --json --group 固定 --pinned --until 2026-12-01T12:00:00+08:00
copym get ID --json          # 或 --raw、--ocr、--save-image 新文件.png
```

时间范围含两端，未写时区按 UTC 计算。把 `next_before_id` 传给下一次查询的 `--before-id` 或 MCP 的 `before_id`，直到返回 `null`。扫描有时间预算，即使当前页为空也可能有下一页。

- 默认关闭访问，开启后只读最近 7 天（`agent_max_age_days`，0 为不限）。`clipboard_latest`、`clipboard_search`、`clipboard_get`、`clipboard_groups` 共用这些限制。只有另行开启 `agent_allow_write` 才能使用 `clipboard_copy`。默认记录并按已有设置同步，传 `record: false` 可跳过记录。
- `agent_exclude_groups`（名称或按键）、`agent_ignore_apps`（来源名称片段）、`agent_ignore_patterns`（正文、OCR、备注正则）均为字符串数组，默认空，不影响录制。配置改动下次调用生效。守护进程将调用摘要和返回、脱敏数量记入 `daemon.log`。
- `agent_redact_secrets` 默认开启，遮盖常见密钥。图片默认只返回完整 OCR 和元数据。设置 `include_image: true` 可获取最长边 1536 像素的 PNG，加 `original_resolution: true` 可取原图。若 OCR 识别到密钥则不返回图片。识别可能遗漏敏感信息，请谨慎授权图片访问。

### 配置

配置文件在 `~/.config/copym/config.toml`（Windows：`%APPDATA%\copym\`，macOS：`~/Library/Application Support/copym/`），大部分选项也可以在设置界面里改。常用的有：

| 选项 | 默认 | 说明 |
|---|---|---|
| `hotkey` | `Alt+C` | 打开弹窗的全局快捷键 |
| `max_items` | 100000 | 最多保存多少条（固定的不计） |
| `paste_on_enter` | true | 回车自动粘贴；false 时只复制 |
| `ignore_apps` / `ignore_patterns` | 密码管理器 / 空 | 不记录的应用、不记录的内容（正则） |
| `theme` / `language` | 跟随系统 | 外观（dark / light）和语言（zh / en） |

### 从源码构建

```sh
cargo build --release    # 产物：target/release/copym
```

---

## English

copym is a clipboard history manager for Linux, Windows, macOS and Android. It remembers everything you copy, text and images; press a shortcut to find it again and paste it into the current window.

### What it's for

- **Get back what you copied a moment ago** after something new overwrote it.
- **Paste things you use often**: replies, addresses, commands, server details go into **pin groups**; they are never cleaned up and are one keystroke away.
- **Search old copies**: any fragment in any language, or a regex. Text inside screenshots is searchable too (built-in OCR).
- **Move content between devices**: computers and phones on the same LAN sync with end-to-end encryption.
- **Safe**: passwords copied from password managers (Bitwarden, 1Password, KeePassXC …) are never recorded.

### Install

Download from [Releases](https://github.com/xiecheesejohn/copym/releases/latest):

| Platform | File | How |
|---|---|---|
| macOS (Apple silicon) | `copym-*-macos-aarch64.dmg` | Drag into Applications. If macOS says it can't verify the developer, click "Open Anyway" at the bottom of System Settings › Privacy & Security |
| Windows | `copym-*-windows-x86_64.zip` | Extract `copym.exe` to a fixed folder (e.g. `%LOCALAPPDATA%\Programs\copym\`) and run it once; then find it in the Start menu |
| Linux | `copym-*-linux-x86_64.tar.gz` | Put `copym` in `~/.local/bin` and run it once |
| Android | `copym-*-android-arm64-v8a.apk` | Install it (older phones: `armeabi-v7a`; not sure: `universal`) |

On desktop, press `Space` then `a` in the popup, turn on "start at login" and save with `Ctrl+S` or `ZZ`. You can also run `copym autostart on` (or `off` to disable it). On macOS, drag copym.app into Applications and open it there first. On Linux, if your window manager skips XDG autostart, configure it to run `copym daemon` (e.g. `exec-once = copym daemon` in Hyprland).

### Basic use

1. Copy as usual; copym records it in the background.
2. Press **`Alt+C`** (macOS: **`Option+C`**) to open the popup.
3. Pick an item with `↑` `↓` or `j` `k`; press `/` to search.
4. Press **`Enter`** to paste into the previous window, `Shift+Enter` to copy only.

**First run:**
- **macOS**: pasting needs copym to be allowed in System Settings › Privacy & Security › Accessibility; macOS asks the first time you press Enter.
- **Linux Wayland**: on GNOME, Hyprland etc. bind the command `copym show` to a shortcut in the system settings (KDE registers it automatically). Pasting needs write access to `/dev/uinput`, or `wtype` / `ydotool`.

### Keys

| Key | Action |
|---|---|
| `j` `k` / `↓` `↑` | Move (with a count: `5j`) |
| `/` | Search; click `.*` or press `Alt+R` for regex |
| `Enter` / `Shift+Enter` | Paste / copy only |
| `Alt+1…9` | Paste item 1…9 |
| `dd` | Delete |
| `m0` | Pin / unpin |
| `m` + letter | Put into that pin group |
| `'` + letter, `Tab`, `Ctrl+1…9` | Switch group |
| `o` | Open a link or path |
| `l` / `→` | Enter detail for text or recognized image text. Images without text open in zoom. |
| `t` / `T` | In the list or zoom, view / copy all recognized image text. Clicking the text also opens detail. |
| `z` / click the image | Zoom with the wheel or `+` `-`, pan by dragging or `hjkl`, `0` fit, `1` actual size, double-click toggles, `q`/`Esc` close (Android supports pinch and double-tap) |
| `[` / `]`, `K` / `J` | In detail or zoom, previous / next image or previous / next item of any kind. Also use `Alt+↑/↓` or `Ctrl+PageUp/PageDown` for images, or just `PageUp/PageDown` in zoom. |
| Detail `j k`, `d u`, `f b` | Move by line, half page or full page, with counts. Jump with `gg`, `G`, `12G`. Find with `/`, then `n` / `N`. |
| Detail `v` / `V` / `Ctrl+A` | Select characters, whole lines or all. Drag or Shift-click also works. Use `h l` for characters, `0 ^ $` for line boundaries and `w b e` for words. At column one outside character selection, or in line selection, `b` pages up. `Ctrl+B` always pages up. |
| Detail `y` / `Ctrl+C`, `yy`, `Y` | Copy the selection, current line or all to history and stay in detail. `p` or Enter records and pastes the selection (or all if unselected) and closes the popup. `Esc` clears the selection, then returns to the list. |
| `e` | Edit the note (search finds notes too) |
| `E` | Edit the text: the item keeps its place, pin and note; ⇧⏎ saves and copies |
| `Space` | Action menu. Press `a` for start at login. On images, `t` / `T` view / copy image text and `A` changes the theme. Otherwise `t` changes the theme. |
| `Ctrl+,` | Open settings |
| `:` | Commands such as `:restart`, `:set bg=dark`, `:set lang=zh` |
| `?` | All keys and commands |
| `Esc` / `q` | Close the popup |

On macOS `Alt` is `⌥` and `Ctrl` is `⌘`. The power button at the bottom right closes the popup, restarts or quits copym.

### Groups

The drop-down next to the search box holds the groups: All, Text, Images, Links, Pinned. "Manage groups…" adds your own, filled automatically by a content regex, the source app or the type:

```toml
[[group]]
name = "Codes"
patterns = ['(?i)code\D{0,12}\d{4,8}']
```

You can have several **pin groups** (e.g. "Replies", "Servers"), each with a letter and an optional global shortcut:

```toml
[[group]]
name = "Replies"
board = 2
key = "r"               # mr in the popup puts the item here, 'r jumps here
hotkey = "Ctrl+Alt+R"   # after copying anywhere, press it to pin that copy here
```

Pinned items are never removed by the history limit.

### LAN sync

1. On one device: press `Space` in the popup › "LAN sync…" › "add a device" (or type `:sync`, or run `copym sync pair`) to get an 8-digit code.
2. On the other: "join another device" in the same window with that code, or `copym sync join 1234-5678`. On Android it is in the top-right menu.

Paired devices on the same LAN then connect by themselves and sync new copies in real time (end-to-end encrypted; synced items go into the history only, your current clipboard is left alone). Allow TCP 47800 and UDP 5353 through the firewall.

### Android

To resume sync after a reboot or app update, turn on "Keep syncing in the background" and then "Start on boot" (off by default) in the top-right menu. On Android 15 and later, tap the notification after rebooting to resume sync. If notifications are disabled, open copym.

Android does not let apps read the clipboard in the background, so on the phone:
- **Computer → phone**: after pairing, copies from the computer show up on the phone; tap one to copy it.
- **Phone → computer**: open copym after copying and it saves the clipboard, or share from any app to "保存到 copym" (save to copym), or use the "保存剪贴板" (save clipboard) quick settings tile.

**With the [Qingjian keyboard](https://gitlab.com/qingjian-team/qingjian), copies are recorded in the background**: Android lets only the current keyboard read the clipboard in the background; Qingjian passes what it reads on to copym through its LAN sync.
1. copym: "Sync › Qingjian keyboard", tap "Show a pairing code".
2. Qingjian: "Clipboard › LAN sync", turn sync on, tap "Enter address", enter `127.0.0.1:53329`, then the code copym shows.
3. Turn on "Keep syncing in the background" in copym's menu so copym keeps running and copies arrive within seconds. Without it Android freezes copym in the background and the copies arrive the next time you open copym.

Both ways: new items in copym (like copies from the computer) show up in Qingjian's clipboard too; turn off "Send to Qingjian" if you don't want that. Deleting on one side does not delete on the other. With "Visible on the LAN" on, Qingjian on other devices (like a computer) can find and pair with copym too.

**copym on a computer can share with Qingjian too** (what Qingjian on the phone copies goes straight into the computer's history, and copies on the computer show up in Qingjian's clipboard on the phone; copym need not be on the phone):
1. Settings › Sync, turn on "Qingjian keyboard" and restart copym (or set `qingjian_sync = true` in config.toml).
2. In the sync panel (`:sync`) click "show a pairing code", or run `copym qingjian code`.
3. Qingjian on the phone: "Clipboard › LAN sync › Nearby devices", tap "copym · computer name" and enter the code; if it is not listed, tap "Enter address" and enter the address copym shows.

To only receive, turn off "send to Qingjian" in the settings (`qingjian_send = false`). copym can also start the pairing: under "Qingjian devices nearby" click "pair" and enter the code that Qingjian shows (`copym qingjian pair CODE@IP:PORT` on the command line). copym listens on port 53329 (`qingjian_port`), so allow it through the firewall; Qingjian's desktop app can run alongside (it uses 53319).


### Command line

```sh
copym                      # open / close the popup
copym search invoice       # search (-r for regex)
copym pin-current Replies  # pin the current clipboard into a pin group
copym restart | copym quit
copym config               # where the config file is
```

### JSON queries and MCP

Start `copym daemon` and enable **Settings › Privacy › Agent access** (`agent_access = true`). The daemon checks the same policy for new filters, `--json`, `get` and MCP. Existing local commands and the popup retain their usual access. Add this stdio server to trusted clients only. Use the absolute executable path if needed.

```json
{"mcpServers":{"copym":{"command":"copym","args":["mcp"]}}}
```

```sh
copym list 5 --json --type text --since 1h --source Code
copym search -r 'invoice|receipt' --json --type image --since 7d --limit 10
copym list --json --group Pinned --pinned --until 2026-12-01T12:00:00Z
copym get ID --json         # or --raw, --ocr, --save-image new-file.png
```

Time bounds are inclusive and default to UTC. Pass `next_before_id` as `--before-id` or MCP `before_id` until it is null. Even an empty page can have a cursor when the scan reaches its time budget.

- Access defaults to off. Once enabled, `clipboard_latest`, `clipboard_search`, `clipboard_get` and `clipboard_groups` can read the last seven days (`agent_max_age_days`, 0 for unlimited). Enable `agent_allow_write` separately for `clipboard_copy`. Copies are recorded and may sync by default. Pass `record: false` to skip recording.
- `agent_exclude_groups` (names or keys), `agent_ignore_apps` (source substrings) and `agent_ignore_patterns` (regexes on text, OCR and notes) are independent of capture settings. They default to empty string arrays. Changes apply on the next call. The daemon logs filter flags, result and redaction counts in `daemon.log`.
- `agent_redact_secrets` defaults to true and masks common keys. Image details include full OCR. Request PNG pixels with `include_image: true` (longest edge up to 1536px) and optionally `original_resolution: true`. If OCR detects a secret, the image is withheld. OCR and masking can miss sensitive information.

### Configuration

The config file is `~/.config/copym/config.toml` (Windows: `%APPDATA%\copym\`, macOS: `~/Library/Application Support/copym/`); most options are also in the settings window. Common ones:

| Option | Default | Meaning |
|---|---|---|
| `hotkey` | `Alt+C` | Global shortcut for the popup |
| `max_items` | 100000 | How many items to keep (pinned ones don't count) |
| `paste_on_enter` | true | Enter pastes; false = copy only |
| `ignore_apps` / `ignore_patterns` | password managers / none | Apps and content (regex) never to record |
| `theme` / `language` | follow the system | dark / light, zh / en |

### Build from source

```sh
cargo build --release    # target/release/copym
```

---

## License / 许可证

Licensed under [GPL-3.0-or-later](LICENSE) (releases up to v0.2.6 were MIT OR Apache-2.0). The Qingjian-compatible sync in [crates/qingjian-clipboard-sync](crates/qingjian-clipboard-sync/README.md) comes from [Qingjian](https://gitlab.com/qingjian-team/qingjian), GPL-3.0-or-later. The built-in OCR model (PP-OCRv6 from PaddleOCR) is Apache-2.0, see [models/ppocr](models/ppocr/README.md); the UI font is Maple Mono NF CN and the key symbol font is cut from Adwaita Sans, both SIL OFL 1.1, see [assets/fonts](assets/fonts/README.md).

采用 [GPL-3.0-or-later](LICENSE) 许可证（v0.2.6 及之前的版本为 MIT 或 Apache-2.0 任选）。与青简互通的同步代码 [crates/qingjian-clipboard-sync](crates/qingjian-clipboard-sync/README.md) 来自[青简输入法](https://gitlab.com/qingjian-team/qingjian)，同为 GPL-3.0-or-later。内置的 OCR 模型（PaddleOCR 的 PP-OCRv6）为 Apache-2.0，见 [models/ppocr](models/ppocr/README.md)；界面字体 Maple Mono NF CN 与截取自 Adwaita Sans 的按键符号字体均为 SIL OFL 1.1，见 [assets/fonts](assets/fonts/README.md)。
