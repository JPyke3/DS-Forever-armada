use std::collections::HashMap;
use std::fs;
use std::io::{Cursor, Write};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use flate2::Compression;
use flate2::write::ZlibEncoder;

use super::http::{FetchError, Span, Spool, Transport};
use super::{
    Cancellation, Error, Key, UpdateCheck, check_update, http, invalid, run, tact,
    validate_managed_install,
};

const EXE: &str = "_forever_/Wow-arm64.exe";
const DLL: &str = "_forever_/Utils/Voice.dll";
const MARK: &str = "Windows arm64 enUS US";
const CDN: &str = "https://mirrora.test/tpr/wow/";
const SECOND: &str = "https://mirrorb.test/tpr/wow/";

fn raw(data: &[u8]) -> Vec<u8> {
    let mut stream = b"BLTE\0\0\0\0Z".to_vec();
    stream.extend(compressed(data));
    stream
}

fn compressed(data: &[u8]) -> Vec<u8> {
    let mut stream = ZlibEncoder::new(Vec::new(), Compression::fast());
    stream.write_all(data).unwrap();
    stream.finish().unwrap()
}

fn chunked(parts: &[(bool, &[u8])]) -> (Key, Vec<u8>) {
    let mut header = b"BLTE".to_vec();
    header.extend_from_slice(&(12 + parts.len() as u32 * 24).to_be_bytes());
    header.extend_from_slice(&(0x0f00_0000 | parts.len() as u32).to_be_bytes());
    let mut payload = Vec::new();
    for &(plain, data) in parts {
        let mut block = vec![if plain { b'N' } else { b'Z' }];
        if plain {
            block.extend_from_slice(data);
        } else {
            block.extend(compressed(data));
        }
        header.extend_from_slice(&(block.len() as u32).to_be_bytes());
        header.extend_from_slice(&(data.len() as u32).to_be_bytes());
        header.extend_from_slice(&Key::digest(&block).0);
        payload.extend(block);
    }
    let encoding = Key::digest(&header);
    header.extend(payload);
    (encoding, header)
}

fn install_manifest(entries: &[(&str, &[u8], &str)]) -> Vec<u8> {
    let tags = [
        ("Windows", 1u16),
        ("arm64", 2),
        ("x86_64", 2),
        ("enUS", 3),
        ("US", 4),
        ("EU", 4),
        ("speech", 5),
        ("text", 5),
    ];
    let mut manifest = b"IN\x01\x10".to_vec();
    manifest.extend_from_slice(&(tags.len() as u16).to_be_bytes());
    manifest.extend_from_slice(&(entries.len() as u32).to_be_bytes());
    for (tag, group) in tags {
        manifest.extend_from_slice(tag.as_bytes());
        manifest.push(0);
        manifest.extend_from_slice(&group.to_be_bytes());
        let mut mask = vec![0; entries.len().div_ceil(8)];
        for (index, (_, _, selected)) in entries.iter().enumerate() {
            if selected.split_whitespace().any(|value| value == tag) {
                mask[index / 8] |= 0x80 >> (index % 8);
            }
        }
        manifest.extend(mask);
    }
    for (name, data, _) in entries {
        manifest.extend_from_slice(name.as_bytes());
        manifest.push(0);
        manifest.extend_from_slice(&Key::digest(data).0);
        manifest.extend_from_slice(&(data.len() as u32).to_be_bytes());
    }
    manifest
}

fn encoding_table(objects: &[(Key, u64, Key)]) -> Vec<u8> {
    let mut objects = objects.to_vec();
    objects.sort_unstable();
    let mut page = Vec::new();
    for (content, size, encoding) in &objects {
        page.push(1);
        page.extend_from_slice(&size.to_be_bytes()[3..]);
        page.extend_from_slice(&content.0);
        page.extend_from_slice(&encoding.0);
    }
    page.resize(1024, 0);
    let mut data = b"EN\x01\x10\x10\0\x01\0\x01".to_vec();
    data.extend_from_slice(&1u32.to_be_bytes());
    data.extend_from_slice(&[0; 9]);
    data.extend_from_slice(&objects[0].0.0);
    data.extend_from_slice(&Key::digest(&page).0);
    data.extend(page);
    data
}

