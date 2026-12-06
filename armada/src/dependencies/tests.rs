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
