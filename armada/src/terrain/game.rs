use super::{MAP_DB2, RETRY, loose};
use crate::art::{HarvestControl, casc, db2, live_cache};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

pub(super) struct GameFiles<'a> {
    helper: &'a Path,
    root: &'a Path,
    loose: Option<PathBuf>,
    live: Option<live_cache::Cache>,
    build: Option<live_cache::Build>,
    open_error: Option<(Instant, String)>,
    attempted: HashSet<String>,
}

pub(super) struct Session<'a, 'paths, 'control> {
    files: &'a mut GameFiles<'paths>,
    control: &'control HarvestControl<'control>,
    reader: Option<casc::Reader<'control>>,
}

impl<'paths> GameFiles<'paths> {
    pub(super) fn new(helper: &'paths Path, root: &'paths Path, cache_root: Option<&Path>) -> Self {
        Self {
            helper,
            root,
            loose: cache_root.map(|dir| dir.join("map-objects")),
            live: cache_root.and_then(|dir| live_cache::Cache::open(dir, root)),
            build: None,
            open_error: None,
            attempted: HashSet::new(),
        }
    }

    pub(super) fn refresh_build(&mut self) -> bool {
        let current = live_cache::Build::read(self.root);
        if self.build == current {
            return false;
        }
        self.build = current;
        self.open_error = None;
        self.attempted.clear();
        true
    }

    pub(super) fn build(&self) -> Option<live_cache::Build> {
        self.build
    }

    pub(super) fn reset_download_budget(&mut self) {
        self.attempted.clear();
    }

    pub(super) fn session<'a, 'control>(
        &'a mut self,
        control: &'control HarvestControl<'control>,
    ) -> Session<'a, 'paths, 'control> {
        Session {
            files: self,
            control,
            reader: None,
        }
    }
}

impl Session<'_, '_, '_> {
    pub(super) fn refresh_build(&mut self) -> bool {
        let changed = self.files.refresh_build();
        if changed {
            self.reader = None;
        }
        changed
    }

    pub(super) fn read(&mut self, fid: u32) -> Result<Option<Vec<u8>>, String> {
        self.read_file(fid, true)
    }

    pub(super) fn read_local(&mut self, fid: u32) -> Result<Option<Vec<u8>>, String> {
        self.read_file(fid, false)
    }

    fn read_file(&mut self, fid: u32, restore_missing: bool) -> Result<Option<Vec<u8>>, String> {
        self.control.check()?;
        let files = &mut self.files;
        if let Some(data) = files
            .live
            .as_ref()
            .zip(files.build.as_ref())
            .and_then(|(cache, build)| cache.read(build, fid))
        {
            return Ok(Some(data));
        }

        let cache = files.loose.as_deref();
        if self.reader.is_none() {
            if let Some((retry_at, err)) = &files.open_error
                && Instant::now() < *retry_at
            {
                return Err(err.clone());
            }
            match casc::Reader::open(files.helper, files.root, cache, self.control) {
                Ok(reader) => {
                    self.reader = Some(reader);
                    files.open_error = None;
                }
                Err(err) => {
                    if self.control.check().is_ok() {
                        files.open_error = Some((Instant::now() + RETRY, err.clone()));
                    }
                    return Err(err);
                }
            }
        }
        let reader = self.reader.as_mut().unwrap();
        let mut result = reader.read(fid);
        if restore_missing
            && let (Ok(Err(missing)), Some(cache)) = (&result, cache)
            && let Some((_, key)) = loose::object_path(missing)
            && files.attempted.len() < 12
            && files.attempted.insert(key.to_owned())
        {
            let fetched = crate::installer::cache_map_object(files.root, cache, key, self.control);
            if self.control.check().is_err() {
                files.attempted.remove(key);
            }
            if fetched {
                result = reader.read(fid);
            }
        }
        match result {
            Ok(Ok(blob)) => {
                if let Some((cache, build)) = files.live.as_mut().zip(files.build.as_ref())
                    && live_cache::Build::read(files.root).as_ref() == Some(build)
                {
                    let _ = cache.store(build, fid, &blob.data);
                }
                Ok(Some(blob.data))
            }
            Ok(Err(missing)) if fid == MAP_DB2 => loose::map_sections(cache, &missing)
                .map(Some)
                .map_err(|err| format!("Read Map.db2: {missing}. {err}")),
            Ok(Err(_)) => Ok(None),
            Err(err) => {
                self.reader = None;
                Err(err)
            }
        }
    }
}

pub(super) fn map_wdts(
    read: &mut impl FnMut(u32) -> Result<Option<Vec<u8>>, String>,
) -> Result<HashMap<u32, u32>, String> {
    const MAP_WDT_FIELD: usize = 21;
    let data = read(MAP_DB2)?.ok_or("Map.db2 is unavailable")?;
    let mut wdts = HashMap::new();
    db2::rows(&data, [MAP_WDT_FIELD], |id, row| {
        wdts.insert(id, row.values[0] as u32);
        Ok(())
    })
    .map_err(|err| format!("Read Map.db2: {err}"))?;
    Ok(wdts)
}
