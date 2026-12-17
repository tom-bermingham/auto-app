use crate::error::{CoreError, CoreResult};
use crate::{new_ulid, DurabilityMode};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StagedFile {
    pub file_id: String,
    pub display_name: String,
    pub media_type: String,
    pub byte_size: u64,
    pub sha256: String,
    pub staging_rel_name: String,
    pub meta_json: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GenerationManifest {
    pub project_id: String,
    pub box_id: String,
    pub execution_id: String,
    pub attempt_id: String,
    pub generation_id: String,
    pub fence: i64,
    pub files: Vec<ManifestFileEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManifestFileEntry {
    pub file_id: String,
    pub display_name: String,
    pub media_type: String,
    pub byte_size: u64,
    pub sha256: String,
    pub rel_name: String,
    pub meta_json: Option<serde_json::Value>,
}

#[derive(Debug, Clone)]
pub struct PromotedGeneration {
    pub generation_id: String,
    pub rel_path: String,
    pub manifest_sha256: String,
    pub files: Vec<(StagedFile, String)>, // (file, rel_path from data_dir)
}

pub fn validate_ulid_segment(id: &str) -> CoreResult<()> {
    if id.len() != 26 || !id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'A'..=b'Z')) {
        return Err(CoreError::Validation(format!(
            "invalid internal identifier segment: '{id}'"
        )));
    }
    Ok(())
}

fn validate_box_segment(id: &str) -> CoreResult<()> {
    let upper = id.to_ascii_uppercase();
    if id.is_empty()
        || id.len() > 80
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        || matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.as_bytes()[3].is_ascii_digit())
    {
        return Err(CoreError::Validation("invalid box key".into()));
    }
    Ok(())
}

pub fn sanitize_display_name(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or("file").trim();
    let cleaned: String = base
        .chars()
        .filter(|c| !c.is_control() && *c != '\0')
        .take(200)
        .collect();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "file.bin".to_string()
    } else {
        cleaned
    }
}

pub fn sniff_media_type(display_name: &str, explicit: Option<&str>) -> String {
    if let Some(m) = explicit {
        let trimmed = m.trim();
        if !trimmed.is_empty() && trimmed != "application/octet-stream" {
            return trimmed.to_string();
        }
    }
    mime_guess::from_path(display_name)
        .first_or_octet_stream()
        .essence_str()
        .to_string()
}

/// Instant header-only metadata extraction (e.g. image width/height) without decoding pixels.
pub fn sniff_file_meta(path: &Path, media_type: &str) -> Option<serde_json::Value> {
    if media_type.starts_with("image/") && media_type != "image/svg+xml" {
        if let Ok(dim) = imagesize::size(path) {
            return Some(serde_json::json!({
                "width": dim.width,
                "height": dim.height,
            }));
        }
    }
    None
}

/// Platform-native zero-copy file clone (APFS clonefile, Linux FICLONE / copy_file_range)
/// with safe buffered copy fallback.
pub fn fast_clone_file(src: &Path, dst: &Path) -> io::Result<u64> {
    #[cfg(target_os = "macos")]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        if let (Ok(c_src), Ok(c_dst)) = (
            CString::new(src.as_os_str().as_bytes()),
            CString::new(dst.as_os_str().as_bytes()),
        ) {
            let rc = unsafe { libc::clonefile(c_src.as_ptr(), c_dst.as_ptr(), 0) };
            if rc == 0 {
                return Ok(fs::metadata(dst)?.len());
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        use std::os::unix::io::AsRawFd;
        const FICLONE: libc::c_ulong = 0x40049409;
        let src_file = File::open(src)?;
        let dst_file = OpenOptions::new().write(true).create_new(true).open(dst)?;
        let rc = unsafe { libc::ioctl(dst_file.as_raw_fd(), FICLONE as _, src_file.as_raw_fd()) };
        if rc == 0 {
            return Ok(src_file.metadata()?.len());
        }
        // Fallback: copy_file_range / std::fs::copy on Linux uses copy_file_range internally
        drop(dst_file);
        let _ = fs::remove_file(dst);
    }

    fs::copy(src, dst)
}

#[cfg(unix)]
pub fn sync_dir(dir: &Path) -> io::Result<()> {
    let f = File::open(dir)?;
    f.sync_all()
}

