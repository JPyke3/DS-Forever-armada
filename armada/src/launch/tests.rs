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
    assert!(EnhancementSlot::Dual.read(&path));
    settings.smart_graphics = true;
    settings.polestar = true;
    settings.write(&path).unwrap();
    EnhancementSlot::Dual.save(&path, false).unwrap();
    settings = Settings::read(&path).unwrap();
    assert!(!EnhancementSlot::Dual.read(&path));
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
fn enhancement_preferences_are_independent_and_survive_routine_saves() {
    let fixture = Fixture::new();
    let path = fixture.path().join("settings.json");
    let single = EnhancementSlot::Single;
    let dual = EnhancementSlot::Dual;
    assert!(!single.read(&path));
    assert!(dual.read(&path));

    for invalid_opt_in in ["null", "1", "\"true\"", "false"] {
        fs::write(
            &path,
            format!(r#"{{"enhancements":true,"single_screen_enhancements":{invalid_opt_in}}}"#),
        )
        .unwrap();
        assert!(!single.read(&path));
        assert!(dual.read(&path));
    }
    assert!(Settings::read(&path).is_none());

    dual.save(&path, false).unwrap();
    single.save(&path, true).unwrap();
    Settings {
        root: fixture.path().join("WoW Forever"),
        region: "eu".into(),
        region_selected: true,
        polestar: true,
        smart_graphics: true,
    }
    .write(&path)
    .unwrap();
    Settings::set_proton_directory(&path, Some(Path::new("/proton"))).unwrap();
    assert!(single.read(&path));
    assert!(!dual.read(&path));

    let settings = Settings::read(&path).unwrap();
    single.save(&path, false).unwrap();
    dual.save(&path, true).unwrap();
    settings.write(&path).unwrap();
    assert!(!single.read(&path));
    assert!(dual.read(&path));
}

#[test]
fn saves_and_clears_proton_without_replacing_other_profile_fields() {
    let fixture = Fixture::new();
    let profile = fixture.path().join("settings.json");
    fs::write(
        &profile,
        br#"{"game_root":"/WoW Forever","region":"eu","frame_limit":40}"#,
    )
    .unwrap();
    let directory = fixture.path().join("Steam/Proton Experimental (ARM64)");
    assert_eq!(Settings::proton_directory(&profile), None);
    Settings::set_proton_directory(&profile, Some(&directory)).unwrap();
    let mut settings = Settings::read(&profile).unwrap();
    settings.region = "us".into();
    settings.write(&profile).unwrap();
    assert_eq!(Settings::proton_directory(&profile), Some(directory));

    Settings::set_proton_directory(&profile, None).unwrap();
    let document: serde_json::Value = serde_json::from_slice(&fs::read(&profile).unwrap()).unwrap();
    assert_eq!(document["game_root"], "/WoW Forever");
    assert_eq!(document["region"], "us");
    assert_eq!(document["frame_limit"], 40);
    assert!(document.get("proton_directory").is_none());
    assert_eq!(Settings::proton_directory(&profile), None);
}

fn make_executable(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, b"#!/bin/sh\n").unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn prefers_armada_store_proton_with_or_without_the_arm64_runner() {
    let fixture = Fixture::new();
    let home = fixture.path();
    let steam = home.join(".local/share/Steam");
    let store = steam.join("compatibilitytools.d/armada-proton");
    let system = home.join("system tools");
    let cachyos = system.join("proton-cachyos-arm64");
    let runner = steam.join("steamapps/common/SteamLinuxRuntime_4-arm64/run");
    make_executable(&store.join("proton"));
    make_executable(&cachyos.join("proton"));

    let discover = || ProtonInstallations::scan(home, &system, None).unwrap();
    let runtime = discover().runtime(None).unwrap();
    assert_eq!(runtime.proton, store.join("proton"));
    assert_eq!(runtime.container, None);
    assert_eq!(
        discover().runtime(Some(&cachyos)).unwrap().proton,
        cachyos.join("proton"),
    );

    make_executable(&runner);
    assert_eq!(
        discover().directories(),
        [store.as_path(), cachyos.as_path()],
    );
    assert_eq!(
        discover().runtime(None).unwrap().proton,
        store.join("proton"),
    );

    fs::set_permissions(store.join("proton"), fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(
        discover().runtime(None).unwrap().proton,
        cachyos.join("proton"),
    );
}

#[test]
fn discovers_armada_first_and_steam_proton_with_the_arm64_runner() {
    let fixture = Fixture::new();
    let home = fixture.path();
    let steam = home.join(".local/share/Steam");
    let custom = steam.join("compatibilitytools.d");
    let common = steam.join("steamapps/common");
    let system = home.join("system tools");
    let armada = system.join("Proton-arm64-armada");
    let patched = custom.join("proton-11.0-2e-arm64-fix");
    let other = custom.join("Z-Other-Proton-ARM64EC");
    let experimental = common.join("Proton Experimental (ARM64)");
    let stable = common.join("Proton 11.0 (ARM64)");
    let newer = common.join("Proton 12.0 (ARM64)");
    let runner = common.join("SteamLinuxRuntime_4-arm64/run");
    for directory in [
        &armada,
        &patched,
        &other,
        &experimental,
        &stable,
        &newer,
        &custom.join("Proton-x86_64"),
        &custom.join(".hidden-arm64"),
        &system.join("Proton-x86_64"),
    ] {
        make_executable(&directory.join("proton"));
    }
    let non_executable = custom.join("Proton-non-executable-arm64/proton");
    fs::create_dir_all(non_executable.parent().unwrap()).unwrap();
    fs::write(non_executable, []).unwrap();

    let without_runner = ProtonInstallations::scan(home, &system, None).unwrap();
    assert_eq!(without_runner.directories(), std::slice::from_ref(&armada));
    let runtime = without_runner.runtime(None).unwrap();
    assert_eq!(runtime.proton, armada.join("proton"));
    assert_eq!(runtime.container, None);

    make_executable(&runner);
    let discover = || ProtonInstallations::scan(home, &system, None).unwrap();
    assert_eq!(
        discover().directories(),
        [&armada, &patched, &other, &experimental, &stable, &newer].map(PathBuf::as_path),
    );
    assert_eq!(
        discover().runtime(None).unwrap().proton,
        armada.join("proton")
    );
    let pinned = discover().runtime(Some(&experimental)).unwrap();
    assert_eq!(pinned.proton, experimental.join("proton"));
    assert_eq!(pinned.container, Some(runner));

    fs::remove_file(armada.join("proton")).unwrap();
    assert_eq!(
        discover().runtime(None).unwrap().proton,
        patched.join("proton")
    );
    fs::remove_file(patched.join("proton")).unwrap();
    fs::remove_file(other.join("proton")).unwrap();
    assert_eq!(
        discover().runtime(None).unwrap().proton,
        experimental.join("proton")
    );
    fs::remove_file(experimental.join("proton")).unwrap();
    let error = discover().runtime(Some(&experimental)).unwrap_err();
    assert!(error.contains(experimental.to_str().unwrap()));
    assert!(error.contains("Choose Automatic"));
    assert_eq!(
        discover().runtime(None).unwrap().proton,
        stable.join("proton")
    );
}

#[test]
fn explicit_override_takes_precedence_even_when_a_saved_version_is_missing() {
    let fixture = Fixture::new();
    let home = fixture.path();
    let system = home.join("system tools");
    let armada = system.join("Proton-arm64-armada");
    let override_directory = home.join("external tool");
    let override_path = OsStr::new("~/external tool");
    let saved = home.join("removed version");
    fs::create_dir_all(home.join(".steam/steam")).unwrap();
    make_executable(&armada.join("proton"));
    make_executable(&override_directory.join("proton"));

    let discover = |value| ProtonInstallations::scan(home, &system, Some(value)).unwrap();
    let installed = discover(override_path);
    assert!(installed.has_override());
    assert_eq!(installed.directories(), std::slice::from_ref(&armada));
    assert_eq!(
        installed.runtime(Some(&saved)).unwrap().proton,
        override_directory.join("proton"),
    );
    assert!(
        discover(OsStr::new("~/missing"))
            .runtime(Some(&armada))
            .unwrap_err()
            .contains("DSF_PROTON")
    );
    assert_eq!(
        discover(OsStr::new(""))
            .runtime(Some(&armada))
            .unwrap()
            .proton,
        armada.join("proton"),
    );
}

#[test]
fn vela_mode_defaults_off_and_survives_other_graphics_changes() {
    let fixture = Fixture::new();
    let game = fixture.game();
    let path = fixture.path().join("settings.json");
    let settings = Settings {
        root: game.root.clone(),
        region: "us".into(),
        region_selected: false,
        polestar: false,
        smart_graphics: false,
    };
    settings.write(&path).unwrap();
    let read = || LaunchPreferences::read(&path, &game.root).unwrap();
    assert!(read().selected(LaunchChoice::Vela(vela::Mode::Off)));
    let proton = fixture.path().join("Selected Proton");
    Settings::set_proton_directory(&path, Some(&proton)).unwrap();
    for mode in [vela::Mode::Enhance, vela::Mode::Cunny, vela::Mode::Off] {
        LaunchPreferences::update(&path, &game.root, LaunchChoice::Vela(mode)).unwrap();
        LaunchPreferences::update(&path, &game.root, LaunchChoice::RecommendedGraphics).unwrap();
        settings.write(&path).unwrap();
        assert!(read().selected(LaunchChoice::Vela(mode)));
        assert_eq!(read().frame_limit, Some(30));
        assert_eq!(
            Settings::proton_directory(&path).as_deref(),
            Some(proton.as_path())
        );
    }
    edit_profile(&path, |profile| {
        profile.insert("vela".into(), "unknown-mode".into());
        Ok(())
    })
    .unwrap();
    assert!(read().selected(LaunchChoice::Vela(vela::Mode::Off)));
}

#[test]
fn runs_the_arm64_game_and_applies_launch_preferences() {
    let fixture = Fixture::new();
    let game = fixture.game();
    assert_eq!(game.product, "wowf");
    assert_eq!(game.executable.file_name().unwrap(), "WOW-ARM64.EXE");
    let steam = fixture.path().join(".steam/steam");
    let patched = steam.join("compatibilitytools.d/proton-11.0-2e-arm64-fix/proton");
    let runner = steam.join("steamapps/common/SteamLinuxRuntime_4-arm64/run");
    for path in [&patched, &runner] {
        make_executable(path);
    }
    let absent_system_tools = fixture.path().join("none");
    let runtime = ProtonInstallations::scan(fixture.path(), &absent_system_tools, None)
        .unwrap()
        .runtime(None)
        .unwrap();
    let prefix = fixture.path().join("Private Prefix");
    let profile = fixture.path().join("settings.json");
    Settings {
        root: game.root.clone(),
        region: "us".into(),
        region_selected: false,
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
    let mut command = proton_command(&runtime, &game, &prefix, None, None).unwrap();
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
            Some(Default::default()),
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
        Some(Default::default()),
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
        Some(Default::default()),
    )
    .unwrap();
    assert_eq!(fs::read(&config).unwrap(), prepared);
    addons::prepare(
        &assets,
        &game,
        "eu",
        true,
        LaunchPreferences::default(),
        Some(Default::default()),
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
            Some(Default::default()),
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
    addons::prepare(
        &assets,
        &game,
        "us",
        false,
        launch,
        Some(Default::default()),
    )
    .unwrap();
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
        Some(Default::default()),
    )
    .unwrap();
    let restored = fs::read_to_string(&config).unwrap();
    assert!(restored.contains("SET worldBaseMip \"0\"\r\n"));
    assert!(restored.contains("SET RAIDworldBaseMip \"1\""));
    assert!(!journal.exists());
}

#[test]
fn render_scale_presets_keep_the_native_window_and_restore_normalized_scales() {
    let fixture = Fixture::new();
    let game = fixture.game();
    let profile = fixture.path().join("settings.json");
    fs::write(
        &profile,
        serde_json::to_vec(&serde_json::json!({
            "game_root": game.root,
            "reticle_tooltip": false,
            "unrelated_preference": "keep"
        }))
        .unwrap(),
    )
    .unwrap();
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let prepare = || prepare_for_launch(&assets, &game, "us", false, &profile, false).unwrap();
    let select = |resolution| {
        LaunchPreferences::update(
            &profile,
            &game.root,
            LaunchChoice::GameResolution(resolution),
        )
        .unwrap();
    };
    let config = game.flavor().join("WTF/Config.wtf");
    let journal = config.with_file_name(".armada-game-resolution.json");
    assert!(prepare().selected(LaunchChoice::GameResolution(GameResolution::Default)));
    assert!(!journal.exists());
    let defaults = fs::read_to_string(&config).unwrap();
    assert!(defaults.contains("SET gxMaximize \"1\"\n"));
    assert!(defaults.contains("SET gxWindowedResolution \"1920x1080\"\n"));
    let config_text = format!(
        "\u{feff}\tset GXWINDOW \"0\"  \r\nSET gxFullscreenResolution \"1920x1080\"\r\n\
         {}SET RenderScale \"0.8\"\r\n\tset RENDERSCALE \"0.7\"  \r\nSET ResampleQuality \"2\"\r\n",
        defaults.replace('\n', "\r\n"),
    );
    let config_bytes = |first, second| {
        let mut bytes = config_text
            .replace("\"0.8\"", &format!("\"{first}\""))
            .replace("\"0.7\"", &format!("\"{second}\""))
            .into_bytes();
        bytes.extend_from_slice(b"unknown \xff bytes");
        bytes
    };
    let original = config_bytes("0.8", "0.7");
    fs::write(&config, &original).unwrap();

    for (choice, saved_choice, scale, normalized) in [
        (GameResolution::P720, "720p", "0.666667", "0.6666667"),
        (GameResolution::P540, "540p", "0.5", "0.500000"),
    ] {
        select(choice);
        let preferences = prepare();
        assert!(preferences.selected(LaunchChoice::GameResolution(choice)));
        assert_eq!(preferences.vela, vela::Mode::Off);
        let saved: serde_json::Value =
            serde_json::from_slice(&fs::read(&profile).unwrap()).unwrap();
        assert_eq!(saved["game_resolution"], saved_choice);
        assert_eq!(fs::read(&config).unwrap(), config_bytes(scale, scale));
        assert!(journal.is_file());
        fs::write(&config, config_bytes(normalized, normalized)).unwrap();
    }

    select(GameResolution::Default);
    prepare();
    assert_eq!(fs::read(&config).unwrap(), original);
    assert!(!journal.exists());
    LaunchPreferences::update(&profile, &game.root, LaunchChoice::RecommendedGraphics).unwrap();
    assert_eq!(
        LaunchPreferences::read(&profile, &game.root)
            .unwrap()
            .game_resolution,
        Some(GameResolution::Default)
    );
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&profile).unwrap()).unwrap();
    assert_eq!(saved["game_resolution"], "default");
    assert_eq!(saved["unrelated_preference"], "keep");
}