fn archive_index(encoding: Key, size: u32, offset: u32) -> (Key, Vec<u8>) {
    let mut block = encoding.0.to_vec();
    block.extend_from_slice(&size.to_be_bytes());
    block.extend_from_slice(&offset.to_be_bytes());
    block.resize(1024, 0);
    let mut toc = encoding.0.to_vec();
    toc.extend_from_slice(&Key::digest(&block).0[..8]);
    let mut footer = Key::digest(&toc).0[..8].to_vec();
    footer.extend_from_slice(&[1, 0, 0, 1, 4, 4, 16, 8]);
    footer.extend_from_slice(&1u32.to_le_bytes());
    footer.extend_from_slice(b"checksum");
    let key = Key::digest(&footer);
    block.extend(toc);
    block.extend(footer);
    (key, block)
}

struct Fixture {
    objects: HashMap<String, Vec<u8>>,
    requests: Mutex<Vec<String>>,
    manifest: Key,
    executable: Key,
    archive: Key,
}

fn path(kind: &str, key: &str) -> String {
    format!("{kind}/{}/{}/{key}", &key[..2], &key[2..4])
}

impl Fixture {
    fn new(version: &str, exe: &[u8], dll: &[u8], extra: &[(&str, &[u8], &str)]) -> Self {
        let mut entries: Vec<(&str, &[u8], &str)> = vec![
            ("Wow-arm64.exe", exe, "Windows arm64 enUS US EU text"),
            ("Utils\\Voice.dll", dll, "Windows arm64 enUS US EU speech"),
            ("Wow.exe", b"AMD64", "Windows x86_64 enUS US EU speech"),
        ];
        entries.extend_from_slice(extra);
        let exe_blte = raw(exe);
        let executable = Key::digest(&exe_blte);
        let (dll_key, dll_blte) = chunked(&[(true, dll)]);
        let prefix = b"An earlier client file";
        let (archive, index) = archive_index(dll_key, dll_blte.len() as u32, prefix.len() as u32);
        let mut archive_bytes = prefix.to_vec();
        archive_bytes.extend(dll_blte);
        archive_bytes.extend_from_slice(b"A later client file");
        let mut objects = HashMap::new();
        let mut add = |kind: &str, key: &str, data: Vec<u8>| {
            for base in [CDN, SECOND] {
                objects.insert(format!("{base}{}", path(kind, key)), data.clone());
            }
        };
        add("data", &executable.to_string(), exe_blte);
        add("data", &archive.to_string(), archive_bytes);
        add("data", &format!("{archive}.index"), index);

        let install = install_manifest(&entries);
        let cut = install.len() / 2;
        let (manifest, manifest_blte) =
            chunked(&[(false, &install[..cut]), (true, &install[cut..])]);
        add("data", &manifest.to_string(), manifest_blte);

        let table = encoding_table(&[
            (Key::digest(exe), exe.len() as u64, executable),
            (Key::digest(dll), dll.len() as u64, dll_key),
        ]);
        let (encoding, table_blte) = chunked(&[(true, &table[..64]), (false, &table[64..])]);
        add("data", &encoding.to_string(), table_blte);

        let build_config = format!(
            "install = {} {manifest}\nencoding = {} {encoding}\n",
            Key::digest(&install),
            Key::digest(&table)
        )
        .into_bytes();
        let cdn_config =
            format!("archives = {archive}\narchive-group = {}\n", "a".repeat(32)).into_bytes();
        let build = Key::digest(&build_config);
        let cdn = Key::digest(&cdn_config);
        add("config", &build.to_string(), build_config);
        add("config", &cdn.to_string(), cdn_config);
        for host in ["us", "eu"] {
            let base = format!("https://{host}.version.battle.net/v2/products/wowf");
            objects.insert(format!("{base}/versions"), format!(
                "Region!STRING:0|BuildConfig!HEX:16|CDNConfig!HEX:16|VersionsName!STRING:0\n## seqn = 1\nus|{build}|{cdn}|{version}\neu|{build}|{cdn}|{version}\n"
            ).into_bytes());
            objects.insert(format!("{base}/cdns"), b"Name!STRING:0|Path!STRING:0|Hosts!STRING:0\nus|tpr/wow|mirrora.test mirrorb.test\neu|tpr/wow|mirrora.test mirrorb.test\n".to_vec());
        }
        Self {
            objects,
            requests: Mutex::new(Vec::new()),
            manifest,
            executable,
            archive,
        }
    }

