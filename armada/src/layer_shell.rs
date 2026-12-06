use std::env;
use std::ffi::{OsStr, OsString, c_int};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use gtk::glib::translate::ToGlibPtr;
use gtk::{gdk, prelude::*};
use libloading::Library;

const MARKER: &str = "DSF_LAYER_SHELL_PRELOAD";
const LIBRARY: &str = "layer-shell/libgtk4-layer-shell.so.0";
type Window = *mut gtk::ffi::GtkWindow;
type SetWindowOption = unsafe extern "C" fn(Window, c_int);

pub fn preload(assets: &Path) -> io::Result<()> {
    if env::var_os(MARKER).is_some()
        || env::var_os("WAYLAND_DISPLAY").is_none()
        || env::var_os("GDK_BACKEND").as_deref() == Some(OsStr::new("x11"))
    {
        return Ok(());
    }
    let library = assets.join(LIBRARY);
    if !library.is_file()
        || library
            .as_os_str()
            .as_bytes()
            .iter()
            .any(|byte| matches!(byte, b' ' | b':'))
    {
        return Ok(());
    }

    let mut preload = library.clone().into_os_string();
    if let Some(existing) = env::var_os("LD_PRELOAD").filter(|value| !value.is_empty()) {
        preload.push(":");
        preload.push(existing);
    }
    // Reexec before GTK connects to Wayland so the library can interpose its client calls.
    Err(Command::new(env::current_exe()?)
        .args(env::args_os().skip(1))
        .env(MARKER, library)
        .env("LD_PRELOAD", preload)
        .exec())
}

pub fn clean_child_environment(command: &mut Command) {
    let Some(ours) = env::var_os(MARKER) else {
        return;
    };
    command.env_remove(MARKER);
    let preload = env::var_os("LD_PRELOAD").unwrap_or_default();
    let libraries: Vec<_> = preload
        .as_bytes()
        .split(|byte| matches!(byte, b':' | b' '))
        .filter(|library| !library.is_empty() && *library != ours.as_bytes())
        .collect();
    if libraries.is_empty() {
        command.env_remove("LD_PRELOAD");
    } else {
        command.env(
            "LD_PRELOAD",
            OsString::from(OsStr::from_bytes(&libraries.join(&b':'))),
        );
    }
}

pub struct LayerShell {
    _library: Library,
    init: unsafe extern "C" fn(Window),
    layer: SetWindowOption,
    keyboard: SetWindowOption,
    exclusive: SetWindowOption,
    anchor: unsafe extern "C" fn(Window, c_int, c_int),
    monitor: unsafe extern "C" fn(Window, *mut gdk::ffi::GdkMonitor),
}

impl LayerShell {
    pub fn open(assets: &Path) -> Option<Self> {
        let path = assets.join(LIBRARY);
        if env::var_os(MARKER).map(PathBuf::from).as_ref() != Some(&path) {
            return None;
        }

        // The packaged library is loaded in this process before GTK. Match the
        // stable GTK4 Layer Shell API and hold the handle for every copied symbol.
        unsafe {
            let library = Library::new(path).ok()?;
            let supported = library
                .get::<unsafe extern "C" fn() -> c_int>(b"gtk_layer_is_supported")
                .ok()?;
            if supported() == 0 {
                return None;
            }
            Some(Self {
                init: *library.get(b"gtk_layer_init_for_window").ok()?,
                layer: *library.get(b"gtk_layer_set_layer").ok()?,
                keyboard: *library.get(b"gtk_layer_set_keyboard_mode").ok()?,
                exclusive: *library.get(b"gtk_layer_set_exclusive_zone").ok()?,
                anchor: *library.get(b"gtk_layer_set_anchor").ok()?,
                monitor: *library.get(b"gtk_layer_set_monitor").ok()?,
                _library: library,
            })
        }
    }

    pub fn initialize(&self, window: &gtk::ApplicationWindow) {
        let window = window.upcast_ref::<gtk::Window>().to_glib_none().0;
        // The window is live on GTK's main thread and has yet to be realized.
        unsafe {
            (self.init)(window);
            (self.layer)(window, 3);
            (self.keyboard)(window, 0);
            (self.exclusive)(window, -1);
            for edge in 0..4 {
                (self.anchor)(window, edge, 1);
            }
        }
    }

    pub fn place(&self, window: &gtk::ApplicationWindow, monitor: &gdk::Monitor) {
        // GTK keeps both objects alive through the call on the main thread.
        unsafe {
            (self.monitor)(
                window.upcast_ref::<gtk::Window>().to_glib_none().0,
                monitor.to_glib_none().0,
            );
        }
    }
}
