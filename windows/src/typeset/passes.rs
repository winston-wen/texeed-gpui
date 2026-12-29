//! Direct LaTeX engines need a bibliography pass between typesetting runs.
//! Keep auxiliary files local to this invocation. Never execute a program
//! name taken from a document or reuse a previous invocation's PDF.
mod reuse;
use super::*;
use crate::safe_path::checked;
use regex::Regex;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    sync::LazyLock,
};

static DIRECTIVE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\\(citation|bibdata|bibstyle|@input)\s*\{([^}]*)\}").unwrap());
static RERUN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)rerun to get|label\(s\) may have changed|(?:re)?run LaTeX|run (?:LaTeX|TeX) again|rerunfilecheck Warning:[^\r\n]*has changed").unwrap()
});
static RESOURCES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<bcf:datasource\b[^>]*>([^<]+)</bcf:datasource>").unwrap());

fn local(root: &Path, name: &str) -> Result<PathBuf> {
    let name = Path::new(name);
    ensure!(name.components().all(|c|matches!(c,std::path::Component::Normal(n) if n.to_str().is_some_and(safe_path::checked_name))||matches!(c,std::path::Component::CurDir)), "无效的辅助文件路径");
    let path = std::path::absolute(root.join(name))?;
    ensure!(path.starts_with(root), "辅助文件超出构建目录");
    Ok(path)
}
pub(super) fn bytes(path: &Path) -> Result<Vec<u8>> {
    let mut f = checked(path, false)?.file;
    ensure!(f.metadata()?.len() <= 4 * 1024 * 1024, "辅助文件过大");
    let mut result = Vec::new();
    f.read_to_end(&mut result)?;
    Ok(result)
}
fn state(dir: &Path) -> Result<[u8; 32]> {
    let mut items = BTreeMap::new();
    let mut folders = vec![dir.to_owned()];
    let mut count = 0;
    while let Some(p) = folders.pop() {
        let _parent = checked(&p, true)?;
        for item in fs::read_dir(p)? {
            let item = item?;
            count += 1;
            ensure!(count <= 10000, "排版辅助文件过多");
            let path = item.path();
            let info = path.symlink_metadata()?;
            ensure!(!latex::reparse(&info), "排版输出不可使用符号链接");
            if info.is_dir() {
                folders.push(path);
                continue;
            }
            if matches!(
                path.extension().and_then(|s| s.to_str()),
                Some("aux" | "toc" | "lof" | "lot" | "out" | "nav" | "snm" | "loa" | "lol" | "thm")
            ) {
                items.insert(path.clone(), Sha256::digest(bytes(&path)?));
            }
        }
    }
    let mut hash = Sha256::new();
    for (p, h) in items {
        hash.update(p.as_os_str().as_encoded_bytes());
        hash.update(h)
    }
    Ok(hash.finalize().into())
}

