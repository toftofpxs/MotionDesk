//! Binding minimal et chargé dynamiquement de l'API cliente libmpv (client.h, API 2.x).
//!
//! La DLL est chargée à l'exécution : si elle est absente ou incompatible, MotionDesk
//! démarre quand même et signale l'erreur au lieu de planter au lancement.

use std::ffi::{c_char, c_double, c_int, c_void, CStr};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use libloading::Library;

#[repr(C)]
pub struct MpvHandle {
    _private: [u8; 0],
}

pub const MPV_FORMAT_STRING: c_int = 1;
pub const MPV_FORMAT_FLAG: c_int = 3;
pub const MPV_FORMAT_INT64: c_int = 4;
pub const MPV_FORMAT_DOUBLE: c_int = 5;

pub const MPV_EVENT_NONE: c_int = 0;
pub const MPV_EVENT_SHUTDOWN: c_int = 1;
pub const MPV_EVENT_END_FILE: c_int = 7;
pub const MPV_EVENT_FILE_LOADED: c_int = 8;
pub const MPV_EVENT_PROPERTY_CHANGE: c_int = 22;

pub const MPV_END_FILE_REASON_ERROR: c_int = 4;

#[repr(C)]
pub struct MpvEvent {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct MpvEventEndFile {
    pub reason: c_int,
    pub error: c_int,
    pub playlist_entry_id: i64,
    pub playlist_insert_id: i64,
    pub playlist_insert_num_entries: c_int,
}

#[repr(C)]
pub struct MpvEventProperty {
    pub name: *const c_char,
    pub format: c_int,
    pub data: *mut c_void,
}

type FnClientApiVersion = unsafe extern "C" fn() -> u64;
type FnCreate = unsafe extern "C" fn() -> *mut MpvHandle;
type FnInitialize = unsafe extern "C" fn(*mut MpvHandle) -> c_int;
type FnTerminateDestroy = unsafe extern "C" fn(*mut MpvHandle);
type FnSetOptionString = unsafe extern "C" fn(*mut MpvHandle, *const c_char, *const c_char) -> c_int;
type FnSetPropertyString = unsafe extern "C" fn(*mut MpvHandle, *const c_char, *const c_char) -> c_int;
type FnSetProperty = unsafe extern "C" fn(*mut MpvHandle, *const c_char, c_int, *mut c_void) -> c_int;
type FnGetProperty = unsafe extern "C" fn(*mut MpvHandle, *const c_char, c_int, *mut c_void) -> c_int;
type FnGetPropertyString = unsafe extern "C" fn(*mut MpvHandle, *const c_char) -> *mut c_char;
type FnCommand = unsafe extern "C" fn(*mut MpvHandle, *mut *const c_char) -> c_int;
type FnWaitEvent = unsafe extern "C" fn(*mut MpvHandle, c_double) -> *mut MpvEvent;
type FnWakeup = unsafe extern "C" fn(*mut MpvHandle);
type FnObserveProperty = unsafe extern "C" fn(*mut MpvHandle, u64, *const c_char, c_int) -> c_int;
type FnErrorString = unsafe extern "C" fn(c_int) -> *const c_char;
type FnFree = unsafe extern "C" fn(*mut c_void);

/// Table de fonctions résolue une seule fois pour tout le processus.
pub struct MpvLib {
    _lib: Library,
    pub path: PathBuf,
    pub api_version: u64,
    pub create: FnCreate,
    pub initialize: FnInitialize,
    pub terminate_destroy: FnTerminateDestroy,
    pub set_option_string: FnSetOptionString,
    pub set_property_string: FnSetPropertyString,
    pub set_property: FnSetProperty,
    pub get_property: FnGetProperty,
    pub get_property_string: FnGetPropertyString,
    pub command: FnCommand,
    pub wait_event: FnWaitEvent,
    pub wakeup: FnWakeup,
    pub observe_property: FnObserveProperty,
    pub error_string: FnErrorString,
    pub free: FnFree,
}

// Les pointeurs de fonctions et la Library sont utilisables depuis n'importe quel thread.
unsafe impl Send for MpvLib {}
unsafe impl Sync for MpvLib {}

static LIB: OnceLock<Result<MpvLib, String>> = OnceLock::new();
static SEARCH_DIRS: OnceLock<Vec<PathBuf>> = OnceLock::new();

pub const DLL_NAME: &str = "libmpv-2.dll";

/// Ajoute des dossiers de recherche (ex. dossier des ressources Tauri). À appeler avant `lib()`.
pub fn set_search_dirs(dirs: Vec<PathBuf>) {
    let _ = SEARCH_DIRS.set(dirs);
}

fn candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(dirs) = SEARCH_DIRS.get() {
        out.extend(dirs.iter().map(|d| d.join(DLL_NAME)));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            out.push(dir.join(DLL_NAME));
            out.push(dir.join("libmpv").join(DLL_NAME));
        }
    }
    // Développement : vendor/libmpv à la racine du dépôt.
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    out.push(manifest.join("..").join("vendor").join("libmpv").join(DLL_NAME));
    out
}

