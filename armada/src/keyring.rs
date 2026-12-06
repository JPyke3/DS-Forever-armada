use std::ffi::{c_char, c_int, c_void};
use std::fs;
use std::io;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use gtk::gio::prelude::CancellableExt;
use gtk::glib::translate::{ToGlibPtr, from_glib_full};
use gtk::{gio, glib};

const SCHEMA: &std::ffi::CStr = c"io.github.JPyke3.DSForeverArmada.Login";
const ACCOUNT: &std::ffi::CStr = c"account";
const BATTLENET: &std::ffi::CStr = c"battlenet";

type NewSchema = unsafe extern "C" fn(*const c_char, c_int, ...) -> *mut c_void;
type UnrefSchema = unsafe extern "C" fn(*mut c_void);
type ClearPassword = unsafe extern "C" fn(
    *const c_void,
    *mut gio::ffi::GCancellable,
    *mut *mut glib::ffi::GError,
    ...
) -> c_int;

pub fn forget(marker: &Path) -> Result<(), String> {
    let library = unsafe { libloading::Library::new("libsecret-1.so.0") }
        .map_err(|_| "No system password storage is available.")?;
    let cancelled = gio::Cancellable::new();
    let cancellation = cancelled.clone();
    let (done, stop) = mpsc::channel::<()>();
    let timer = std::thread::spawn(move || {
        if stop.recv_timeout(Duration::from_secs(30)).is_err() {
            cancellation.cancel();
        }
    });
    let result = clear_password(&library, &cancelled);
    let _ = done.send(());
    let _ = timer.join();
    result?;

    match fs::remove_file(marker) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("Could not remove the saved login setting: {error}")),
    }
}

fn clear_password(
    library: &libloading::Library,
    cancelled: &gio::Cancellable,
) -> Result<(), String> {
    let unavailable = "No system password storage is available.";
    // These signatures and the string attribute type come from libsecret 1.
    // The schema and all varargs live through the call and end in a null pointer.
    unsafe {
        let new = library
            .get::<NewSchema>(b"secret_schema_new")
            .map_err(|_| unavailable)?;
        let unref = library
            .get::<UnrefSchema>(b"secret_schema_unref")
            .map_err(|_| unavailable)?;
        let clear = library
            .get::<ClearPassword>(b"secret_password_clear_sync")
            .map_err(|_| unavailable)?;
        let end = std::ptr::null::<c_char>();
        let schema = new(SCHEMA.as_ptr(), 0, ACCOUNT.as_ptr(), 0 as c_int, end);
        if schema.is_null() {
            return Err(unavailable.into());
        }
        let mut error = std::ptr::null_mut();
        clear(
            schema,
            cancelled.to_glib_none().0,
            &mut error,
            ACCOUNT.as_ptr(),
            BATTLENET.as_ptr(),
            end,
        );
        unref(schema);
        if error.is_null() {
            Ok(())
        } else {
            drop(from_glib_full::<_, glib::Error>(error));
            Err("Could not access system password storage. Sign in in the game instead.".into())
        }
    }
}
