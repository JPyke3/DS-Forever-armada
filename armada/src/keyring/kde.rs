use std::ffi::OsStr;
use std::thread;
use std::time::{Duration, Instant};

use gio::prelude::CancellableExt;
use glib::variant::ToVariant;

const SECRET_SERVICE: &str = "org.freedesktop.secrets";
const KDE_COMPAT: &str = "org.kde.secretservicecompat";
const DBUS: &str = "org.freedesktop.DBus";

pub(super) fn start_if_needed(cancelled: &gio::Cancellable) -> Option<()> {
    let bus = gio::bus_get_sync(gio::BusType::Session, Some(cancelled)).ok()?;
    let call = |method, args: Option<&glib::Variant>| {
        bus.call_sync(
            Some(DBUS),
            "/org/freedesktop/DBus",
            DBUS,
            method,
            args,
            None,
            gio::DBusCallFlags::NONE,
            1000,
            Some(cancelled),
        )
        .ok()
    };
    let name = (SECRET_SERVICE,).to_variant();
    let has_owner = || {
        call("NameHasOwner", Some(&name))
            .and_then(|reply| reply.get::<(bool,)>())
            .map(|(owned,)| owned)
    };
    if has_owner()? {
        return Some(());
    }
    let (services,) = call("ListActivatableNames", None)?.get::<(Vec<String>,)>()?;
    if services.iter().any(|name| name == SECRET_SERVICE)
        || !services.iter().any(|name| name == KDE_COMPAT)
    {
        return Some(());
    }

    // In Thor Gaming Mode, the user bus cannot see the Gamescope display.
    // Start the installed wallet with the launcher's display so it can prompt for unlock.
    let wallet = gio::Subprocess::newv(
        &[OsStr::new("/usr/bin/ksecretd")],
        gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_SILENCE,
    )
    .ok()?;
    let deadline = Instant::now() + Duration::from_secs(3);
    while !cancelled.is_cancelled() && Instant::now() < deadline {
        if has_owner() == Some(true) {
            return Some(());
        }
        thread::sleep(Duration::from_millis(50));
    }
    wallet.force_exit();
    None
}