unsafe fn sym<T: Copy>(lib: &Library, name: &[u8]) -> Result<T, String> {
    lib.get::<T>(name)
        .map(|s| *s)
        .map_err(|e| format!("symbole {} introuvable : {e}", String::from_utf8_lossy(name)))
}

fn load() -> Result<MpvLib, String> {
    let mut errors = Vec::new();
    for path in candidates() {
        if !path.is_file() {
            continue;
        }
        // SAFETY: on charge une DLL connue dont on résout uniquement des symboles documentés.
        match unsafe { Library::new(&path) } {
            Ok(lib) => unsafe {
                let api_version: FnClientApiVersion = sym(&lib, b"mpv_client_api_version\0")?;
                let v = api_version();
                if (v >> 16) != 2 {
                    errors.push(format!("{} : API cliente {}.{} non supportée", path.display(), v >> 16, v & 0xffff));
                    continue;
                }
                return Ok(MpvLib {
                    path: path.clone(),
                    api_version: v,
                    create: sym(&lib, b"mpv_create\0")?,
                    initialize: sym(&lib, b"mpv_initialize\0")?,
                    terminate_destroy: sym(&lib, b"mpv_terminate_destroy\0")?,
                    set_option_string: sym(&lib, b"mpv_set_option_string\0")?,
                    set_property_string: sym(&lib, b"mpv_set_property_string\0")?,
                    set_property: sym(&lib, b"mpv_set_property\0")?,
                    get_property: sym(&lib, b"mpv_get_property\0")?,
                    get_property_string: sym(&lib, b"mpv_get_property_string\0")?,
                    command: sym(&lib, b"mpv_command\0")?,
                    wait_event: sym(&lib, b"mpv_wait_event\0")?,
                    wakeup: sym(&lib, b"mpv_wakeup\0")?,
                    observe_property: sym(&lib, b"mpv_observe_property\0")?,
                    error_string: sym(&lib, b"mpv_error_string\0")?,
                    free: sym(&lib, b"mpv_free\0")?,
                    _lib: lib,
                });
            },
            Err(e) => errors.push(format!("{} : {e}", path.display())),
        }
    }
    if errors.is_empty() {
        Err(format!("{DLL_NAME} introuvable (placez-la à côté de l'exécutable ou dans vendor/libmpv)"))
    } else {
        Err(errors.join(" ; "))
    }
}

/// Accès à la bibliothèque, chargée paresseusement une seule fois.
pub fn lib() -> Result<&'static MpvLib, String> {
    LIB.get_or_init(load).as_ref().map_err(Clone::clone)
}

pub fn error_string(code: c_int) -> String {
    match lib() {
        // SAFETY: mpv_error_string renvoie une chaîne statique.
        Ok(l) => unsafe { CStr::from_ptr((l.error_string)(code)).to_string_lossy().into_owned() },
        Err(_) => format!("erreur mpv {code}"),
    }
}
