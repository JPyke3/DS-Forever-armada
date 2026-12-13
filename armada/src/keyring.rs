use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::{LazyLock, mpsc};
use std::time::Duration;

use gio::prelude::CancellableExt;
use glib::translate::{ToGlibPtr, from_glib_full};

use crate::launch::LoginCredentials;

mod kde;

// Existing Secret Service entries are keyed by this schema, independent of the app name.
const SCHEMA: &CStr = c"io.github.JPyke3.DSForeverArmada.Login";
const ACCOUNT: &CStr = c"account";
const BATTLENET: &CStr = c"battlenet";
const UNAVAILABLE: &str = "No system password storage is available.";
const ACCESS_ERROR: &str = "Could not access system password storage. Sign in in the game instead.";

// libsecret registers GTypes whose callbacks must remain loaded for the process lifetime.
static LIBRARY: LazyLock<Option<libloading::Library>> =
    LazyLock::new(|| unsafe { libloading::Library::new("libsecret-1.so.0").ok() });

type NewSchema = unsafe extern "C" fn(*const c_char, c_int, ...) -> *mut c_void;
type UnrefSchema = unsafe extern "C" fn(*mut c_void);
type Cancel = *mut gio::ffi::GCancellable;
type Error = *mut *mut glib::ffi::GError;
type ClearPassword = unsafe extern "C" fn(*const c_void, Cancel, Error, ...) -> c_int;
type LookupPassword = unsafe extern "C" fn(*const c_void, Cancel, Error, ...) -> *mut c_char;
type SearchPasswords =
    unsafe extern "C" fn(*const c_void, c_int, Cancel, Error, ...) -> *mut glib::ffi::GList;
type FreePassword = unsafe extern "C" fn(*mut c_char);
type StorePassword = unsafe extern "C" fn(
    *const c_void,
    *const c_char,
    *const c_char,
    *const c_char,
    Cancel,
    Error,
    ...
) -> c_int;

#[derive(serde::Deserialize, serde::Serialize)]
pub struct SavedLogin {
    version: u8,
    pub executable: PathBuf,
    #[serde(flatten)]
    credentials: LoginCredentials,
}

impl SavedLogin {
    fn decode(bytes: &[u8]) -> Option<Self> {
        let saved: Self = serde_json::from_slice(bytes).ok()?;
        (saved.version == 1
            && saved.executable.is_absolute()
            && saved.credentials.validate().is_ok())
        .then_some(saved)
    }

    pub fn for_executable(&self, executable: &Path) -> Option<&LoginCredentials> {
        (self.executable == executable).then_some(&self.credentials)
    }
}

pub fn lookup() -> Result<Option<SavedLogin>, String> {
    with_storage(|library, schema, cancel, error| unsafe {
        let lookup = library
            .get::<LookupPassword>(b"secret_password_lookup_sync")
            .map_err(|_| UNAVAILABLE)?;
        let free = library
            .get::<FreePassword>(b"secret_password_free")
            .map_err(|_| UNAVAILABLE)?;
        let password = lookup(
            schema,
            cancel,
            error,
            ACCOUNT.as_ptr(),
            BATTLENET.as_ptr(),
            ptr::null::<c_char>(),
        );
        if password.is_null() {
            return Ok(None);
        }
        let saved = SavedLogin::decode(CStr::from_ptr(password).to_bytes());
        free(password);
        Ok(saved)
    })
}

pub fn save(executable: PathBuf, credentials: LoginCredentials) -> Result<(), String> {
    let failed = "The login was not saved to system password storage.";
    let saved = SavedLogin {
        version: 1,
        executable,
        credentials,
    };
    let json = serde_json::to_vec(&saved).map_err(|_| failed)?;
    let secret = CString::new(json).map_err(|_| failed)?;
    with_storage(|library, schema, cancel, error| unsafe {
        let store = library
            .get::<StorePassword>(b"secret_password_store_sync")
            .map_err(|_| UNAVAILABLE)?;
        let stored = store(
            schema,
            ptr::null(),
            c"Respec: Forever Battle.net login".as_ptr(),
            secret.as_ptr(),
            cancel,
            error,
            ACCOUNT.as_ptr(),
            BATTLENET.as_ptr(),
            ptr::null::<c_char>(),
        );
        (stored != 0).then_some(()).ok_or_else(|| failed.into())
    })
}

