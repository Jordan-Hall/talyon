//! Small TDLib JSON ABI adapter. Loading does not create a client or log in.
use std::ffi::{CStr, CString, c_char, c_void};
use std::path::Path;
type Create = unsafe extern "C" fn() -> i32;
type Send = unsafe extern "C" fn(i32, *const c_char);
type Receive = unsafe extern "C" fn(f64) -> *const c_char;
type Execute = unsafe extern "C" fn(*const c_char) -> *const c_char;
pub struct Library {
    create: Create,
    send: Send,
    receive: Receive,
    execute: Execute,
}
// The library remains loaded for process lifetime: TDLib owns worker threads.
impl Library {
    pub fn load(path: &Path) -> Result<Self, String> {
        let handle = platform::open(path)?;
        unsafe {
            let create = platform::symbol(handle, c"td_create_client_id")?;
            let send = platform::symbol(handle, c"td_send")?;
            let receive = platform::symbol(handle, c"td_receive")?;
            let execute = platform::symbol(handle, c"td_execute")?;
            Ok(Self {
                create: std::mem::transmute::<*mut c_void, Create>(create),
                send: std::mem::transmute::<*mut c_void, Send>(send),
                receive: std::mem::transmute::<*mut c_void, Receive>(receive),
                execute: std::mem::transmute::<*mut c_void, Execute>(execute),
            })
        }
    }
    pub fn create(&self) -> i32 {
        unsafe { (self.create)() }
    }
    pub fn send(&self, id: i32, request: &serde_json::Value) -> Result<(), String> {
        let raw = CString::new(request.to_string()).map_err(|_| "invalid TDLib request")?;
        unsafe { (self.send)(id, raw.as_ptr()) };
        Ok(())
    }
    pub fn quiet(&self) {
        // Disable TDLib's own log sink before supplying secrets or reading chats.
        unsafe {
            (self.execute)(
                c"{\"@type\":\"setLogStream\",\"log_stream\":{\"@type\":\"logStreamEmpty\"}}"
                    .as_ptr(),
            );
        }
    }
    pub fn receive(&self) -> Result<Option<serde_json::Value>, String> {
        let ptr = unsafe { (self.receive)(0.1) };
        if ptr.is_null() {
            return Ok(None);
        }
        // Copy/parse before the next TDLib call invalidates the returned pointer.
        let bytes = unsafe { CStr::from_ptr(ptr) }.to_bytes();
        serde_json::from_slice(bytes)
            .map(Some)
            .map_err(|_| "invalid TDLib response".into())
    }
}
#[cfg(windows)]
mod platform {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryExW(path: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    pub fn open(path: &Path) -> Result<*mut c_void, String> {
        if !path.is_absolute() {
            return Err("CORE_TDLIB_PATH must be an absolute trusted library path".into());
        }
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        if wide[..wide.len() - 1].contains(&0) {
            return Err("invalid library path".into());
        }
        // DLL directory + default safe directories; never current-directory search.
        let h = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), 0x100 | 0x1000) };
        if h.is_null() {
            Err(
                "TDLib could not be loaded; install the matching native library and dependencies"
                    .into(),
            )
        } else {
            Ok(h)
        }
    }
    pub unsafe fn symbol(h: *mut c_void, name: &CStr) -> Result<*mut c_void, String> {
        let p = unsafe { GetProcAddress(h, name.as_ptr()) };
        if p.is_null() {
            Err("unsupported TDLib JSON ABI".into())
        } else {
            Ok(p)
        }
    }
}
#[cfg(unix)]
mod platform {
    use super::*;
    use std::os::unix::ffi::OsStrExt;
    #[link(name = "dl")]
    unsafe extern "C" {
        fn dlopen(path: *const c_char, flags: i32) -> *mut c_void;
        fn dlsym(h: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    pub fn open(path: &Path) -> Result<*mut c_void, String> {
        if !path.is_absolute()
            && !(cfg!(target_os = "android") && path == Path::new("libtdjson.so"))
        {
            return Err("TDLib path must be absolute".into());
        }
        let path = CString::new(path.as_os_str().as_bytes()).map_err(|_| "invalid library path")?;
        let h = unsafe { dlopen(path.as_ptr(), 2) };
        if h.is_null() {
            Err("TDLib native library unavailable".into())
        } else {
            Ok(h)
        }
    }
    pub unsafe fn symbol(h: *mut c_void, name: &CStr) -> Result<*mut c_void, String> {
        let p = unsafe { dlsym(h, name.as_ptr()) };
        if p.is_null() {
            Err("unsupported TDLib JSON ABI".into())
        } else {
            Ok(p)
        }
    }
}
