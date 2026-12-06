use super::{RECIPE, casc, db2, pixels, sha256};
use gtk::gdk_pixbuf::Pixbuf;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::Path;

const UPSTREAM: &str = "91c027c060e8e23276e984baf8b90d6b9f2d8442";
const RECIPE_HASH: &str = "968de13b3883d2c244f4afd4a368565dbbbd3e66747aa1a2ee2912f4d1a627d0";
const RIGHTS: &str =
    "Game art and fonts retain their original rights. Private local use only; do not redistribute.";
const KIT: &str = "ui/kit/";
const MAX_PACK_BYTES: u64 = 512 << 20;
const FONTS: [(&str, &str); 3] = [
    ("morpheus.ttf", "DSF Title"),
    ("frizqt__.ttf", "DSF Body"),
    ("arialn.ttf", "DSF Numbers"),
];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Recipe {
    fonts: BTreeMap<u32, String>,
    db2: Tables,
    textures: BTreeMap<u32, String>,
    online: BTreeMap<u32, String>,
    by_id: BTreeMap<u32, String>,
    crops: BTreeMap<String, (u32, i32, i32, i32, i32)>,
    ui: Ui,
    scenes: BTreeMap<u32, f64>,
    members: BTreeMap<String, String>,
    patterns: Vec<(String, String)>,
    scale: BTreeMap<String, f64>,
    cuts: BTreeMap<String, [i32; 4]>,
    minimap: Minimap,
    home: Home,
    also: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct Tables {
    atlas: u32,
    member: u32,
}

#[derive(Deserialize)]
struct Ui {
    textures: BTreeMap<u32, String>,
    crops: BTreeMap<String, (u32, i32, i32, i32, i32)>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Minimap {
    members: BTreeMap<String, String>,
    profs: BTreeMap<String, String>,
    profs_round: BTreeMap<String, String>,
    round: BTreeMap<String, u32>,
    textures: BTreeMap<String, u32>,
    object_icons: BTreeMap<String, [i32; 2]>,
    trim: Vec<String>,
    object_icons_fid: u32,
    ring_from: String,
    size: i32,
}

#[derive(Deserialize)]
struct Home {
    tile: String,
    cracked: String,
}

#[derive(Clone, Copy)]
struct Part {
    fid: u32,
    area: Option<[i32; 4]>,
}

struct Job {
    path: String,
    part: Part,
    treatment: Treatment,
}

enum Treatment {
    Whole,
    Atlas { cut: Option<[i32; 4]>, scale: f64 },
    Scene(f64),
    AlphaTrim,
    Grid([i32; 2]),
    Ring(i32),
}

impl Job {
    fn render(&self, image: &Pixbuf, ring: Option<&Pixbuf>) -> Result<Pixbuf, &'static str> {
        let image = match self.part.area {
            Some(area) => pixels::crop(image, area)?,
            None => image.clone(),
        };
        match self.treatment {
            Treatment::Whole => Ok(image),
            Treatment::Atlas { cut, scale } => {
                let image = if let Some([l, t, r, b]) = cut {
                    let r = if r <= 0 { image.width() + r } else { r };
                    let b = if b <= 0 { image.height() + b } else { b };
                    pixels::crop(&image, [l, t, r, b])?
                } else {
                    image
                };
                if scale == 1. {
                    Ok(image)
                } else {
                    let w = (f64::from(image.width()) * scale).round_ties_even() as i32;
                    let h = (f64::from(image.height()) * scale).round_ties_even() as i32;
                    pixels::resize(&image, w, h)
                }
            }
            Treatment::Scene(focus) => pixels::scene(&image, focus),
            Treatment::AlphaTrim => pixels::trim(&image),
            Treatment::Grid([y, x]) => {
                let n = image.width() / 8;
                pixels::crop(&image, [x * n, y * n, (x + 1) * n, (y + 1) * n])
            }
            Treatment::Ring(size) => {
                pixels::round_pin(&image, ring.ok_or("Minimap ring unavailable")?, size)
            }
        }
    }
}

#[derive(Debug, PartialEq, Serialize)]
struct Input {
    sha256: String,
    size: usize,
    casc_content_key: String,
}

#[derive(Clone, Serialize)]
struct Output {
    sha256: String,
    size: usize,
    file_data_ids: Vec<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dimensions: Option<[i32; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_box: Option<[i32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    alias_of: Option<String>,
}

#[derive(Default)]
struct Pack {
    inputs: BTreeMap<u32, Input>,
    files: BTreeMap<String, Output>,
    missing: BTreeMap<String, String>,
    bytes: u64,
}

impl Pack {
    fn payload(
        &mut self,
        reader: &mut casc::Reader<'_>,
        fid: u32,
    ) -> Result<Result<Vec<u8>, String>, String> {
        let blob = match reader.read(fid)? {
            Ok(blob) => blob,
            Err(err) => return Ok(Err(err)),
        };
        let value = Input {
            sha256: sha256(&blob.data),
            size: blob.data.len(),
            casc_content_key: blob.content_key,
        };
        if let Some(old) = self.inputs.insert(fid, value)
            && self.inputs[&fid] != old
        {
            return Err(format!("CASC file {fid} changed during harvest"));
        }
        Ok(Ok(blob.data))
    }

    fn emit(
        &mut self,
        root: &Path,
        path: String,
        data: &[u8],
        file_data_ids: Vec<u32>,
        dimensions: Option<[i32; 2]>,
        source_box: Option<[i32; 4]>,
    ) -> Result<(), String> {
        let file = Output {
            sha256: sha256(data),
            size: data.len(),
            file_data_ids,
            dimensions,
            source_box,
            alias_of: None,
        };
        self.write(root, path, data, file)
    }

    fn write(
        &mut self,
        root: &Path,
        path: String,
        data: &[u8],
        file: Output,
    ) -> Result<(), String> {
        if self.bytes + data.len() as u64 > MAX_PACK_BYTES {
            return Err("Local game art exceeds its cache size limit".into());
        }
        let target = root.join(&path);
        fs::create_dir_all(target.parent().expect("pack file has a parent"))
            .map_err(|err| err.to_string())?;
        match fs::File::create_new(&target).and_then(|mut file| file.write_all(data)) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                return Err(format!("Duplicate game art output {path}"));
            }
            Err(err) => return Err(format!("Write game art output {path}: {err}")),
        }
        self.files.insert(path, file);
        self.bytes += data.len() as u64;
        Ok(())
    }
}

pub(super) fn source(game_root: &Path, build: &[u8]) -> Result<Value, String> {
    let text = std::str::from_utf8(build).map_err(|err| format!("Read .build.info: {err}"))?;
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    let header = lines.next().ok_or("Empty .build.info")?;
    let columns: Vec<_> = header
        .split('|')
        .map(|field| field.split('!').next().unwrap())
        .collect();
    let index = |name| {
        columns
            .iter()
            .position(|&key| key == name)
            .ok_or_else(|| format!("Missing .build.info column {name}"))
    };
    let active = index("Active")?;
    let product = index("Product")?;
    let mut rows = lines
        .map(|line| line.split('|').collect::<Vec<_>>())
        .filter(|row| row.get(active) == Some(&"1") && row.get(product) == Some(&"wowf"));
    let row = rows.next().ok_or("No active wowf row in .build.info")?;
    if rows.next().is_some() {
        return Err("More than one active wowf row in .build.info".into());
    }
    let get = |name| index(name).ok().and_then(|index| row.get(index).copied());
    let key = |name| {
        get(name)
            .map(str::to_ascii_lowercase)
            .filter(|key| casc::content_key(key))
            .ok_or_else(|| format!("Invalid {name} in .build.info"))
    };
    Ok(json!({
        "kind": "casc",
        "product": "wowf",
        "version": get("Version"),
        "branch": get("Branch"),
        "build_info_sha256": sha256(build),
        "build_key": key("Build Key")?,
        "cdn_key": key("CDN Key")?,
        "streamed": game_root.join(".ds-streamed").exists(),
        "locale_mask": 2
    }))
}

pub(super) fn harvest(
    out: &Path,
    reader: &mut casc::Reader<'_>,
    source: Value,
) -> Result<(), String> {
    if sha256(RECIPE) != RECIPE_HASH {
        return Err("Pinned art recipe checksum mismatch".into());
    }
    let recipe: Recipe =
        serde_json::from_slice(RECIPE).map_err(|err| format!("Read game art recipe: {err}"))?;
    let mut pack = Pack::default();
    let mut css = String::new();
    for (&fid, name) in &recipe.fonts {
        let path = format!("fonts/{name}");
        match pack.payload(reader, fid)? {
            Ok(data) if matches!(data.get(..4), Some(b"\0\x01\0\0" | b"true" | b"OTTO")) => {
                pack.emit(out, path, &data, vec![fid], None, None)?;
            }
            Ok(_) => {
                pack.missing.insert(path, "Not an SFNT font".into());
            }
            Err(err) => {
                pack.missing.insert(path, err);
            }
        }
    }
    for (name, family) in FONTS {
        if pack.files.contains_key(&format!("fonts/{name}")) {
            css.push_str(&format!("@font-face {{ font-family: '{family}'; src: url('fonts/{name}') format('truetype'); }}\n"));
        }
    }
    required(&pack, FONTS.map(|(name, _)| format!("fonts/{name}")))?;

    let atlas = pack
        .payload(reader, recipe.db2.atlas)?
        .map_err(|err| format!("Read UI atlas table: {err}"))?;
    let member = pack
        .payload(reader, recipe.db2.member)?
        .map_err(|err| format!("Read UI atlas member table: {err}"))?;
    let members = atlas_members(&atlas, &member)?;
    drop((atlas, member));
    let jobs = plan(&recipe, &members, &mut pack.missing)?;
    let ring_part = members
        .get(&recipe.minimap.ring_from.to_lowercase())
        .copied();
    let ring = if let Some(part) = ring_part {
        let render = pack.payload(reader, part.fid)?.and_then(|data| {
            let image = pixels::blp(&data)?;
            match part.area {
                Some(area) => pixels::crop(&image, area).map_err(String::from),
                None => Ok(image),
            }
        });
        match render {
            Ok(image) => Some(image),
            Err(reason) => {
                pack.missing.insert("minimap:ring".into(), reason);
                None
            }
        }
    } else {
        None
    };
    for (fid, group) in jobs {
        let texture = pack
            .payload(reader, fid)?
            .and_then(|data| pixels::blp(&data).map_err(String::from));
        for job in group {
            reader.check()?;
            let result = texture
                .as_ref()
                .map_err(String::as_str)
                .and_then(|image| job.render(image, ring.as_ref()));
            let image = match result {
                Ok(image) => image,
                Err(reason) => {
                    pack.missing
                        .insert(job.path, format!("fid {fid}: {reason}"));
                    continue;
                }
            };
            let data = image
                .save_to_bufferv("png", &[])
                .map_err(|err| format!("Encode {}: {err}", job.path))?;
            let mut fids = vec![fid];
            if matches!(job.treatment, Treatment::Ring(_))
                && let Some(part) = ring_part
                && part.fid != fid
            {
                fids.push(part.fid);
            }
            pack.emit(
                out,
                job.path,
                &data,
                fids,
                Some([image.width(), image.height()]),
                job.part.area,
            )?;
        }
    }
    required(
        &pack,
        ["left", "center", "right"].map(|part| format!("{KIT}button_up_{part}.png")),
    )?;
    for (name, original) in recipe.also {
        let source = image_path(KIT, &original)?;
        let target = image_path(KIT, &name)?;
        if let Some(mut entry) = pack.files.get(&source).cloned() {
            let data = fs::read(out.join(&source)).map_err(|err| err.to_string())?;
            entry.alias_of = Some(source);
            entry.source_box = None;
            pack.write(out, target, &data, entry)?;
        } else {
            pack.missing
                .insert(target, format!("Alias source {source} is unavailable"));
        }
    }
    pack.emit(out, "fonts.css".into(), css.as_bytes(), vec![], None, None)?;
    let manifest = json!({
        "schema": 1,
        "upstream": UPSTREAM,
        "recipe_sha256": RECIPE_HASH,
        "rights": RIGHTS,
        "source": source,
        "mode": "kit",
        "inputs": pack.inputs,
        "files": pack.files,
        "missing": pack.missing
    });
    let manifest = serde_json::to_vec_pretty(&manifest).map_err(|err| err.to_string())?;
    fs::write(out.join("manifest.json"), manifest)
        .map_err(|err| format!("Write game art manifest: {err}"))
}

fn required<const N: usize>(pack: &Pack, paths: [String; N]) -> Result<(), String> {
    for path in paths {
        if !pack.files.contains_key(&path) {
            let reason = pack
                .missing
                .get(&path)
                .map(String::as_str)
                .unwrap_or("No game art output");
            return Err(format!("Missing required local game art {path}: {reason}"));
        }
    }
    Ok(())
}

fn atlas_members(atlas: &[u8], members: &[u8]) -> Result<BTreeMap<String, Part>, String> {
    let mut textures = BTreeMap::new();
    db2::rows(atlas, [1], |id, row| {
        if let Ok(fid) = u32::try_from(row.values[0])
            && fid != 0
        {
            textures.insert(id, fid);
        }
        Ok(())
    })
    .map_err(|err| format!("Read UI atlas table: {err}"))?;
    let mut parts = BTreeMap::new();
    db2::rows(members, [0, 2, 3, 4, 5, 6, 7, 8], |_, row| {
        let name = row.string(0)?;
        let [_, atlas, w, h, l, r, t, b] = row.values;
        if !name.is_empty()
            && let Ok(atlas) = u32::try_from(atlas)
            && let Some(&fid) = textures.get(&atlas)
            && r - l == w
            && b - t == h
            && w > 0
            && h > 0
            && let [Ok(l), Ok(t), Ok(r), Ok(b)] = [l, t, r, b].map(i32::try_from)
        {
            parts.insert(
                name.to_lowercase(),
                Part {
                    fid,
                    area: Some([l, t, r, b]),
                },
            );
        }
        Ok(())
    })
    .map_err(|err| format!("Read UI atlas member table: {err}"))?;
    if parts.is_empty() {
        return Err("No readable UI atlas members".into());
    }
    Ok(parts)
}

fn image_path(prefix: &str, name: &str) -> Result<String, String> {
    if name.is_empty()
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
    {
        return Err(format!("Invalid texture name in game art recipe: {name}"));
    }
    Ok(format!("{prefix}{name}.png"))
}

fn plan(
    recipe: &Recipe,
    members: &BTreeMap<String, Part>,
    missing: &mut BTreeMap<String, String>,
) -> Result<BTreeMap<u32, Vec<Job>>, String> {
    let mut jobs: BTreeMap<u32, Vec<Job>> = BTreeMap::new();
    let mut add = |prefix: &str, name: &str, part: Option<Part>, treatment| {
        let path = image_path(prefix, name)?;
        if let Some(part) = part {
            jobs.entry(part.fid).or_default().push(Job {
                path,
                part,
                treatment,
            });
        } else {
            missing.insert(path, "Member absent from this build's UI atlas".into());
        }
        Ok::<_, String>(())
    };
    let whole = |fid| Some(Part { fid, area: None });
    for (prefix, textures) in [
        (KIT, &recipe.textures),
        (KIT, &recipe.online),
        ("ui/", &recipe.ui.textures),
    ] {
        for (&fid, name) in textures {
            add(prefix, name, whole(fid), Treatment::Whole)?;
        }
    }
    for &fid in recipe.by_id.keys() {
        let path = format!("fid_{fid}");
        add(KIT, &path, whole(fid), Treatment::Whole)?;
    }
    for (prefix, crops) in [(KIT, &recipe.crops), ("ui/", &recipe.ui.crops)] {
        for (name, &(fid, l, t, r, b)) in crops {
            add(
                prefix,
                name,
                Some(Part {
                    fid,
                    area: Some([l, t, r, b]),
                }),
                Treatment::Whole,
            )?;
        }
    }
    for (&fid, &focus) in &recipe.scenes {
        let path = format!("scene_{fid}");
        add(KIT, &path, whole(fid), Treatment::Scene(focus))?;
    }

    let mut wanted: BTreeMap<_, _> = recipe
        .members
        .iter()
        .map(|(member, name)| (member.to_lowercase(), name.clone()))
        .collect();
    for (pattern, replacement) in &recipe.patterns {
        let pattern =
            Regex::new(pattern).map_err(|err| format!("Invalid art recipe pattern: {err}"))?;
        let replacement = replacement.replace("\\1", "${1}").replace("\\2", "${2}");
        for member in members.keys() {
            if !wanted.contains_key(member)
                && let Some(captures) = pattern.captures(member)
            {
                let mut name = String::new();
                captures.expand(&replacement, &mut name);
                wanted.insert(member.clone(), name);
            }
        }
    }
    for (member, name) in &wanted {
        let cut = recipe.cuts.get(name).copied();
        let scale = recipe
            .scale
            .iter()
            .find_map(|(prefix, scale)| name.starts_with(prefix).then_some(*scale))
            .unwrap_or(1.);
        add(
            KIT,
            name,
            members.get(member).copied(),
            Treatment::Atlas { cut, scale },
        )?;
    }

    let minimap = &recipe.minimap;
    for (name, member) in minimap.members.iter().chain(&minimap.profs) {
        let treatment = if minimap.trim.contains(name) {
            Treatment::AlphaTrim
        } else {
            Treatment::Whole
        };
        add(
            KIT,
            name,
            members.get(&member.to_lowercase()).copied(),
            treatment,
        )?;
    }
    for (name, member) in &minimap.profs_round {
        add(
            KIT,
            name,
            members.get(&member.to_lowercase()).copied(),
            Treatment::Ring(minimap.size),
        )?;
    }
    for (name, &fid) in &minimap.round {
        add(KIT, name, whole(fid), Treatment::Ring(minimap.size))?;
    }
    for (name, &fid) in &minimap.textures {
        add(KIT, name, whole(fid), Treatment::Whole)?;
    }
    for (name, &cell) in &minimap.object_icons {
        add(
            KIT,
            name,
            whole(minimap.object_icons_fid),
            Treatment::Grid(cell),
        )?;
    }
    for (name, member) in [
        ("home_stone_tile", &recipe.home.tile),
        ("home_stone_cracked", &recipe.home.cracked),
    ] {
        add(
            KIT,
            name,
            members.get(&member.to_lowercase()).copied(),
            Treatment::Whole,
        )?;
    }
    Ok(jobs)
}