pub fn forget(marker: &Path) -> Result<(), String> {
    with_storage(|library, schema, cancel, error| unsafe {
        let clear = library
            .get::<ClearPassword>(b"secret_password_clear_sync")
            .map_err(|_| UNAVAILABLE)?;
        let search = library
            .get::<SearchPasswords>(b"secret_password_search_sync")
            .map_err(|_| UNAVAILABLE)?;
        clear(
            schema,
            cancel,
            error,
            ACCOUNT.as_ptr(),
            BATTLENET.as_ptr(),
            ptr::null::<c_char>(),
        );
        if (*error).is_null() {
            // Clear skips locked items. A metadata-only search includes them.
            let remaining = glib::List::<glib::Object>::from_glib_full(search(
                schema,
                0,
                cancel,
                error,
                ACCOUNT.as_ptr(),
                BATTLENET.as_ptr(),
                ptr::null::<c_char>(),
            ));
            if !remaining.is_empty() {
                return Err(
                    "Unlock system password storage and try forgetting the login again.".into(),
                );
            }
        }
        Ok(())
    })?;
    match fs::remove_file(marker) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("Could not remove the saved login setting: {error}")),
    }
}

fn with_storage<T>(
    operation: impl FnOnce(&libloading::Library, *const c_void, Cancel, Error) -> Result<T, String>,
) -> Result<T, String> {
    let library = LIBRARY.as_ref().ok_or(UNAVAILABLE)?;
    let new = unsafe { library.get::<NewSchema>(b"secret_schema_new") }.map_err(|_| UNAVAILABLE)?;
    let unref =
        unsafe { library.get::<UnrefSchema>(b"secret_schema_unref") }.map_err(|_| UNAVAILABLE)?;
    // libsecret's schema attribute type 0 is a string. Its varargs end with a null pointer.
    let schema = unsafe {
        new(
            SCHEMA.as_ptr(),
            0,
            ACCOUNT.as_ptr(),
            0 as c_int,
            ptr::null::<c_char>(),
        )
    };
    if schema.is_null() {
        return Err(UNAVAILABLE.into());
    }

    let cancelled = gio::Cancellable::new();
    let cancellation = cancelled.clone();
    let (done, stop) = mpsc::channel::<()>();
    let timer = std::thread::spawn(move || {
        if stop.recv_timeout(Duration::from_secs(30)).is_err() {
            cancellation.cancel();
        }
    });
    let _ = kde::start_if_needed(&cancelled);
    let mut error = ptr::null_mut();
    let result = operation(library, schema, cancelled.to_glib_none().0, &mut error);
    unsafe { unref(schema) };
    let _ = done.send(());
    let _ = timer.join();
    if error.is_null() {
        result
    } else {
        drop(unsafe { from_glib_full::<_, glib::Error>(error) });
        Err(ACCESS_ERROR.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launch::game_at;
    use std::os::unix::fs::symlink;

    #[test]
    fn saved_login_follows_the_installed_client_across_updates_but_not_flavor_redirects() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        fs::create_dir(root.join("Data")).unwrap();
        fs::write(root.join(".build.info"), "Product!STRING:0\nwowf\n").unwrap();
        for name in ["first", "second"] {
            fs::create_dir(root.join(name)).unwrap();
            fs::write(root.join(name).join("Wow-arm64.exe"), b"fixture").unwrap();
        }
        let flavor = root.join("_forever_");
        symlink("first", &flavor).unwrap();
        let first = game_at(root).unwrap().unwrap();
        let bytes = serde_json::to_vec(&SavedLogin {
            version: 1,
            executable: first.executable.clone(),
            credentials: LoginCredentials {
                email: "player@example.invalid".into(),
                password: "fixture".into(),
                account: None,
            },
        })
        .unwrap();
        fs::write(flavor.join("Wow-arm64.exe"), b"updated fixture").unwrap();
        let updated = game_at(root).unwrap().unwrap();
        assert!(
            SavedLogin::decode(&bytes)
                .unwrap()
                .for_executable(&updated.executable)
                .is_some()
        );

        fs::remove_file(&flavor).unwrap();
        symlink("second", flavor).unwrap();
        let second = game_at(root).unwrap().unwrap();
        assert!(
            SavedLogin::decode(&bytes)
                .unwrap()
                .for_executable(&second.executable)
                .is_none()
        );
    }

    #[test]
    fn rejects_unbound_legacy_and_invalid_saved_logins() {
        for payload in [
            br#"["player@example.invalid","fixture"]"#.as_slice(),
            br#"{"version":2,"executable":"/game/Wow.exe","email":"player@example.invalid","password":"fixture"}"#,
            br#"{"version":1,"executable":"/game/Wow.exe","email":"player@example.invalid","password":"a\nb"}"#,
        ] {
            assert!(SavedLogin::decode(payload).is_none());
        }
    }
}