    fn old_manifest(&mut self, old: &Self) {
        for base in [CDN, SECOND] {
            let url = format!("{base}{}", path("data", &old.manifest.to_string()));
            self.objects.insert(url.clone(), old.objects[&url].clone());
        }
    }

    fn run(
        &self,
        root: &Path,
        update: bool,
        cancel: &AtomicBool,
        progress: impl Fn(&str),
    ) -> super::Result<()> {
        run(root, " US ", update, cancel, &progress, self)
    }
}

impl Transport for Fixture {
    fn get(
        &self,
        url: &str,
        out: &mut dyn Spool,
        limit: u64,
        span: Option<Span>,
        cancel: &Cancellation<'_>,
    ) -> Result<(), FetchError> {
        cancel.check()?;
        self.requests.lock().unwrap().push(url.to_owned());
        let data = self.objects.get(url).ok_or(FetchError::Missing(404))?;
        let data = span.map_or(data.as_slice(), |span| {
            &data[span.offset as usize..(span.offset + span.length) as usize]
        });
        assert!(data.len() as u64 <= limit);
        out.write_all(data)?;
        out.rewind()?;
        Ok(())
    }
}

#[test]
fn china_prefers_local_tables_and_keeps_the_cn_build_and_cdn_on_fallback() {
    const CHINA: &str = "https://cn.version.battlenet.com.cn/v2/products/wowf";
    const GLOBAL: &str = "https://us.version.battle.net/v2/products/wowf";
    let requested = AtomicBool::new(false);
    let cancel = Cancellation::new(&requested);
    let key = Key::digest(b"cn build").to_string();
    let cdn = Key::digest(b"cn cdn");
    let object = format!("https://cn.test/tpr/wow/{}", path("config", &key));
    for base in [CHINA, GLOBAL] {
        let mut fixture = Fixture::new("1.60.1.70959", b"exe", b"dll", &[]);
        fixture.objects.insert(object.clone(), b"cn build".to_vec());
        let versions = format!("{base}/versions");
        let cdns = format!("{base}/cdns");
        let mut builds = fixture.objects[&format!("{GLOBAL}/versions")].clone();
        builds.extend_from_slice(format!("cn|{key}|{cdn}|1.60.1.70960\n").as_bytes());
        fixture.objects.insert(versions.clone(), builds);
        fixture.objects.insert(
            cdns.clone(),
            b"Name|Path|Hosts|Servers\nus|tpr/wow|us.test|\n\
              cn|tpr/wow|cn.test|http://cn.test/ https://cn.test/?maxhosts=4\n"
                .to_vec(),
        );

        let build = http::target(&fixture, "cn", &cancel).unwrap();
        assert_eq!(build.region, "cn");
        assert_eq!(build.build.to_string(), key);
        let bytes = http::Cdn::new(&fixture, &build, &cancel)
            .bytes("config", &key, 100, None, |_| Ok(()))
            .unwrap();
        assert_eq!(bytes, b"cn build");
        let mut expected = Vec::new();
        if base == GLOBAL {
            expected.push(format!("{CHINA}/versions"));
        }
        expected.extend([versions, cdns, object.clone()]);
        assert_eq!(*fixture.requests.lock().unwrap(), expected);
    }
    let fixture = Fixture::new("1.60.1.70959", b"exe", b"dll", &[]);
    assert!(http::target(&fixture, "cn", &cancel).is_err());
}

