use std::cmp::Ordering;
use std::io::Write;
use std::os::unix::fs::symlink;

use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::*;

fn game(root: &Path) -> Game {
    let flavor = root.join("_forever_");
    fs::create_dir(&flavor).unwrap();
    fs::create_dir(root.join("Data")).unwrap();
    fs::write(root.join(".build.info"), "Product!STRING:0\nwowf\n").unwrap();
    fs::write(flavor.join("Wow-arm64.exe"), "").unwrap();
    game_at(root).unwrap().unwrap()
}

fn archive(path: &Path, files: &[(&str, &str)]) {
    let mut zip = ZipWriter::new(File::create(path).unwrap());
    for (name, data) in files {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

#[test]
fn reviewed_imports_preserve_collisions_and_back_up_only_owned_folders() {
    let temp = tempfile::tempdir().unwrap();
    let game = game(temp.path());
    let addons = game.flavor().join("Interface/AddOns");
    fs::create_dir_all(addons.join("sHARED")).unwrap();
    fs::write(addons.join("sHARED/keep"), "existing").unwrap();
    let saved = game.flavor().join("WTF/Account/A/SavedVariables");
    fs::create_dir_all(&saved).unwrap();
    fs::write(saved.join("One.lua"), "user settings").unwrap();
    let source = temp.path().join("selected.zip");
    archive(
        &source,
        &[
            (
                "outer/One/One_Forever.toc",
                "## Title: |cffffaa00First|r\n## Version: 1.2\n## Interface: 16001\n",
            ),
            ("outer/One/main.lua", "-- original"),
            ("outer/Shared/Shared.toc", "## Interface: 16001\n"),
            (
                "outer/Blizzard_Test/Blizzard_Test.toc",
                "## Interface: 16001\n",
            ),
        ],
    );
    let review = Review::read(&game, vec![source.clone()]).unwrap();
    assert!(review.errors.is_empty());
    let one = review
        .candidates
        .iter()
        .find(|entry| entry.name == "One")
        .unwrap();
    assert_eq!(one.manifest.title, "First");
    assert_eq!(one.manifest.version, "1.2");
    assert!(one.manifest.compatible);
    assert_eq!(
        review
            .candidates
            .iter()
            .filter(|entry| entry.blocked.is_some())
            .count(),
        2
    );
    assert!(!addons.join("One").exists());

    archive(
        &source,
        &[("Different/Different.toc", "## Title: Replacement")],
    );
    review.install(&game).unwrap();
    assert_eq!(
        fs::read_to_string(addons.join("One/main.lua")).unwrap(),
        "-- original"
    );
    assert_eq!(
        fs::read_to_string(addons.join("sHARED/keep")).unwrap(),
        "existing"
    );
    assert!(!addons.join("Blizzard_Test").exists());
    assert_eq!(Inventory::read(&game).unwrap().imports[0].name, "One");
    assert!(Removal::Imported("sHARED".into()).remove(&game).is_err());
    Removal::Imported("One".into()).remove(&game).unwrap();
    assert!(!addons.join("One").exists());
    let backup = fs::read_dir(&addons)
        .unwrap()
        .flatten()
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".dsf-backup-")
        })
        .unwrap();
    assert_eq!(
        fs::read_to_string(backup.path().join("One/main.lua")).unwrap(),
        "-- original"
    );
    assert_eq!(
        fs::read_to_string(saved.join("One.lua")).unwrap(),
        "user settings"
    );
}

