//! JNI bridge exposing `muziz-core` as `libmuziz_tv.so` (`arm64-v8a` & `armeabi-v7a`)
//! to `com.muziz.tv.core.MuzizNative` in Kotlin.

use jni::objects::{JClass, JString};
use jni::sys::{jboolean, jint, jstring};
use jni::JNIEnv;
use muziz_core::YtmClient;
use serde::Serialize;
use std::sync::OnceLock;
use tokio::runtime::Runtime;

static RT: OnceLock<Runtime> = OnceLock::new();
static CLIENT: OnceLock<YtmClient> = OnceLock::new();

fn runtime() -> &'static Runtime {
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(3)
            .enable_all()
            .build()
            .expect("tokio runtime")
    })
}

fn client() -> &'static YtmClient {
    CLIENT.get_or_init(|| YtmClient::new("vi", "VN").expect("YtmClient"))
}

#[derive(Serialize)]
struct Envelope<T: Serialize> {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

fn to_jstring<T: Serialize>(env: &JNIEnv, res: Result<T, String>) -> jstring {
    let payload = match res {
        Ok(data) => Envelope { ok: true, data: Some(data), error: None },
        Err(err) => Envelope { ok: false, data: None, error: Some(err) },
    };
    let json = serde_json::to_string(&payload)
        .unwrap_or_else(|e| format!(r#"{{"ok":false,"error":"{e}"}}"#));
    env.new_string(json)
        .map(|s| s.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn read_opt_str(env: &mut JNIEnv, s: JString) -> Option<String> {
    if s.is_null() {
        return None;
    }
    env.get_string(&s)
        .ok()
        .map(|js| js.to_string_lossy().into_owned())
        .filter(|x| !x.is_empty())
}

#[no_mangle]
pub extern "system" fn Java_com_muziz_tv_core_MuzizNative_setCookie(
    mut env: JNIEnv,
    _class: JClass,
    cookie: JString,
) {
    let c = read_opt_str(&mut env, cookie);
    client().set_cookie(c);
}

#[no_mangle]
pub extern "system" fn Java_com_muziz_tv_core_MuzizNative_setLocale(
    mut env: JNIEnv,
    _class: JClass,
    hl: JString,
    gl: JString,
) {
    let hl = read_opt_str(&mut env, hl).unwrap_or_else(|| "vi".into());
    let gl = read_opt_str(&mut env, gl).unwrap_or_else(|| "VN".into());
    client().set_locale(&hl, &gl);
}

#[no_mangle]
pub extern "system" fn Java_com_muziz_tv_core_MuzizNative_accountStatus(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    let res = runtime().block_on(client().account_status());
    to_jstring(&env, Ok(res))
}

#[no_mangle]
pub extern "system" fn Java_com_muziz_tv_core_MuzizNative_getHome(
    mut env: JNIEnv,
    _class: JClass,
    mood_params: JString,
    chart_country: JString,
) -> jstring {
    let mood = read_opt_str(&mut env, mood_params);
    let country = read_opt_str(&mut env, chart_country);
    let res = runtime()
        .block_on(client().home(mood.as_deref(), country.as_deref()))
        .map_err(|e| format!("{e:#}"));
    to_jstring(&env, res)
}

#[no_mangle]
pub extern "system" fn Java_com_muziz_tv_core_MuzizNative_getExplore(
    mut env: JNIEnv,
    _class: JClass,
    country: JString,
) -> jstring {
    let country = read_opt_str(&mut env, country);
    let res = runtime()
        .block_on(client().explore(country.as_deref()))
        .map_err(|e| format!("{e:#}"));
    to_jstring(&env, res)
}

#[no_mangle]
pub extern "system" fn Java_com_muziz_tv_core_MuzizNative_getCharts(
    mut env: JNIEnv,
    _class: JClass,
    country: JString,
) -> jstring {
    let country = read_opt_str(&mut env, country);
    let res = runtime()
        .block_on(client().charts(country.as_deref()))
        .map_err(|e| format!("{e:#}"));
    to_jstring(&env, res)
}

#[no_mangle]
pub extern "system" fn Java_com_muziz_tv_core_MuzizNative_search(
    mut env: JNIEnv,
    _class: JClass,
    query: JString,
) -> jstring {
    let q = read_opt_str(&mut env, query).unwrap_or_default();
    let res = runtime()
        .block_on(client().search(&q))
        .map_err(|e| format!("{e:#}"));
    to_jstring(&env, res)
}

#[no_mangle]
pub extern "system" fn Java_com_muziz_tv_core_MuzizNative_getCollection(
    mut env: JNIEnv,
    _class: JClass,
    id: JString,
    is_album: jboolean,
) -> jstring {
    let id = read_opt_str(&mut env, id).unwrap_or_default();
    let res = runtime()
        .block_on(client().collection(&id, is_album != 0))
        .map_err(|e| format!("{e:#}"));
    to_jstring(&env, res)
}

#[no_mangle]
pub extern "system" fn Java_com_muziz_tv_core_MuzizNative_getLikedSongs(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    let res = runtime()
        .block_on(client().liked_songs())
        .map_err(|e| format!("{e:#}"));
    to_jstring(&env, res)
}

#[no_mangle]
pub extern "system" fn Java_com_muziz_tv_core_MuzizNative_getLibraryPlaylists(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    let res = runtime()
        .block_on(client().library_playlists())
        .map_err(|e| format!("{e:#}"));
    to_jstring(&env, res)
}

#[no_mangle]
pub extern "system" fn Java_com_muziz_tv_core_MuzizNative_setLike(
    mut env: JNIEnv,
    _class: JClass,
    video_id: JString,
    liked: jboolean,
) -> jstring {
    let vid = read_opt_str(&mut env, video_id).unwrap_or_default();
    let res = runtime()
        .block_on(client().set_like(&vid, liked != 0))
        .map(|_| true)
        .map_err(|e| format!("{e:#}"));
    to_jstring(&env, res)
}

#[no_mangle]
pub extern "system" fn Java_com_muziz_tv_core_MuzizNative_getArtist(
    mut env: JNIEnv,
    _class: JClass,
    channel_id: JString,
) -> jstring {
    let cid = read_opt_str(&mut env, channel_id).unwrap_or_default();
    let res = runtime()
        .block_on(client().artist(&cid))
        .map_err(|e| format!("{e:#}"));
    to_jstring(&env, res)
}

#[no_mangle]
pub extern "system" fn Java_com_muziz_tv_core_MuzizNative_getMood(
    mut env: JNIEnv,
    _class: JClass,
    params: JString,
) -> jstring {
    let p = read_opt_str(&mut env, params).unwrap_or_default();
    let res = runtime()
        .block_on(client().mood(&p))
        .map_err(|e| format!("{e:#}"));
    to_jstring(&env, res)
}

#[no_mangle]
pub extern "system" fn Java_com_muziz_tv_core_MuzizNative_getRadio(
    mut env: JNIEnv,
    _class: JClass,
    video_id: JString,
) -> jstring {
    let vid = read_opt_str(&mut env, video_id).unwrap_or_default();
    let res = runtime()
        .block_on(client().radio(&vid))
        .map_err(|e| format!("{e:#}"));
    to_jstring(&env, res)
}

#[no_mangle]
pub extern "system" fn Java_com_muziz_tv_core_MuzizNative_resolveStream(
    mut env: JNIEnv,
    _class: JClass,
    video_id: JString,
) -> jstring {
    let vid = read_opt_str(&mut env, video_id).unwrap_or_default();
    let res = runtime()
        .block_on(client().resolve_stream(&vid))
        .map_err(|e| format!("{e:#}"));
    to_jstring(&env, res)
}

#[no_mangle]
pub extern "system" fn Java_com_muziz_tv_core_MuzizNative_getLyrics(
    mut env: JNIEnv,
    _class: JClass,
    title: JString,
    artist: JString,
    duration_secs: jint,
) -> jstring {
    let t = read_opt_str(&mut env, title).unwrap_or_default();
    let a = read_opt_str(&mut env, artist).unwrap_or_default();
    let dur = (duration_secs > 0).then_some(duration_secs as u32);
    let res = runtime().block_on(client().lyrics(&t, &a, dur));
    to_jstring(&env, Ok(res))
}
