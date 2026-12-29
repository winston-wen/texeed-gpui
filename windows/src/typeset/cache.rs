//! Persistent last-good previews. The renderer and asynchronous exports use
//! private copies, so a rebuild can never change a PDF being read or exported.
use super::*;
use crate::safe_path::{Checked, checked, checked_name};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{self, Write},
    os::windows::fs::MetadataExt,
    path::{Component, Prefix},
    time::SystemTime,
};

type Fingerprints = BTreeMap<String, String>;
const ARTIFACTS: [&str; 4] = ["pdf", "synctex.gz", "synctex", "texeed-layout"];
const CAP: u64 = 4 * 1024 * 1024;
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Manifest {
    version: u32,
    root: PathBuf,
    main: PathBuf,
    settings: String,
    engine: String,
    inputs: Fingerprints,
    outputs: Fingerprints,
}

// Keep the fingerprints of the displayed build in memory. A different
// window may already have published a newer cache for the same entry.
pub(crate) struct InputSnapshot {
    cache: Cache,
    inputs: Fingerprints,
}
impl InputSnapshot {
    pub(crate) fn current(&self, stop: &StopSignal) -> bool {
        self.inputs.iter().all(|(name, hash)| {
            !stop.load(Ordering::Acquire)
                && self
                    .cache
                    .fingerprint(name)
                    .is_ok_and(|(now, _)| now == *hash)
        })
    }
}
#[derive(Clone)]
pub(super) struct Cache {
    root: PathBuf,
    main: PathBuf,
    key: String,
    settings: String,
    engine: Option<String>,
}
fn stamp(m: &fs::Metadata) -> String {
    format!("{}:{}", m.len(), m.last_write_time() + 504911232000000000)
}
fn local_drive(path: &Path) -> bool {
    let Some(Component::Prefix(p)) = path.components().next() else {
        return false;
    };
    let Prefix::Disk(d) = p.kind() else {
        return false;
    };
    if !path.is_absolute() {
        return false;
    }
    let drive = [d as u16, 58, 92, 0];
    // SAFETY: the UTF-16 drive name is NUL-terminated for this call.
    unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(drive.as_ptr()) == 3 }
}
pub(super) fn hex(hash: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(hash.len() * 2);
    for byte in hash {
        write!(out, "{byte:02X}").unwrap()
    }
    out
}
pub(super) fn digest(mut src: impl Read, mut dst: impl Write) -> Result<String> {
    let mut hash = Sha256::new();
    let mut buf = vec![0; 65536];
    loop {
        let count = src.read(&mut buf)?;
        if count == 0 {
            break;
        }
        hash.update(&buf[..count]);
        dst.write_all(&buf[..count])?;
    }
    Ok(hex(&hash.finalize()))
}
fn short(path: &Path) -> Result<Vec<u8>> {
    let handle = checked(path, false)?;
    ensure!(handle.file.metadata()?.len() <= CAP, "缓存记录过大");
    let mut bytes = Vec::new();
    handle.file.take(CAP + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= CAP, "缓存记录过大");
    Ok(bytes)
}
fn relative(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && path.components().all(
            |p| matches!(p, Component::Normal(name) if name.to_str().is_some_and(checked_name)),
        )
}
fn parent_lock(dir: &Path) -> Result<Checked> {
    match fs::create_dir(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    checked(dir, true)
}
impl Cache {
    pub(super) fn new(root: &Path, main: &Path, index: usize, custom: &str) -> Result<Self> {
        let name = main.strip_prefix(root)?;
        ensure!(relative(name), "预览入口无效");
        let normalized = name.to_string_lossy().replace('\\', "/").to_uppercase();
        let key = format!(
            "entry-{}",
            hex(&Sha256::digest(normalized)[..8]).to_ascii_lowercase()
        );
        let settings = serde_json::to_string(&(
            index,
            custom,
            ["TEXINPUTS", "BIBINPUTS", "BSTINPUTS", "TEXMFHOME"].map(|key| std::env::var(key).ok()),
        ))?;
        let engine = engine::Tools::detect()
            .resolve(index, custom)
            .ok()
            .and_then(|e| {
                let m = e.exe.metadata().ok()?;
                Some(format!("{}\n{}|{}", e.name, e.exe.display(), stamp(&m)))
            });
        Ok(Self {
            root: root.to_owned(),
            main: main.to_owned(),
            key,
            settings,
            engine,
        })
    }
    fn directory(&self, kind: &str) -> PathBuf {
        self.root
            .join(".texeed")
            .join(kind)
            .join(&self.key)
            .join("gpui")
    }
    fn prepare(&self, kind: &str) -> Result<Checked> {
        let header = checked(&self.root, true)?;
        let mut p = self.root.clone();
        let mut lock = header;
        for part in [".texeed", kind, &self.key, "gpui"] {
            p.push(part);
            let next = parent_lock(&p)?;
            drop(lock);
            lock = next;
        }
        Ok(lock)
    }
    fn key_for(&self, p: &Path) -> Result<String> {
        if let Ok(rel) = p.strip_prefix(&self.root) {
            ensure!(
                relative(rel)
                    && !rel
                        .components()
                        .next()
                        .unwrap()
                        .as_os_str()
                        .eq_ignore_ascii_case(".texeed"),
                "无效的项目依赖"
            );
            return Ok(format!("local:{}", rel.display()));
        }
        ensure!(local_drive(p), "无法验证外部依赖");
        Ok(format!("external:{}", p.display()))
    }
    fn fingerprint(&self, key: &str) -> Result<(String, SystemTime)> {
        if let Some(rel) = key.strip_prefix("local:") {
            let p = self.root.join(rel);
            ensure!(self.key_for(&p)? == key, "缓存路径无效");
            let input = checked(&p, false)?;
            let t = input.file.metadata()?.modified()?;
            return Ok((digest(input.file, io::sink())?, t));
        }
        let path = Path::new(key.strip_prefix("external:").context("依赖无效")?);
        ensure!(
            local_drive(path) && !path.starts_with(&self.root),
            "外部依赖无效"
        );
        let m = path.metadata()?;
        ensure!(m.is_file(), "外部依赖不可用");
        Ok((format!("stamp:{}", stamp(&m)), m.modified()?))
    }
    pub(super) fn before(&self, inputs: &latex::Inputs) -> Result<Fingerprints> {
        inputs
            .files()
            .map(|p| {
                let k = self.key_for(p)?;
                let (s, _) = self.fingerprint(&k)?;
                Ok((k, s))
            })
            .collect()
    }

    fn recorder(&self, file: &Path, keys: &mut std::collections::BTreeSet<String>) -> Result<()> {
        let dir = file.parent().unwrap();
        let fls = short(&file.with_extension("fls"))?;
        let log = tool_output(&fls);
        ensure!(
            log.lines().any(|s| s.starts_with("INPUT ")),
            "编译器未记录输入"
        );
        for line in log.lines().filter_map(|s| s.strip_prefix("INPUT ")) {
            let p = std::path::absolute(
                self.main
                    .parent()
                    .unwrap()
                    .join(line.trim().trim_matches('"')),
            )?;
            if p.starts_with(dir) || p.starts_with(self.root.join(".texeed")) {
                continue;
            }
            keys.insert(self.key_for(&p)?);
            ensure!(keys.len() <= 10000, "依赖过多");
        }
        Ok(())
    }
    pub(super) fn publish(
        &self,
        pdf: &Pdf,
        inputs: &mut latex::Inputs,
        before: Fingerprints,
        started: SystemTime,
        stop: &StopSignal,
    ) -> Result<()> {
        let engine = self.engine.as_ref().context("无法识别排版工具")?;
        let mut keys = before
            .keys()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>();
        for p in inputs.files() {
            keys.insert(self.key_for(p)?);
        }
        let recorded = self.recorder(&pdf.file, &mut keys);
        // No recorder (e.g. Tectonic) still produces a usable last-good
        // preview, but it must not suppress the next automatic compilation.
        let mut verified = recorded.is_ok() && !inputs.unresolved_bibliography;
        let mut after = Fingerprints::new();
        for k in keys {
            ensure!(!stop.load(Ordering::Acquire), "已停止编译");
            if let Some(rel) = k.strip_prefix("local:") {
                inputs.record(self.root.join(rel));
            }
            if let Ok((s, t)) = self.fingerprint(&k) {
                verified &= match before.get(&k) {
                    Some(old) => old == &s,
                    None => t <= started,
                };
                if let Some(rel) = k.strip_prefix("local:") {
                    inputs.recorded_source(self.root.join(rel), &s);
                }
                after.insert(k, s);
            } else {
                verified = false;
            }
        }
        if let Ok(_guard) = self.prepare("build") {
            for ext in ["fls", "log", "aux", "bbl"] {
                if let Ok(data) = short(&pdf.file.with_extension(ext)) {
                    let _ = storage::replace(
                        &self.directory("build").join(format!("preview.{ext}")),
                        &data,
                    );
                }
            }
        }
        let _guard = self.prepare("preview")?;
        let folder = self.directory("preview");
        let mut outputs = Fingerprints::new();
        // Install sidecars first and the manifest last. Every restored byte
        // is checked against the same manifest before SyncTeX is enabled.
        for ext in ARTIFACTS.iter().rev() {
            let src = pdf.file.with_extension(ext);
            if !src.try_exists()? {
                continue;
            }
            let input = checked(&src, false)?;
            let mut tmp = tempfile::NamedTempFile::new_in(&folder)?;
            let signature = digest(input.file, &mut tmp)?;
            tmp.as_file().sync_all()?;
            ensure!(!stop.load(Ordering::Acquire), "已停止编译");
            tmp.persist(folder.join(format!("preview.{ext}")))?;
            outputs.insert(ext.to_string(), signature);
        }
        let info = Manifest {
            version: if verified { 1 } else { 0 },
            root: self.root.clone(),
            main: self.main.clone(),
            settings: self.settings.clone(),
            engine: engine.clone(),
            inputs: after,
            outputs,
        };
        let bytes = serde_json::to_vec(&info)?;
        ensure!(bytes.len() as u64 <= CAP, "缓存记录过大");
        storage::replace(&folder.join("preview.texeed-cache.json"), &bytes)?;
        if let Err(e) = recorded {
            bail!("未能完整记录依赖。{e:#}")
        }
        ensure!(verified, "依赖无法核对或在编译期间改变");
        inputs.snapshot = Some(Arc::new(InputSnapshot {
            cache: self.clone(),
            inputs: info.inputs,
        }));
        Ok(())
    }
    fn verify(&self, m: &Manifest, inputs: &mut latex::Inputs) -> Result<()> {
        ensure!(
            m.version == 1
                && m.root == self.root
                && m.main == self.main
                && m.settings == self.settings
                && Some(&m.engine) == self.engine.as_ref()
                && m.inputs.len() <= 10000,
            "编译设置已变化"
        );
        for p in inputs.files() {
            ensure!(m.inputs.contains_key(&self.key_for(p)?), "新增依赖");
        }
        for (k, s) in &m.inputs {
            ensure!(&self.fingerprint(k)?.0 == s, "编译依赖已变更");
        }
        for (k, s) in &m.inputs {
            if let Some(rel) = k.strip_prefix("local:") {
                inputs.recorded_source(self.root.join(rel), s);
                inputs.record(self.root.join(rel))
            }
        }
        Ok(())
    }
    pub(super) fn load(
        &self,
        source: &str,
        stop: &StopSignal,
    ) -> Option<(Pdf, latex::Inputs, bool)> {
        let mut inputs = latex::Inputs::scan(&self.root, &self.main, source);
        let folder = self.directory("preview");
        let manifest = short(&folder.join("preview.texeed-cache.json"))
            .ok()
            .and_then(|s| serde_json::from_slice::<Manifest>(&s).ok());
        let home = self.main.parent()?;
        let sibling = self.main.with_extension("pdf");
        let path = sibling.file_name()?;
        let old = self.root.join(".texeed/preview");
        let mut choices = vec![folder.join("preview.pdf"), old.join(&self.key).join(path)];
        if home == self.root {
            choices.push(old.join(path))
        }
        choices.extend([sibling.clone(), home.join("build").join(path)]);
        for (i, p) in choices.into_iter().enumerate() {
            if stop.load(Ordering::Acquire) {
                return None;
            }
            if !p.is_file() {
                continue;
            }
            let own = (i == 0).then_some(manifest.as_ref()).flatten();
            if let Ok((pdf, matched)) = copy_preview(&p, own, stop) {
                let current = matched && own.is_some_and(|m| self.verify(m, &mut inputs).is_ok());
                if current && let Some(m) = manifest {
                    inputs.snapshot = Some(Arc::new(InputSnapshot {
                        cache: self.clone(),
                        inputs: m.inputs,
                    }));
                }
                return Some((pdf, inputs, current));
            }
        }
        None
    }
}
fn copy_preview(source: &Path, m: Option<&Manifest>, stop: &StopSignal) -> Result<(Pdf, bool)> {
    let dir = tempfile::Builder::new()
        .prefix("texeed-restore-")
        .tempdir()?;
    let file = dir.path().join("preview.pdf");
    let mut matched = m.is_some();
    for ext in ARTIFACTS {
        let expected = m.and_then(|m| m.outputs.get(ext));
        if ext != "pdf" && expected.is_none() {
            continue;
        }
        let input = checked(&source.with_extension(ext), false);
        if ext != "pdf" && input.is_err() {
            matched = false;
            continue;
        }
        let input = input?;
        let mut output = fs::File::create(file.with_extension(ext))?;
        let signature = digest(input.file, &mut output)?;
        matched &= expected == Some(&signature);
    }
    let pdf = analyze(file, dir, stop)?;
    Ok((pdf, matched))
}

impl latex::Inputs {
    // SyncTeX may reference an input opened through a macro which the
    // literal scanner could not resolve. Verify the exact bytes that were
    // fingerprinted for the preview before admitting this as a jump target.
    fn recorded_source(&mut self, path: PathBuf, fingerprint: &str) {
        use sha2::{Digest, Sha256};
        if !storage::editable(&path)
            || self.sources.contains_key(&path)
            || self.sources.len() >= 1024
        {
            return;
        }
        let Ok(input) = crate::safe_path::checked(&path, false) else {
            return;
        };
        if !input
            .file
            .metadata()
            .is_ok_and(|m| m.len() <= 8 * 1024 * 1024)
        {
            return;
        }
        let mut data = Vec::new();
        if input
            .file
            .take(8 * 1024 * 1024 + 1)
            .read_to_end(&mut data)
            .is_err()
        {
            return;
        }
        if hex(&Sha256::digest(&data)) != fingerprint {
            return;
        }
        let Ok((_, decoded)) = crate::encoding::Encoding::decode(&data) else {
            return;
        };
        std::sync::Arc::make_mut(&mut self.sources).insert(
            path,
            Sha256::digest(decoded.replace("\r\n", "\n").as_bytes()).into(),
        );
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    #[ignore = "requires TeX Live with PDFium"]
    fn preview_roundtrip() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().join("文稿 例子");
        fs::create_dir_all(root.join("nested"))?;
        let main = root.join("文章.tex");
        let source = r"\documentclass{article}
\def\chapterpath{piece.tex}
\begin{document}
\input{\chapterpath}
\end{document}";
        let part = root.join("piece.tex");
        fs::write(&main, source)?;
        fs::write(&part, "one")?;
        for engine in [2, 0] {
            let stop = StopSignal::default();
            let c = Cache::new(&root, &main, engine, "")?;
            let mut inputs = latex::Inputs::scan(&root, &main, source);
            let before = c.before(&inputs)?;
            let start = SystemTime::now();
            let (pdf, _) = compile(&main, &stop, engine, "")?;
            c.publish(&pdf, &mut inputs, before, start, &stop)?;
            let (restored, known, current) = c.load(source, &stop).unwrap();
            assert!(current && known.contains(&part));
            assert!(known.sources.contains_key(&part));
            assert!(inputs.sources.contains_key(&part));
            for deps in [&inputs, &known] {
                assert!(deps.snapshot.as_ref().unwrap().current(&stop));
            }
            assert_eq!(fs::read(&restored.file)?, fs::read(&pdf.file)?);
            assert!(restored.file.with_extension("synctex.gz").exists());
            let other = Cache::new(&root, &root.join("nested/文章.tex"), engine, "")?;
            assert_ne!(other.key, c.key);
            assert!(other.load(source, &stop).is_none());
            assert!(
                !Cache::new(&root, &main, 4, "")?
                    .load(source, &stop)
                    .unwrap()
                    .2
            );
            fs::write(&part, "two")?;
            for deps in [&inputs, &known] {
                assert!(!deps.snapshot.as_ref().unwrap().current(&stop));
            }
            assert!(!c.load(source, &stop).unwrap().2);
            fs::write(&part, "one")?;
            assert!(c.load(source, &stop).unwrap().2);
            fs::write(
                c.directory("preview").join("preview.synctex.gz"),
                b"invalid",
            )?;
            assert!(!c.load(source, &stop).unwrap().2);
            fs::write(
                c.directory("preview").join("preview.texeed-cache.json"),
                b"invalid",
            )?;
            assert!(!c.load(source, &stop).unwrap().2);
        }
        Ok(())
    }
    #[::core::prelude::v1::test]
    fn invalid_paths_never_escape_cache() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let c = Cache::new(root, &root.join("main.tex"), 2, "")?;
        for key in [
            "local:../secret",
            r"local:\s",
            r"local:.texeed\a",
            r"external:\\outside\secret",
            "local:paper.tex:stream",
        ] {
            assert!(c.fingerprint(key).is_err(), "{key}");
        }
        let other = tempfile::tempdir()?;
        if std::os::windows::fs::symlink_dir(other.path(), root.join(".texeed")).is_ok() {
            assert!(c.prepare("preview").is_err());
            assert_eq!(fs::read_dir(other.path())?.count(), 0);
        }
        Ok(())
    }
}