#[test]
fn native_regions_never_query_china_for_patch_tables() {
    let requested = AtomicBool::new(false);
    let cancel = Cancellation::new(&requested);
    let mut fixture = Fixture::new("1.60.1.70959", b"exe", b"dll", &[]);
    fixture.objects.clear();
    for region in ["us", "eu", "kr", "tw"] {
        assert!(http::target(&fixture, region, &cancel).is_err());
        let mut requests = fixture.requests.lock().unwrap();
        assert_eq!(
            *requests,
            [
                "https://us.version.battle.net/v2/products/wowf/versions",
                "https://eu.version.battle.net/v2/products/wowf/versions",
            ]
        );
        requests.clear();
    }
}

#[test]
fn install_verifies_mirrors_and_reads_archived_files() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let wow = b"Windows ARM64 client".repeat(8192);
    let dll = b"Windows ARM64 utility";
    let mut fixture = Fixture::new("1.60.1.70959", &wow, dll, &[]);
    let executable = path("data", &fixture.executable.to_string());
    fixture
        .objects
        .insert(format!("{CDN}{executable}"), b"corrupt".to_vec());
    fixture
        .run(root, false, &AtomicBool::new(false), |_| {})
        .unwrap();

    assert_eq!(fs::read(root.join(EXE)).unwrap(), wow);
    assert_eq!(fs::read(root.join(DLL)).unwrap(), dll);
    assert!(!root.join("_forever_/Wow.exe").exists());
    assert_eq!(fs::read(root.join(".ds-streamed")).unwrap(), b"");
    assert!(
        fs::read_to_string(root.join(".build.info"))
            .unwrap()
            .contains("1.60.1.70959")
    );
    assert!(
        root.join(format!("Data/indices/{}.index", fixture.archive))
            .is_file()
    );
    assert!(
        fixture
            .requests
            .lock()
            .unwrap()
            .contains(&format!("{SECOND}{executable}"))
    );
    fixture.requests.lock().unwrap().clear();

    fixture
        .run(root, false, &AtomicBool::new(false), |_| {})
        .unwrap();
    let requests = fixture.requests.lock().unwrap();
    let archive_index = format!("{}.index", fixture.archive);
    assert!(
        !requests
            .iter()
            .any(|url| url.ends_with(&executable) || url.ends_with(&archive_index))
    );
}

#[test]
fn read_only_update_check_compares_build_keys_and_never_offers_a_downgrade() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("game");
    let first = Fixture::new("1.60.1.70959", b"old wow", b"old dll", &[]);
    let cancel = AtomicBool::new(false);
    assert!(check_update(&root, "us", &cancel, &first, None, || {}).is_err());
    assert!(!root.exists());
    first.run(&root, false, &cancel, |_| {}).unwrap();
    let original = fs::read(root.join(".build.info")).unwrap();
    first.requests.lock().unwrap().clear();
    validate_managed_install(&root).unwrap();
    let UpdateCheck::Current(checked) =
        check_update(&root, "us", &cancel, &first, None, || {}).unwrap()
    else {
        panic!("expected the installed build to be current");
    };
    let UpdateCheck::Current(checked) =
        check_update(&root, "us", &cancel, &first, Some(checked), || {}).unwrap()
    else {
        panic!("expected the same build to remain current");
    };
    assert_eq!(first.requests.lock().unwrap().len(), 2);
    let changed = Fixture::new("1.60.1.70959", b"new wow", b"new dll", &[]);
    assert!(matches!(
        check_update(&root, "US", &cancel, &changed, None, || {}).unwrap(),
        UpdateCheck::Available(version) if version == "1.60.1.70959"
    ));
    let older = Fixture::new("1.59.10.99999", b"newer bytes", b"newer dll", &[]);
    assert!(matches!(
        check_update(&root, "us", &cancel, &older, None, || {}).unwrap(),
        UpdateCheck::Current(_)
    ));
    assert!(matches!(
        check_update(&root, "eu", &cancel, &first, None, || {}).unwrap(),
        UpdateCheck::Unavailable(_)
    ));
    assert_eq!(first.requests.lock().unwrap().len(), 2);
    assert_eq!(fs::read(root.join(".build.info")).unwrap(), original);
    assert_eq!(fs::read(root.join(EXE)).unwrap(), b"old wow");

    fs::create_dir(root.join(".dsf-update")).unwrap();
    assert!(validate_managed_install(&root).is_err());
    assert!(check_update(&root, "us", &cancel, &first, Some(checked), || {}).is_err());
    assert!(root.join(".dsf-update").is_dir());
    assert_eq!(first.requests.lock().unwrap().len(), 2);
}

