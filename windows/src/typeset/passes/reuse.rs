//! A bbl is executable TeX. Keep one private, atomic record per entry.
//! Never seed the next build with a bbl supplied in the project directory.
use super::*;
use std::os::windows::fs::MetadataExt;

pub(in crate::typeset) struct Pending {
    path: PathBuf,
    data: Vec<u8>,
}

impl Pending {
    pub(in crate::typeset) fn save(self) -> Result<()> {
        let folder = self.path.parent().unwrap();
        let home = folder.parent().unwrap();
        fs::create_dir_all(home)?;
        let _home = checked(home, true)?;
        fs::create_dir_all(folder)?;
        let _folder = checked(folder, true)?;
        storage::replace(&self.path, &self.data)
    }
}

pub(super) struct Slot {
    path: PathBuf,
    signature: [u8; 32],
}

fn field(hash: &mut Sha256, data: &[u8]) {
    hash.update((data.len() as u64).to_le_bytes());
    hash.update(data);
}

impl Slot {
    pub(super) fn new(
        home: &Path,
        main: &Path,
        cmd: &Command,
        r: &Request,
        exe: &Path,
    ) -> Result<Self> {
        let path = main.as_os_str().as_encoded_bytes();
        let mut hash = Sha256::new();
        hash.update(b"texeed-bib-1");
        field(&mut hash, path);
        hash.update(r.key);
        for program in [Path::new(cmd.get_program()), exe] {
            let meta = program.metadata()?;
            field(&mut hash, program.as_os_str().as_encoded_bytes());
            hash.update(meta.len().to_le_bytes());
            hash.update(meta.last_write_time().to_le_bytes());
        }
        for key in [
            "TEXINPUTS",
            "BIBINPUTS",
            "BSTINPUTS",
            "TEXMFHOME",
            "BIBER_CONFIG",
        ] {
            field(
                &mut hash,
                std::env::var_os(key).unwrap_or_default().as_encoded_bytes(),
            );
        }
        Ok(Self {
            path: home
                .join("bibliography")
                .join(format!("{}.bin", cache::hex(&Sha256::digest(path)))),
            signature: hash.finalize().into(),
        })
    }

    pub(super) fn restore(&self, output: &Path) -> Result<()> {
        let mut file = checked(&self.path, false)?.file;
        let len = file.metadata()?.len();
        ensure!((65..=4 * 1024 * 1024 + 64).contains(&len), "无效文献缓存");
        let mut signature = [0; 32];
        file.read_exact(&mut signature)?;
        ensure!(signature == self.signature, "文献输入已改变");
        let mut digest = [0; 32];
        file.read_exact(&mut digest)?;
        let mut data = Vec::new();
        file.take(len - 64).read_to_end(&mut data)?;
        ensure!(
            data.len() as u64 == len - 64 && Sha256::digest(&data)[..] == digest,
            "文献输出已改变"
        );
        storage::replace(output, &data)
    }

    pub(super) fn pending(self, bbl: &[u8]) -> Pending {
        let mut data = Vec::with_capacity(bbl.len() + 64);
        data.extend_from_slice(&self.signature);
        data.extend_from_slice(&Sha256::digest(bbl));
        data.extend_from_slice(bbl);
        Pending {
            path: self.path,
            data,
        }
    }
}

pub(super) fn resource(hash: &mut Sha256, path: &Path) -> Result<()> {
    field(hash, path.as_os_str().as_encoded_bytes());
    let file = checked(path, false)?.file;
    hash.update(cache::digest(file, std::io::sink())?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn a_modified_or_foreign_bbl_cannot_seed_the_next_build() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("state/bibliography/one.bin");
        let output = dir.path().join("preview.bbl");
        let slot = |byte| Slot {
            path: path.clone(),
            signature: [byte; 32],
        };
        slot(7).pending(b"original").save()?;
        slot(7).restore(&output)?;
        assert_eq!(fs::read(&output)?, b"original");
        fs::write(&output, b"other")?;
        assert!(slot(6).restore(&output).is_err());
        let mut data = fs::read(&path)?;
        data[65] ^= 1;
        fs::write(&path, data)?;
        assert!(slot(7).restore(&output).is_err());
        assert_eq!(fs::read(&output)?, b"other");
        Ok(())
    }
    #[::core::prelude::v1::test]
    fn dependency_graph_follows_children_and_local_styles_across_build_directories() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let wd = dir.path();
        let request = |folder: &str| -> Result<_> {
            let build = wd.join(folder);
            fs::create_dir_all(&build)?;
            fs::write(
                build.join("preview.aux"),
                r"\@input{child.aux}\bibstyle{plain}\bibdata{中文}",
            )?;
            fs::write(build.join("child.aux"), r"\citation{a}")?;
            Ok(inspect(&build, wd)?.unwrap())
        };
        assert!(!request("one")?.cacheable);
        fs::write(wd.join("中文.bib"), "abc")?;
        let bare = request("one")?;
        assert!(bare.cacheable);
        assert_eq!(bare.key, request("two")?.key);
        fs::write(wd.join("plain.bst"), "data")?;
        let local = request("two")?;
        assert_ne!(local.key, bare.key);
        fs::write(wd.join("plain.bst"), "next")?;
        let updated = request("one")?;
        assert_ne!(updated.key, local.key);
        fs::write(wd.join("one/child.aux"), r"\citation{b}")?;
        assert_ne!(inspect(&wd.join("one"), wd)?.unwrap().key, updated.key);
        Ok(())
    }
}
