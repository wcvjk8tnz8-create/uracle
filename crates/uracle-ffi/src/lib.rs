//! C ABI + JNI surface. Swift/Kotlin own the UI, Rust owns the bytes.

use serde_json::json;
use std::ffi::{c_char, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use uracle_core::{DownloadOptions, Progress, Stage};

/// Cancel flag of the in-flight download, shared by the C ABI and JNI.
static ACTIVE: OnceLock<Mutex<Option<Arc<AtomicBool>>>> = OnceLock::new();

fn active_slot() -> &'static Mutex<Option<Arc<AtomicBool>>> {
    ACTIVE.get_or_init(|| Mutex::new(None))
}

fn clear_active() {
    *active_slot().lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Shared synchronous entry point. Returns a JSON result string.
/// Both `uracle_download` (Swift) and the JNI export (Kotlin) funnel through here.
fn run_download<F>(
    url: &str,
    dest: &Path,
    threads: usize,
    overwrite: bool,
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
        ..DownloadOptions::default()
    };

    // release profile sets panic="abort", so catch_unwind is intentionally absent.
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

    let outcome = rt.block_on(async {
        match uracle_core::download(url, dest, &opts, cancel, on_progress).await {
            Ok(()) => json!({"ok":true,"path":dest.to_string_lossy()}).to_string(),
            Err(e) => json!({"ok":false,"error":e.to_string(),"code":e.code()}).to_string(),
        }
    });
    clear_active();
    outcome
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
    /// 0 means unknown (typical for HLS)
    pub total: u64,
    pub speed_bps: u64,
    pub stage: u8,
}

/// Invoked from Rust worker threads. Never touch UI directly.
pub type UracleProgressCallback = Option<extern "C" fn(UracleProgressC, *mut c_void)>;

fn to_cstring(s: String) -> *mut c_char {
    CString::new(s)
        .unwrap_or_else(|_| CString::new("{\"ok\":false,\"error\":\"nul\"}").unwrap())
        .into_raw()
}

/// Synchronous download. Returns a JSON string owned by the caller;
/// release it with `uracle_free_string`.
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

    to_cstring(run_download(
        &url,
        &dest,
        threads as usize,
        overwrite != 0,
        on_progress,
    ))
}

/// Ask the in-flight download to stop. Cooperative: checked per chunk.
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

/// # Safety
/// `s` must come from `uracle_download` and must not be freed twice.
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

    /// Kotlin: `UracleNative.download(url, dest, threads, overwrite, listener)`
    /// The listener is a `fun interface` with `onProgress(long,long,long,int)`.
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
            on_progress,
        );
        match env.new_string(out) {
            Ok(s) => s.into_raw(),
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
