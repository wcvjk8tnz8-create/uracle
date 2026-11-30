//! C ABI + JNI surface. Swift/Kotlin own the UI, Rust owns the bytes.

use serde_json::json;
use std::ffi::{c_char, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use uracle_core::{DownloadOptions, Progress, Stage};

static ACTIVE: OnceLock<Mutex<Option<Arc<AtomicBool>>>> = OnceLock::new();
/// Latest progress, readable from any thread. Dart/Flutter polls this instead
/// of taking a callback: dart:ffi callbacks cannot be invoked from Rust worker
/// threads, so a plain pollable snapshot is the safe cross-thread contract.
static PROGRESS: OnceLock<Mutex<UracleProgressC>> = OnceLock::new();

fn active_slot() -> &'static Mutex<Option<Arc<AtomicBool>>> {
    ACTIVE.get_or_init(|| Mutex::new(None))
}

fn progress_slot() -> &'static Mutex<UracleProgressC> {
    PROGRESS.get_or_init(|| {
        Mutex::new(UracleProgressC {
            downloaded: 0,
            total: 0,
            speed_bps: 0,
            stage: 0,
        })
    })
}

fn clear_active() {
    *active_slot().lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn outcome_json(outcome: &uracle_core::DownloadOutcome) -> String {
    json!({
        "ok": true,
        "path": outcome.path.to_string_lossy(),
        "format": outcome.format.label(),
        "ext": outcome.format.extension(),
        "mime": outcome.mime(),
        "apple_playable": outcome.format.apple_playable(),
        "warning": outcome.warning.clone(),
    })
    .to_string()
}

fn run_download<F>(
    url: &str,
    dest: &Path,
    threads: usize,
    overwrite: bool,
    headers: Vec<(String, String)>,
    on_progress: F,
) -> String
where
    F: Fn(Progress) + Send + Sync + 'static,
{
    let cancel = Arc::new(AtomicBool::new(false));
    *active_slot().lock().unwrap_or_else(|e| e.into_inner()) = Some(cancel.clone());

    let opts = DownloadOptions {
        threads: threads.clamp(1, 32),
        overwrite,
        headers,
        ..DownloadOptions::default()
    };

    let rt = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            clear_active();
            return json!({"ok":false,"error":e.to_string()}).to_string();
        }
    };

    let on_progress = move |p: Progress| {
        *progress_slot().lock().unwrap_or_else(|e| e.into_inner()) = UracleProgressC {
            downloaded: p.downloaded,
            total: p.total.unwrap_or(0),
            speed_bps: p.speed_bps,
            stage: stage_code(p.stage),
        };
        on_progress(p);
    };
    *progress_slot().lock().unwrap_or_else(|e| e.into_inner()) = UracleProgressC {
        downloaded: 0, total: 0, speed_bps: 0, stage: 0,
    };

    let outcome = rt.block_on(async {
        match uracle_core::download(url, dest, &opts, cancel, on_progress).await {
            Ok(o) => outcome_json(&o),
            Err(e) => json!({"ok":false,"error":e.to_string(),"code":e.code()}).to_string(),
        }
    });
    clear_active();
    outcome
}

/// Parse an options JSON blob into extra request headers.
/// Accepted shapes:
///   {"headers":{"Cookie":"...","X-Uracle-Po-Token":"..."}}
///   {"cookie":"...","po_token":"..."}
///   [["Cookie","..."]]
fn parse_options_json(raw: Option<&str>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let Some(s) = raw else { return out };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(s) else { return out };
    if let Some(obj) = v.get("headers").and_then(|x| x.as_object()) {
        for (k, val) in obj {
            if let Some(s) = val.as_str() { out.push((k.clone(), s.to_string())); }
        }
    }
    if let Some(a) = v.as_array() {
        for pair in a {
            if let Some(p) = pair.as_array() {
                if p.len() == 2 {
                    if let (Some(k), Some(val)) = (p[0].as_str(), p[1].as_str()) {
                        out.push((k.to_string(), val.to_string()));
                    }
                }
            }
        }
    }
    if let Some(c) = v.get("cookie").and_then(|x| x.as_str()) {
        if !out.iter().any(|(k, _)| k.eq_ignore_ascii_case("cookie")) {
            out.push(("Cookie".to_string(), c.to_string()));
        }
    }
    if let Some(p) = v.get("po_token").and_then(|x| x.as_str()) {
        out.push(("x-uracle-po-token".to_string(), p.to_string()));
    }
    out
}

fn options_from_ptr(p: *const c_char) -> Vec<(String, String)> {
    if p.is_null() { return Vec::new(); }
    let s = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
    parse_options_json(Some(&s))
}

fn stage_code(s: Stage) -> u8 {
    match s {
        Stage::Probing => 0,
        Stage::Downloading => 1,
        Stage::Merging => 2,
        Stage::Done => 3,
    }
}