#[cfg(not(unix))]
pub fn sync_dir(_dir: &Path) -> io::Result<()> {
    Ok(())
}

/// Single-pass streaming writer that computes SHA-256 and enforces byte limits on the fly.
pub struct SinglePassFileWriter {
    writer: BufWriter<File>,
    hasher: Sha256,
    bytes_written: u64,
    max_bytes: u64,
    path: PathBuf,
    file_id: String,
    display_name: String,
    media_type: String,
    sync_on_finish: bool,
}

impl SinglePassFileWriter {
    pub fn write_chunk(&mut self, chunk: &[u8]) -> CoreResult<()> {
        let next = self.bytes_written.saturating_add(chunk.len() as u64);
        if next > self.max_bytes {
            return Err(CoreError::Validation(format!(
                "file '{}' exceeds max byte limit of {} bytes",
                self.display_name, self.max_bytes
            )));
        }
        self.writer.write_all(chunk)?;
        self.hasher.update(chunk);
        self.bytes_written = next;
        Ok(())
    }

    pub fn finish(mut self) -> CoreResult<StagedFile> {
        self.writer.flush()?;
        let file = self
            .writer
            .into_inner()
            .map_err(|e| CoreError::Io(e.into_error()))?;
        if self.sync_on_finish {
            file.sync_data()?;
        }
        drop(file);
        let sha256 = hex::encode(self.hasher.finalize());
        let meta_json = sniff_file_meta(&self.path, &self.media_type);
        let staging_rel_name = self
            .path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        Ok(StagedFile {
            file_id: self.file_id,
            display_name: self.display_name,
            media_type: self.media_type,
            byte_size: self.bytes_written,
            sha256,
            staging_rel_name,
            meta_json,
        })
    }
}

/// Per-attempt staging workspace on the same filesystem as `store/`.
pub struct StagingArea {
    dir: PathBuf,
    max_file_bytes: u64,
    max_files: usize,
    files_created: usize,
}

