//! C ABI surface. Keep it small: Swift/Kotlin own the UI, Rust owns the bytes.

use serde_json::json;
use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use uracle_core::{DownloadOptions, Stage};

/// Cancel flag of the in-flight download, reachable from `uracle_request_cancel`.
static ACTIVE: OnceLock<Mutex<Option<Arc<AtomicBool>>>> = OnceLock::new();

fn active_slot() -> &'static Mutex<Option<Arc<AtomicBool>>> {
    ACTIVE.get_or_init(|| Mutex::new(None))
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct UracleProgressC {
    pub downloaded: u64,
    /// 0 means unknown (typical for HLS)
    pub total: u64,
    pub speed_bps: u64,
    /// 0=probing 1=downloading 2=merging 3=done
    pub stage: u8,
}

/// Callback is invoked from Rust worker threads. Never touch UI directly.
pub type UracleProgressCallback =
    Option<extern "C" fn(UracleProgressC, *mut c_void)>;

fn to_cstring(s: String) -> *mut c_char {
    CString::new(s).unwrap_or_else(|_| CString::new("{\"ok\":false,\"error\":\"nul\"}").unwrap()).into_raw()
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
        Ok(v) => std::path::PathBuf::from(v),
        Err(_) => return to_cstring(json!({"ok":false,"error":"invalid utf8"}).to_string()),
    };

    let cancel = Arc::new(AtomicBool::new(false));
    *active_slot().lock().unwrap_or_else(|e| e.into_inner()) = Some(cancel.clone());
    let opts = DownloadOptions {
        threads: (threads as usize).clamp(1, 32),
        overwrite: overwrite != 0,
        ..DownloadOptions::default()
    };

    // The callback pointer is Send-safe as a plain function pointer; userdata is
    // passed through opaquely and is owned by the caller (Swift retains it).
    let cb_ptr = callback.map(|f| f as usize).unwrap_or(0);
    let ud = userdata as usize;
    let on_progress = move |p: uracle_core::Progress| {
        if cb_ptr == 0 {
            return;
        }
        let f: extern "C" fn(UracleProgressC, *mut c_void) =
            unsafe { std::mem::transmute::<usize, extern "C" fn(UracleProgressC, *mut c_void)>(cb_ptr) };
        f(
            UracleProgressC {
                downloaded: p.downloaded,
                total: p.total.unwrap_or(0),
                speed_bps: p.speed_bps,
                stage: match p.stage {
                    Stage::Probing => 0,
                    Stage::Downloading => 1,
                    Stage::Merging => 2,
                    Stage::Done => 3,
                },
            },
            ud as *mut c_void,
        );
    };

    // release profile sets panic="abort", so catch_unwind is intentionally absent.
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            *active_slot().lock().unwrap_or_else(|e| e.into_inner()) = None;
            return to_cstring(json!({"ok":false,"error":e.to_string()}).to_string());
        }
    };
    let outcome = rt.block_on(async {
        match uracle_core::download(&url, &dest, &opts, cancel, on_progress).await {
            Ok(()) => json!({"ok":true,"path":dest.to_string_lossy()}).to_string(),
            Err(e) => json!({"ok":false,"error":e.to_string(),"code":e.code()}).to_string(),
        }
    });
    *active_slot().lock().unwrap_or_else(|e| e.into_inner()) = None;
    to_cstring(outcome)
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