#[test]
fn cancelled_update_keeps_old_client_and_retry_updates_only_owned_files() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let first = Fixture::new("1.60.1.70959", b"old wow", b"old dll", &[]);
    let cancel = AtomicBool::new(false);
    first.run(root, false, &cancel, |_| {}).unwrap();
    let record = fs::read(root.join(".build.info")).unwrap();
    let user = root.join("_forever_/Utils/local.ini");
    fs::write(&user, b"settings").unwrap();
    fs::rename(root.join(DLL), root.join("_forever_/Utils/voice.DLL")).unwrap();

    let new_dll = b"new dll";
    let mut second = Fixture::new(
        "1.60.1.70960",
        b"new wow",
        new_dll,
        &[("New.dll", new_dll, &format!("{MARK} text"))],
    );
    second.old_manifest(&first);
    let cancelled = second.run(root, true, &cancel, |message| {
        if message.starts_with("Saving") {
            cancel.store(true, Ordering::Relaxed);
        }
    });
    assert!(matches!(cancelled, Err(Error::Cancelled)));
    assert_eq!(fs::read(root.join(EXE)).unwrap(), b"old wow");
    assert_eq!(fs::read(root.join(".build.info")).unwrap(), record);
    assert!(!root.join(".dsf-update").exists());
    assert!(!root.join("_forever_/New.dll").exists());

    cancel.store(false, Ordering::Relaxed);
    second.run(root, true, &cancel, |_| {}).unwrap();
    assert_eq!(fs::read(root.join(EXE)).unwrap(), b"new wow");
    assert_eq!(
        fs::read(root.join("_forever_/Utils/voice.DLL")).unwrap(),
        new_dll
    );
    assert_eq!(fs::read(root.join("_forever_/New.dll")).unwrap(), new_dll);
    assert_eq!(fs::read(user).unwrap(), b"settings");
    assert_ne!(fs::read(root.join(".build.info")).unwrap(), record);
    assert!(!root.join(".dsf-update").exists());
}

#[test]
fn existing_unmanaged_build_modified_files_and_symlinks_are_untouched() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let first = Fixture::new("1.60.1.70959", b"old wow", b"old dll", &[]);
    let cancel = AtomicBool::new(false);
    let marker = root.join(".build.info");
    fs::write(&marker, b"Other product").unwrap();
    assert!(first.run(root, false, &cancel, |_| {}).is_err());
    assert_eq!(fs::read(&marker).unwrap(), b"Other product");
    assert!(first.requests.lock().unwrap().is_empty());
    fs::remove_file(&marker).unwrap();

    let outside = tempfile::tempdir().unwrap();
    fs::create_dir(root.join("_forever_")).unwrap();
    std::os::unix::fs::symlink(outside.path(), root.join("_forever_/Utils")).unwrap();
    assert!(first.run(root, false, &cancel, |_| {}).is_err());
    assert_eq!(outside.path().read_dir().unwrap().count(), 0);
    assert!(!root.join("Data").exists());
    fs::remove_file(root.join("_forever_/Utils")).unwrap();

    first.run(root, false, &cancel, |_| {}).unwrap();
    let original = fs::read(&marker).unwrap();
    fs::write(root.join(DLL), b"local changes").unwrap();
    let mut second = Fixture::new("1.60.1.70960", b"new wow", b"new dll", &[]);
    second.old_manifest(&first);
    assert!(second.run(root, true, &cancel, |_| {}).is_err());
    assert_eq!(fs::read(root.join(DLL)).unwrap(), b"local changes");
    assert_eq!(fs::read(marker).unwrap(), original);
}