struct Request {
    tool: &'static str,
    key: [u8; 32],
    aux: BTreeMap<PathBuf, String>,
    resources: Vec<PathBuf>,
    cacheable: bool,
}
fn resolve(wd: &Path, name: &str, suffix: &str) -> Result<PathBuf> {
    let name = name.trim().trim_matches('"');
    let mut p = std::path::absolute(wd.join(name))?;
    if !p
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case(suffix))
    {
        p = std::path::absolute(wd.join(format!("{name}.{suffix}")))?;
    }
    Ok(p)
}
fn inspect(build: &Path, wd: &Path) -> Result<Option<Request>> {
    let mut hash = Sha256::new();
    let mut pending = vec![build.join("preview.aux")];
    let mut aux = BTreeMap::new();
    let mut bibtex = false;
    let mut resources = std::collections::BTreeSet::new();
    let mut cacheable = true;
    let mut total = 0;
    while let Some(path) = pending.pop() {
        if !path.try_exists()? {
            cacheable = false;
            continue;
        }
        if aux.contains_key(&path) {
            continue;
        }
        ensure!(aux.len() < 1024, "辅助文件依赖过多");
        let data = bytes(&path)?;
        total += data.len();
        ensure!(total <= 32 * 1024 * 1024, "辅助文件总量过大");
        let text = tool_output(&data);
        hash.update(path.strip_prefix(build)?.as_os_str().as_encoded_bytes());
        hash.update([0]);
        for m in DIRECTIVE.captures_iter(&text) {
            hash.update(m[0].as_bytes());
            match &m[1] {
                "@input" => pending.push(local(build, m[2].trim())?),
                "bibdata" | "bibstyle" => {
                    let is_data = &m[1] == "bibdata";
                    bibtex |= is_data;
                    for name in m[2].split(',') {
                        let p = resolve(wd, name, if is_data { "bib" } else { "bst" })?;
                        if p.is_file() {
                            resources.insert(p);
                        } else if is_data || name.contains(['/', '\\', ':']) {
                            // Only a bare distribution style may remain unresolved.
                            cacheable = false;
                        }
                    }
                }
                _ => {}
            }
        }
        aux.insert(path, text);
    }
    let bcf = build.join("preview.bcf");
    let tool = if bibtex {
        "bibtex"
    } else if bcf.try_exists()? {
        let data = bytes(&bcf)?;
        hash.update(&data);
        for item in RESOURCES.captures_iter(&tool_output(&data)) {
            let name = item[1].trim().replace("&amp;", "&");
            ensure!(!name.contains("://"), "文献处理仅支持本地文件");
            let p = std::path::absolute(wd.join(name))?;
            if p.is_file() {
                resources.insert(p);
            } else {
                cacheable = false;
            }
        }
        "biber"
    } else {
        return Ok(None);
    };
    hash.update(tool);
    cacheable &= !resources.is_empty();
    for file in &resources {
        if reuse::resource(&mut hash, file).is_err() {
            cacheable = false;
        }
    }
    Ok(Some(Request {
        tool,
        key: hash.finalize().into(),
        aux,
        cacheable,
        resources: resources.into_iter().collect(),
    }))
}

// BibTeX cannot reliably open Unicode names or names with spaces. Stage
// rewritten copies of the aux graph and point them at ASCII aliases.
fn prepare(request: &Request, build: &Path, wd: &Path, run: &Path) -> Result<()> {
    let mut aliases = BTreeMap::<PathBuf, String>::new();
    for (path, text) in &request.aux {
        let target = run.join(path.strip_prefix(build)?);
        fs::create_dir_all(target.parent().unwrap())?;
        let mut next = String::new();
        let mut cursor = 0;
        for m in DIRECTIVE.captures_iter(text) {
            let suffix = match &m[1] {
                "bibdata" => "bib",
                "bibstyle" => "bst",
                _ => continue,
            };
            let names = m.get(2).unwrap();
            next.push_str(&text[cursor..names.start()]);
            cursor = names.end();
            for (i, raw) in names.as_str().split(',').enumerate() {
                if i > 0 {
                    next.push(',')
                }
                let p = resolve(wd, raw, suffix)?;
                if !p.is_file() {
                    next.push_str(raw);
                    continue;
                }
                if !aliases.contains_key(&p) {
                    let alias = format!("resource{}", aliases.len());
                    let mut source = checked(&p, false)?;
                    let mut target = fs::File::create_new(run.join(format!("{alias}.{suffix}")))?;
                    std::io::copy(&mut source.file, &mut target)?;
                    aliases.insert(p.clone(), alias);
                }
                next.push_str(&aliases[&p]);
            }
        }
        next.push_str(&text[cursor..]);
        fs::write(target, next)?;
    }
    Ok(())
}