// ------------------------------------------------------------------ C ABI
#[repr(C)]
#[derive(Clone, Copy)]
pub struct UracleProgressC {
    pub downloaded: u64,
    pub total: u64,
    pub speed_bps: u64,
    pub stage: u8,
}

pub type UracleProgressCallback = Option<extern "C" fn(UracleProgressC, *mut c_void)>;

fn to_cstring(s: String) -> *mut c_char {
    CString::new(s)
        .unwrap_or_else(|_| CString::new("{\"ok\":false,\"error\":\"nul\"}").unwrap())
        .into_raw()
}

/// Synchronous download. Returns JSON with the real path + detected format.
///
/// # Safety
/// `url` and `dest` must be valid NUL-terminated UTF-8 pointers.
#[no_mangle]
pub unsafe extern "C" fn uracle_download(
    url: *const c_char,
    dest: *const c_char,
    threads: u32,
    overwrite: u8,
    callback: UracleProgressCallback,
    userdata: *mut c_void,
) -> *mut c_char {
    uracle_download_ex(url, dest, threads, overwrite, std::ptr::null(), callback, userdata)
}

/// Same as `uracle_download`, with extra request headers / Cookie / po token.
///
/// # Safety
/// All pointers must be valid NUL-terminated UTF-8 (or null for options_json).
#[no_mangle]
pub unsafe extern "C" fn uracle_download_ex(
    url: *const c_char,
    dest: *const c_char,
    threads: u32,
    overwrite: u8,
    options_json: *const c_char,
    callback: UracleProgressCallback,
    userdata: *mut c_void,
) -> *mut c_char {
    if url.is_null() || dest.is_null() {
        return to_cstring(json!({"ok":false,"error":"null pointer"}).to_string());
    }
    let url = match CStr::from_ptr(url).to_str() {
        Ok(v) => v.to_owned(),
        Err(_) => return to_cstring(json!({"ok":false,"error":"invalid utf8"}).to_string()),
    };
    let dest = match CStr::from_ptr(dest).to_str() {
        Ok(v) => PathBuf::from(v),
        Err(_) => return to_cstring(json!({"ok":false,"error":"invalid utf8"}).to_string()),
    };

    let cb_ptr = callback.map(|f| f as usize).unwrap_or(0);
    let ud = userdata as usize;
    let on_progress = move |p: Progress| {
        if cb_ptr == 0 {
            return;
        }
        let f: extern "C" fn(UracleProgressC, *mut c_void) = unsafe {
            std::mem::transmute::<usize, extern "C" fn(UracleProgressC, *mut c_void)>(cb_ptr)
        };
        f(
            UracleProgressC {
                downloaded: p.downloaded,
                total: p.total.unwrap_or(0),
                speed_bps: p.speed_bps,
                stage: stage_code(p.stage),
            },
            ud as *mut c_void,
        );
    };

    let headers = options_from_ptr(options_json);
    to_cstring(run_download(&url, &dest, threads as usize, overwrite != 0, headers, on_progress))
}

/// Inspect a link without downloading. Returns:
/// `{"ok":true,"suggested_name":"video.mp4","hls":false,"format":"MP4"}`
///
/// # Safety
/// `url` must be a valid NUL-terminated UTF-8 pointer.
#[no_mangle]
pub unsafe extern "C" fn uracle_inspect(url: *const c_char) -> *mut c_char {
    uracle_inspect_ex(url, std::ptr::null())
}

/// Inspect with Cookie / headers so YouTube resolution can use the session.
///
/// # Safety
/// `url` must be valid NUL-terminated UTF-8; `options_json` may be null.
#[no_mangle]
pub unsafe extern "C" fn uracle_inspect_ex(
    url: *const c_char,
    options_json: *const c_char,
) -> *mut c_char {
    if url.is_null() {
        return to_cstring(json!({"ok":false,"error":"null pointer"}).to_string());
    }
    let url = match CStr::from_ptr(url).to_str() {
        Ok(v) => v.to_owned(),
        Err(_) => return to_cstring(json!({"ok":false,"error":"invalid utf8"}).to_string()),
    };
    let headers = options_from_ptr(options_json);
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => return to_cstring(json!({"ok":false,"error":e.to_string()}).to_string()),
    };
    let out = rt.block_on(async {
        let opts = DownloadOptions { headers, ..DownloadOptions::default() };
        match uracle_core::inspect(&url, &opts).await {
            Ok(i) => json!({
                "ok": true,
                "suggested_name": i.suggested_name,
                "hls": i.is_hls,
                "format": i.format.label(),
                "ext": i.format.extension(),
                "note": i.note,
            })
            .to_string(),
            Err(e) => json!({"ok":false,"error":e.to_string()}).to_string(),
        }
    });
    to_cstring(out)
}

#[no_mangle]
pub extern "C" fn uracle_request_cancel() {
    if let Some(c) = active_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
    {
        c.store(true, Ordering::Relaxed);
    }
}

