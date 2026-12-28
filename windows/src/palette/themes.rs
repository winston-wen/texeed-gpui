//! Directory lookup and color inheritance follow the Windows ThemeManager.
//! Validate the whole theme before changing any editor, preview or setting.
use super::*;
use anyhow::{Context as _, Result, ensure};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone)]
pub(crate) struct Definition {
    pub name: String,
    pub dark: bool,
    pub colors: HashMap<String, Hsla>,
}
impl Global for Definition {}
fn valid_id(id: &str) -> bool {
    (1..=80).contains(&id.len())
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}
pub(crate) fn directory() -> Result<PathBuf> {
    Ok(std::env::current_exe()?.with_file_name("Themes"))
}
fn color(s: &str) -> Option<Hsla> {
    let digits = s.strip_prefix('#')?;
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let word = u32::from_str_radix(digits, 16).ok()?;
    match digits.len() {
        6 => Some(rgb(word).into()),
        8 => Some(rgba(word.rotate_left(8)).into()),
        _ => None,
    }
}
fn parse(id: &str, src: &str, built_in: bool) -> Result<Definition> {
    let v: Value = serde_json::from_str(src.trim_start_matches('\u{feff}'))?;
    let obj = v.as_object().context("主题文件内容必须是对象。")?;
    let get = |k: &str| {
        obj.iter()
            .find_map(|(n, v)| n.eq_ignore_ascii_case(k).then_some(v))
            .unwrap_or(&Value::Null)
    };
    ensure!(get("id") == id, "主题 ID 和文件名不一致。");
    let name = get("name")
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .context("缺少主题名称。")?;
    let dark = match get("isDark") {
        Value::Null => false,
        v => v.as_bool().context("isDark 必须是布尔值。")?,
    };
    let values = get("colors").as_object().context("缺少主题颜色。")?;
    let mut colors = HashMap::new();
    if !built_in {
        colors = builtin(DARK).colors;
        if !dark {
            let light = builtin(LIGHT);
            for key in ["ChatEmphasis", "RevisionCaret"] {
                colors.insert(key.to_string(), light.colors[key]);
            }
        }
    }
    for (k, v) in values {
        ensure!(built_in || colors.contains_key(k), "未知的主题颜色 {k}。");
        let value = v
            .as_str()
            .and_then(color)
            .with_context(|| format!("主题颜色 {k} 无效。请使用 #RRGGBB 或 #AARRGGBB。"))?;
        colors.insert(k.clone(), value);
    }
    Ok(Definition {
        name: name.to_owned(),
        dark,
        colors,
    })
}
pub(crate) fn builtin(id: &str) -> Definition {
    let source = match id {
        LIGHT => include_str!("../../assets/github-light-default.json"),
        DARK => include_str!("../../assets/ristretto.json"),
        _ => unreachable!(),
    };
    parse(id, source, true).expect("bundled theme")
}
fn load_at(dir: &Path, id: &str) -> Result<Definition> {
    ensure!(valid_id(id), "主题 ID 无效。");
    let file = dir.join(format!("{id}.json"));
    if matches!(id, DARK | LIGHT) && !file.try_exists()? {
        return Ok(builtin(id));
    }
    let meta = fs::symlink_metadata(&file).context("无法读取主题文件。")?;
    ensure!(
        meta.is_file() && meta.len() <= 1024 * 1024,
        "主题文件过大或路径无效。"
    );
    parse(id, &fs::read_to_string(file)?, false)
}
pub(crate) fn load(id: &str) -> Result<Definition> {
    load_at(&directory()?, id)
}
pub(crate) fn list() -> Vec<(String, String)> {
    let mut names = vec![DARK.to_string(), LIGHT.to_string()];
    if let Ok(dir) = directory()
        && let Ok(files) = fs::read_dir(dir)
    {
        for e in files.flatten() {
            let path = e.path();
            if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("json"))
                && let Some(name) = path.file_stem().and_then(|s| s.to_str())
                && valid_id(name)
                && !names.iter().any(|s| s == name)
            {
                names.push(name.to_owned())
            }
        }
    }
    names
        .into_iter()
        .filter_map(|id| {
            let t = load(&id)
                .ok()
                .or_else(|| matches!(id.as_str(), DARK | LIGHT).then(|| builtin(&id)))?;
            Some((id, t.name))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn inherit_only_known_roles_and_preserve_alpha() -> Result<()> {
        let d = tempfile::tempdir()?;
        let file = d.path().join("sample.json");
        fs::write(
            &file,
            r##"{"ID":"sample","Name":"印刷","IsDark":false,"Colors":{"Ink":"#80ff0000"}}"##,
        )?;
        let t = load_at(d.path(), "sample")?;
        assert!(!t.dark);
        assert_eq!(t.colors["Ink"], Hsla::from(rgba(0xff000080)));
        assert_eq!(
            t.colors["RevisionCaret"],
            builtin(LIGHT).colors["RevisionCaret"]
        );
        assert_eq!(
            t.colors["PanelBackground"],
            builtin(DARK).colors["PanelBackground"]
        );
        for bad in ["../sample", "", "SAMPLE", "hello_world"] {
            assert!(load_at(d.path(), bad).is_err())
        }
        for bad in [
            r##"{"Extraneous":"#000000"}"##,
            r##"{"Ink":"#10"}"##,
            r##"{"Ink":"#-0ff00"}"##,
        ] {
            fs::write(
                &file,
                format!(r#"{{"id":"sample","name":"test","colors":{bad}}}"#),
            )?;
            assert!(load_at(d.path(), "sample").is_err())
        }
        Ok(())
    }
}
