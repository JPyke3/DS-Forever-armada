use std::cell::RefCell;
use std::ffi::{CString, c_int, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use glib::translate::from_glib;
use gtk::prelude::*;
use gtk::{gdk, gio, glib, pango};

pub(crate) struct ArtTheme {
    css: gtk::CssProvider,
    pack: RefCell<Option<PathBuf>>,
}

impl ArtTheme {
    pub(crate) fn new() -> Self {
        Self {
            css: gtk::CssProvider::new(),
            pack: RefCell::new(None),
        }
    }

    pub(crate) fn install(&self, display: &gdk::Display) {
        gtk::style_context_add_provider_for_display(
            display,
            &self.css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
        );
    }

    pub(crate) fn uninstall(&self, display: &gdk::Display) {
        gtk::style_context_remove_provider_for_display(display, &self.css);
    }

    pub(crate) fn apply(&self, pack: Option<&Path>, context: &pango::Context) {
        if self.pack.borrow().as_deref() == pack {
            return;
        }
        self.pack.replace(pack.map(Path::to_path_buf));
        if let Some(pack) = pack {
            install_fonts(pack, context);
        }
        self.css.load_from_string(&art_styles(pack));
    }
}

fn install_fonts(pack: &Path, context: &pango::Context) {
    let Some(map) = context.font_map() else {
        return;
    };
    let fonts: Vec<_> = ["morpheus.ttf", "frizqt__.ttf", "arialn.ttf"]
        .into_iter()
        .map(|name| pack.join("fonts").join(name))
        .filter(|path| path.is_file())
        .filter_map(|path| CString::new(path.as_os_str().as_bytes()).ok())
        .collect();
    if fonts.is_empty() {
        return;
    }

    type AddFont = unsafe extern "C" fn(*mut c_void, *const u8) -> c_int;
    type GetMapType = unsafe extern "C" fn() -> glib::ffi::GType;
    type ChangeMap = unsafe extern "C" fn(*mut c_void);
    // Use the Fontconfig backend on Linux, including Pango versions before 1.56.
    // The default FcConfig accepts NULL, and the map's type is checked before refreshing it.
    unsafe {
        let Ok(fontconfig) = libloading::Library::new("libfontconfig.so.1") else {
            return;
        };
        let Ok(pango_fc) = libloading::Library::new("libpangoft2-1.0.so.0") else {
            return;
        };
        let Ok(add) = fontconfig.get::<AddFont>(b"FcConfigAppFontAddFile") else {
            return;
        };
        let Ok(map_type) = pango_fc.get::<GetMapType>(b"pango_fc_font_map_get_type") else {
            return;
        };
        let Ok(changed) = pango_fc.get::<ChangeMap>(b"pango_fc_font_map_config_changed") else {
            return;
        };
        let map_type: glib::Type = from_glib(map_type());
        if !map.type_().is_a(map_type) {
            return;
        }
        let mut added = false;
        for font in fonts {
            added |= add(std::ptr::null_mut(), font.as_ptr().cast()) != 0;
        }
        if added {
            changed(map.as_ptr().cast());
        }
    }
}

fn art_styles(pack: Option<&Path>) -> String {
    let Some(kit) = pack.map(|pack| pack.join("ui/kit")) else {
        return String::new();
    };
    let asset = |name: &str| {
        let path = kit.join(name);
        path.is_file()
            .then(|| format!("url(\"{}\")", gio::File::for_path(path).uri()))
    };
    let mut styles = String::new();
    if let Some(stone) = asset("ground_rock.png") {
        styles.push_str(&format!(
            ".ds-setup-prompt, .companion-home .ds-panel.home-room {{ background-image: radial-gradient(ellipse at top, rgba(14, 11, 8, 0.4), rgba(14, 11, 8, 0.77)), {stone}; background-repeat: no-repeat, repeat; }}",
        ));
    }
    for (state, selector) in [
        ("up", ":not(:active):not(:disabled)"),
        ("down", ":active:not(:disabled)"),
        ("disabled", ":disabled"),
    ] {
        let urls: Option<Vec<_>> = ["left", "right", "center"]
            .into_iter()
            .map(|piece| asset(&format!("button_{state}_{piece}.png")))
            .collect();
        if let Some(urls) = urls {
            styles.push_str(&format!(
                ".ds-screen button.ds-action{selector} {{ background-image: {}; background-size: auto 100%, auto 100%, calc(100% - 16px) 100%; background-position: left, right, center; background-repeat: no-repeat; background-origin: border-box; border-color: transparent; }}",
                urls.join(", "),
            ));
        }
    }
    styles
}
