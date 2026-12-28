//! Search the configured toolchain before spawning from a document directory.
//! Use absolute executable paths to avoid picking up a project-local program.
use anyhow::{Context, Result, ensure};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

pub const LABELS: [&str; 6] = [
    "自动选择",
    "latexmk（自动管理交叉引用与文献）",
    "XeLaTeX（推荐中文项目）",
    "pdfLaTeX",
    "LuaLaTeX",
    "Tectonic",
];
const NAMES: [&str; 5] = ["latexmk", "xelatex", "pdflatex", "lualatex", "tectonic"];

pub struct Tools(Vec<PathBuf>);
impl Tools {
    pub fn detect() -> Self {
        let mut dirs: Vec<_> = env::split_paths(&env::var_os("PATH").unwrap_or_default())
            .filter(|p| p.is_absolute())
            .collect();
        for base in [
            "LOCALAPPDATA",
            "APPDATA",
            "ProgramFiles",
            "ProgramFiles(x86)",
        ]
        .into_iter()
        .filter_map(env::var_os)
        .map(PathBuf::from)
        {
            for path in ["MiKTeX", "MiKTeX 2.9", "Programs/MiKTeX"] {
                let bin = base.join(path).join("miktex/bin");
                dirs.extend([bin.join("x64"), bin]);
            }
        }
        let drive = format!(r"{}\", env::var("SystemDrive").unwrap_or("C:".into()));
        for base in [
            Some(PathBuf::from(drive)),
            env::var_os("ProgramFiles").map(PathBuf::from),
        ]
        .into_iter()
        .flatten()
        {
            let mut versions = fs::read_dir(base.join("texlive"))
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.path())
                .collect::<Vec<_>>();
            versions.sort_unstable();
            for path in versions.into_iter().rev() {
                dirs.extend([path.join("bin/windows"), path.join("bin/win32")])
            }
        }
        Self(dirs)
    }
    pub fn find(&self, name: &str) -> Option<PathBuf> {
        let exe = format!("{name}.exe");
        self.0
            .iter()
            .map(|dir| dir.join(&exe))
            .find(|p| p.is_file())
    }
    pub fn list(&self) -> Vec<(&'static str, PathBuf)> {
        NAMES
            .into_iter()
            .filter_map(|n| Some((n, self.find(n)?)))
            .collect()
    }
    pub fn resolve(&self, index: usize, custom: &str) -> Result<Engine> {
        ensure!(index <= NAMES.len(), "未知排版引擎");
        let requested = index.checked_sub(1).map(|i| NAMES[i]);
        let (name, exe) = if !custom.trim().is_empty() {
            let path = executable(custom)?;
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            let name = requested
                .or_else(|| NAMES.into_iter().find(|n| n.eq_ignore_ascii_case(&stem)))
                .context("自定义编译器路径需要同时选择对应的编译引擎。")?;
            (name, path)
        } else if let Some(n) = requested {
            (
                n,
                self.find(n)
                    .with_context(|| format!("未找到 {n}，请在设置中填写可执行文件路径。"))?,
            )
        } else {
            self.list()
                .into_iter()
                .next()
                .context("未找到 LaTeX 编译器。请安装 TeX Live、MiKTeX 或 Tectonic。")?
        };
        Ok(Engine {
            name,
            exe,
            xetex: name == "latexmk" && self.find("xelatex").is_some(),
        })
    }
}
pub fn executable(raw: &str) -> Result<PathBuf> {
    let path = PathBuf::from(raw.trim().trim_matches('"'));
    ensure!(
        path.is_absolute() && path.is_file(),
        "找不到可执行文件，请检查路径。"
    );
    ensure!(
        path.extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("exe")),
        "请选择 .exe 文件，不支持命令行脚本。"
    );
    Ok(path)
}
pub struct Engine {
    pub name: &'static str,
    pub(crate) exe: PathBuf,
    xetex: bool,
}
impl Engine {
    pub fn command(&self, source: &Path, out: &Path) -> Result<(Command, usize, PathBuf)> {
        let mut cmd = Command::new(&self.exe);
        let root = source.parent().context("未找到主文件所在目录")?;
        cmd.current_dir(root);
        let file = source.file_name().context("主文件名无效")?;
        if self.name == "tectonic" {
            cmd.args([
                "-X",
                "compile",
                "--untrusted",
                "--synctex",
                "--keep-logs",
                "--keep-intermediates",
                "--outdir",
            ])
            .arg(out)
            .arg(source);
            return Ok((cmd, 1, out.join(file).with_extension("pdf")));
        }
        let managed = self.name == "latexmk";
        let output = out.to_string_lossy().replace('\\', "/");
        if managed {
            cmd.args(["-norc", if self.xetex { "-xelatex" } else { "-pdf" }])
                .arg(format!("-outdir={output}"));
        } else {
            cmd.arg("-recorder")
                .arg(format!("-output-directory={output}"));
        }
        cmd.args([
            "-no-shell-escape",
            "-interaction=nonstopmode",
            "-halt-on-error",
            "-file-line-error",
            "-synctex=1",
            "-jobname=preview",
        ])
        .arg(driver(file, out)?);
        Ok((cmd, if managed { 1 } else { 4 }, out.join("preview.pdf")))
    }
}
fn driver(file: &std::ffi::OsStr, out: &Path) -> Result<String> {
    let name = format!("./{}", file.to_string_lossy());
    if name.contains(['%', '{', '}', '\r', '\n', '#']) {
        return Ok(name);
    }
    let dir = out.join("texeed-driver");
    fs::create_dir_all(&dir)?;
    let driver = dir.join("texeed-layout.tex");
    let tex = format!(
        "{}\n\\input{{\\detokenize{{{name}}}}}\n",
        include_str!("../assets/layout.tex")
    );
    fs::write(&driver, tex)?;
    Ok(driver.to_string_lossy().replace('\\', "/"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn configured_paths_and_priority() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let tools = Tools(vec![temp.path().into()]);
        for n in [
            "pdflatex.exe",
            "xelatex.exe",
            "latexmk.exe",
            "custom.exe",
            "custom.bat",
        ] {
            fs::write(temp.path().join(n), "")?;
        }
        assert_eq!(tools.resolve(0, "")?.name, "latexmk");
        assert_eq!(tools.resolve(2, "")?.name, "xelatex");
        assert!(tools.resolve(4, "").is_err());
        let custom = temp.path().join("custom.exe");
        let custom = custom.to_str().unwrap();
        assert!(tools.resolve(0, custom).is_err());
        assert_eq!(tools.resolve(3, custom)?.name, "pdflatex");
        assert!(tools.resolve(3, &custom.replace(".exe", ".bat")).is_err());
        let (cmd, passes, _) = tools
            .resolve(0, "")?
            .command(&temp.path().join("-test.tex"), temp.path())?;
        assert_eq!(passes, 1);
        let args = cmd
            .get_args()
            .map(|s| s.to_string_lossy())
            .collect::<Vec<_>>();
        assert!(
            fs::read_to_string(temp.path().join("texeed-driver/texeed-layout.tex"))?
                .contains("./-test.tex")
        );
        for arg in ["-norc", "-no-shell-escape", "-xelatex"] {
            assert!(args.iter().any(|s| s == arg))
        }
        Ok(())
    }
}