fn bibliography(
    r: &Request,
    exe: &Path,
    build: &Path,
    wd: &Path,
    stop: &StopSignal,
) -> Result<String> {
    let mut cmd = Command::new(exe);
    let output = build.join("preview.bbl");
    let log = if r.tool == "bibtex" {
        let tmp = tempfile::tempdir()?;
        prepare(r, build, wd, tmp.path())?;
        cmd.current_dir(tmp.path()).arg("preview");
        let log = execute(&mut cmd, stop, build)?;
        let data = bytes(&tmp.path().join("preview.bbl"))?;
        storage::replace(&output, &data)?;
        log
    } else {
        cmd.current_dir(wd)
            .arg("--input-directory")
            .arg(build)
            .arg("--output-directory")
            .arg(build)
            .arg("preview");
        if output.try_exists()? {
            fs::remove_file(&output)?
        }
        execute(&mut cmd, stop, build)?
    };
    ensure!(
        checked(&output, false)?.file.metadata()?.len() > 0,
        "{} 未生成文献文件。",
        r.tool
    );
    Ok(log)
}
pub(super) fn run(
    source: &Path,
    inputs: &mut latex::Inputs,
    build: &Path,
    cmd: &mut Command,
    stop: &StopSignal,
    home: Option<&Path>,
) -> Result<(String, Option<reuse::Pending>)> {
    let wd = source.parent().unwrap();
    let output = build.join("preview.bbl");
    let mut pending = None;
    let mut key = None;
    let mut processed = HashSet::new();
    let mut previous = state(build)?;
    let mut log = String::new();
    for pass in 1..=4 {
        ensure!(!stop.load(Ordering::Acquire), "已停止编译");
        // Keep the previous pass's aux and bbl, never its output files.
        for ext in [
            "pdf",
            "log",
            "fls",
            "synctex",
            "synctex.gz",
            "texeed-layout",
            "bcf",
        ] {
            let p = build.join(format!("preview.{ext}"));
            if p.try_exists()? {
                fs::remove_file(p)?
            }
        }
        let run = execute(cmd, stop, build).with_context(|| format!("第 {pass} 遍排版失败。"))?;
        log.push_str(&format!("第 {pass} 遍排版\n{run}\n"));
        let pass_log = bytes(&build.join("preview.log"))
            .map(|b| tool_output(&b))
            .unwrap_or(run);
        let next = state(build)?;
        let mut again = previous != next || RERUN.is_match(&pass_log);
        previous = next;
        if let Some(r) = inspect(build, wd)? {
            inputs.unresolved_bibliography |= !r.cacheable;
            let request = pass_log
                .to_ascii_lowercase()
                .contains(&format!("run {}", r.tool));
            let current = bytes(&output)
                .ok()
                .map(|data| (r.key, Sha256::digest(data)));
            if key.is_none() || key != current || request && !processed.contains(&r.key) {
                ensure!(pass < 4, "第 4 遍后文献依赖仍未稳定，请检查引用和配置。");
                ensure!(!stop.load(Ordering::Acquire), "已停止编译");
                let exe = engine::Tools::detect()
                    .find(r.tool)
                    .with_context(|| format!("未找到文献处理工具 {}。", r.tool))?;
                let slot = home
                    .filter(|_| r.cacheable)
                    .and_then(|home| reuse::Slot::new(home, source, cmd, &r, &exe).ok());
                // A fresh build directory has no bbl on pass one. Honor a
                // persistent rerun request after LaTeX has read the restored file.
                let reused = pass == 1 && slot.as_ref().is_some_and(|s| s.restore(&output).is_ok());
                if reused {
                    log.push_str(&format!("文献输入未改变，复用 {} 结果。\n", r.tool));
                } else {
                    let result = bibliography(&r, &exe, build, wd, stop)?;
                    log.push_str(&format!("{}\n{result}\n", r.tool));
                    processed.insert(r.key);
                }
                let data = bytes(&output)?;
                key = Some((r.key, Sha256::digest(&data)));
                pending = slot.filter(|_| !reused).map(|s| s.pending(&data));
                for p in r.resources {
                    inputs.record(p)
                }
                again = true;
            }
        }
        if !again {
            log.push_str(&format!("辅助文件已稳定，完成 {pass} 遍编译。"));
            break;
        }
    }
    Ok((log, pending))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    #[ignore = "requires TeX Live with BibTeX, Biber and PDFium"]
    fn reference_passes() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let root = folder.path().join("稿件 draft");
        fs::create_dir_all(root.join("chap"))?;
        let main = root.join("main.tex");
        fs::write(root.join("chap/one.tex"), r"Paper \cite{work}.")?;
        let entry =
            r"@book{work,title={The Trial},author={Doe, Jane},year={2020},publisher={Example}}";
        fs::write(root.join("文献.bib"), entry)?;
        fs::write(root.join("refs.bib"), entry)?;
        for (tool, body) in [
            (
                "bibtex",
                r"\begin{document}\include{chap/one}\bibliographystyle{plain}\bibliography{文献}",
            ),
            (
                "biber",
                r"\usepackage[backend=biber]{biblatex}\addbibresource{refs.bib}\begin{document}\include{chap/one}\printbibliography",
            ),
        ] {
            fs::write(
                &main,
                format!("\\documentclass{{article}}\n{body}\n\\end{{document}}"),
            )?;
            let home = folder.path().join("state");
            let resource = if tool == "bibtex" {
                root.join("文献.bib")
            } else {
                root.join("refs.bib")
            };
            let build = || -> Result<_> {
                let mut inputs = latex::Inputs::scan(&root, &main, &fs::read_to_string(&main)?);
                let result = compile_project(
                    &main,
                    &StopSignal::default(),
                    2,
                    "",
                    &mut inputs,
                    Some(&home),
                )?;
                assert!(inputs.contains(&resource));
                assert!(!inputs.unresolved_bibliography);
                Ok(result)
            };
            let (pdf, log) = build()?;
            let data = tool_output(&bytes(&pdf.file.with_extension("bbl"))?);
            assert!(data.contains("Trial"), "{data}");
            let last = tool_output(&bytes(&pdf.file.with_extension("log"))?);
            assert!(
                !last.contains("undefined citations")
                    && !last.contains("Citation 'work'")
                    && !last.contains("Citation \x60work'")
            );
            assert_eq!(log.lines().filter(|&s| s == tool).count(), 1);
            assert!(pdf.pages.len() >= 2);
            assert_eq!(fs::read_to_string(root.join("文献.bib"))?, entry);
            assert_eq!(fs::read_dir(&root)?.count(), 4);
            fs::write(
                root.join("chap/one.tex"),
                r"\section{Text}\label{label} Revised paper \cite{work}.",
            )?;
            let (same, log) = build()?;
            assert!(log.contains(&format!("复用 {tool} 结果")), "{log}");
            assert!(!log.lines().any(|s| s == tool), "{log}");
            assert_eq!(bytes(&same.file.with_extension("bbl"))?, data.as_bytes());
            fs::write(&resource, entry.replace("Trial", "Castle"))?;
            let (changed, log) = build()?;
            assert_eq!(log.lines().filter(|&s| s == tool).count(), 1, "{log}");
            assert!(!log.contains("复用"));
            assert!(tool_output(&bytes(&changed.file.with_extension("bbl"))?).contains("Castle"));
            fs::write(resource, entry)?;
            fs::write(root.join("chap/one.tex"), r"Paper \cite{work}.")?;
        }
        Ok(())
    }
    #[::core::prelude::v1::test]
    fn ignore_nonbibliography_aux_changes() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("preview.aux");
        let check = |label: &str, cite: &str| -> Result<_> {
            fs::write(
                &path,
                format!("\\newlabel{{{label}}}{{1}}\\citation{{{cite}}}\\bibdata{{refs}}"),
            )?;
            Ok(inspect(dir.path(), dir.path())?.unwrap().key)
        };
        assert_eq!(check("x", "one")?, check("y", "one")?);
        assert_ne!(check("x", "one")?, check("x", "two")?);
        fs::write(&path, r"\@input{../other.aux}")?;
        assert!(inspect(dir.path(), dir.path()).is_err());
        Ok(())
    }
}
