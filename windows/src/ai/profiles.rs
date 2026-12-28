//! Application-wide Magpie profiles. DPAPI binds a key to its owner, profile and endpoint.
use super::*;
use anyhow::{Context as _, ensure};
use gpui_component::{
    Sizable, WindowExt,
    button::{Button, ButtonVariants},
    dialog::DialogButtonProps,
    form::{field, v_form},
    h_flex,
    input::Input,
    v_flex,
};
use send::Connection;

pub(super) fn secret(input: &[u8], binding: &str, protect: bool) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    ensure!(
        !input.is_empty() && input.len() < 65536,
        "网关密钥长度无效。"
    );
    let blob = |data: &[u8]| CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr().cast_mut(),
    };
    let source = blob(input);
    let entropy = blob(binding.as_bytes());
    let mut out = CRYPT_INTEGER_BLOB::default();
    // Windows borrows the two inputs for this call and returns a LocalAlloc buffer.
    let ok = unsafe {
        if protect {
            CryptProtectData(
                &source,
                null(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &source,
                null_mut(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
    };
    ensure!(
        ok != 0 && !out.pbData.is_null(),
        "无法使用当前 Windows 账户处理此连接的密钥。"
    );
    // The DPAPI result remains valid until LocalFree, including on decrypt.
    let bytes = unsafe {
        let data = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
        let bytes = data.to_vec();
        data.fill(0);
        LocalFree(out.pbData.cast());
        bytes
    };
    Ok(bytes)
}
fn file() -> PathBuf {
    storage::home().join("ai/profiles.json")
}
fn read() -> Result<Value> {
    let path = file();
    if !path.try_exists()? {
        return Ok(json!({"Profiles":[],"ActiveProfileId":null}));
    }
    let v: Value = serde_json::from_slice(&std::fs::read(path)?)?;
    let mut ids = HashSet::new();
    ensure!(
        v["Profiles"].is_array()
            && array(&v["Profiles"])
                .iter()
                .all(|p| !text(&p["Id"]).is_empty() && ids.insert(text(&p["Id"]))),
        "连接目录不完整，已保留原文件。"
    );
    Ok(v)
}
struct Edit {
    profile: Value,
    name: Entity<InputState>,
    url: Entity<InputState>,
    key: Entity<InputState>,
    model: Entity<InputState>,
    effort: Entity<InputState>,
}
impl Edit {
    fn new(v: Value, w: &mut Window, cx: &mut App) -> Self {
        let mut input = |k: &str, placeholder: &str| {
            cx.new(|cx| {
                InputState::new(w, cx)
                    .default_value(text(&v[k]).to_string())
                    .placeholder(placeholder.to_string())
            })
        };
        let name = input("Name", "连接名称");
        let url = input("BaseUrl", "http://127.0.0.1:3425/v1");
        let model = input("Model", "模型 ID");
        let effort = input("ReasoningEffort", "留空使用服务端默认");
        let key = cx.new(|cx| {
            InputState::new(w, cx)
                .masked(true)
                .placeholder(if v["ProtectedKey"].is_null() {
                    "本机网关可留空"
                } else {
                    "留空保留已保存的密钥"
                })
        });
        Self {
            profile: v,
            name,
            url,
            key,
            model,
            effort,
        }
    }
    fn save(&self, cx: &App) -> Result<Value> {
        let mut v = self.profile.clone();
        let value = |e: &Entity<InputState>| e.read(cx).value().trim().to_owned();
        let (base, _) = Connection::address(&value(&self.url))?;
        let key = value(&self.key);
        if !key.is_empty() {
            let binding = format!("{}\n{}", text(&v["Id"]), base);
            v["ProtectedKey"] = json!(secret(key.as_bytes(), &binding, true)?);
        } else if !v["ProtectedKey"].is_null() {
            ensure!(v["BaseUrl"] == base, "更换地址后请重新输入密钥。")
        }
        v["BaseUrl"] = json!(base);
        v["Name"] = json!(value(&self.name));
        v["Model"] = json!(value(&self.model));
        v["ReasoningEffort"] = json!(value(&self.effort));
        ensure!(
            !text(&v["Name"]).is_empty() && !text(&v["Model"]).is_empty(),
            "请填写名称和默认模型。"
        );
        Connection::from_profile(&v)?;
        Ok(v)
    }
}
pub(super) struct Manager {
    parent: WeakEntity<Workspace>,
    data: Value,
    edit: Option<Edit>,
    error: String,
    p: Palette,
}
impl Manager {
    fn write(&mut self, next: Value, cx: &mut Context<Self>) -> Result<()> {
        ensure!(
            read()? == self.data,
            "连接列表已在其他窗口更新，请重新打开设置。"
        );
        let active = Connection::active(&next)?;
        let path = file();
        std::fs::create_dir_all(path.parent().unwrap())?;
        storage::replace(&path, &serde_json::to_vec_pretty(&next)?)?;
        self.data = next;
        self.parent.update(cx, |this, cx| {
            this.change_connection(active, cx);
            cx.notify()
        })?;
        Ok(())
    }
    fn apply(&mut self, action: impl FnOnce(&mut Value) -> Result<()>, cx: &mut Context<Self>) {
        let mut next = self.data.clone();
        match action(&mut next).and_then(|_| self.write(next, cx)) {
            Ok(()) => {
                self.error.clear();
                self.edit = None
            }
            Err(e) => self.error = format!("{e:#}"),
        }
        cx.notify()
    }
    fn prompt_delete(&self, id: String, w: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        w.open_alert_dialog(cx, move |d, _, _| {
            let this = this.clone();
            let id = id.clone();
            d.title("删除此连接？")
                .confirm()
                .button_props(
                    DialogButtonProps::default()
                        .ok_text("删除")
                        .cancel_text("取消"),
                )
                .child("会话和草稿将保留。")
                .on_ok(move |_, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.apply(
                            |v| {
                                if v["ActiveProfileId"] == id {
                                    v["ActiveProfileId"] = Value::Null
                                }
                                v["Profiles"]
                                    .as_array_mut()
                                    .unwrap()
                                    .retain(|p| p["Id"] != id);
                                Ok(())
                            },
                            cx,
                        )
                    });
                    true
                })
        });
    }
}
impl Render for Manager {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.p;
        let mut panel = v_flex().gap_3().w_full();
        if let Some(e) = &self.edit {
            panel =
                panel
                    .child(
                        v_form()
                            .child(field().label("名称").child(Input::new(&e.name)))
                            .child(field().label("Magpie 网关").child(Input::new(&e.url)))
                            .child(field().label("网关密钥").child(Input::new(&e.key)))
                            .child(field().label("默认模型").child(Input::new(&e.model)))
                            .child(field().label("默认推理强度").child(Input::new(&e.effort))),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .justify_end()
                            .child(Button::new("back").label("取消").on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.edit = None;
                                    this.error.clear();
                                    cx.notify()
                                },
                            )))
                            .child(Button::new("save").primary().label("保存").on_click(
                                cx.listener(|this, _, _, cx| {
                                    let item = this.edit.as_ref().unwrap().save(cx);
                                    this.apply(
                                        |v| {
                                            let item = item?;
                                            let list = v["Profiles"]
                                                .as_array_mut()
                                                .context("连接列表损坏")?;
                                            if let Some(old) =
                                                list.iter_mut().find(|p| p["Id"] == item["Id"])
                                            {
                                                *old = item
                                            } else {
                                                list.push(item)
                                            }
                                            Ok(())
                                        },
                                        cx,
                                    )
                                }),
                            )),
                    );
        } else {
            let mut list = v_flex()
                .id("profile-list")
                .max_h(px(340.))
                .overflow_y_scroll()
                .gap_1();
            for (idx, item) in array(&self.data["Profiles"]).iter().enumerate() {
                let active = item["Id"] == self.data["ActiveProfileId"];
                let id = text(&item["Id"]).to_owned();
                let delete = id.clone();
                list = list.child(
                    h_flex()
                        .gap_2()
                        .py_2()
                        .border_b_1()
                        .border_color(p.line)
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .truncate()
                                        .text_color(if active { p.accent } else { p.ink })
                                        .child(text(&item["Name"]).to_owned()),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(12.))
                                        .text_color(p.muted)
                                        .child(format!("Magpie · {}", text(&item["Model"]))),
                                ),
                        )
                        .child(
                            Button::new(("activate", idx))
                                .small()
                                .label(if active { "停用" } else { "激活" })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.apply(
                                        |v| {
                                            v["ActiveProfileId"] =
                                                if active { Value::Null } else { json!(id) };
                                            Ok(())
                                        },
                                        cx,
                                    )
                                })),
                        )
                        .child(
                            Button::new(("edit", idx))
                                .small()
                                .ghost()
                                .label("编辑")
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.edit =
                                        Some(Edit::new(this.data["Profiles"][idx].clone(), w, cx));
                                    cx.notify()
                                })),
                        )
                        .child(
                            Button::new(("delete", idx))
                                .small()
                                .ghost()
                                .label("删除")
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.prompt_delete(delete.clone(), w, cx)
                                })),
                        ),
                )
            }
            panel=panel.child(list).when(self.data["ActiveProfileId"].is_null(),|d|d.child(div().text_color(p.muted).child("当前没有激活的连接")))
                .child(h_flex().justify_end().gap_2()

                .child(Button::new("add").primary().label("添加 Magpie").on_click(cx.listener(|this,_,w,cx|{
                    this.edit=Some(Edit::new(json!({"Id":uid(),"Kind":"magpie","Name":"Magpie","BaseUrl":"http://127.0.0.1:3425/v1"}),w,cx));cx.notify()
                }))));
        }
        panel.when(!self.error.is_empty(), |d| {
            d.child(div().text_color(p.error).child(self.error.clone()))
        })
    }
}
impl Workspace {
    pub fn load_profiles(&mut self, cx: &mut Context<Self>) -> Result<()> {
        if self.ai.manager.is_some() {
            return Ok(());
        }
        let data = read()?;
        let parent = cx.weak_entity();
        let manager = cx.new(|_| Manager {
            data,
            parent,
            p: self.p,
            error: String::new(),
            edit: None,
        });
        self.ai.manager = Some(manager);
        Ok(())
    }
    pub fn show_ai_settings(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        self.load_profiles(cx)?;
        if !self.tabs.is_empty() {
            self.activate(Key::Settings, w, cx)
        }
        Ok(())
    }
    pub fn has_settings(&self) -> bool {
        self.ai.manager.is_some()
    }
    pub fn close_profiles(&mut self) {
        self.ai.manager = None
    }
    pub fn update_profile_palette(&self, cx: &mut App) {
        if let Some(m) = &self.ai.manager {
            m.update(cx, |m, cx| {
                m.p = self.p;
                cx.notify()
            })
        }
    }
    pub fn settings_view(&self, cx: &Context<Self>) -> Div {
        let welcome = self.tabs.is_empty();
        let panel = v_flex()
            .w_full()
            .max_w(px(536.))
            .p_4()
            .gap_4()
            .child(
                div()
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("AI 设置"),
            )
            .child(self.ai.manager.as_ref().unwrap().clone());
        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(self.p.bg)
            .when(welcome, |d| {
                d.child(
                    h_flex().px_4().pt_3().child(
                        Button::new("return")
                            .ghost()
                            .label("← 返回欢迎页")
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.close_profiles();
                                w.focus(&this.focus, cx);
                                cx.notify()
                            })),
                    ),
                )
            })
            .child(
                v_flex()
                    .id("profile-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .items_center()
                    .child(panel),
            )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn keys_are_not_reused_for_another_profile_or_endpoint() {
        let saved = secret(b"fixture", "one\nhttps://example.org/v1", true).unwrap();
        assert_eq!(
            secret(&saved, "one\nhttps://example.org/v1", false).unwrap(),
            b"fixture"
        );
        assert!(secret(&saved, "two\nhttps://example.org/v1", false).is_err());
        assert!(secret(&saved, "one\nhttps://example.net/v1", false).is_err());
        for url in [
            "http://example.org",
            "https://user@example.org/v1",
            "https://example.org/v1?key=no",
            "http://127.0.0.1:8888/v2",
        ] {
            assert!(Connection::address(url).is_err())
        }
        assert_eq!(
            Connection::address("http://127.0.0.1:3425/").unwrap(),
            ("http://127.0.0.1:3425/v1".into(), true)
        );
    }
}