#[test]
fn import_rechecks_destinations_and_rejects_symlinked_game_directories() {
    let temp = tempfile::tempdir().unwrap();
    let game = game(temp.path());
    let source = temp.path().join("race.zip");
    archive(&source, &[("One/One.toc", ""), ("Two/Two.toc", "")]);
    let review = Review::read(&game, vec![source.clone()]).unwrap();
    let addons = game.flavor().join("Interface/AddOns");
    fs::create_dir(addons.join("tWO")).unwrap();
    assert_eq!(
        review.install(&game).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert!(!addons.join("One").exists());
    drop(review);
    let moved = temp.path().join("outside");
    fs::rename(&addons, &moved).unwrap();
    symlink(&moved, &addons).unwrap();
    assert!(Review::read(&game, vec![source]).is_err());
}

#[test]
fn archive_boundaries_reject_unsafe_names_types_and_limits() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("bad.zip");
    let cancel = AtomicBool::new(false);
    let reject = || {
        assert!(
            Archive::open(
                &path,
                MAX_IMPORT_BYTES,
                MAX_UNPACKED_BYTES,
                MAX_IMPORT_ENTRIES,
                &cancel
            )
            .is_err()
        );
    };
    for names in [
        ["Misc/Okay.txt", "Misc/COM1.txt"],
        ["Misc/Okay.txt", "Misc/.dsf-addon-owner"],
        ["Misc/Okay.txt", "misc/Conflict.txt"],
        ["Misc", "Misc/Child"],
    ] {
        archive(&path, &[(names[0], "data"), (names[1], "data")]);
        reject();
    }
    for (original, rejected) in [
        ("Misc/zz/escaped", "Misc/../escaped"),
        ("Misc/Okax.txt", "Misc/Okay.txt"),
    ] {
        archive(&path, &[("Misc/Okay.txt", "data"), (original, "data")]);
        // ZipWriter disallows duplicate names. Change both headers in the fixture.
        let mut bytes = fs::read(&path).unwrap();
        let offsets: Vec<_> = bytes
            .windows(original.len())
            .enumerate()
            .filter_map(|(index, name)| (name == original.as_bytes()).then_some(index))
            .collect();
        for offset in offsets {
            bytes[offset..offset + original.len()].copy_from_slice(rejected.as_bytes());
        }
        fs::write(&path, bytes).unwrap();
        reject();
    }
    let mut zip = ZipWriter::new(File::create(&path).unwrap());
    zip.add_symlink("Misc/linked", "../elsewhere", SimpleFileOptions::default())
        .unwrap();
    zip.finish().unwrap();
    reject();
    archive(&path, &[("One/One.toc", "longer than limit")]);
    for (compressed, expanded, entries) in [(1, 100, 1), (1000, 1, 1), (1000, 100, 0)] {
        assert!(Archive::open(&path, compressed, expanded, entries, &cancel).is_err());
    }
}

#[test]
fn catalog_pins_match_upstream_1050() {
    assert_eq!(MANNERS.version, "1.15.25");
    assert_eq!(MANNERS.size, 20_661_874);
    assert_eq!(
        MANNERS.sha256,
        "212bc5e01c5baa97f912b3a338b33bcdf034535d83caba4c4cab42ab4b3470a5"
    );
    assert_eq!(
        MANNERS.url,
        "https://github.com/fpsacha/Manners/releases/download/v1.15.25/Manners-v1.15.25.zip"
    );

    assert_eq!(SPARKLES.version, "2.2.0");
    assert_eq!(SPARKLES.size, 28_288);
    assert_eq!(
        SPARKLES.sha256,
        "b546e46b0bc1c70c6bfd506678f1ac7e82fe1be8814e0aeba9d06d7fac437aec"
    );
    assert_eq!(
        SPARKLES.url,
        "https://github.com/svengabr/ForeverLootSparkles/releases/download/v2.2.0/ForeverLootSparkles-v2.2.0-forever.zip"
    );

    assert_eq!(LEVELSMITH.version, "1.13.0");
    assert_eq!(
        LEVELSMITH.folders,
        &["LevelSmith", "LevelSmith_DSForever"][..]
    );
    assert_eq!(LEVELSMITH.size, 144_548);
    assert_eq!(
        LEVELSMITH.sha256,
        "aa8f5d9d1891ff42824314a9e50d5c06de364b0eefab50c5b159158d64b3968b"
    );
    assert_eq!(
        LEVELSMITH.url,
        "https://github.com/tsnider92/LevelSmith/releases/download/1.13.0/LevelSmith-DSForever-1.13.0.zip"
    );

    assert_eq!(QUESTTRAIL.version, "3.2.1");
    assert_eq!(QUESTTRAIL.folders, &["QuestTrail"][..]);
    assert_eq!(QUESTTRAIL.size, 7_656_314);
    assert_eq!(
        QUESTTRAIL.sha256,
        "3e1c72b7a159d2d895d8bee46c059d49c02fe0d54e3098b4abe5342fd98ad8b2"
    );
    assert_eq!(
        QUESTTRAIL.url,
        "https://mediafilez.forgecdn.net/files/9234/965/QuestTrail-3.2.1.zip"
    );

    assert!(std::ptr::eq(PACKAGES[5], &LEVELSMITH));
    assert!(std::ptr::eq(PACKAGES[6], &QUESTTRAIL));
    assert_eq!(PACKAGES.len(), 7);
}