struct Offline;

impl Transport for Offline {
    fn get(
        &self,
        _: &str,
        _: &mut dyn Spool,
        _: u64,
        _: Option<Span>,
        _: &Cancellation<'_>,
    ) -> Result<(), FetchError> {
        Err(invalid("fixture is offline").into())
    }
}

#[test]
fn retry_recovers_python_ordered_journal_before_network() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let first = Fixture::new("1.60.1.70959", b"old wow", b"old dll", &[]);
    let cancel = AtomicBool::new(false);
    first.run(root, false, &cancel, |_| {}).unwrap();

    let journal = root.join(".dsf-update");
    fs::create_dir(&journal).unwrap();
    fs::copy(root.join(".build.info"), journal.join("before")).unwrap();
    fs::write(journal.join("after"), b"new marker").unwrap();
    fs::write(
        journal.join("paths"),
        br#"{"Wow-arm64.exe": true, "Utils/Voice.dll": true, "Extra.dll": false}"#,
    )
    .unwrap();
    for (index, (name, data)) in [
        (EXE, b"new wow".as_slice()),
        (DLL, b"new dll"),
        ("_forever_/Extra.dll", b"new file"),
    ]
    .into_iter()
    .enumerate()
    {
        let dest = root.join(name);
        if dest.exists() {
            fs::rename(&dest, journal.join(format!("old-{index}"))).unwrap();
        }
        let source = journal.join(format!("new-{index}"));
        fs::write(&source, data).unwrap();
        fs::hard_link(source, dest).unwrap();
    }
    let error = run(root, "us", true, &cancel, &|_| {}, &Offline).unwrap_err();
    assert!(error.to_string().contains("fixture is offline"));
    assert_eq!(fs::read(root.join(EXE)).unwrap(), b"old wow");
    assert_eq!(fs::read(root.join(DLL)).unwrap(), b"old dll");
    assert!(!root.join("_forever_/Extra.dll").exists());
    assert!(!journal.exists());

    fs::create_dir(&journal).unwrap();
    fs::write(journal.join("before"), b"old marker").unwrap();
    fs::copy(root.join(".build.info"), journal.join("after")).unwrap();
    fs::hard_link(root.join(EXE), journal.join("new-0")).unwrap();
    fs::remove_file(root.join(EXE)).unwrap();
    fs::write(root.join(EXE), b"committed").unwrap();
    let error = run(root, "us", true, &cancel, &|_| {}, &Offline).unwrap_err();
    assert!(error.to_string().contains("fixture is offline"));
    assert_eq!(fs::read(root.join(EXE)).unwrap(), b"committed");
    assert!(!journal.exists());
}

#[test]
fn blte_rejects_truncated_trailing_oversized_and_bad_digest_streams() {
    let requested = AtomicBool::new(false);
    let cancel = Cancellation {
        requested: &requested,
        aborted: AtomicBool::new(false),
    };
    let data = b"zlib input".repeat(8192);
    let encoded = raw(&data);
    let content = Key::digest(&data);
    for (candidate, limit, digest) in [
        (encoded[..encoded.len() - 1].to_vec(), data.len(), content),
        (
            [encoded.as_slice(), b"trailing"].concat(),
            data.len(),
            content,
        ),
        (encoded.clone(), data.len() - 1, content),
        (encoded.clone(), data.len(), Key([0xff; 16])),
    ] {
        let encoding = Key::digest(&candidate);
        let mut output = Vec::new();
        assert!(
            tact::decode(
                &mut Cursor::new(candidate),
                &mut output,
                digest,
                encoding,
                limit as u64,
                None,
                &cancel
            )
            .is_err()
        );
    }
    let mut output = Vec::new();
    tact::decode(
        &mut Cursor::new(encoded.clone()),
        &mut output,
        content,
        Key::digest(&encoded),
        data.len() as u64,
        Some(data.len() as u64),
        &cancel,
    )
    .unwrap();
    assert_eq!(output, data);
}
