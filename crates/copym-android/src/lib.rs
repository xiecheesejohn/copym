//! JNI entry points for `io.github.xiecheesejohn.copym.Native` (Kotlin).
//!
//! Every function maps 1:1 onto [`app::App`]. Errors become a Java
//! `RuntimeException` with the message; structured results are JSON strings.

pub mod app;
pub mod qingjian;

use app::{App, R};
use jni::objects::{JByteArray, JClass, JString};
use jni::sys::{jboolean, jbyteArray, jint, jlong, jstring, JNI_FALSE, JNI_TRUE};
use jni::JNIEnv;
use std::sync::{Arc, OnceLock};

static APP: OnceLock<Arc<App>> = OnceLock::new();

fn app() -> R<&'static Arc<App>> {
    APP.get().ok_or_else(|| "copym core not initialised".to_string())
}

fn throw(env: &mut JNIEnv, msg: &str) {
    let _ = env.throw_new("java/lang/RuntimeException", msg);
}

fn get_string(env: &mut JNIEnv, s: &JString) -> R<String> {
    if s.is_null() {
        return Ok(String::new());
    }
    env.get_string(s).map(Into::into).map_err(|e| e.to_string())
}

fn opt_string(env: &mut JNIEnv, s: &JString) -> R<Option<String>> {
    Ok(Some(get_string(env, s)?).filter(|s| !s.is_empty()))
}

/// Run `f`, turning `Err` into a Java exception and returning `default`.
fn guard<T>(env: &mut JNIEnv, default: T, f: impl FnOnce(&mut JNIEnv) -> R<T>) -> T {
    match f(env) {
        Ok(v) => v,
        Err(e) => {
            throw(env, &e);
            default
        }
    }
}

fn new_string(env: &mut JNIEnv, s: &str) -> R<jstring> {
    env.new_string(s).map(|s| s.into_raw()).map_err(|e| e.to_string())
}

fn new_bytes(env: &mut JNIEnv, b: Option<Vec<u8>>) -> R<jbyteArray> {
    match b {
        Some(b) => env.byte_array_from_slice(&b).map(|a| a.into_raw()).map_err(|e| e.to_string()),
        None => Ok(std::ptr::null_mut()),
    }
}

