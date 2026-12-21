//! Launchers for artifacts installed as apps, on Windows: `.lnk` shortcuts made by the shell's own
//! ShellLink object, with the app's AppUserModelID in their property store so the taskbar shows
//! the app's window under the shortcut's icon and name (and pins that), and the AppUserModelID of
//! the app's own process.
//!
//! COM through its raw vtables: windows-sys has the functions and the class id but not the
//! interfaces. Unused slots are `usize`, which keeps each table's layout (every slot is a pointer).

use super::win::wide;
use std::ffi::{OsString, c_void};
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use windows_sys::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Programs, SHGetKnownFolderPath, SetCurrentProcessExplicitAppUserModelID, ShellLink};
use windows_sys::core::{GUID, HRESULT};

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *const c_void, coinit: u32) -> HRESULT;
    fn CoUninitialize();
    fn CoCreateInstance(clsid: *const GUID, outer: *mut c_void, context: u32, iid: *const GUID, out: *mut *mut c_void) -> HRESULT;
    fn CoTaskMemFree(p: *const c_void);
}

const COINIT_APARTMENTTHREADED: u32 = 0x2;
const COINIT_DISABLE_OLE1DDE: u32 = 0x4;
const CLSCTX_INPROC_SERVER: u32 = 0x1;
/// A PROPVARIANT's type: a NUL-terminated UTF-16 string.
const VT_LPWSTR: u16 = 31;

const IID_ISHELLLINKW: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
const IID_IPERSISTFILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);
const IID_IPROPERTYSTORE: GUID = GUID::from_u128(0x886d8eeb_8cf2_4446_8d02_cdba1dbdcf99);

#[repr(C)]
struct PropertyKey {
    fmtid: GUID,
    pid: u32,
}

/// `System.AppUserModel.ID`.
const PKEY_APPUSERMODEL_ID: PropertyKey = PropertyKey { fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3), pid: 5 };

/// A PROPVARIANT holding a string: the type, three reserved words, then a union two pointers wide
/// (as Windows' is: 16 bytes on 32-bit Windows, 24 on 64-bit).
#[repr(C)]
struct PropVariant {
    vt: u16,
    reserved: [u16; 3],
    value: *const u16,
    rest: *const c_void,
}

#[repr(C)]
struct UnknownVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

/// IShellLinkW, in ShObjIdl_core.h's order.
#[repr(C)]
struct ShellLinkVtbl {
    base: UnknownVtbl,
    get_path: usize,
    get_id_list: usize,
    set_id_list: usize,
    get_description: usize,
    set_description: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
    get_working_directory: usize,
    set_working_directory: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
    get_arguments: usize,
    set_arguments: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
    get_hotkey: usize,
    set_hotkey: usize,
    get_show_cmd: usize,
    set_show_cmd: usize,
    get_icon_location: usize,
    set_icon_location: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> HRESULT,
    set_relative_path: usize,
    resolve: usize,
    set_path: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
}

/// IPersistFile (after IPersist's GetClassID).
#[repr(C)]
struct PersistFileVtbl {
    base: UnknownVtbl,
    get_class_id: usize,
    is_dirty: usize,
    load: usize,
    save: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> HRESULT,
    save_completed: usize,
    get_cur_file: usize,
}

/// IPropertyStore.
#[repr(C)]
struct PropertyStoreVtbl {
    base: UnknownVtbl,
    get_count: usize,
    get_at: usize,
    get_value: usize,
    set_value: unsafe extern "system" fn(*mut c_void, *const PropertyKey, *const PropVariant) -> HRESULT,
    commit: unsafe extern "system" fn(*mut c_void) -> HRESULT,
}

/// A COM interface, released when dropped.
struct Com(*mut c_void);

impl Com {
    /// The interface's function table, read as `V`.
    ///
    /// # Safety
    /// The interface's table has `V`'s layout (the interface `V` describes, or one derived from it).
    unsafe fn table<V>(&self) -> &V {
        // SAFETY: a COM interface pointer points to a pointer to its table (the caller's promise
        // covers the table's layout)
        unsafe { &**(self.0 as *const *const V) }
    }

    /// Another interface of the same object.
    fn query(&self, iid: &GUID, what: &str) -> std::io::Result<Com> {
        let mut out = std::ptr::null_mut();
        // SAFETY: every interface starts with IUnknown's three functions
        let hr = unsafe { (self.table::<UnknownVtbl>().query_interface)(self.0, iid, &mut out) };
        check(hr, what)?;
        Ok(Com(out))
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: an interface this value holds a reference to
        unsafe { (self.table::<UnknownVtbl>().release)(self.0) };
    }
}

