//! [`SyncOptions`]：启动同步服务要给的东西。

use std::net::SocketAddr;
use std::path::PathBuf;

pub struct SyncOptions {
    /// 身份和配对名单放的目录。
    pub directory: PathBuf,

    /// 给别的设备看的名字。
    pub name: String,

    /// 型号或电脑名，显示在名字旁边。
    pub model: String,

    /// 自己用 mDNS 公布和发现。安卓关掉，由系统的 NsdManager 代劳，结果经 [`super::SyncService::report`] 交进来。
    pub own_discovery: bool,

    /// 指定监听地址（copym 补丁）：同一台机器上还有青简时不去抢它的 53319；只给 `127.0.0.1` 时局域网连不进来。
    /// `None` 照旧：先试 53319，占用了就随便挑一个。
    pub listen: Option<SocketAddr>,

    /// 连不上已配对设备时扫局域网找它（copym 补丁）。只和本机青简连的 copym 关掉，不去探两百多个地址。
    pub scan: bool,
}
