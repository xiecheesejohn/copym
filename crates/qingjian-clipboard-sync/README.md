# qingjian-clipboard-sync（vendored）

青简输入法的局域网剪贴板同步，copym 用它和青简互通（安卓上由青简在后台读剪贴板、推给本机的 copym）。

- 来源：<https://gitlab.com/qingjian-team/qingjian> 的 `crates/qingjian-clipboard-sync`，
  提交 `2c1137479c7d40170cf7128401f0959396dfbe95`（2026-12-10），版本 0.1.1。
- 许可证：GPL-3.0-or-later，版权归青简的作者。
- copym 的改动（升级时重新打上）：
  1. `Cargo.toml` 去掉了 workspace 继承，写成具体版本。
  2. `SyncOptions::listen`：可以指定监听地址，不再固定先占 53319（同一台手机上青简自己要用）。
  3. `SyncOptions::scan`：可以关掉“连不上就扫局域网”。
