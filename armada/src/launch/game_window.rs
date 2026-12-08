use std::{
    env,
    ffi::OsStr,
    fs,
    os::unix::ffi::OsStrExt,
    path::Path,
    process::Child,
    thread,
    time::{Duration, SystemTime},
};

use x11rb::{
    connection::Connection as _,
    protocol::{
        res::{ClientIdMask, ClientIdSpec, ConnectionExt as _},
        xproto::{Atom, AtomEnum, ConnectionExt as _, MapState, PropMode, Window, WindowClass},
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

use super::Game;

pub(super) fn is_game_process(pid: u32, game: &Game, prefix: &Path) -> bool {
    let process = Path::new("/proc").join(pid.to_string());
    let executable = game.executable.file_name().unwrap();
    fs::read_to_string(process.join("comm"))
        .is_ok_and(|name| OsStr::new(name.trim()).eq_ignore_ascii_case(executable))
        && fs::read(process.join("environ")).is_ok_and(|environment| {
            environment.split(|byte| *byte == 0).any(|entry| {
                entry.strip_prefix(b"STEAM_COMPAT_DATA_PATH=")
                    == Some(prefix.as_os_str().as_bytes())
            })
        })
}

fn steam_app_id(game_id: &str) -> Option<u32> {
    let id: u64 = game_id.parse().ok()?;
    let app_id = match u32::try_from(id) {
        Ok(app_id) => app_id,
        // Steam's CGameID stores a non-Steam shortcut's app ID in the upper word.
        Err(_) if id as u32 == 0x0200_0000 => (id >> 32) as u32,
        Err(_) => return None,
    };
    (app_id != 0).then_some(app_id)
}

pub(crate) fn wait_for_gamescope_window(
    child: &mut Child,
    game: &Game,
    prefix: &Path,
    mut asset_activity: impl FnMut(bool),
) -> bool {
    let started = SystemTime::now();
    let data = game.root.join("Data/data");
    let app_id = env::var("SteamGameId")
        .ok()
        .and_then(|id| steam_app_id(&id))
        .or_else(|| env::var("SteamAppId").ok().and_then(|id| steam_app_id(&id)));
    let display = env::var("DISPLAY")
        .ok()
        .filter(|display| !display.is_empty())
        .or_else(|| env::var("STEAM_GAME_DISPLAY_0").ok());
    let mut windows = None;
    let mut saving = false;
    while matches!(child.try_wait(), Ok(None)) {
        if windows.is_none() {
            windows = display.as_deref().and_then(GameWindows::connect);
        }
        if let Some(probe) = &windows {
            match probe.ready(game, prefix, app_id) {
                Some(true) => return true,
                Some(false) => {}
                None => windows = None,
            }
        }
        let active = recent_asset_writes(&data, started);
        if active != saving {
            saving = active;
            asset_activity(saving);
        }
        thread::sleep(Duration::from_millis(500));
    }
    false
}

struct GameWindows {
    connection: RustConnection,
    root: Window,
    steam_game: Atom,
}

impl GameWindows {
    fn connect(display: &str) -> Option<Self> {
        let (connection, screen) = x11rb::connect(Some(display)).ok()?;
        let root = connection.setup().roots[screen].root;
        let steam_game = connection
            .intern_atom(false, b"STEAM_GAME")
            .ok()?
            .reply()
            .ok()?
            .atom;
        Some(Self {
            connection,
            root,
            steam_game,
        })
    }

    fn ready(&self, game: &Game, prefix: &Path, app_id: Option<u32>) -> Option<bool> {
        // Gamescope does not publish _NET_CLIENT_LIST.
        let windows = self.connection.query_tree(self.root).ok()?.reply().ok()?;
        Some(
            windows
                .children
                .into_iter()
                .rev()
                .filter_map(|window| self.viewable_game_window(window, game, prefix))
                .any(|window| app_id.is_none_or(|id| self.tag_for_steam(window, id))),
        )
    }

    fn viewable_game_window(&self, window: Window, game: &Game, prefix: &Path) -> Option<Window> {
        let connection = &self.connection;
        let attributes = connection
            .get_window_attributes(window)
            .ok()?
            .reply()
            .ok()?;
        if attributes.map_state != MapState::VIEWABLE
            || attributes.class != WindowClass::INPUT_OUTPUT
            || attributes.override_redirect
        {
            return None;
        }
        let ids = connection
            .res_query_client_ids(&[ClientIdSpec {
                client: window,
                mask: ClientIdMask::LOCAL_CLIENT_PID,
            }])
            .ok()?
            .reply()
            .ok()?;
        let pid = ids.ids.first()?.value.first().copied()?;
        if !is_game_process(pid, game, prefix) {
            return None;
        }
        let geometry = connection.get_geometry(window).ok()?.reply().ok()?;
        (geometry.width > 1 && geometry.height > 1).then_some(window)
    }

    fn tag_for_steam(&self, window: Window, app_id: u32) -> bool {
        // Gamescope uses STEAM_GAME to associate XWayland windows with the active shortcut.
        self.connection
            .change_property32(
                PropMode::REPLACE,
                window,
                self.steam_game,
                AtomEnum::CARDINAL,
                &[app_id],
            )
            .is_ok_and(|request| request.check().is_ok())
    }
}

fn recent_asset_writes(data: &Path, started: SystemTime) -> bool {
    fs::read_dir(data).is_ok_and(|entries| {
        entries.filter_map(Result::ok).any(|entry| {
            let name = entry.file_name();
            let name = name.as_bytes();
            let archive = name
                .strip_prefix(b"data.")
                .is_some_and(|number| number.len() == 3 && number.iter().all(u8::is_ascii_digit));
            (archive || name.ends_with(b".idx"))
                && entry.file_type().is_ok_and(|kind| kind.is_file())
                && entry
                    .metadata()
                    .and_then(|metadata| metadata.modified())
                    .is_ok_and(|modified| {
                        modified >= started
                            && modified
                                .elapsed()
                                .is_ok_and(|age| age < Duration::from_secs(5))
                    })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::steam_app_id;

    #[test]
    fn gamescope_uses_the_shortcuts_32_bit_app_id() {
        assert_eq!(steam_app_id("9756277976814583808"), Some(2271560481));
        assert_eq!(steam_app_id("2271560481"), Some(2271560481));
        assert_eq!(steam_app_id("0"), None);
        assert_eq!(steam_app_id("4294967296"), None);
    }
}