#[test]
fn addon_options_round_trip_and_keep_defaults() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("addon-options.json");
    let stop_close = &SPOKEN.options[0];
    let stop_accept = &SPOKEN.options[1];

    let mut options = Options::default();
    assert!(options.get(&SPOKEN, stop_close));
    assert!(!options.get(&SPOKEN, stop_accept));
    options.set(&SPOKEN, stop_close, false);
    options.set(&SPOKEN, stop_accept, true);
    options.write(&path).unwrap();

    let read = Options::read(&path).unwrap();
    assert!(!read.get(&SPOKEN, stop_close));
    assert!(read.get(&SPOKEN, stop_accept));
    let missing = Options::read(&temp.path().join("none.json")).unwrap();
    assert!(missing.get(&SPOKEN, stop_close));
}

#[test]
fn backup_cap_keeps_newest_two_per_addon_and_leaves_young_and_unmanaged_alone() {
    let temp = tempfile::tempdir().unwrap();
    let game = game(temp.path());
    let directory = Directory::open(game.flavor(), true).unwrap();
    let addons = directory.path();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let make = |name: String| fs::create_dir(addons.join(name)).unwrap();

    make(format!(".dsf-backup-Manners-{}", now - 300_000)); // oldest: gone
    make(format!(".dsf-backup-Manners-{}", now - 200_000)); // kept
    make(format!(".dsf-backup-Manners-{}", now - 100_000)); // kept
    make(format!(".dsf-backup-Polestar-{}", now - 300_000)); // under the cap: kept
    make(format!(".dsf-backup-Polestar-{}", now - 10)); // young: kept
    make(".dsf-backup-Notours".into()); // not our shape: ignored
    fs::write(
        addons.join(format!(".dsf-backup-Spoken-{}", now - 300_000)),
        "file",
    )
    .unwrap();

    let deleted = directory.cap_backups().unwrap();
    assert_eq!(
        deleted,
        vec![format!(".dsf-backup-Manners-{}", now - 300_000)]
    );
    assert!(
        !addons
            .join(format!(".dsf-backup-Manners-{}", now - 300_000))
            .exists()
    );
    assert!(
        addons
            .join(format!(".dsf-backup-Manners-{}", now - 200_000))
            .is_dir()
    );
    assert!(
        addons
            .join(format!(".dsf-backup-Manners-{}", now - 100_000))
            .is_dir()
    );
    assert!(addons.join(".dsf-backup-Notours").is_dir());
}

#[test]
fn version_order_is_numeric_and_prereleases_rank_below_plain() {
    assert_eq!(version_compare("1.10", "1.2"), Ordering::Greater);
    assert_eq!(version_compare("1.2.0", "1.2"), Ordering::Equal);
    assert_eq!(version_compare("1.2.0-beta.1", "1.2.0"), Ordering::Less);
    assert_eq!(
        version_compare("1.2.0-rc.2", "1.2.0-beta.9"),
        Ordering::Greater
    );
}