impl StagingArea {
    pub fn new(dir: PathBuf, max_file_bytes: u64, max_files: usize) -> CoreResult<Self> {
        fs::create_dir_all(&dir)?;
        Ok(Self {
            dir,
            max_file_bytes,
            max_files,
            files_created: 0,
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn begin_file(
        &mut self,
        display_name: &str,
        media_type: Option<&str>,
    ) -> CoreResult<SinglePassFileWriter> {
        if self.files_created >= self.max_files {
            return Err(CoreError::Validation(format!(
                "exceeded max file count per generation ({})",
                self.max_files
            )));
        }
        self.files_created += 1;
        let file_id = new_ulid();
        let clean_name = sanitize_display_name(display_name);
        let mime = sniff_media_type(&clean_name, media_type);
        let path = self.dir.join(format!("{file_id}.data"));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        Ok(SinglePassFileWriter {
            writer: BufWriter::with_capacity(64 * 1024, file),
            hasher: Sha256::new(),
            bytes_written: 0,
            max_bytes: self.max_file_bytes,
            path,
            file_id,
            display_name: clean_name,
            media_type: mime,
            // Generation files (including reflinks) are synced together at promotion.
            sync_on_finish: false,
        })
    }

    pub fn write_bytes(
        &mut self,
        display_name: &str,
        media_type: Option<&str>,
        data: &[u8],
    ) -> CoreResult<StagedFile> {
        let mut w = self.begin_file(display_name, media_type)?;
        w.write_chunk(data)?;
        w.finish()
    }

    /// Zero-copy reflink-clone an existing immutable file into this staging area.
    /// If `known_sha256` is provided (from an already-verified committed file), skips re-hashing!
    pub fn clone_existing_file(
        &mut self,
        src_path: &Path,
        display_name: &str,
        media_type: Option<&str>,
        known_sha256: Option<&str>,
        known_meta: Option<serde_json::Value>,
    ) -> CoreResult<StagedFile> {
        if self.files_created >= self.max_files {
            return Err(CoreError::Validation(format!(
                "exceeded max file count per generation ({})",
                self.max_files
            )));
        }
        self.files_created += 1;
        let file_id = new_ulid();
        let clean_name = sanitize_display_name(display_name);
        let mime = sniff_media_type(&clean_name, media_type);
        let dst_path = self.dir.join(format!("{file_id}.data"));
        let byte_size = fast_clone_file(src_path, &dst_path)?;
        if byte_size > self.max_file_bytes {
            let _ = fs::remove_file(&dst_path);
            return Err(CoreError::Validation(format!(
                "cloned file '{}' exceeds max byte limit",
                clean_name
            )));
        }
        let sha256 = match known_sha256 {
            Some(s) if s.len() == 64 => s.to_string(),
            _ => compute_file_sha256(&dst_path)?,
        };
        let meta_json = known_meta.or_else(|| sniff_file_meta(&dst_path, &mime));
        Ok(StagedFile {
            file_id: file_id.clone(),
            display_name: clean_name,
            media_type: mime,
            byte_size,
            sha256,
            staging_rel_name: format!("{file_id}.data"),
            meta_json,
        })
    }

    pub fn cleanup(self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

pub fn compute_file_sha256(path: &Path) -> CoreResult<String> {
    let mut f = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

#[derive(Clone)]
pub struct FileStore {
    root: PathBuf,
    durability: DurabilityMode,
    max_file_bytes: u64,
}

impl FileStore {
    pub fn open(
        root: PathBuf,
        durability: DurabilityMode,
        max_file_bytes: u64,
    ) -> CoreResult<Self> {
        fs::create_dir_all(root.join("staging"))?;
        fs::create_dir_all(root.join("drafts"))?;
        fs::create_dir_all(root.join("store"))?;
        fs::create_dir_all(root.join("objects"))?;
        fs::create_dir_all(root.join("backups"))?;
        Ok(Self {
            root,
            durability,
            max_file_bytes,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn durability(&self) -> DurabilityMode {
        self.durability
    }

    pub fn resolve_rel(&self, rel_path: &str) -> PathBuf {
        self.root.join(rel_path)
    }

    pub fn create_staging(&self, attempt_id: &str) -> CoreResult<StagingArea> {
        validate_ulid_segment(attempt_id)?;
        let dir = self.root.join("staging").join(attempt_id);
        StagingArea::new(dir, self.max_file_bytes, 1024)
    }

    /// Write a staged draft asset for `asset_table` into `drafts/<box-id>/<draft-id>.part`.
    pub fn begin_draft_file(
        &self,
        box_id: &str,
        display_name: &str,
        media_type: Option<&str>,
    ) -> CoreResult<(String, String, SinglePassFileWriter)> {
        validate_box_segment(box_id)?;
        let box_dir = self.root.join("drafts").join(box_id);
        fs::create_dir_all(&box_dir)?;
        let draft_id = new_ulid();
        let clean_name = sanitize_display_name(display_name);
        let mime = sniff_media_type(&clean_name, media_type);
        let rel_path = format!("drafts/{box_id}/{draft_id}.part");
        let abs_path = self.root.join(&rel_path);
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&abs_path)?;
        let writer = SinglePassFileWriter {
            writer: BufWriter::with_capacity(64 * 1024, file),
            hasher: Sha256::new(),
            bytes_written: 0,
            max_bytes: self.max_file_bytes,
            path: abs_path,
            file_id: draft_id.clone(),
            display_name: clean_name,
            media_type: mime,
            // Drafts can be acknowledged independently of a generation.
            sync_on_finish: self.durability == DurabilityMode::Strict,
        };
        Ok((draft_id, rel_path, writer))
    }

    pub fn remove_draft_file(&self, rel_path: &str) {
        if let ["drafts", box_id, file] = rel_path.split('/').collect::<Vec<_>>().as_slice() {
            if validate_box_segment(box_id).is_err()
                || !file
                    .strip_suffix(".part")
                    .is_some_and(|id| validate_ulid_segment(id).is_ok())
            {
                return;
            }
            let _ = fs::remove_file(self.root.join(rel_path));
        }
    }

    pub fn remove_box_drafts_dir(&self, box_id: &str) {
        if validate_box_segment(box_id).is_ok() {
            let _ = fs::remove_dir_all(self.root.join("drafts").join(box_id));
        }
    }

    /// Atomic commit step 2–3: write manifest, sync, and atomically rename staging dir to final generation path.
    pub fn promote_staging(
        &self,
        staging: StagingArea,
        project_id: &str,
        box_id: &str,
        execution_id: &str,
        attempt_id: &str,
        generation_id: &str,
        fence: i64,
        staged_files: Vec<StagedFile>,
    ) -> CoreResult<PromotedGeneration> {
        validate_ulid_segment(project_id)?;
        validate_box_segment(box_id)?;
        validate_ulid_segment(generation_id)?;

        let manifest = GenerationManifest {
            project_id: project_id.to_string(),
            box_id: box_id.to_string(),
            execution_id: execution_id.to_string(),
            attempt_id: attempt_id.to_string(),
            generation_id: generation_id.to_string(),
            fence,
            files: staged_files
                .iter()
                .map(|f| ManifestFileEntry {
                    file_id: f.file_id.clone(),
                    display_name: f.display_name.clone(),
                    media_type: f.media_type.clone(),
                    byte_size: f.byte_size,
                    sha256: f.sha256.clone(),
                    rel_name: f.staging_rel_name.clone(),
                    meta_json: f.meta_json.clone(),
                })
                .collect(),
        };

        crate::crash_point("staged");
        for f in &staged_files {
            validate_ulid_segment(&f.file_id)?;
            if f.staging_rel_name != format!("{}.data", f.file_id) {
                return Err(CoreError::Validation("invalid staging file name".into()));
            }
            let path = staging.dir().join(&f.staging_rel_name);
            let meta = path.symlink_metadata()?;
            if !meta.is_file() || meta.len() != f.byte_size {
                return Err(CoreError::Validation("invalid staged file or size".into()));
            }
            // Keep occurrence paths for old readers and backups. Link them to one
            // immutable object, using link's create-if-absent semantics under races.
            if f.sha256.len() != 64 || !f.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(CoreError::Validation("invalid object digest".into()));
            }
            let bucket = self.root.join("objects").join(&f.sha256[..2]);
            let fresh = !bucket.exists();
            fs::create_dir_all(&bucket)?;
            let object = bucket.join(&f.sha256);
            match fs::hard_link(&path, &object) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    let m = object.symlink_metadata()?;
                    if !m.is_file()
                        || m.len() != f.byte_size
                        || compute_file_sha256(&object)? != f.sha256
                    {
                        return Err(CoreError::Conflict("object integrity failure".into()));
                    }
                    // It is safe to discard only the private staging entry. The
                    // object cannot be replaced with bytes of a different digest.
                    let tmp = path.with_extension("adopting");
                    fs::hard_link(&object, &tmp)?;
                    fs::remove_file(&path)?;
                    fs::rename(tmp, &path)?;
                }
                Err(e) => return Err(e.into()),
            }
            if self.durability == DurabilityMode::Strict {
                sync_dir(&bucket)?;
                if fresh {
                    sync_dir(&self.root.join("objects"))?
                }
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&path, fs::Permissions::from_mode(0o444))?;
            }
            if self.durability == DurabilityMode::Strict {
                OpenOptions::new()
                    .read(true)
                    .write(cfg!(windows))
                    .open(path)?
                    .sync_all()?;
            }
        }
        let manifest_bytes = serde_json::to_vec_pretty(&manifest)?;
        let manifest_sha256 = crate::vault::sha256_hex(&manifest_bytes);
        let manifest_path = staging.dir().join("manifest.json");
        {
            let mut mf = File::create(&manifest_path)?;
            mf.write_all(&manifest_bytes)?;
            if self.durability == DurabilityMode::Strict {
                mf.sync_all()?;
            }
        }

        crate::crash_point("manifest_synced");
        if self.durability == DurabilityMode::Strict {
            sync_dir(staging.dir())?;
        }

        let parent_dir = self.root.join("store").join(project_id).join(box_id);
        fs::create_dir_all(&parent_dir)?;
        let final_dir = parent_dir.join(generation_id);
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            #[link(name = "kernel32")]
            extern "system" {
                fn MoveFileExW(old: *const u16, new: *const u16, flags: u32) -> i32;
            }
            let wide = |p: &Path| {
                p.as_os_str()
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect::<Vec<_>>()
            };
            let src = wide(staging.dir());
            let dst = wide(&final_dir);
            // MOVEFILE_WRITE_THROUGH, no replacement of pre-existing generations.
            if unsafe { MoveFileExW(src.as_ptr(), dst.as_ptr(), 8) } == 0 {
                return Err(io::Error::last_os_error().into());
            }
        }
        #[cfg(not(windows))]
        fs::rename(staging.dir(), &final_dir)?;
        crate::crash_point("renamed");

        if self.durability == DurabilityMode::Strict {
            sync_dir(&parent_dir)?;
        }

        let gen_rel = format!("store/{project_id}/{box_id}/{generation_id}");
        let files = staged_files
            .into_iter()
            .map(|f| {
                let rel = format!("{gen_rel}/{}", f.staging_rel_name);
                (f, rel)
            })
            .collect();

        Ok(PromotedGeneration {
            generation_id: generation_id.to_string(),
            rel_path: gen_rel,
            manifest_sha256,
            files,
        })
    }

    pub fn remove_generation_dir(&self, rel_path: &str) -> CoreResult<()> {
        let path = Path::new(rel_path);
        if !path.starts_with("store")
            || path.components().count() != 4
            || !path
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
        {
            return Err(CoreError::Validation("invalid generation rel_path".into()));
        }
        let abs = self.root.join(rel_path);
        // Unlinking read-only files on Unix needs only parent directory permissions.
        match fs::remove_dir_all(abs) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn verify_generation_files(&self, rel_path: &str) -> CoreResult<bool> {
        let dir = self.root.join(rel_path);
        let manifest_path = dir.join("manifest.json");
        if !manifest_path.exists() {
            return Ok(false);
        }
        let bytes = fs::read(&manifest_path)?;
        let manifest: GenerationManifest = serde_json::from_slice(&bytes)?;
        if rel_path
            != format!(
                "store/{}/{}/{}",
                manifest.project_id, manifest.box_id, manifest.generation_id
            )
        {
            return Ok(false);
        }
        for entry in &manifest.files {
            if Path::new(&entry.rel_name).file_name() != Some(entry.rel_name.as_ref()) {
                return Ok(false);
            }
            let fp = dir.join(&entry.rel_name);
            if !fp.exists() {
                return Ok(false);
            }
            let meta = fs::symlink_metadata(&fp)?;
            if !meta.is_file()
                || meta.len() != entry.byte_size
                || compute_file_sha256(&fp)? != entry.sha256
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Returns `(available_bytes, total_bytes)` on the filesystem hosting `<data-dir>`.
    #[cfg(unix)]
    pub fn disk_space(&self) -> CoreResult<(u64, u64)> {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let c_path = CString::new(self.root.as_os_str().as_bytes())
            .map_err(|_| CoreError::Internal("invalid data_dir path".into()))?;
        let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
        let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
        if rc != 0 {
            return Err(CoreError::Io(io::Error::last_os_error()));
        }
        let frsize = stat.f_frsize as u64;
        let avail = (stat.f_bavail as u64).saturating_mul(frsize);
        let total = (stat.f_blocks as u64).saturating_mul(frsize);
        Ok((avail, total))
    }

    #[cfg(windows)]
    pub fn disk_space(&self) -> CoreResult<(u64, u64)> {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        extern "system" {
            fn GetDiskFreeSpaceExW(
                path: *const u16,
                available: *mut u64,
                total: *mut u64,
                free: *mut u64,
            ) -> i32;
        }
        let path: Vec<_> = self
            .root
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let (mut available, mut total) = (0, 0);
        if unsafe {
            GetDiskFreeSpaceExW(
                path.as_ptr(),
                &mut available,
                &mut total,
                std::ptr::null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error().into());
        }
        Ok((available, total))
    }

    pub fn check_disk_headroom(&self, reserve_bytes: u64, reserve_pct: f64) -> CoreResult<()> {
        let (avail, total) = self.disk_space()?;
        let pct_bytes = ((total as f64) * (reserve_pct / 100.0)) as u64;
        let threshold = reserve_bytes.max(pct_bytes).min(total / 2);
        if avail < threshold {
            return Err(CoreError::DiskLow(format!(
                "available {} MB below reserve threshold {} MB",
                avail / (1024 * 1024),
                threshold / (1024 * 1024)
            )));
        }
        Ok(())
    }
}
