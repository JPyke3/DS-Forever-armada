use std::os::unix::fs::symlink;

use super::*;

pub(super) struct Fixture(PathBuf);

impl Fixture {
    pub(super) fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = env::temp_dir().join(format!("dsf-launch-{}-{number}", std::process::id()));
            let mut builder = fs::DirBuilder::new();
            match builder.mode(0o700).create(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("{error}"),
            }
        }
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }

    pub(super) fn game(&self) -> Game {
        let root = self.path();
        fs::create_dir_all(root.join("Data")).unwrap();
        fs::create_dir_all(root.join("_forever_")).unwrap();
        fs::write(
            root.join(".build.info"),
            b"\xef\xbb\xbfActive!DEC:1|Product!STRING:0\n1|wow\n0|wowf\n",
        )
        .unwrap();
        fs::write(root.join("_forever_/WOW-ARM64.EXE"), b"").unwrap();
        game_at(root).unwrap().unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn reads_python_settings_and_round_trips_flags() {
    let fixture = Fixture::new();
    let path = fixture.path().join("settings.json");
    fs::write(
        &path,
        br#"{"game_root":"/WoW Forever","region":"eu","polestar":1,"frame_limit":40,"ask_game_account":true}"#,
    )
    .unwrap();
    let mut settings = Settings::read(&path).unwrap();
    assert_eq!(settings.root, Path::new("/WoW Forever"));
    assert!(!settings.polestar && !settings.smart_graphics);
    assert!(settings.enhancements);
    settings.smart_graphics = true;
    settings.polestar = true;
    settings.write(&path).unwrap();
    Settings::set_enhancements(&path, false).unwrap();
    settings = Settings::read(&path).unwrap();
    assert!(!settings.enhancements);
    assert!(settings.polestar && settings.smart_graphics);
    settings.write(&path).unwrap();
    assert_eq!(Settings::read(&path), Some(settings));
    let document: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(document["game_root"], "/WoW Forever");
    assert_eq!(document["smart_graphics"], true);
    assert_eq!(document["frame_limit"], 40);
    assert_eq!(document["ask_game_account"], true);
}

#[test]
fn selects_arm64_executable_and_preserves_steam_runtime_order() {
    let fixture = Fixture::new();
    let game = fixture.game();
    assert_eq!(game.product, "wowf");
    assert_eq!(game.executable.file_name().unwrap(), "WOW-ARM64.EXE");
    let steam = fixture.path().join(".steam/steam");
    let patched = steam.join("compatibilitytools.d/proton-11.0-2e-arm64-fix/proton");
    let experimental = steam.join("steamapps/common/Proton Experimental (ARM64)/proton");
    let runner = steam.join("steamapps/common/SteamLinuxRuntime_4-arm64/run");
    for path in [&patched, &experimental, &runner] {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"#!/bin/sh\n").unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let absent_system_tools = fixture.path().join("none");
    let runtime = find_runtime(fixture.path(), &absent_system_tools, None).unwrap();
    assert_eq!(runtime.proton, patched);
    assert_eq!(runtime.container.as_ref(), Some(&runner));
    let override_dir = experimental.parent().unwrap().as_os_str();
    assert_eq!(
        find_runtime(fixture.path(), &absent_system_tools, Some(override_dir))
            .unwrap()
            .proton,
        experimental,
    );
    let prefix = fixture.path().join("Private Prefix");
    let profile = fixture.path().join("settings.json");
    Settings {
        root: game.root.clone(),
        region: "us".into(),
        region_selected: false,
        enhancements: true,
        polestar: false,
        smart_graphics: false,
    }
    .write(&profile)
    .unwrap();
    LaunchPreferences::update(&profile, &game.root, LaunchChoice::FrameLimit(Some(0))).unwrap();
    LaunchPreferences::update(
        &profile,
        &game.root,
        LaunchChoice::VideoMemoryLimit(Some(3072)),
    )
    .unwrap();
    assert!(
        LaunchPreferences::update(
            &profile,
            Path::new("/other game"),
            LaunchChoice::FrameLimit(Some(60)),
        )
        .is_err()
    );
    let performance = LaunchPreferences::read(&profile, &game.root).unwrap();
    let mut command = proton_command(&runtime, &game, &prefix, None).unwrap();
    performance.configure(&mut command, &game);
    let environment: std::collections::BTreeMap<_, _> = command.get_envs().collect();
    assert_eq!(
        environment.get(OsStr::new("DXVK_FRAME_RATE")),
        Some(&Some(OsStr::new("0")))
    );
    let config = environment[OsStr::new("DXVK_CONFIG")]
        .unwrap()
        .to_string_lossy();
    assert!(
        config.ends_with("[WOW-ARM64.EXE];dxgi.maxDeviceMemory=3072;dxgi.maxSharedMemory=3072")
    );
    assert_eq!(command.get_program(), runner.as_os_str());
    assert_eq!(
        command.get_args().collect::<Vec<_>>(),
        [
            OsStr::new("--"),
            patched.as_os_str(),
            OsStr::new("waitforexitandrun"),
            game.executable.as_os_str(),
            OsStr::new("-d3d11")
        ],
    );
    assert!(
        command.get_envs().any(
            |(key, value)| key == "STEAM_COMPAT_DATA_PATH" && value == Some(prefix.as_os_str())
        )
    );
    assert_eq!(command.get_current_dir(), Some(game.flavor()));
    assert_eq!(
        prefix.metadata().unwrap().permissions().mode() & 0o777,
        0o700
    );

    for (id, expected) in [
        ("0", false),
        ("01", false),
        ("1\n", false),
        ("12527339731723223040", true),
    ] {
        assert_eq!(steam_game_id(Some(OsStr::new(id))), expected);
    }
}

#[test]
fn unsupported_regions_leave_the_game_untouched_until_a_native_region_is_chosen() {
    let fixture = Fixture::new();
    let game = fixture.game();
    let config = game.flavor().join("WTF/Config.wtf");
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let prepare = |code, selected| {
        addons::prepare(
            &assets,
            &game,
            code,
            selected,
            LaunchPreferences::default(),
            true,
        )
    };
    for code in ["cn", " CN ", "unknown"] {
        assert!(prepare(code, true).is_err());
        assert!(!config.exists());
    }
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    let original = "\u{feff}SeT\tPortal \"CN\"\r\nSET portal cn\r\n";
    fs::write(&config, original).unwrap();
    assert!(prepare("us", false).is_err());
    assert_eq!(fs::read_to_string(&config).unwrap(), original);
    assert!(!game.flavor().join("Interface").exists());
    for (code, portal) in [("EU", "eu"), ("tw", "kr"), ("us", "us"), ("kr", "kr")] {
        prepare(code, true).unwrap();
        assert!(fs::read_to_string(&config).unwrap().starts_with(&format!(
            "\u{feff}SeT\tPortal \"{portal}\"\r\nSET portal \"{portal}\"\r\n"
        )));
    }
}

#[test]
fn bundled_assets_preserve_custom_config_and_enable_only_managed_addons() {
    let fixture = Fixture::new();
    let game = fixture.game();
    let wtf = game.flavor().join("WTF");
    let account = wtf.join("Account/player");
    fs::create_dir_all(&account).unwrap();
    let config = wtf.join("Config.wtf");
    let list = account.join("AddOns.txt");
    fs::write(
        &config,
        b"\xef\xbb\xbfSET developerLog \"0\"\r\nSET gxApi \"D3D12\"\r\n",
    )
    .unwrap();
    fs::write(
        &list,
        b"\xef\xbb\xbfWowCompanion: disabled\r\nUserAddon: disabled\r\n",
    )
    .unwrap();

    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    addons::prepare(
        &assets,
        &game,
        "tw",
        false,
        LaunchPreferences::default(),
        true,
    )
    .unwrap();
    let prepared = fs::read(&config).unwrap();
    assert!(prepared.starts_with(b"\xef\xbb\xbfSET developerLog \"1\"\r\nSET gxApi \"D3D12\"\r\n"));
    assert!(String::from_utf8_lossy(&prepared).contains("SET portal \"kr\"\r\n"));
    assert!(
        String::from_utf8_lossy(&prepared)
            .contains("SET useUiScale \"1\"\r\nSET uiScale \"1\"\r\n")
    );
    assert_eq!(
        fs::read(&list).unwrap(),
        b"\xef\xbb\xbfWowCompanion: enabled\r\nUserAddon: disabled\r\n"
    );
    assert_eq!(
        fs::read_to_string(game.flavor().join(".flavor.info")).unwrap(),
        "Product Flavor!STRING:0\nwowf\n"
    );
    addons::prepare(
        &assets,
        &game,
        "tw",
        false,
        LaunchPreferences::default(),
        true,
    )
    .unwrap();
    assert_eq!(fs::read(&config).unwrap(), prepared);
    addons::prepare(
        &assets,
        &game,
        "eu",
        true,
        LaunchPreferences::default(),
        true,
    )
    .unwrap();
    assert!(
        fs::read_to_string(config)
            .unwrap()
            .contains("SET portal \"eu\"\r\n")
    );
}

#[test]
fn bundled_assets_keep_existing_ui_scale_settings() {
    let fixture = Fixture::new();
    let game = fixture.game();
    let config = game.flavor().join("WTF/Config.wtf");
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");

    for existing in [
        "\u{feff}SeT\tUSEUISCALE \"0\"",
        "SET UISCALE \"0.85\"",
        "SET useUiScale \"1\"\nSET uiScale \"0.85\"",
    ] {
        fs::write(&config, existing).unwrap();
        addons::prepare(
            &assets,
            &game,
            "us",
            false,
            LaunchPreferences::default(),
            true,
        )
        .unwrap();
        let prepared = fs::read_to_string(&config).unwrap();
        let scale_lines: Vec<_> = prepared
            .lines()
            .filter(|line| line.to_ascii_lowercase().contains("uiscale"))
            .collect();
        assert_eq!(scale_lines, existing.lines().collect::<Vec<_>>());
    }
}

#[test]
fn launch_config_preserves_selected_account_identity_and_restores_managed_textures() {
    let fixture = Fixture::new();
    let game = fixture.game();
    let wtf = game.flavor().join("WTF");
    fs::create_dir_all(&wtf).unwrap();
    let config = wtf.join("Config.wtf");
    let journal = wtf.join(".armada-low-memory-graphics.json");
    fs::write(
        &config,
        "\u{feff}SET accountName \"fixture@example.invalid\"\r\nSET accountList \"First|!Second\"\r\nSET worldBaseMip \"0\"\r\n",
    )
    .unwrap();
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let launch = LaunchPreferences {
        ask_game_account: true,
        low_memory_graphics: true,
        ..LaunchPreferences::default()
    };
    addons::prepare(&assets, &game, "us", false, launch, true).unwrap();
    let reduced = fs::read_to_string(&config).unwrap();
    assert!(reduced.starts_with("\u{feff}SET accountName \"fixture@example.invalid\"\r\n"));
    assert!(!reduced.contains("accountList"));
    assert!(reduced.contains("SET worldBaseMip \"2\""));
    assert!(reduced.contains("SET RAIDworldBaseMip \"2\""));
    assert!(journal.is_file());

    // A manual edit to the raid group survives, while the untouched group is restored.
    fs::write(
        &config,
        reduced.replace("SET RAIDworldBaseMip \"2\"", "SET RAIDworldBaseMip \"1\""),
    )
    .unwrap();
    addons::prepare(
        &assets,
        &game,
        "us",
        false,
        LaunchPreferences::default(),
        true,
    )
    .unwrap();
    let restored = fs::read_to_string(&config).unwrap();
    assert!(restored.contains("SET worldBaseMip \"0\"\r\n"));
    assert!(restored.contains("SET RAIDworldBaseMip \"1\""));
    assert!(!journal.exists());
}

#[test]
fn manual_login_refuses_case_variants_and_dangling_links() {
    let fixture = Fixture::new();
    let game = fixture.game();
    assert!(check_manual_login(&game).is_ok());
    let conflict = game.flavor().join("LOGIN.TXT");
    symlink("missing-target", &conflict).unwrap();
    assert!(check_manual_login(&game).is_err());
    assert_eq!(conflict.read_link().unwrap(), Path::new("missing-target"));
}

#[test]
fn staging_with_no_guardian_entry_point_fails_closed() {
    let fixture = Fixture::new();
    let game = fixture.game();
    let credentials = LoginCredentials {
        email: "fixture@example.invalid".into(),
        password: "fixture password".into(),
        account: None,
    };
    // The libtest executable lacks main's internal guardian dispatch.
    let Err(error) = stage_login(&game, &credentials) else {
        panic!("staging succeeded without a guardian");
    };
    assert!(error.contains("cleanup"));
    assert!(!error.contains("fixture"));
    assert!(!game.flavor().join("login.txt").exists());
}

#[test]
fn smart_mode_sets_the_frame_limit_aside_without_forgetting_it() {
    let fixture = Fixture::new();
    let game = fixture.game();
    let profile = fixture.path().join("settings.json");
    Settings {
        root: game.root.clone(),
        region: "us".into(),
        region_selected: false,
        enhancements: true,
        polestar: false,
        smart_graphics: true,
    }
    .write(&profile)
    .unwrap();
    LaunchPreferences::update(&profile, &game.root, LaunchChoice::FrameLimit(Some(40))).unwrap();
    LaunchPreferences::note_smart_mode(&profile, &game.root, true).unwrap();
    let saved = fs::read(&profile).unwrap();
    assert_eq!(
        LaunchPreferences::note_smart_mode(&profile, &game.root, true).unwrap(),
        false
    );
    assert_eq!(fs::read(&profile).unwrap(), saved);
    let waiting = LaunchPreferences::read(&profile, &game.root).unwrap();
    assert!(!waiting.frame_limit_aside);
    assert_eq!(waiting.frame_limit, Some(40));

    let addon = game.flavor().join("Interface/AddOns/ForeverSmartGraphics");
    fs::create_dir_all(&addon).unwrap();
    fs::write(
        addon.join("ForeverSmartGraphics.toc"),
        b"## Interface: 11507\n",
    )
    .unwrap();
    let aside = LaunchPreferences::read(&profile, &game.root).unwrap();
    assert!(aside.frame_limit_aside);
    let mut command = Command::new("true");
    aside.configure(&mut command, &game);
    assert!(command.get_envs().all(|(key, _)| key != "DXVK_FRAME_RATE"));

    let account = game.flavor().join("WTF/Account/Player");
    fs::create_dir_all(&account).unwrap();
    fs::write(
        account.join("AddOns.txt"),
        b"ForeverSmartGraphics: disabled\r\n",
    )
    .unwrap();
    let limited = LaunchPreferences::read(&profile, &game.root).unwrap();
    assert!(!limited.frame_limit_aside);
    let mut command = Command::new("true");
    limited.configure(&mut command, &game);
    assert_eq!(
        command
            .get_envs()
            .find(|(key, _)| *key == "DXVK_FRAME_RATE")
            .and_then(|(_, value)| value),
        Some(OsStr::new("40"))
    );

    LaunchPreferences::note_smart_mode(&profile, &game.root, false).unwrap();
    let restored = LaunchPreferences::read(&profile, &game.root).unwrap();
    assert!(!restored.frame_limit_aside);
    assert_eq!(restored.frame_limit, Some(40));
    assert!(LaunchPreferences::note_smart_mode(&profile, Path::new("/other game"), true).is_ok());
    assert_eq!(
        LaunchPreferences::read(&profile, &game.root)
            .unwrap()
            .frame_limit,
        Some(40)
    );
}

#[test]
fn recommended_graphics_keeps_the_cap_with_smart_mode_and_applies_config_once() {
    let fixture = Fixture::new();
    let game = fixture.game();
    let profile = fixture.path().join("settings.json");
    fs::write(
        &profile,
        serde_json::json!({
            "game_root": game.root,
            "frame_limit": 40,
            "video_memory_limit": 3072,
            "smart_mode": true,
            "ask_game_account": true,
            "region": "eu",
        })
        .to_string(),
    )
    .unwrap();

    let addon = game.flavor().join("Interface/AddOns/ForeverSmartGraphics");
    fs::create_dir_all(&addon).unwrap();
    fs::write(
        addon.join("ForeverSmartGraphics.toc"),
        b"## Interface: 11507\n",
    )
    .unwrap();
    let config = game.flavor().join("WTF/Config.wtf");
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    fs::write(
        &config,
        "\u{feff}SET ResampleQuality \"1\"\r\nSET resamplequality \"2\"\r\nSET RenderScale \"0.8\"\r\n",
    )
    .unwrap();
    assert!(
        LaunchPreferences::read(&profile, &game.root)
            .unwrap()
            .frame_limit_aside
    );

    LaunchPreferences::update(&profile, &game.root, LaunchChoice::RecommendedGraphics).unwrap();
    assert!(prepare_for_launch(fixture.path(), &game, "eu", false, &profile, true).is_err());
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let launch = prepare_for_launch(&assets, &game, "eu", false, &profile, true).unwrap();
    let mut command = Command::new("true");
    launch.configure(&mut command, &game);
    assert!(
        command
            .get_envs()
            .any(|(key, value)| key == "DXVK_FRAME_RATE" && value == Some(OsStr::new("30")))
    );
    assert_eq!(launch.video_memory_limit, Some(3072));
    assert!(launch.ask_game_account);
    let prepared = fs::read_to_string(&config).unwrap();
    assert!(prepared.starts_with('\u{feff}'));
    assert!(prepared.contains("SET RenderScale \"0.8\"\r\n"));
    assert!(prepared.contains("SET worldBaseMip \"2\"\r\n"));
    assert!(prepared.contains("SET ResampleQuality \"3\"\r\n"));
    assert_eq!(
        prepared
            .to_ascii_lowercase()
            .matches("resamplequality")
            .count(),
        1
    );

    let manual_resample =
        prepared.replace("SET ResampleQuality \"3\"", "SET ResampleQuality \"2\"");
    fs::write(&config, &manual_resample).unwrap();
    let next = prepare_for_launch(&assets, &game, "eu", false, &profile, true).unwrap();
    assert!(next.frame_limit_with_smart);
    assert_eq!(fs::read_to_string(&config).unwrap(), manual_resample);

    let manual =
        LaunchPreferences::update(&profile, &game.root, LaunchChoice::FrameLimit(Some(60)))
            .unwrap();
    assert!(manual.frame_limit_aside);
    assert!(manual.low_memory_graphics);
    assert_eq!(manual.video_memory_limit, Some(3072));
}

#[test]
fn reticle_tooltip_defaults_on_and_tracks_the_saved_choice_at_launch() {
    let fixture = Fixture::new();
    let game = fixture.game();
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let profile = fixture.path().join("settings.json");
    fs::write(
        &profile,
        serde_json::json!({"game_root": game.root}).to_string(),
    )
    .unwrap();
    let config = game.flavor().join("WTF/Config.wtf");
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    fs::write(&config, "SET gamepadcursorcentering \"0\"\r\nSET GamePadCursorCentering \"0\"\r\nSET GamePadCursorCenteredEmulation \"0\"\r\n").unwrap();

    for choice in [None, Some(false), Some(true)] {
        if let Some(on) = choice {
            LaunchPreferences::update(&profile, &game.root, LaunchChoice::ReticleTooltip(on))
                .unwrap();
        }
        let on = choice.unwrap_or(true);
        let launch = prepare_for_launch(&assets, &game, "us", false, &profile, true).unwrap();
        assert!(launch.selected(LaunchChoice::ReticleTooltip(on)));
        let prepared = fs::read_to_string(&config).unwrap();
        assert!(prepared.contains("SET GamePadCursorCenteredEmulation \"0\"\r\n"));
        assert_eq!(
            prepared
                .to_ascii_lowercase()
                .matches("gamepadcursorcentering")
                .count(),
            usize::from(on)
        );
        assert_eq!(
            prepared.contains("SET GamePadCursorCentering \"1\"\r\n"),
            on
        );
    }
}

#[test]
fn enhancements_park_bundled_and_owned_addons_until_reenabled() {
    let fixture = Fixture::new();
    let game = fixture.game();
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let prepare = |enabled| {
        addons::prepare(
            &assets,
            &game,
            "us",
            false,
            LaunchPreferences::default(),
            enabled,
        )
    };
    prepare(true).unwrap();

    let interface = game.flavor().join("Interface");
    let active = interface.join("AddOns");
    let parked = interface.join(".dsf-disabled-addons");
    let bundled: Vec<_> = fs::read_dir(&active)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert!(bundled.iter().any(|name| name == "WowCompanion"));
    let owned = ["QuestieDB", "ForeverSmartGraphics", "Polestar"];
    for name in owned {
        let path = active.join(name);
        fs::create_dir(&path).unwrap();
        fs::write(path.join(".dsf-addon-owner"), name.to_ascii_lowercase()).unwrap();
        fs::write(path.join("keep.lua"), name).unwrap();
    }
    for (name, owner) in [("Polestar_Nav", None), ("UserAddon", Some("imported"))] {
        let path = active.join(name);
        fs::create_dir(&path).unwrap();
        if let Some(owner) = owner {
            fs::write(path.join(".dsf-addon-owner"), owner).unwrap();
        }
        fs::write(path.join("keep.lua"), name).unwrap();
    }

    let character = game.flavor().join("WTF/Account/Test/Realm/Character");
    fs::create_dir_all(character.join("SavedVariables")).unwrap();
    let saved = character.join("SavedVariables/WowCompanion.lua");
    fs::write(&saved, "keep history").unwrap();
    let list = character.join("AddOns.txt");
    let disabled = "WowCompanion: disabled\nUserAddon: enabled\n";
    fs::write(&list, disabled).unwrap();
    let config = game.flavor().join("WTF/Config.wtf");
    fs::write(
        &config,
        "SET developerLog \"0\"\nSET RenderScale \"0.73\"\n",
    )
    .unwrap();

    // A previous run stopped after moving only the first folder.
    fs::create_dir(&parked).unwrap();
    fs::rename(active.join("WowCompanion"), parked.join("WowCompanion")).unwrap();
    for _ in 0..2 {
        prepare(false).unwrap();
        for name in &bundled {
            assert!(!active.join(name).exists());
            assert!(parked.join(name).is_dir());
        }
        for name in owned {
            assert!(!active.join(name).exists());
            assert_eq!(
                fs::read_to_string(parked.join(name).join("keep.lua")).unwrap(),
                name
            );
        }
        assert_eq!(fs::read_to_string(&list).unwrap(), disabled);
        assert_eq!(fs::read_to_string(&saved).unwrap(), "keep history");
        let config = fs::read_to_string(&config).unwrap();
        assert!(config.contains("SET developerLog \"0\""));
        assert!(config.contains("SET RenderScale \"0.73\""));
    }

    fs::rename(parked.join("QuestieDB"), active.join("QuestieDB")).unwrap();
    prepare(true).unwrap();
    assert!(fs::read_dir(&parked).unwrap().next().is_none());
    for name in bundled {
        assert!(active.join(name).is_dir());
    }
    for name in owned.into_iter().chain(["Polestar_Nav", "UserAddon"]) {
        assert_eq!(
            fs::read_to_string(active.join(name).join("keep.lua")).unwrap(),
            name
        );
    }
    assert_eq!(
        fs::read_to_string(&list).unwrap(),
        "WowCompanion: enabled\nUserAddon: enabled\n"
    );
    assert_eq!(fs::read_to_string(saved).unwrap(), "keep history");
}

#[test]
fn enhancements_keep_conflicting_copies_and_resume_restoration() {
    let fixture = Fixture::new();
    let game = fixture.game();
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let prepare = |enabled| {
        addons::prepare(
            &assets,
            &game,
            "us",
            false,
            LaunchPreferences::default(),
            enabled,
        )
    };
    prepare(true).unwrap();
    let active = game.flavor().join("Interface/AddOns");
    let parked = game.flavor().join("Interface/.dsf-disabled-addons");
    fs::create_dir(&parked).unwrap();
    fs::write(parked.join("wowcompanion"), b"user's file").unwrap();
    assert_eq!(
        prepare(false).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(
        fs::read(parked.join("wowcompanion")).unwrap(),
        b"user's file"
    );
    assert!(active.join("WowCompanion/WowCompanion.toc").is_file());
    fs::rename(
        parked.join("wowcompanion"),
        fixture.path().join("first-copy"),
    )
    .unwrap();

    prepare(false).unwrap();
    fs::create_dir(active.join("wowcompanion")).unwrap();
    fs::write(active.join("wowcompanion/keep.lua"), b"user's copy").unwrap();
    assert!(prepare(true).is_err());
    assert_eq!(
        fs::read(active.join("wowcompanion/keep.lua")).unwrap(),
        b"user's copy"
    );
    assert!(parked.join("WowCompanion/WowCompanion.toc").is_file());
    fs::rename(
        active.join("wowcompanion"),
        fixture.path().join("second-copy"),
    )
    .unwrap();
    fs::rename(parked.join("WowCompanion"), parked.join("wowcompanion")).unwrap();
    prepare(true).unwrap();
    assert!(active.join("WowCompanion/WowCompanion.toc").is_file());
    assert!(!active.join("wowcompanion").exists());
}

#[test]
fn enhancements_leave_linked_addon_folders_alone() {
    let fixture = Fixture::new();
    let game = fixture.game();
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let prepare = |enabled| {
        addons::prepare(
            &assets,
            &game,
            "us",
            false,
            LaunchPreferences::default(),
            enabled,
        )
    };
    prepare(true).unwrap();
    let active = game.flavor().join("Interface/AddOns/WowCompanion");
    let external = fixture.path().join("external");
    fs::rename(&active, &external).unwrap();
    symlink(&external, &active).unwrap();
    assert!(prepare(false).is_err());
    assert_eq!(fs::read_link(active).unwrap(), external);
    assert!(external.join("WowCompanion.toc").is_file());
}

#[test]
fn only_single_steam_sessions_share_the_game_display() {
    let fixture = Fixture::new();
    let game = fixture.game();
    let scale = OsStr::new("WINIT_X11_SCALE_FACTOR");
    for display in [PlayDisplay::SteamSingle, PlayDisplay::GamescopeSingle] {
        let command = companion_command(&game, &display, None).unwrap();
        let args: Vec<_> = command.get_args().collect();
        assert!(args.ends_with(&[
            OsStr::new("--game-controls"),
            OsStr::new("--display"),
            OsStr::new("single")
        ]));
        let env: std::collections::HashMap<_, _> = command.get_envs().collect();
        for key in ["WAYLAND_DISPLAY", "WAYLAND_SOCKET", "SteamOverlayGameId"] {
            assert_eq!(env[OsStr::new(key)], None);
        }
        assert_eq!(
            env[OsStr::new("DISABLE_GAMESCOPE_WSI")],
            Some(OsStr::new("1"))
        );
        assert_eq!(env.get(scale), Some(&Some(OsStr::new("1"))));
    }
    let lower = PlayDisplay::SteamLower("/run/gamescope-secondary".into());
    let bottom = companion_command(&game, &lower, None).unwrap();
    assert_eq!(bottom.get_args().last(), Some(OsStr::new("gaming-mode")));
    assert!(
        bottom
            .get_envs()
            .any(|(k, v)| k == "WAYLAND_DISPLAY"
                && v == Some(OsStr::new("/run/gamescope-secondary")))
    );
    let desktop = companion_command(&game, &PlayDisplay::Companion, None).unwrap();
    assert!(!desktop.get_args().any(|arg| arg == "--display"));
    for command in [bottom, desktop] {
        assert!(!command.get_envs().any(|(key, _)| key == scale));
    }
}