#[test]
fn update_check_picks_the_newest_plain_release_on_the_package_track() {
    let digest = format!("sha256:{}", "ab".repeat(32));
    let releases = serde_json::json!([
        {
            "draft": false,
            "prerelease": false,
            "tag_name": "v1.15.25",
            "assets": [{
                "name": "Manners-v1.15.25.zip",
                "digest": digest.clone(),
                "size": MANNERS.size,
                "browser_download_url": "https://example.invalid/1.15.25"
            }]
        },
        {
            "draft": false,
            "prerelease": true,
            "tag_name": "v1.16.0-beta.1",
            "assets": []
        },
        {
            "draft": false,
            "prerelease": false,
            "tag_name": "v1.15.26",
            "assets": [{
                "name": "Manners-v1.15.26.zip",
                "digest": digest,
                "size": MANNERS.size + 1_000,
                "browser_download_url": "https://example.invalid/1.15.26"
            }]
        }
    ]);
    let release = pick_release(&MANNERS, &releases).unwrap();
    assert_eq!(release.version, "1.15.26");
    assert_eq!(
        release.notice(&MANNERS),
        "A newer version is out: Manners 1.15.26 (you have 1.15.25)."
    );
}

#[test]
fn managed_repair_preserves_matching_external_folders() {
    let temp = tempfile::tempdir().unwrap();
    let game = game(temp.path());
    let directory = Directory::open(game.flavor(), true).unwrap();
    let package = &POLESTAR;
    let path = directory.path().join("Polestar");
    fs::create_dir(&path).unwrap();
    fs::write(
        path.join("Polestar.toc"),
        format!("## Version: {}", package.version),
    )
    .unwrap();
    let owned = Installed::read(package, &directory, &directory.index().unwrap());
    assert!(owned.installable(package));
    assert!(!owned.missing.contains(&"Polestar"));
    assert!(owned.owned.is_empty());

    fs::write(path.join("Polestar.toc"), "## Version: different").unwrap();
    let owned = Installed::read(package, &directory, &directory.index().unwrap());
    assert!(!owned.installable(package));
    assert!(Removal::Managed(package).remove(&game).is_err());
    assert!(path.is_dir());
}

#[test]
fn managed_folders_remain_protected_until_play_restores_parked_addons() {
    let temp = tempfile::tempdir().unwrap();
    let game = game(temp.path());
    let interface = game.flavor().join("Interface");
    let parked = interface.join(".dsf-disabled-addons/foreversmartgraphics");
    let active = interface.join("AddOns/ForeverSmartGraphics");
    fs::create_dir_all(&parked).unwrap();
    fs::write(parked.join(".dsf-addon-owner"), "foreversmartgraphics").unwrap();
    fs::write(parked.join("settings.lua"), "original").unwrap();

    assert!(Inventory::read(&game).unwrap().is_parked(&SMART_GRAPHICS));
    let retry = AtomicBool::new(false);
    assert!(
        install_package(game.flavor(), &SMART_GRAPHICS, &retry, &|_| {
            panic!("the parked add-on must not reach download")
        })
        .is_err()
    );
    assert!(!active.exists());

    fs::create_dir_all(&active).unwrap();
    fs::write(active.join(".dsf-addon-owner"), "foreversmartgraphics").unwrap();
    assert!(Removal::Managed(&SMART_GRAPHICS).remove(&game).is_err());
    assert!(active.is_dir());
    assert_eq!(
        fs::read_to_string(parked.join("settings.lua")).unwrap(),
        "original"
    );

    fs::remove_dir_all(active.parent().unwrap()).unwrap();
    reconcile_launch_addons(game.flavor(), &BTreeSet::new(), false).unwrap();
    let inventory = Inventory::read(&game).unwrap();
    assert!(!inventory.is_parked(&SMART_GRAPHICS));
    assert_eq!(inventory.package(&SMART_GRAPHICS), PackageState::Owned);
}

#[test]
fn first_run_handles_optional_install_preferences_without_addons() {
    let temp = tempfile::tempdir().unwrap();
    let game = game(temp.path());
    let cancelled = AtomicBool::new(true);
    let progress = |_: &str| panic!("a cancelled launch must not download add-ons");

    install_dependencies(game.flavor(), false, false, false, &cancelled, progress).unwrap();
    for (polestar, smart_graphics) in [(true, false), (false, true)] {
        assert_eq!(
            install_dependencies(
                game.flavor(),
                polestar,
                smart_graphics,
                false,
                &cancelled,
                progress
            ),
            Err("Add-on download cancelled".to_owned())
        );
    }
    assert!(!game.flavor().join("Interface").exists());
}
