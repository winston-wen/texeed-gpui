//! Model availability belongs to a connection. Selections belong to a
//! conversation and are not replaced when a refreshed catalog loses an item.
use super::*;
use anyhow::ensure;
use gpui_component::{
    Disableable, Sizable,
    button::{Button, ButtonVariants},
    menu::PopupMenuItem,
};
use send::Connection;

#[derive(Clone, Debug)]
pub(super) struct Model {
    pub id: String,
    name: String,
    levels: Vec<String>,
    default: String,
    pub window: Option<u64>,
}
impl Model {
    fn parse(v: &Value) -> Option<Self> {
        let id = v["id"].as_str()?.trim();
        if id.is_empty() {
            return None;
        }
        let mut levels = vec![];
        for item in array(
            v.get("supported_reasoning_levels")
                .unwrap_or(&v["reasoning_levels"]),
        ) {
            let level = item.as_str().unwrap_or_else(|| text(&item["effort"]));
            if !level.trim().is_empty() && !levels.iter().any(|v| v == level) {
                levels.push(level.to_owned())
            }
        }
        Some(Self {
            id: id.to_string(),
            name: v["display_name"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(id)
                .to_owned(),
            default: text(&v["default_reasoning_level"]).to_owned(),
            levels,
            window: v["context_window"].as_u64().filter(|&n| n > 0),
        })
    }
    fn accepts(&self, effort: &str) -> bool {
        effort.is_empty() || self.levels.iter().any(|s| s == effort)
    }
    fn default_label(&self) -> String {
        if self.default.is_empty() {
            "服务端默认".into()
        } else {
            format!("默认·{}", level_name(&self.default))
        }
    }
}
fn level_name(level: &str) -> &str {
    match level {
        "none" => "不推理",
        "minimal" => "最少",
        "low" => "低",
        "medium" => "中",
        "high" => "高",
        "xhigh" => "很高",
        "max" => "最高",
        _ => level,
    }
}

#[derive(Default)]
pub(super) struct Models {
    available: Vec<Model>,
    pending: Option<String>,
    tried: bool,
    error: String,
}
impl Models {
    fn parse(v: &Value) -> Result<Vec<Model>> {
        let mut seen = HashSet::new();
        let models = array(&v["data"])
            .iter()
            .filter_map(Model::parse)
            .filter(|m| seen.insert(m.id.clone()))
            .collect::<Vec<_>>();
        ensure!(!models.is_empty(), "连接未返回可用模型。");
        Ok(models)
    }
    pub fn get(&self, id: &str) -> Option<&Model> {
        self.available.iter().find(|m| m.id == id)
    }
    pub fn validate(&self, id: &str, effort: &str) -> Result<()> {
        if self.available.is_empty() {
            return Ok(());
        }
        let Some(m) = self.get(id) else {
            anyhow::bail!("当前会话选择的模型暂不可用，请刷新模型或选择其他模型。")
        };
        ensure!(
            m.accepts(effort),
            "当前会话的推理强度暂不可用，请重新选择。"
        );
        Ok(())
    }
    pub fn initialize(book: &mut Book, i: usize, conn: Option<&Connection>) {
        let Some(conn) = conn else { return };
        let h = book.header(i);
        if h["SelectedModelId"].is_null() {
            let h = book.edit_header(i);
            h["SelectedModelId"] = json!(conn.model);
            h["SelectedReasoningEffort"] = json!(conn.effort);
        } else if h["SelectedReasoningEffort"].is_null() {
            let effort = if h["SelectedModelId"] == conn.model {
                conn.effort.as_str()
            } else {
                ""
            };
            book.edit_header(i)["SelectedReasoningEffort"] = json!(effort)
        }
    }
    pub fn usage(&self, h: &Value) -> String {
        let id = text(&h["SelectedModelId"]);
        let u = &h["ContextUsage"];
        if u["Model"] == id && !id.is_empty() {
            if let Some(n) = u["ContextWindow"].as_u64().filter(|n| *n > 0) {
                let count = u["InputTokens"]
                    .as_u64()
                    .unwrap_or_default()
                    .saturating_add(u["OutputTokens"].as_u64().unwrap_or_default());
                return format!("{:.1}%", count as f64 * 100. / n as f64);
            }
        } else if self.get(id).is_some_and(|m| m.window.is_some()) {
            return "0.0%".into();
        }
        "—".into()
    }
}

#[derive(Clone, Copy)]
pub(super) enum Choice {
    Permission,
    Effort,
    Model,
}
const PERMISSIONS: [&str; 3] = ["完全访问", "执行前询问", "只读"];
impl Workspace {
    pub(super) fn change_connection(&mut self, conn: Option<Connection>, cx: &mut Context<Self>) {
        if self.ai.connection == conn {
            return;
        }
        self.ai.connection = conn;
        self.ai.models = Models::default();
        if let Some(b) = self.ai.book.as_mut() {
            for &i in self.ai.chats.keys() {
                Models::initialize(b, i, self.ai.connection.as_ref())
            }
            if !self.ai.chats.is_empty() {
                self.save_chat_later(cx);
                if self.ai.connection.is_some() {
                    self.refresh_models(cx)
                }
            }
        }
        cx.notify()
    }
    pub(super) fn load_models(&mut self, cx: &mut Context<Self>) {
        if self.ai.connection.is_some() && !self.ai.models.tried {
            self.refresh_models(cx)
        }
    }
    pub(super) fn refresh_models(&mut self, cx: &mut Context<Self>) {
        let Some(conn) = self.ai.connection.clone() else {
            self.message = "请在 AI 设置中激活已配置的连接。".into();
            cx.notify();
            return;
        };
        if self.ai.models.pending.is_some() {
            return;
        }
        let token = uid();
        self.ai.models.pending = Some(token.clone());
        self.ai.models.tried = true;
        self.ai.models.error.clear();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { Models::parse(&conn.list_models()?) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let models = &mut this.ai.models;
                if models.pending.as_ref() != Some(&token) {
                    return;
                }
                models.pending = None;
                match result {
                    Ok(v) => models.available = v,
                    Err(e) => models.error = format!("读取模型失败。{e}"),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn set_choice(&mut self, i: usize, kind: Choice, key: &str, cx: &mut Context<Self>) {
        let Some(chat) = self.ai.chats.get_mut(&i) else {
            return;
        };
        if chat.pending.is_some() {
            return;
        }
        let b = self.ai.book.as_mut().unwrap();
        let old = b.header(i).clone();
        let h = b.edit_header(i);
        match kind {
            Choice::Permission => {
                let Ok(n) = key.parse::<usize>() else { return };
                if n >= PERMISSIONS.len() {
                    return;
                }
                h["Permission"] = json!(n);
            }
            Choice::Model => {
                let Some(m) = self.ai.models.get(key) else {
                    return;
                };
                h["SelectedModelId"] = json!(key);
                if !m.accepts(text(&h["SelectedReasoningEffort"])) {
                    h["SelectedReasoningEffort"] = json!("")
                }
                h["ModelPreferenceExplicit"] = json!(true);
            }
            Choice::Effort => {
                let Some(m) = self.ai.models.get(text(&h["SelectedModelId"])) else {
                    return;
                };
                if !m.accepts(key) {
                    return;
                }
                h["SelectedReasoningEffort"] = json!(key);
                h["ModelPreferenceExplicit"] = json!(true);
            }
        }
        if let Err(e) = b.save() {
            *b.edit_header(i) = old;
            chat.status = format!("保存会话选择失败。{e:#}");
        }
        cx.notify()
    }
    pub(super) fn model_notice(&self, h: &Value) -> String {
        let models = &self.ai.models;
        if !models.error.is_empty() {
            return models.error.clone();
        }
        if let Err(e) = models.validate(
            text(&h["SelectedModelId"]),
            text(&h["SelectedReasoningEffort"]),
        ) {
            return e.to_string();
        }
        String::new()
    }
    pub(super) fn picker(&self, i: usize, kind: Choice, cx: &Context<Self>) -> AnyElement {
        let h = self.ai.book.as_ref().unwrap().header(i);
        let models = &self.ai.models;
        let id = text(&h["SelectedModelId"]);
        let effort = text(&h["SelectedReasoningEffort"]);
        let model = models.get(id);
        let (tag, label, tip, disabled) = match kind {
            Choice::Permission => {
                let n = revision::runner::permission(self.ai.book.as_ref().unwrap(), i) as usize;
                (
                    "permission",
                    PERMISSIONS.get(n).copied().unwrap_or("只读").to_string(),
                    match n {
                        0 => {
                            "按明确指令直接改稿。自动执行命令、修改文件、访问网络，使用当前 Windows 用户权限。"
                        }
                        1 => {
                            "保存 AI 会话改稿及执行 Shell 命令前确认。项目源码编辑、保存和编译自动执行。"
                        }
                        _ => "仅使用项目读取与搜索工具。禁止修改、保存、编译及 Shell。",
                    },
                    false,
                )
            }
            Choice::Effort => {
                let label = if effort.is_empty() {
                    model.map_or_else(|| "服务端默认".into(), Model::default_label)
                } else {
                    level_name(effort).to_string()
                };
                (
                    "reasoning",
                    label,
                    "推理强度",
                    model.is_none() || models.pending.is_some(),
                )
            }
            Choice::Model => {
                let label = model.map_or_else(
                    || {
                        if id.is_empty() {
                            "选择模型".into()
                        } else {
                            id.to_owned()
                        }
                    },
                    |m| m.name.clone(),
                );
                (
                    "model",
                    label,
                    "选择当前会话的模型",
                    models.available.is_empty() || models.pending.is_some(),
                )
            }
        };
        let disabled = disabled || self.ai.chats[&i].pending.is_some();
        let owner = cx.weak_entity();
        let trigger = Button::new((tag, i))
            .ghost()
            .small()
            .label(label)
            .tooltip(tip)
            .disabled(disabled);
        if disabled {
            return trigger.into_any_element();
        }
        view::menu_button(trigger, owner.clone(), move |mut menu, _, cx| {
            let Some(view) = owner.upgrade() else {
                return menu;
            };
            let this = view.read(cx);
            let Some(b) = this
                .ai
                .book
                .as_ref()
                .filter(|_| this.ai.chats.contains_key(&i))
            else {
                return menu;
            };
            let h = b.header(i);
            let id = text(&h["SelectedModelId"]);
            let effort = text(&h["SelectedReasoningEffort"]);
            let mut options = vec![];
            match kind {
                Choice::Model => {
                    for m in &this.ai.models.available {
                        options.push((m.id.clone(), m.name.clone(), m.id == id, true))
                    }
                    if !id.is_empty() && this.ai.models.get(id).is_none() {
                        options.push((id.to_owned(), format!("{id}（当前不可用）"), true, false))
                    }
                }
                Choice::Effort => {
                    if let Some(m) = this.ai.models.get(id) {
                        options.push((String::new(), m.default_label(), effort.is_empty(), true));
                        for level in &m.levels {
                            options.push((
                                level.clone(),
                                level_name(level).to_string(),
                                level == effort,
                                true,
                            ))
                        }
                        if !m.accepts(effort) {
                            options.push((
                                effort.to_owned(),
                                format!("{}（当前不可用）", level_name(effort)),
                                true,
                                false,
                            ))
                        }
                    }
                }
                Choice::Permission => {
                    for (n, name) in PERMISSIONS.iter().enumerate() {
                        options.push((
                            n.to_string(),
                            name.to_string(),
                            revision::runner::permission(b, i).min(2) == n as u64,
                            true,
                        ))
                    }
                }
            }
            for (key, label, selected, enabled) in options {
                let owner = owner.clone();
                menu = menu.item(
                    PopupMenuItem::new(label)
                        .checked(selected)
                        .disabled(!enabled)
                        .on_click(move |_, _, cx| {
                            let _ = owner.update(cx, |this, cx| this.set_choice(i, kind, &key, cx));
                        }),
                )
            }
            menu
        })
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn magpie_levels_and_context_are_bound_to_model() -> Result<()> {
        let value = json!({"data":[{"id":"a","display_name":"Model A","supported_reasoning_levels":["high",{"effort":"low"},"high",null],"default_reasoning_level":"low","context_window":1000},{"id":"b","reasoning_levels":["xhigh"]},{"id":"b"},{"id":" "}]});
        let m = Models {
            available: Models::parse(&value)?,
            ..Default::default()
        };
        assert_eq!(m.available.len(), 2);
        assert_eq!(m.get("a").unwrap().levels, ["high", "low"]);
        assert_eq!(m.get("a").unwrap().default_label(), "默认·低");
        assert!(m.validate("a", "xhigh").is_err());
        assert!(m.validate("missing", "").is_err());
        assert!(m.validate("b", "xhigh").is_ok());
        let mut h = json!({"SelectedModelId":"a"});
        assert_eq!(m.usage(&h), "0.0%");
        h["ContextUsage"] =
            json!({"Model":"a","InputTokens":60,"OutputTokens":7,"ContextWindow":1000});
        assert_eq!(m.usage(&h), "6.7%");
        h["SelectedModelId"] = json!("b");
        assert_eq!(m.usage(&h), "—");
        assert!(Connection::from_profile(&json!({"Id":"other","Kind":"unknown","BaseUrl":"http://localhost:9090/v1","Model":"b"})).is_err());
        let mut c = Connection::from_profile(
            &json!({"Id":"mine","Kind":"magpie","BaseUrl":"http://localhost:9090/v1","Model":"b"}),
        )?;
        let turn = json!({"ConnectionProfileId":"mine","Model":"a","ReasoningEffort":"low"});
        c.choose(&h, Some(&turn), &m)?;
        assert_eq!((c.model.as_str(), c.effort.as_str()), ("a", "low"));
        assert!(
            c.choose(&h, Some(&json!({"ConnectionProfileId":"other"})), &m)
                .is_err()
        );
        Ok(())
    }
}