fn check(hr: HRESULT, what: &str) -> std::io::Result<()> {
    if hr < 0 { Err(std::io::Error::other(format!("{what} failed (0x{:08x})", hr as u32))) } else { Ok(()) }
}

/// Makes the shortcut `lnk` to `target` with `args`, starting in `dir`, with the icon in the
/// `.ico` file `icon`, `description` as its comment, and `app_id` as its AppUserModelID. An
/// existing file of that name is replaced. COM runs on a thread of its own, in an apartment of
/// its own, whatever the calling thread has set up.
pub fn shortcut(lnk: &Path, target: &Path, args: &str, dir: &Path, icon: &Path, description: &str, app_id: &str) -> std::io::Result<()> {
    let (lnk, target, args, dir, icon, description, app_id) =
        (wide(lnk), wide(target), wide(args), wide(dir), wide(icon), wide(description), wide(app_id));
    std::thread::spawn(move || {
        // SAFETY: no reserved pointer; balanced by CoUninitialize below when it succeeds
        let init = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        check(init, "Starting COM")?;
        let made = (|| -> std::io::Result<()> {
            let mut p = std::ptr::null_mut();
            // SAFETY: the ShellLink class, asked for its IShellLinkW
            check(unsafe { CoCreateInstance(&ShellLink, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, &IID_ISHELLLINKW, &mut p) }, "Making a shortcut")?;
            let link = Com(p);
            // SAFETY: `link` is an IShellLinkW; every string is NUL-terminated and outlives the call
            unsafe {
                let t = link.table::<ShellLinkVtbl>();
                check((t.set_path)(link.0, target.as_ptr()), "Setting the shortcut's program")?;
                check((t.set_arguments)(link.0, args.as_ptr()), "Setting the shortcut's arguments")?;
                check((t.set_working_directory)(link.0, dir.as_ptr()), "Setting the shortcut's folder")?;
                check((t.set_icon_location)(link.0, icon.as_ptr(), 0), "Setting the shortcut's icon")?;
                check((t.set_description)(link.0, description.as_ptr()), "Setting the shortcut's comment")?;
            }
            let store = link.query(&IID_IPROPERTYSTORE, "Opening the shortcut's properties")?;
            let value = PropVariant { vt: VT_LPWSTR, reserved: [0; 3], value: app_id.as_ptr(), rest: std::ptr::null() };
            // SAFETY: `store` is an IPropertyStore; SetValue copies the string
            unsafe {
                let t = store.table::<PropertyStoreVtbl>();
                check((t.set_value)(store.0, &PKEY_APPUSERMODEL_ID, &value), "Setting the shortcut's app id")?;
                check((t.commit)(store.0), "Keeping the shortcut's app id")?;
            }
            let file = link.query(&IID_IPERSISTFILE, "Opening the shortcut's file")?;
            // SAFETY: `file` is an IPersistFile; the path is NUL-terminated
            check(unsafe { (file.table::<PersistFileVtbl>().save)(file.0, lnk.as_ptr(), 1) }, "Saving the shortcut")
        })();
        // SAFETY: balances the CoInitializeEx above, after every interface was released
        unsafe { CoUninitialize() };
        made
    })
    .join()
    .unwrap_or_else(|_| Err(std::io::Error::other("making the shortcut panicked")))
}

/// A known folder of the user's, by its id.
fn known(id: &GUID) -> Option<PathBuf> {
    let mut p: *mut u16 = std::ptr::null_mut();
    // SAFETY: the current user's folder (no token); Windows allocates the string, freed below
    let hr = unsafe { SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut p) };
    let path = (hr >= 0 && !p.is_null()).then(|| {
        let mut n = 0;
        // SAFETY: a NUL-terminated string Windows wrote
        while unsafe { *p.add(n) } != 0 {
            n += 1;
        }
        // SAFETY: `n` UTF-16 units before the NUL
        PathBuf::from(OsString::from_wide(unsafe { std::slice::from_raw_parts(p, n) }))
    });
    // SAFETY: freeing what SHGetKnownFolderPath allocated (it may allocate on failure too)
    unsafe { CoTaskMemFree(p as *const c_void) };
    path
}

/// The Start menu's Programs folder and the desktop's folder.
pub fn known_folders() -> (Option<PathBuf>, Option<PathBuf>) {
    (known(&FOLDERID_Programs), known(&FOLDERID_Desktop))
}

/// Gives this process the AppUserModelID of an app's shortcuts, so the taskbar groups its window
/// with them and shows their icon and name. Before the first window.
pub fn set_app_id(id: &str) -> std::io::Result<()> {
    let w = wide(id);
    // SAFETY: a NUL-terminated string
    check(unsafe { SetCurrentProcessExplicitAppUserModelID(w.as_ptr()) }, "Setting the app's id")
}
