//! Shared data types: clipboard content, item metadata and the IPC protocol.

use serde::{Deserialize, Serialize};

/// A captured clipboard payload.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Content {
    Text(String),
    /// Image is always normalised to PNG bytes.
    Image { png: Vec<u8>, width: u32, height: u32 },
}

impl Content {
    pub fn kind(&self) -> Kind {
        match self {
            Content::Text(_) => Kind::Text,
            Content::Image { .. } => Kind::Image,
        }
    }

    pub fn byte_len(&self) -> usize {
        match self {
            Content::Text(t) => t.len(),
            Content::Image { png, .. } => png.len(),
        }
    }

    pub fn text_hash(text: &str) -> u64 {
        xxhash_rust::xxh3::xxh3_64_with_seed(text.as_bytes(), 1)
    }

    pub fn hash(&self) -> u64 {
        match self {
            Content::Text(t) => Self::text_hash(t),
            Content::Image { png, .. } => xxhash_rust::xxh3::xxh3_64_with_seed(png, 2),
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Kind {
    Text,
    Image,
}

/// Lightweight description of a history entry (no full payload).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ItemMeta {
    pub id: u64,
    pub kind: Kind,
    /// Text: first part of the text. Image: empty.
    pub preview: String,
    pub chars: u32,
    pub lines: u32,
    pub bytes: u64,
    pub width: u32,
    pub height: u32,
    /// Unix seconds of the last time it was copied.
    pub created: i64,
    pub pinned: bool,
    pub source: Option<String>,
    pub hash: u64,
    /// OCR preview (None = not processed yet / not an image). Use GetOcr for the full text.
    pub ocr: Option<String>,
    /// Pin group the item is in (`GroupDef::board`); 0 = not pinned.
    pub board: u32,
    /// Note typed by the user.
    pub note: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Filter {
    All,
    Text,
    Image,
    Pinned,
}

/// Newest first. Time bounds include the whole Unix second, while the cursor
/// excludes the last id of the previous page. A missing kind means either.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct QueryFilter {
    pub query: String,
    pub regex: bool,
    pub kind: Option<Kind>,
    pub group: Option<String>,
    pub pinned_only: bool,
    pub source: Option<String>,
    pub since: Option<i64>,
    pub until: Option<i64>,
    pub limit: u32,
    pub before_id: Option<u64>,
}

impl Default for QueryFilter {
    fn default() -> Self {
        Self {
            query: String::new(), regex: false, kind: None, group: None,
            pinned_only: false, source: None, since: None, until: None,
            limit: 20, before_id: None,
        }
    }
}

/// Rules of a history group (a saved filter). Every set condition must hold.
/// Regexes run against the item's text (or the text recognized in an image).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct GroupRule {
    /// `None` = text and images.
    pub kind: Option<Kind>,
    /// Only pinned items.
    pub pinned: bool,
    /// At least one must match (empty = no constraint).
    pub patterns: Vec<String>,
    /// Source application must match at least one (empty = no constraint).
    pub apps: Vec<String>,
    /// None of these may match the content / the source app ("other" groups).
    pub exclude: Vec<String>,
    pub exclude_apps: Vec<String>,
    /// Only items in this pin group.
    pub board: Option<u32>,
}

/// Popup details have the same local access as Get. The enhanced CLI must
/// apply the same privacy policy and audit as MCP, even for OCR alone.
#[derive(Debug, Serialize, Deserialize)]
pub enum OcrAccess {
    Agent,
    Popup,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Request {
    /// `regex`: treat `query` as a (case-insensitive) regular expression.
    List { query: String, filter: Filter, regex: bool, limit: u32 },
    Get { id: u64 },
    Thumb { id: u64 },
    /// Put the item back on the system clipboard (and move it to the top).
    Activate { id: u64 },
    Delete { id: u64 },
    /// Pin into the first pin group, or unpin.
    TogglePin { id: u64 },
    /// Put the item into pin group `board` (0 = unpin).
    SetPin { id: u64, board: u32 },
    /// Put the newest item (the current clipboard) into pin group `board`.
    PinLatest { board: u32 },
    /// Remove every non-pinned item.
    Clear,
    /// `None` toggles.
    SetPaused(Option<bool>),
    Status,
    /// Open the popup, or close it when already open.
    /// Carries the caller's `XDG_ACTIVATION_TOKEN` so Wayland compositors focus the window.
    ToggleGui { activation_token: Option<String> },
    Quit,
    SyncStatus,
    /// Open a pairing window and return a one-time code.
    SyncPair,
    /// Join another device's group. `addr` ("ip:port") skips mDNS discovery.
    SyncJoin { code: String, addr: Option<String> },
    SyncLeave,
    /// One page of a group's items (`None` = everything); `before` is the
    /// `next` of the previous page. Answered with [`Response::Page`].
    ListGroup { query: String, regex: bool, group: Option<GroupRule>, before: Option<u64>, limit: u32 },
    /// Number of items in each group for the current search; `None` = invalid rule.
    GroupCounts { query: String, regex: bool, groups: Vec<GroupRule> },
    /// Forget all OCR results and recognize every image again.
    RedoOcr,
    /// Send the paste shortcut to the focused window (after the popup closed).
    Paste,
    /// Replace `ignore_apps`: saved to config.toml and used right away.
    SetIgnoredApps { apps: Vec<String> },
    /// Read config.toml again (filters, paste keys; the rest needs a restart).
    ReloadConfig,
    /// The newer release found by the background check; `now` checks again first.
    CheckUpdate { now: bool },
    /// Set the note of an item (empty = remove it).
    SetNote { id: u64, note: String },
    /// Replace the text of an item (keeps its place, pin and note); `copy`
    /// also puts it on the clipboard and moves it to the top.
    EditText { id: u64, text: String, copy: bool },
    /// Put a text on the clipboard; `record: false` keeps it out of the
    /// history (a filled-in snippet).
    CopyText { text: String, record: bool },
    /// Paste these items one by one: the first goes on the clipboard now,
    /// each `PasteNext` (hotkey / `copym paste-next`) pastes the next one.
    QueueStart { ids: Vec<u64> },
    PasteNext,
    QueueInfo,
    QueueClear,
    /// The link with the Qingjian input method: answered with
    /// [`Response::Json`] (`copym_qingjian::Status`).
    QingjianStatus,
    /// Pair with the Qingjian device showing `code`; `code@ip:port`.
    QingjianPair { code: String },
    /// Show a code for a Qingjian device to enter: [`Response::Pairing`].
    QingjianBeginPairing,
    QingjianCancelPairing,
    QingjianUnpair { id: String },
    /// Fetch what the paired Qingjian devices have now.
    QingjianSync,
    // Keep these at the end: postcard encodes variants by ordinal.
    QueryItems { filter: QueryFilter, include_full_text: bool },
    /// Full text recognized in an image, without the preview length limit.
    GetOcr { id: u64, access: OcrAccess },
    AgentGet { id: u64, offset_chars: u64, max_chars: u64, include_image: bool },
    AgentGroups,
    AgentCopy { text: String, record: bool },
}

/// A release newer than the running build.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UpdateInfo {
    pub version: String,
    /// Release page.
    pub url: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SyncInfo {
    pub enabled: bool,
    pub paired: bool,
    pub device_name: String,
    pub device_id: String,
    pub port: u16,
    /// (name, address)
    pub peers: Vec<(String, String)>,
    pub pairing_code: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Response {
    Items(Vec<ItemMeta>),
    Content(Option<Content>),
    /// PNG encoded thumbnail.
    Thumb(Option<Vec<u8>>),
    Status { paused: bool, count: usize, backend: String, ocr: Option<String> },
    Sync(SyncInfo),
    Pairing { code: String, addrs: Vec<String>, expires_secs: u64 },
    Joined { name: String },
    Counts(Vec<Option<u32>>),
    /// `next`: cursor for the following page, `None` = no more items.
    Page { items: Vec<ItemMeta>, next: Option<u64> },
    /// Per-group counts; `more` = some are lower bounds (shown as "n+").
    GroupCounts { counts: Vec<Option<u32>>, more: bool },
    Update(Option<UpdateInfo>),
    Ok,
    Err(String),
    /// The paste queue: items left, all items, and the paste-next hotkey.
    Queue { left: u32, total: u32, hotkey: String },
    /// A structure owned by another crate, as JSON.
    Json(String),
    /// Sanitized agent output. Keep the optional image binary on the socket.
    Agent { json: String, png: Option<Vec<u8>> },
    /// None while pending, Some("") when no text was recognized.
    Ocr(Option<String>),
}

pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
