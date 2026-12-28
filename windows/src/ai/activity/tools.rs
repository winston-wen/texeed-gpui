//! Process history keeps metadata, never the bytes of an attachment or a
//! second copy of a private revision page.
use super::*;

pub(in crate::ai) struct Call {
    id: String,
    label: String,
    args: Value,
    name: String,
}
impl Call {
    pub(in crate::ai) fn new(name: &str, raw: &str) -> Self {
        let args = serde_json::from_str(raw).unwrap_or(Value::Null);
        let action = match name {
            "workspace" => "正在查看项目目录",
            "read_answer_revision" => "正在读取指定轮次的原稿",
            "read_related_answer_revision" => "正在复核可能受影响的轮次",
            "apply_answer_revision" => "正在保存该轮整理稿",
            "await_revision_reply" | "await_user_input" => "正在准备澄清问题",
            "shell" => args["intent"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("执行项目命令"),
            "read_source" => "正在读取源码",
            "search_source" => "正在检索源码",
            "list_files" => "正在检查项目",
            "list_directory" => "正在查找目录与模板",
            "list_attachments" => "正在列出附件",
            "list_attachment_directory" => "正在查看引用文件夹",
            "read_attachment" | "read_attachment_media" => "正在读取附件",
            "search_attachments" => "正在搜索附件",
            "replace_source" => "正在修改",
            "create_source" => "正在创建文件",
            "save_project" => "正在保存项目",
            "compile_project" => "正在编译并检查结果",
            _ => "正在处理",
        };
        let label = if let Some(f) = args["file"].as_str() {
            format!("{action} · {f}")
        } else {
            action.to_owned()
        };
        Self {
            id: format!("tool-{}", uid()),
            label,
            args,
            name: name.to_owned(),
        }
    }
    fn format(&self, result: &str) -> (String, String) {
        let name = self.name.as_str();
        let error = [
            "项目操作未完成",
            "未执行本次改稿操作",
            "操作失败",
            "未授权改稿",
            "用户已发送",
            "本轮正在等待",
            "请修正问题",
        ]
        .iter()
        .any(|s| result.starts_with(s));
        let first = result.lines().next().unwrap_or("").trim();
        let mut body = result.to_owned();
        let mut failed = false;
        if name.contains("attachment") && !error {
            body = if let Ok(Value::Object(mut data)) = serde_json::from_str::<Value>(result) {
                failed = data.contains_key("error");
                for k in ["content", "base64", "image_url", "file_data", "data"] {
                    data.remove(k);
                }
                if let Some(rows) = data.get_mut("matches").and_then(Value::as_array_mut) {
                    for row in rows.iter_mut().filter_map(Value::as_object_mut) {
                        row.remove("excerpt");
                    }
                }
                serde_json::to_string_pretty(&data).unwrap_or_default()
            } else {
                failed = true;
                "附件工具未返回有效的元数据。".into()
            };
        }
        let summary = if error {
            first.to_owned()
        } else {
            match name {
                "workspace" => "已查看项目目录".into(),
                "shell" => self.shell(result, first),
                "await_revision_reply" | "await_user_input" => "本轮需要用户确认".into(),
                "read_answer_revision" => "已读取指定轮次的原稿".into(),
                "read_related_answer_revision" => "已读取可能受影响的轮次".into(),
                "read_source" if result.starts_with("文件：") => {
                    self.label.replacen("正在", "已", 1)
                }
                "search_source"
                    if !result.starts_with("未找到") && !result.starts_with("搜索词长度") =>
                {
                    "已完成源码检索".into()
                }
                "list_files" => "已检查项目文件".into(),
                "list_directory" => "已查看项目目录".into(),
                _ if failed => "附件操作未完成，详情中查看原因".into(),
                "list_attachments" => "已列出附件".into(),
                "list_attachment_directory" => "已查看引用文件夹".into(),
                "read_attachment" => "已读取附件片段".into(),
                "read_attachment_media" => "已读取图像或 PDF 附件".into(),
                "search_attachments" => "已搜索附件".into(),
                "replace_source" if result.starts_with("已修改") => {
                    format!("{} · 可在编辑器撤销", self.label.replacen("正在", "已", 1))
                }
                _ => first.to_owned(),
            }
        };
        let details = match name {
            "workspace" | "apply_answer_revision" => body,
            "await_revision_reply" | "await_user_input" if !error => summary.clone(),
            "read_answer_revision" | "read_related_answer_revision" if !error => {
                let page: Value = serde_json::from_str(result).unwrap_or_default();
                format!(
                    "已读取 {} 段，共 {} 段。",
                    array(&page["rows"]).len(),
                    page["total_rows"]
                )
            }
            "shell" => format!("命令\n{}\n\n命令输出\n{body}", text(&self.args["command"])),
            _ => format!(
                "参数\n{}\n\n结果\n{body}",
                serde_json::to_string_pretty(&self.args).unwrap_or_default()
            ),
        };
        (summary.chars().take(260).collect(), details)
    }
    fn shell(&self, result: &str, first: &str) -> String {
        if first == "Shell 退出码：0" {
            return format!("{} · 成功", self.label);
        }
        if !first.starts_with("Shell 退出码：") {
            return format!("{} · {first}", self.label);
        }
        let reason = result
            .split_once("标准错误：")
            .map_or("", |(_, s)| s.trim())
            .lines()
            .next()
            .unwrap_or("");
        if reason.is_empty() {
            format!("{} · 失败（详情中查看命令输出）", self.label)
        } else {
            format!(
                "{} · 失败。{}",
                self.label,
                reason.chars().take(120).collect::<String>()
            )
        }
    }
    pub(in crate::ai) fn emit(
        &self,
        ws: &mut Workspace,
        i: usize,
        token: &str,
        result: Option<&str>,
        cx: &mut Context<Workspace>,
    ) -> Result<()> {
        let (label, details) = if let Some(result) = result {
            self.format(result)
        } else {
            (self.label.clone(), "等待执行结果…".to_owned())
        };
        update(ws, i, token, self.id.clone(), (&label, &details), cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn attachment_activity_keeps_only_observation_metadata() {
        for name in [
            "read_attachment",
            "read_attachment_media",
            "search_attachments",
        ] {
            let call = Call::new(name, "{}");
            let (summary,detail)=call.format(r#"{"file":"a","matches":[{"line":3,"excerpt":"secret"}],"content":"secret","image_url":"secret","base64":"secret","file_data":"secret"}"#);
            assert!(
                !summary.contains("secret")
                    && !detail.contains("secret")
                    && detail.contains("line")
            );
            assert!(!call.format("secret").1.contains("secret"));
            assert!(call.format(r#"{"error":"missing"}"#).0.contains("未完成"));
        }
        let call = Call::new("read_answer_revision", "{}");
        assert_eq!(
            call.format(r#"{"rows":["private"],"total_rows":2}"#).1,
            "已读取 1 段，共 2 段。"
        );
        let call = Call::new("shell", r#"{"command":"cmd","intent":"检查"}"#);
        assert_eq!(call.format("Shell 退出码：0\n").0, "检查 · 成功");
        assert_eq!(
            call.format("Shell 退出码：1\n标准错误：\n故障\n详情").0,
            "检查 · 失败。故障"
        );
    }
}