fn jbool(b: bool) -> jboolean {
    if b { JNI_TRUE } else { JNI_FALSE }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_open<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    data_dir: JString<'l>,
    device_name: JString<'l>,
    peers: JString<'l>,
    qingjian_lan: jboolean,
    qingjian_send: jboolean,
) {
    guard(&mut env, (), |env| {
        if APP.get().is_some() {
            return Ok(());
        }
        // messages from the core follow the phone's language
        copym_core::i18n::set_lang(copym_core::i18n::Lang::resolve("auto", sys_locale::get_locale().as_deref()));
        let dir = get_string(env, &data_dir)?;
        let name = get_string(env, &device_name)?;
        let peers = get_string(env, &peers)?;
        let a = App::open(&dir, &name, app::SYNC_PORT, &peers, true, qingjian::LISTEN_PORT, qingjian_lan == JNI_TRUE, qingjian_send == JNI_TRUE)?;
        let _ = APP.set(a);
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_version<'l>(_: JNIEnv<'l>, _: JClass<'l>) -> jlong {
    APP.get().map(|a| a.version() as jlong).unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_list<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    query: JString<'l>,
    regex: jboolean,
    filter: jint,
    limit: jint,
) -> jstring {
    guard(&mut env, std::ptr::null_mut(), |env| {
        let q = get_string(env, &query)?;
        let json = app()?.list(&q, regex != JNI_FALSE, filter, limit.max(1) as usize)?;
        new_string(env, &json)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_text<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, id: jlong) -> jstring {
    guard(&mut env, std::ptr::null_mut(), |env| match app()?.text(id as u64)? {
        Some(t) => new_string(env, &t),
        None => Ok(std::ptr::null_mut()),
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_image<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, id: jlong) -> jbyteArray {
    guard(&mut env, std::ptr::null_mut(), |env| {
        let b = app()?.image(id as u64)?;
        new_bytes(env, b)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_thumb<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, id: jlong) -> jbyteArray {
    guard(&mut env, std::ptr::null_mut(), |env| {
        let b = app()?.thumb(id as u64)?;
        new_bytes(env, b)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_addText<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    text: JString<'l>,
    source: JString<'l>,
) -> jboolean {
    guard(&mut env, JNI_FALSE, |env| {
        let t = get_string(env, &text)?;
        let s = opt_string(env, &source)?;
        app()?.add_text(t, s).map(jbool)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_addImage<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    png: JByteArray<'l>,
    source: JString<'l>,
) -> jboolean {
    guard(&mut env, JNI_FALSE, |env| {
        let bytes = env.convert_byte_array(&png).map_err(|e| e.to_string())?;
        let s = opt_string(env, &source)?;
        app()?.add_image(bytes, s).map(jbool)
    })
}

macro_rules! unit_by_id {
    ($jname:ident, $method:ident) => {
        #[unsafe(no_mangle)]
        pub extern "system" fn $jname<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, id: jlong) {
            guard(&mut env, (), |_| app()?.$method(id as u64))
        }
    };
}

unit_by_id!(Java_io_github_xiecheesejohn_copym_Native_touch, touch);
unit_by_id!(Java_io_github_xiecheesejohn_copym_Native_delete, delete);
unit_by_id!(Java_io_github_xiecheesejohn_copym_Native_togglePin, toggle_pin);

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_clear<'l>(mut env: JNIEnv<'l>, _: JClass<'l>) {
    guard(&mut env, (), |_| app()?.clear())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_syncStatus<'l>(mut env: JNIEnv<'l>, _: JClass<'l>) -> jstring {
    guard(&mut env, std::ptr::null_mut(), |env| {
        let s = app()?.sync_status();
        new_string(env, &s)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_pairStart<'l>(mut env: JNIEnv<'l>, _: JClass<'l>) -> jstring {
    guard(&mut env, std::ptr::null_mut(), |env| {
        let s = app()?.pair_start()?;
        new_string(env, &s)
    })
}

/// Blocking (mDNS discovery + handshake, up to ~10 s): call off the main thread.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_join<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, code: JString<'l>) -> jstring {
    guard(&mut env, std::ptr::null_mut(), |env| {
        let c = get_string(env, &code)?;
        let name = app()?.join(&c)?;
        new_string(env, &name)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_leave<'l>(mut env: JNIEnv<'l>, _: JClass<'l>) {
    guard(&mut env, (), |_| app()?.leave())
}

// -------------------------------------------------------------- qingjian --

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_qingjianStatus<'l>(mut env: JNIEnv<'l>, _: JClass<'l>) -> jstring {
    guard(&mut env, std::ptr::null_mut(), |env| {
        let s = app()?.qingjian_status();
        new_string(env, &s)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_qingjianPair<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, code: JString<'l>) {
    guard(&mut env, (), |env| {
        let c = get_string(env, &code)?;
        app()?.qingjian_pair(&c)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_qingjianUnpair<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, id: JString<'l>) {
    guard(&mut env, (), |env| {
        let id = get_string(env, &id)?;
        app()?.qingjian_unpair(&id)
    })
}

/// Restart the Qingjian link: open to the LAN or loopback only.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_qingjianSetLan<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, lan: jboolean) {
    guard(&mut env, (), |_| app()?.qingjian_set_lan(lan == JNI_TRUE))
}

/// Restart the Qingjian link: offer copym's items to Qingjian or not.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_qingjianSetSend<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, send: jboolean) {
    guard(&mut env, (), |_| app()?.qingjian_set_send(send == JNI_TRUE))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_qingjianBeginPairing<'l>(mut env: JNIEnv<'l>, _: JClass<'l>) -> jstring {
    guard(&mut env, std::ptr::null_mut(), |env| {
        let code = app()?.qingjian_begin_pairing()?;
        new_string(env, &code)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_qingjianCancelPairing<'l>(mut env: JNIEnv<'l>, _: JClass<'l>) {
    guard(&mut env, (), |_| app()?.qingjian_cancel_pairing())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_qingjianFound<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    id: JString<'l>,
    name: JString<'l>,
    model: JString<'l>,
    address: JString<'l>,
) {
    guard(&mut env, (), |env| {
        let (id, name, model, address) = (get_string(env, &id)?, get_string(env, &name)?, get_string(env, &model)?, get_string(env, &address)?);
        app()?.qingjian_found(&id, &name, &model, &address)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_qingjianGone<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, id: JString<'l>) {
    guard(&mut env, (), |env| {
        let id = get_string(env, &id)?;
        app()?.qingjian_gone(&id)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_qingjianSync<'l>(mut env: JNIEnv<'l>, _: JClass<'l>) {
    guard(&mut env, (), |_| app()?.qingjian_sync())
}

// ---------------------------------------------------------------- groups --

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_groups<'l>(mut env: JNIEnv<'l>, _: JClass<'l>) -> jstring {
    guard(&mut env, std::ptr::null_mut(), |env| {
        let s = app()?.groups_json();
        new_string(env, &s)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_setGroups<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, json: JString<'l>) {
    guard(&mut env, (), |env| {
        let j = get_string(env, &json)?;
        app()?.set_groups(&j)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_listGroup<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    query: JString<'l>,
    regex: jboolean,
    group: jint,
    limit: jint,
) -> jstring {
    guard(&mut env, std::ptr::null_mut(), |env| {
        let q = get_string(env, &query)?;
        let json = app()?.list_group(&q, regex != JNI_FALSE, group, limit.max(1) as usize)?;
        new_string(env, &json)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_groupCounts<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    query: JString<'l>,
    regex: jboolean,
) -> jstring {
    guard(&mut env, std::ptr::null_mut(), |env| {
        let q = get_string(env, &query)?;
        let json = app()?.group_counts(&q, regex != JNI_FALSE)?;
        new_string(env, &json)
    })
}

/// Count for one group of an unsaved draft; -1 = invalid rule.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_draftCount<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    groups: JString<'l>,
    index: jint,
) -> jint {
    let groups = match get_string(&mut env, &groups) {
        Ok(g) => g,
        Err(_) => return -1,
    };
    app()
        .ok()
        .and_then(|a| a.draft_count(&groups, index.max(0) as usize).ok().flatten())
        .map(|n| n as jint)
        .unwrap_or(-1)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_detail<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, id: jlong) -> jstring {
    guard(&mut env, std::ptr::null_mut(), |env| {
        let s = app()?.detail(id as u64)?;
        new_string(env, &s)
    })
}

/// Replace the text of an item; throws on failure (empty text, missing item).
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_editText<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, id: jlong, text: JString<'l>) {
    guard(&mut env, (), |env| {
        let text = get_string(env, &text)?;
        app()?.edit_text(id as u64, text)
    })
}

/// Set the note of an item (empty = remove it).
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_setNote<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, id: jlong, note: JString<'l>) {
    guard(&mut env, (), |env| {
        let note = get_string(env, &note)?;
        app()?.set_note(id as u64, &note)
    })
}

/// Snippet fields of a text: JSON `[[name, default], …]`, or null when the
/// text has no placeholders.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_templateFields<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, text: JString<'l>) -> jstring {
    guard(&mut env, std::ptr::null_mut(), |env| {
        let text = get_string(env, &text)?;
        if !copym_core::template::is_template(&text) {
            return Ok(std::ptr::null_mut());
        }
        let fields: Vec<(String, String)> = copym_core::template::fields(&text).into_iter().map(|f| (f.name, f.default)).collect();
        new_string(env, &serde_json::to_string(&fields).map_err(|e| e.to_string())?)
    })
}

/// Fill in a snippet. `inputs`: JSON object name -> value; `tz_offset`:
/// seconds east of UTC; `clipboard`: what `{{clipboard}}` becomes.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_xiecheesejohn_copym_Native_templateExpand<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    text: JString<'l>,
    inputs: JString<'l>,
    tz_offset: jlong,
    clipboard: JString<'l>,
) -> jstring {
    guard(&mut env, std::ptr::null_mut(), |env| {
        let text = get_string(env, &text)?;
        let inputs: std::collections::HashMap<String, String> = serde_json::from_str(&get_string(env, &inputs)?).unwrap_or_default();
        let clipboard = get_string(env, &clipboard)?;
        let env_ = copym_core::template::Env { local_secs: copym_core::model::now_secs() + tz_offset, clipboard: &clipboard, inputs: &inputs };
        new_string(env, &copym_core::template::expand(&text, &env_))
    })
}