#[test]
fn legacy_window_presets_recover_before_the_saved_render_scale_is_applied() {
    let fixture = Fixture::new();
    let game = fixture.game();
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let config = game.flavor().join("WTF/Config.wtf");
    let journal = config.with_file_name(".armada-game-resolution.json");
    let normal = LaunchPreferences {
        game_resolution: Some(GameResolution::Default),
        ..LaunchPreferences::default()
    };
    let preset = LaunchPreferences {
        game_resolution: Some(GameResolution::P540),
        ..normal
    };
    let prepare =
        |preferences| addons::prepare(&assets, &game, "us", false, preferences, None).unwrap();
    prepare(LaunchPreferences::default());
    let original = format!(
        "SET RenderScale \"0.7\"\n{}",
        fs::read_to_string(&config).unwrap()
    );
    let reduced = format!(
        "SET gxWindow \"1\"\nSET gxFullscreenResolution \"960x540\"\n{}",
        original
            .replace("gxMaximize \"1\"", "gxMaximize \"0\"")
            .replace(
                "gxWindowedResolution \"1920x1080\"",
                "gxWindowedResolution \"960x540\""
            )
    );
    let resized = "\tset gxWindowedResolution \"1440x900\"";
    for (applied, current, restored, selection) in [
        (true, reduced.clone(), original.clone(), preset),
        (
            false,
            reduced.replace("SET gxWindowedResolution \"960x540\"", resized),
            original.replace("SET gxWindowedResolution \"1920x1080\"", resized),
            preset,
        ),
        (false, original.clone(), original.clone(), preset),
        (true, reduced, original, normal),
    ] {
        fs::write(&config, current).unwrap();
        fs::write(
            &journal,
            format!(
                r#"{{"resolution":"540p","originals":[[],["31"],["313932307831303830"],[]],"applied":{applied}}}"#
            ),
        )
        .unwrap();

        prepare(selection);
        if selection == preset {
            assert_eq!(
                fs::read_to_string(&config).unwrap(),
                restored.replace("RenderScale \"0.7\"", "RenderScale \"0.5\"")
            );
            prepare(normal);
        }
        assert_eq!(fs::read_to_string(&config).unwrap(), restored);
        assert!(!journal.exists());
    }
}