/// Snapshot of the current download, safe to call from any thread at any time.
/// Returns 1 on success, 0 if `out` is null. Used by Flutter's polling timer.
///
/// # Safety
/// `out` must point to a valid `UracleProgressC`.
#[no_mangle]
pub unsafe extern "C" fn uracle_progress(out: *mut UracleProgressC) -> u8 {
    if out.is_null() {
        return 0;
    }
    let p = *progress_slot().lock().unwrap_or_else(|e| e.into_inner());
    *out = p;
    1
}

/// # Safety
/// `s` must come from `uracle_download` / `uracle_inspect`, freed only once.
#[no_mangle]
pub unsafe extern "C" fn uracle_free_string(s: *mut c_char) {
    if !s.is_null() {
        drop(CString::from_raw(s));
    }
}

#[no_mangle]
pub extern "C" fn uracle_version() -> *const c_char {
    static V: &str = concat!("uracle ", env!("CARGO_PKG_VERSION"), "\0");
    V.as_ptr() as *const c_char
}

// ------------------------------------------------------------------- JNI
#[cfg(target_os = "android")]
mod android {
    use super::*;
    use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};
    use jni::sys::{jboolean, jint, jstring};
    use jni::{JNIEnv, JavaVM};

    static JVM: OnceLock<JavaVM> = OnceLock::new();

    #[no_mangle]
    pub extern "system" fn Java_dev_uracle_UracleNative_download<'local>(
        mut env: JNIEnv<'local>,
        _class: JClass<'local>,
        url: JString<'local>,
        dest: JString<'local>,
        threads: jint,
        overwrite: jboolean,
        listener: JObject<'local>,
    ) -> jstring {
        let vm = match env.get_java_vm() {
            Ok(v) => v,
            Err(_) => return std::ptr::null_mut(),
        };
        JVM.get_or_init(|| vm);

        let url: String = match env.get_string(&url) {
            Ok(s) => s.into(),
            Err(_) => return std::ptr::null_mut(),
        };
        let dest: String = match env.get_string(&dest) {
            Ok(s) => s.into(),
            Err(_) => return std::ptr::null_mut(),
        };

        let listener: Arc<Mutex<GlobalRef>> = match env.new_global_ref(&listener) {
            Ok(g) => Arc::new(Mutex::new(g)),
            Err(_) => return std::ptr::null_mut(),
        };

        let on_progress = move |p: Progress| {
            let Some(vm) = JVM.get() else { return };
            let Ok(mut e) = vm.attach_current_thread() else { return };
            let Ok(g) = listener.lock() else { return };
            let _ = e.call_method(
                g.as_obj(),
                "onProgress",
                "(JJJI)V",
                &[
                    JValue::from(p.downloaded as i64),
                    JValue::from(p.total.unwrap_or(0) as i64),
                    JValue::from(p.speed_bps as i64),
                    JValue::from(stage_code(p.stage) as i32),
                ],
            );
        };

        let out = run_download(
            &url,
            Path::new(&dest),
            threads.max(1) as usize,
            overwrite != 0,
            Vec::new(),
            on_progress,
        );
        match env.new_string(out) {
            Ok(s) => s.into_raw(),
            Err(_) => std::ptr::null_mut(),
        }
    }

    #[no_mangle]
    pub extern "system" fn Java_dev_uracle_UracleNative_inspect<'local>(
        mut env: JNIEnv<'local>,
        _class: JClass<'local>,
        url: JString<'local>,
    ) -> jstring {
        let url: String = match env.get_string(&url) {
            Ok(s) => s.into(),
            Err(_) => return std::ptr::null_mut(),
        };
        let c = match std::ffi::CString::new(url) {
            Ok(c) => c,
            Err(_) => return std::ptr::null_mut(),
        };
        let raw = unsafe { super::uracle_inspect(c.as_ptr()) };
        let s = if raw.is_null() {
            "{\"ok\":false}".to_string()
        } else {
            let v = unsafe { CStr::from_ptr(raw) }.to_string_lossy().into_owned();
            unsafe { super::uracle_free_string(raw) };
            v
        };
        match env.new_string(s) {
            Ok(v) => v.into_raw(),
            Err(_) => std::ptr::null_mut(),
        }
    }

    #[no_mangle]
    pub extern "system" fn Java_dev_uracle_UracleNative_cancel(
        _env: JNIEnv<'_>,
        _class: JClass<'_>,
    ) {
        super::uracle_request_cancel();
    }

    #[no_mangle]
    pub extern "system" fn Java_dev_uracle_UracleNative_version<'local>(
        env: JNIEnv<'local>,
        _class: JClass<'local>,
    ) -> jstring {
        match env.new_string(concat!("uracle ", env!("CARGO_PKG_VERSION"))) {
            Ok(s) => s.into_raw(),
            Err(_) => std::ptr::null_mut(),
        }
    }
}