#[test]
fn render_scale_presets_reapply_after_runtime_changes_and_preserve_edits() {
    let fixture = Fixture::new();
    let game = fixture.game();
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let config = game.flavor().join("WTF/Config.wtf");
    let journal = config.with_file_name(".armada-game-resolution.json");
    let normal = LaunchPreferences::default();
    let preset = LaunchPreferences {
        game_resolution: Some(GameResolution::P540),
        ..normal
    };
    let prepare =
        |preferences| addons::prepare(&assets, &game, "us", false, preferences, None).unwrap();
    prepare(normal);
    let original = fs::read_to_string(&config).unwrap();
    prepare(preset);
    let active = fs::read_to_string(&config).unwrap();
    let edited = active.replace("RenderScale \"0.5\"", "RenderScale \"0.6\"");

    fs::write(&config, &edited).unwrap();
    prepare(normal);
    assert_eq!(fs::read_to_string(&config).unwrap(), edited);
    assert!(!journal.exists());

    fs::write(&config, original).unwrap();
    prepare(preset);
    fs::write(&config, &edited).unwrap();
    prepare(preset);
    assert_eq!(fs::read_to_string(&config).unwrap(), active);
    prepare(normal);
    assert_eq!(fs::read_to_string(&config).unwrap(), edited);
    assert!(!journal.exists());
}

#[test]
fn render_scale_recovers_from_a_pending_apply_with_or_without_the_config_write() {
    let fixture = Fixture::new();
    let game = fixture.game();
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let config = game.flavor().join("WTF/Config.wtf");
    let journal = config.with_file_name(".armada-game-resolution.json");
    let normal = LaunchPreferences::default();
    let preset = LaunchPreferences {
        game_resolution: Some(GameResolution::P720),
        ..normal
    };
    let prepare =
        |preferences| addons::prepare(&assets, &game, "us", false, preferences, None).unwrap();
    prepare(normal);
    let original = fs::read_to_string(&config).unwrap();
    let active = format!("SET RenderScale \"0.666667\"\n{original}");

    for current in [&original, &active] {
        for selection in [normal, preset] {
            prepare(preset);
            let mut pending: serde_json::Value =
                serde_json::from_slice(&fs::read(&journal).unwrap()).unwrap();
            pending["applied"] = false.into();
            fs::write(&journal, pending.to_string()).unwrap();
            fs::write(&config, current).unwrap();

            prepare(selection);
            if selection == preset {
                assert_eq!(fs::read_to_string(&config).unwrap(), active);
                prepare(normal);
            }
            assert_eq!(fs::read_to_string(&config).unwrap(), original);
            assert!(!journal.exists());
        }
    }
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
fn launch_uses_the_smart_frame_limit_after_restoring_the_addon_with_enhancements_off() {
    let fixture = Fixture::new();
    let game = fixture.game();
    let path = fixture.path().join("settings.json");
    fs::write(
        &path,
        serde_json::json!({
            "game_root": game.root,
            "frame_limit": 40,
            "smart_mode": true,
        })
        .to_string(),
    )
    .unwrap();
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let active = game.flavor().join("Interface/AddOns");
    let parked = game
        .flavor()
        .join("Interface/.dsf-disabled-addons/foreversmartgraphics");
    fs::create_dir_all(&parked).unwrap();
    fs::write(parked.join(".dsf-addon-owner"), "foreversmartgraphics").unwrap();
    fs::write(
        parked.join("ForeverSmartGraphics.toc"),
        "## Interface: 11507",
    )
    .unwrap();

    let read = || LaunchPreferences::read(&path, &game.root).unwrap();
    assert!(!read().frame_limit_aside);
    for enhancements in [false, false, true, false] {
        let preferences =
            prepare_for_launch(&assets, &game, "us", false, &path, enhancements).unwrap();
        assert_eq!(
            preferences.frame_limit_note(),
            Some("Frame limit: set aside while smart mode is on")
        );
        assert!(read().frame_limit_aside);
        let mut command = Command::new("true");
        preferences.configure(&mut command, &game);
        assert!(command.get_envs().all(|(key, _)| key != "DXVK_FRAME_RATE"));
        assert!(!parked.exists());
        assert!(
            active
                .join("foreversmartgraphics/ForeverSmartGraphics.toc")
                .is_file()
        );
        assert_eq!(active.join("WowCompanion").is_dir(), enhancements);
    }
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
fn enhancements_park_only_bundled_addons_and_restore_legacy_catalog_folders() {
    let fixture = Fixture::new();
    let game = fixture.game();
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let prepare = |enabled: bool| {
        addons::prepare(
            &assets,
            &game,
            "us",
            false,
            LaunchPreferences::default(),
            enabled.then(Default::default),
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
    let owned = [
        ("QuestieDB", "questiedb"),
        ("ForeverSmartGraphics", "foreversmartgraphics"),
        ("Polestar", "polestar"),
        ("Spoken_Quests", "spoken"),
        ("SpokenQuestsAudioShared", "spokenquestsaudioalliance"),
    ];
    for (name, owner) in owned {
        let path = active.join(name);
        fs::create_dir(&path).unwrap();
        fs::write(path.join(".dsf-addon-owner"), owner).unwrap();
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

    fs::create_dir(&parked).unwrap();
    for name in [
        "WowCompanion",
        "Polestar",
        "Spoken_Quests",
        "SpokenQuestsAudioShared",
        "QuestieDB",
    ] {
        fs::rename(active.join(name), parked.join(name)).unwrap();
    }
    let imported = parked.join("Manners");
    fs::create_dir(&imported).unwrap();
    fs::write(imported.join(".dsf-addon-owner"), "imported").unwrap();
    let sparkles = parked.join("ForeverLootSparkles");
    let marker = fixture.path().join("sparkles-owner");
    fs::create_dir(&sparkles).unwrap();
    fs::write(&marker, "foreverlootsparkles").unwrap();
    symlink(marker, sparkles.join(".dsf-addon-owner")).unwrap();
    fs::create_dir(parked.join("QuestTrail")).unwrap();
    let linked = fixture.path().join("external");
    fs::create_dir(&linked).unwrap();
    fs::write(linked.join(".dsf-addon-owner"), "levelsmith").unwrap();
    symlink(linked, parked.join("LevelSmith")).unwrap();
    for _ in 0..2 {
        prepare(false).unwrap();
        for name in &bundled {
            assert!(!active.join(name).exists());
            assert!(parked.join(name).is_dir());
        }
        for (name, _) in owned {
            assert!(!parked.join(name).exists());
            assert_eq!(
                fs::read_to_string(active.join(name).join("keep.lua")).unwrap(),
                name
            );
        }
        for name in ["Manners", "ForeverLootSparkles", "QuestTrail", "LevelSmith"] {
            assert!(!active.join(name).exists());
            assert!(parked.join(name).symlink_metadata().is_ok());
        }
        assert_eq!(fs::read_to_string(&list).unwrap(), disabled);
        assert_eq!(fs::read_to_string(&saved).unwrap(), "keep history");
        let config = fs::read_to_string(&config).unwrap();
        assert!(config.contains("SET developerLog \"0\""));
        assert!(config.contains("SET RenderScale \"0.73\""));
    }

    for (name, _) in owned {
        fs::rename(active.join(name), parked.join(name)).unwrap();
    }
    prepare(true).unwrap();
    for name in bundled {
        assert!(active.join(name).is_dir());
    }
    for name in owned
        .into_iter()
        .map(|(name, _)| name)
        .chain(["Polestar_Nav", "UserAddon"])
    {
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
    let prepare = |enabled: bool| {
        addons::prepare(
            &assets,
            &game,
            "us",
            false,
            LaunchPreferences::default(),
            enabled.then(Default::default),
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

    let polestar = parked.join("Polestar");
    fs::create_dir(&polestar).unwrap();
    fs::write(polestar.join(".dsf-addon-owner"), "polestar").unwrap();
    fs::write(active.join("POLESTAR"), b"user's file").unwrap();
    assert_eq!(
        prepare(false).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(active.join("POLESTAR")).unwrap(), b"user's file");
    assert!(polestar.is_dir());
    assert!(active.join("WowCompanion/WowCompanion.toc").is_file());
    assert!(!parked.join("WowCompanion").exists());
    fs::remove_file(active.join("POLESTAR")).unwrap();

    prepare(false).unwrap();
    assert!(active.join("Polestar").is_dir());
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
    let prepare = |enabled: bool| {
        addons::prepare(
            &assets,
            &game,
            "us",
            false,
            LaunchPreferences::default(),
            enabled.then(Default::default),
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
    let proton = fixture.path().join("Selected Proton");
    let scale = OsStr::new("WINIT_X11_SCALE_FACTOR");
    for display in [PlayDisplay::SteamSingle, PlayDisplay::GamescopeSingle] {
        let command = companion_command(&game, &proton, &display, None, None).unwrap();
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
    let bottom = companion_command(&game, &proton, &lower, None, None).unwrap();
    assert_eq!(bottom.get_args().last(), Some(OsStr::new("gaming-mode")));
    assert!(
        bottom
            .get_envs()
            .any(|(k, v)| k == "WAYLAND_DISPLAY"
                && v == Some(OsStr::new("/run/gamescope-secondary")))
    );
    let desktop = companion_command(&game, &proton, &PlayDisplay::Companion, None, None).unwrap();
    assert!(!desktop.get_args().any(|arg| arg == "--display"));
    for command in [bottom, desktop] {
        assert!(!command.get_envs().any(|(key, _)| key == scale));
        assert!(
            command
                .get_envs()
                .any(|(key, value)| { key == "DSF_PROTON" && value == Some(proton.as_os_str()) })
        );
    }
}

#[test]
fn companion_receives_the_status_path_and_mode_only_for_a_managed_vela_request() {
    use clap::Parser;

    let fixture = Fixture::new();
    let game = fixture.game();
    let status = vela::StatusFile {
        path: fixture.path().join("vela session/npusr.status.json"),
        mode: vela::Mode::Cunny,
    };
    let proton = fixture.path().join("Selected Proton");
    for request in [None, Some(&status)] {
        let command =
            companion_command(&game, &proton, &PlayDisplay::Companion, None, request).unwrap();
        assert!(
            command
                .get_envs()
                .any(|(key, value)| { key == "DSF_PROTON" && value == Some(proton.as_os_str()) })
        );
        let options = crate::Options::try_parse_from(
            std::iter::once(command.get_program()).chain(command.get_args()),
        )
        .unwrap();
        assert_eq!(
            options.session_vela_status.as_ref(),
            request.map(|status| &status.path)
        );
        assert_eq!(options.session_vela_mode, request.map(|status| status.mode));
        assert!(
            !command
                .get_envs()
                .any(|(key, _)| key.to_string_lossy().starts_with("VELA_"))
        );
    }
}

#[test]
fn play_applies_spoken_options_before_loading_interact() {
    let fixture = Fixture::new();
    let game = fixture.game();
    let profile = fixture.path().join("settings.json");
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let prepare = || prepare_for_launch(&assets, &game, "us", false, &profile, true).unwrap();
    let installed = game.flavor().join("Interface/AddOns/WowCompanionInteract");
    let options = installed.join("SpokenOptions.lua");
    prepare();
    let toc = fs::read_to_string(installed.join("WowCompanionInteract.toc")).unwrap();
    assert!(toc.contains("SpokenOptions.lua\nInteract.lua"));
    assert!(
        fs::read_to_string(&options)
            .unwrap()
            .contains("close = true, accept = false")
    );
    fs::write(
        profile.with_file_name("addon-options.json"),
        br#"{"spoken.stop_close":false,"spoken.stop_accept":true}"#,
    )
    .unwrap();
    prepare();
    assert!(
        fs::read_to_string(&options)
            .unwrap()
            .contains("close = false, accept = true")
    );
}
