//! Typesetting preferences. Preview controls apply immediately, while closing
//! the dialog without acceptance restores the original per-entry zoom.
use super::*;
use anyhow::ensure;
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::{
    Disableable, IndexPath, Sizable, WindowExt,
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    combobox::{Combobox, ComboboxEvent, ComboboxState},
    h_flex,
    input::{Input, InputEvent, InputState},
    radio::{Radio, RadioGroup},
    select::{SearchableVec, Select, SelectState},
    v_flex,
};
use std::fs;

type Field = Entity<InputState>;
struct Options {
    owner: WeakEntity<Workspace>,
    entry: Option<usize>,
    original: Settings,
    original_zoom: zoom::Zoom,
    offset: Point<Pixels>,
    retained: Option<Pixels>,
    confirmed: bool,
    name: Field,
    title: Option<String>,
    project: bool,
    delay: Field,
    engine: Entity<SelectState<SearchableVec<String>>>,
    follow: Entity<SelectState<SearchableVec<String>>>,
    compiler: Field,
    synctex: Field,
    detected: Option<Vec<(&'static str, PathBuf)>>,
    font: Field,
    families: Entity<ComboboxState<SearchableVec<String>>>,
    font_size: Field,
    limit: Field,
    percent: Field,
    fit: bool,
    live: bool,
    currency: bool,
    invert: bool,
    crop: bool,
    compress: bool,
    error: String,
    events: Vec<Subscription>,
    p: Palette,
}
fn valid_num(value: &str, min: f32, max: f32) -> Option<f32> {
    value
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|n| (min..=max).contains(n))
}
fn percentage(value: &str) -> Option<f32> {
    valid_num(value.trim().trim_end_matches(['%', '％']), 20., 800.).map(|n| n / 100.)
}
fn percent(z: f32) -> String {
    let s = format!("{:.2}", z * 100.);
    format!("{}%", s.trim_end_matches('0').trim_end_matches('.'))
}
pub fn editor_font(settings: &Settings, cx: &App) -> Font {
    let mut families = settings
        .editor_font_family
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let name = families.next().unwrap_or("Sarasa Mono SC");
    let mut face = font(name.to_owned());
    let fallback = families.map(str::to_owned).collect::<Vec<_>>();
    if !fallback.is_empty() {
        face.fallbacks = Some(FontFallbacks(Arc::new(fallback)))
    }
    if cx.global::<palette::themes::Definition>().dark
        && name.eq_ignore_ascii_case("Sarasa Mono SC")
    {
        face.weight = FontWeight::LIGHT
    }
    face
}

pub(super) fn set_name(project: &mut project::Project, raw: &str) -> Result<()> {
    let name = raw.trim();
    if project.root.as_os_str().is_empty() || name == project.name {
        return Ok(());
    }
    ensure!(
        name.encode_utf16().count() <= 200 && !name.chars().any(char::is_control),
        "项目名称最多 200 字，且不能包含换行或控制字符。"
    );
    let path = storage::project_file(&project.root, "project.json")?;
    fs::create_dir_all(path.parent().unwrap())?;
    if let Ok(m) = fs::metadata(&path) {
        ensure!(m.len() <= 16384, "项目设置超过 16 KB，无法安全修改。")
    }
    let mut data = match fs::read(&path) {
        Ok(bytes) => {
            serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))?
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
        Err(e) => return Err(e.into()),
    };
    ensure!(data.is_object(), "项目设置格式无效，无法保存项目名。");
    data["Name"] = name.into();
    let encoded = serde_json::to_vec(&data)?;
    ensure!(encoded.len() <= 16384, "项目设置超过 16 KB，未写入。");
    storage::replace(&path, &encoded)?;
    project.name = name.into();
    Ok(())
}

impl Workspace {
    pub fn options(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let entry = self.entry_for(self.active);
        let s = &self.settings;
        let t = entry.and_then(|i| self.tabs.get(i));
        let zoom = t.and_then(|t| t.pages.zoom.manual);
        let z = t
            .and_then(|t| {
                t.pdf
                    .as_ref()
                    .map(|p| t.pages.plan(&p.pages, s.auto_width_maximum_cm).scale * 0.75)
            })
            .or(zoom)
            .unwrap_or(1.);
        let retained = t.and_then(|t| t.pages.retained_width);
        let title = self
            .primary_entry()
            .and_then(|i| latex::title(&self.tabs[i].editor.read(cx).value()));
        let owner = cx.weak_entity();
        let state = cx.new(|cx| {
            let follow = cx.new(|cx| {
                SelectState::new(
                    SearchableVec::new(synctex::follow::MODES.map(str::to_owned).to_vec()),
                    Some(IndexPath::new(s.follow_mode.min(3))),
                    w,
                    cx,
                )
            });
            let engine = cx.new(|cx| {
                SelectState::new(
                    SearchableVec::new(engine::LABELS.map(str::to_owned).to_vec()),
                    Some(IndexPath::new(s.engine.min(5))),
                    w,
                    cx,
                )
            });
            let mut names = cx.text_system().all_font_names();
            names.retain(|name| !name.trim().is_empty() && !name.starts_with('@'));
            names.sort_by_cached_key(|name| name.to_lowercase());
            let selected = names
                .iter()
                .position(|n| n.eq_ignore_ascii_case(&s.editor_font_family))
                .map(IndexPath::new)
                .into_iter()
                .collect();
            let families = cx.new(|cx| {
                ComboboxState::new(SearchableVec::new(names), selected, w, cx)
                    .multiple(false)
                    .searchable(true)
            });
            let mut make = |value: String| cx.new(|cx| InputState::new(w, cx).default_value(value));
            let mut view = Options {
                owner,
                entry,
                engine,
                follow,
                compiler: make(s.engine_path.clone()),
                synctex: make(s.synctex_path.clone()),
                detected: None,
                original: s.clone(),
                original_zoom: t.map(|t| t.pages.zoom).unwrap_or_default(),
                offset: t.map(|t| t.pages.scroll.offset()).unwrap_or_default(),
                retained,
                confirmed: false,
                name: make(self.project.name.clone()),
                project: !self.tabs.is_empty(),
                title,
                delay: make(s.debounce_ms.to_string()),
                font: make(s.editor_font_family.clone()),
                families,
                font_size: make(s.font_size.to_string()),
                limit: make(s.auto_width_maximum_cm.to_string()),
                percent: make(percent(z)),
                fit: zoom.is_none(),
                live: s.live_preview,
                currency: s.replace_currency_symbols,
                invert: s.invert_pdf_colors,
                crop: s.auto_crop_pdf,
                compress: s.compress_pdf_whitespace,
                error: String::new(),
                events: vec![],
                p: self.p,
            };
            view.events.push(cx.subscribe_in(
                &view.families,
                w,
                |this: &mut Options, _, event: &ComboboxEvent<SearchableVec<String>>, w, cx| {
                    if let ComboboxEvent::Change(values) = event
                        && let Some(name) = values.first()
                    {
                        this.font
                            .update(cx, |field, cx| field.set_value(name.clone(), w, cx));
                    }
                },
            ));
            for field in [
                &view.name,
                &view.compiler,
                &view.synctex,
                &view.percent,
                &view.limit,
                &view.delay,
                &view.font,
                &view.font_size,
            ] {
                let family = field == &view.font;
                let preview = field == &view.percent || field == &view.limit;
                view.events.push(cx.subscribe_in(
                    field,
                    w,
                    move |this: &mut Options, field, event: &InputEvent, w, cx| match event {
                        InputEvent::Change if family => {
                            let name = field.read(cx).value().trim().to_owned();
                            if this.families.read(cx).selected_value().as_ref() != Some(&name) {
                                this.families.update(cx, |list, cx| {
                                    list.set_selected_values(&[name], w, cx)
                                });
                            }
                        }
                        InputEvent::Change if preview => this.preview(w, cx),
                        InputEvent::PressEnter { .. } => this.accept(w, cx),
                        _ => (),
                    },
                ));
            }
            view
        });
        w.open_dialog(cx, move |d, _, _| {
            let options = state.clone();
            d.title("排版设置")
                .width(px(580.))
                .overlay_closable(false)
                .child(state.clone())
                .on_close(move |_, w, cx| options.update(cx, |v, cx| v.cancel(w, cx)))
        });
    }
}
impl Options {
    fn values(&self, cx: &App) -> Result<(f32, Option<f32>)> {
        let limit = valid_num(&self.limit.read(cx).value(), 1., 200.);
        ensure!(limit.is_some() || !self.fit, "自动宽度上限须为 1–200 cm。");
        let zoom = if self.fit {
            None
        } else {
            let text = self.percent.read(cx).value();
            let z = self
                .original_zoom
                .manual
                .filter(|&n| percent(n) == text.as_ref())
                .or_else(|| percentage(&text));
            let max = if self.crop { 800. } else { 300. };
            ensure!(
                z.is_some_and(|z| z <= max / 100.),
                "缩放倍率须为 20–{max}%。"
            );
            z
        };
        Ok((limit.unwrap_or(self.original.auto_width_maximum_cm), zoom))
    }
    fn preview(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Ok((limit, z)) = self.values(cx) else {
            return;
        };
        let _ = self.owner.update(cx, |ws, cx| {
            ws.settings.auto_width_maximum_cm = limit;
            ws.preview_colors(self.invert);
            ws.settings.auto_crop_pdf = self.crop;
            ws.settings.compress_pdf_whitespace = self.compress;
            if let Some(i) = self.entry {
                ws.set_zoom(i, z, None, w, cx)
            }
            cx.notify()
        });
        if self.fit {
            let value = if let Some(i) = self.entry
                && let Some(ws) = self.owner.upgrade()
            {
                let t = &ws.read(cx).tabs[i];
                t.pdf
                    .as_ref()
                    .map(|p| percent(t.pages.plan(&p.pages, limit).scale * 0.75))
            } else {
                None
            };
            if let Some(value) = value
                && value != self.percent.read(cx).value().as_ref()
            {
                self.percent.update(cx, |e, cx| e.set_value(value, w, cx));
            }
        }
        cx.notify()
    }
    fn cancel(&self, w: &mut Window, cx: &mut Context<Self>) {
        if self.confirmed {
            return;
        }
        let _ = self.owner.update(cx, |ws, cx| {
            ws.settings.auto_width_maximum_cm = self.original.auto_width_maximum_cm;
            ws.preview_colors(self.original.invert_pdf_colors);
            ws.settings.auto_crop_pdf = self.original.auto_crop_pdf;
            ws.settings.compress_pdf_whitespace = self.original.compress_pdf_whitespace;
            if let Some(i) = self.entry {
                if let Some(pdf) = &mut ws.tabs[i].pdf {
                    pdf.set_style(typeset::Display::from_settings(&self.original))
                }
                let pages = &mut ws.tabs[i].pages;
                pages.zoom = self.original_zoom;
                pages.retained_width = self.retained;
                pages.scroll.set_offset(self.offset);
                pages.refresh(w, cx);
            }
            cx.notify()
        });
    }
    fn accept(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        match self.save(w, cx) {
            Ok(()) => w.close_dialog(cx),
            Err(e) => {
                self.error = format!("{e:#}");
                cx.notify()
            }
        }
    }
    fn save(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let delay = self
            .delay
            .read(cx)
            .value()
            .trim()
            .parse::<u64>()
            .ok()
            .filter(|n| (400..=10000).contains(n));
        let size = valid_num(&self.font_size.read(cx).value(), 10., 30.);
        ensure!(
            delay.is_some() && size.is_some(),
            "编译延迟须为 400–10000 毫秒，字号须为 10–30。"
        );
        let (limit, z) = self.values(cx)?;
        let mut font = self.font.read(cx).value().trim().to_owned();
        if font.is_empty() {
            font = Settings::default().editor_font_family
        }
        let name = self.name.read(cx).value();
        let follow = self
            .follow
            .read(cx)
            .selected_index(cx)
            .map_or(2, |idx| idx.row);
        let engine = self
            .engine
            .read(cx)
            .selected_index(cx)
            .map_or(0, |idx| idx.row);
        let compiler = self.compiler.read(cx).value().trim().to_owned();
        let sync = self.synctex.read(cx).value().trim().to_owned();
        for raw in [&compiler, &sync] {
            if !raw.is_empty() {
                engine::executable(raw)?;
            }
        }
        self.owner.update(cx, |ws, cx| -> Result<()> {
            ensure!(ws.writable, "配置文件读取失败，无法保存。");
            set_name(&mut ws.project, &name)?;
            ws.settings(|s| {
                s.engine = engine;
                s.follow_mode = follow;
                s.engine_path = compiler;
                s.synctex_path = sync;
                s.live_preview = self.live;
                s.debounce_ms = delay.unwrap();
                s.font_size = size.unwrap();
                s.editor_font_family = font;
                s.replace_currency_symbols = self.currency;
                s.invert_pdf_colors = self.invert;
                s.auto_crop_pdf = self.crop;
                s.compress_pdf_whitespace = self.compress;
                s.auto_width_maximum_cm = limit;
            })?;
            ws.editor_font = editor_font(&ws.settings, cx);
            if self.original.follow_mode != follow {
                ws.follow = Default::default();
                if !ws.tabs.is_empty() {
                    ws.start_source(ws.active);
                    ws.resume_source(w, cx)
                }
            }
            for (j, t) in ws.tabs.iter_mut().enumerate() {
                if self.entry != Some(j)
                    && let Some(pdf) = &mut t.pdf
                {
                    let anchor = t.pages.remember(&pdf.pages);
                    pdf.set_style(typeset::Display::from_settings(&ws.settings));
                    if !self.crop {
                        t.pages.zoom.manual = t.pages.zoom.manual.map(|v| v.min(3.))
                    }
                    t.pages.restore(&pdf.pages, limit, anchor);
                }
            }
            if let Some(i) = self.entry
                && ws.tabs[i].pages.zoom.manual != z
            {
                ws.set_zoom(i, z, None, w, cx)
            }
            {
                ws.pending.cancel_auto();
                for t in &mut ws.tabs {
                    t.timer = None
                }
                if self.live && !ws.tabs.is_empty() {
                    ws.live_project(w, cx)
                }
            }
            w.set_window_title(&ws.caption());
            cx.notify();
            Ok(())
        })??;
        self.confirmed = true;
        Ok(())
    }
    fn detect(&mut self, cx: &mut Context<Self>) {
        let task = cx.background_spawn(async { engine::Tools::detect().list() });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                s.detected = Some(result);
                cx.notify()
            });
        })
        .detach();
    }
    fn step(&mut self, factor: f32, w: &mut Window, cx: &mut Context<Self>) {
        let z = percentage(&self.percent.read(cx).value()).unwrap_or(1.);
        self.fit = false;
        self.percent.update(cx, |e, cx| {
            e.set_value(
                percent((z * factor).clamp(0.2, if self.crop { 8. } else { 3. })),
                w,
                cx,
            )
        });
        self.preview(w, cx)
    }
}

impl Render for Options {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.p;
        let caption = move |text: &'static str| {
            div()
                .text_size(px(13.))
                .text_color(p.muted)
                .w(px(106.))
                .flex_none()
                .child(text)
        };
        let section = move |text: &'static str| {
            div()
                .border_t_1()
                .border_color(p.line)
                .pt_2()
                .font_weight(FontWeight::SEMIBOLD)
                .child(text)
        };
        let max_height = (w.viewport_size().height - px(200.)).max(px(100.));
        let browse = |id: &'static str, field: &Field| {
            let input = field.clone();
            Button::new(id)
                .small()
                .label("浏览…")
                .on_click(move |_, w, cx| {
                    let input = input.downgrade();
                    let dialog = FileDialog::new()
                        .set_parent(w)
                        .add_filter("可执行文件", &["exe"]);
                    w.spawn(cx, async move |cx| {
                        if let Some(file) = dialog.pick_file().await {
                            let _ = input.update_in(cx, |e, w, cx| {
                                e.set_value(file.path().to_string_lossy().into_owned(), w, cx)
                            });
                        }
                    })
                    .detach()
                })
        };
        let (detected, paths) = match &self.detected {
            None => ("支持 TeX Live、MiKTeX 和 Tectonic".into(), String::new()),
            Some(found) if found.is_empty() => {
                ("未发现引擎，请手动选择可执行文件。".into(), String::new())
            }
            Some(found) => (
                found
                    .iter()
                    .map(|(name, _)| *name)
                    .collect::<Vec<_>>()
                    .join("、"),
                found
                    .iter()
                    .map(|(_, p)| p.to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
        };
        v_flex()
            .gap_3()
            .text_size(px(14.))
            .child(
                v_flex()
                    .id("options-body")
                    .overflow_y_scrollbar()
                    .max_h(max_height)
                    .gap(px(9.))
                    .pr_2()
                    .when(self.project, |v| {
                        v.child(
                            h_flex()
                                .gap_2()
                                .child(caption("项目名称"))
                                .child(Input::new(&self.name).small().flex_1())
                                .child(
                                    Button::new("use-title")
                                        .small()
                                        .label(r"使用 \title")
                                        .disabled(self.title.is_none())
                                        .on_click(cx.listener(|s, _, w, cx| {
                                            if let Some(title) = s.title.clone() {
                                                s.name.update(cx, |e, cx| e.set_value(title, w, cx))
                                            }
                                        })),
                                ),
                        )
                    })
                    .child(
                        h_flex()
                            .gap_2()
                            .child(caption("排版引擎"))
                            .child(Select::new(&self.engine).small().flex_1()),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(caption("引擎可执行文件"))
                            .child(Input::new(&self.compiler).small().flex_1())
                            .child(browse("browse-compiler", &self.compiler)),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(caption("SyncTeX 路径"))
                            .child(Input::new(&self.synctex).small().flex_1())
                            .child(browse("browse-sync", &self.synctex)),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                div()
                                    .text_color(p.muted)
                                    .text_size(px(12.))
                                    .flex_1()
                                    .child(detected),
                            )
                            .child(
                                Button::new("detect")
                                    .small()
                                    .label("检测工具")
                                    .when(!paths.is_empty(), |b| b.tooltip(paths))
                                    .on_click(cx.listener(|s, _, _, cx| s.detect(cx))),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(caption("编译延迟"))
                            .child(Input::new(&self.delay).small().w(px(82.)))
                            .child("毫秒"),
                    )
                    .child(
                        Checkbox::new("live")
                            .checked(self.live)
                            .label("实时预览：编辑后自动保存并编译")
                            .on_change(cx.listener(|s, b: &bool, _, cx| {
                                s.live = *b;
                                cx.notify()
                            })),
                    )
                    .child(section("PDF 预览"))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                RadioGroup::horizontal("zoom-kind")
                                    .children([
                                        Radio::new("manual").label("手动倍率"),
                                        Radio::new("auto").label("自动宽度"),
                                    ])
                                    .selected_index(Some(usize::from(self.fit)))
                                    .on_change(cx.listener(|s, i: &usize, w, cx| {
                                        s.fit = *i == 1;
                                        s.preview(w, cx)
                                    })),
                            )
                            .child(div().flex_1())
                            .child(
                                Button::new("minus")
                                    .small()
                                    .label("−")
                                    .on_click(cx.listener(|s, _, w, cx| s.step(1. / 1.15, w, cx))),
                            )
                            .child(
                                Input::new(&self.percent)
                                    .small()
                                    .w(px(96.))
                                    .disabled(self.fit),
                            )
                            .child(
                                Button::new("plus")
                                    .small()
                                    .label("+")
                                    .on_click(cx.listener(|s, _, w, cx| s.step(1.15, w, cx))),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(caption("自动宽度上限"))
                            .child(
                                Input::new(&self.limit)
                                    .small()
                                    .w(px(82.))
                                    .disabled(!self.fit),
                            )
                            .child("cm")
                            .child(
                                div()
                                    .text_color(p.muted)
                                    .text_size(px(12.))
                                    .child("按系统 DPI 估算"),
                            ),
                    )
                    .child(
                        Checkbox::new("invert")
                            .checked(self.invert)
                            .label("PDF 反色预览（导出保持原色）")
                            .on_change(cx.listener(|s, b: &bool, w, cx| {
                                s.invert = *b;
                                s.preview(w, cx)
                            })),
                    )
                    .child(
                        h_flex()
                            .gap_4()
                            .child(
                                Checkbox::new("crop")
                                    .checked(self.crop)
                                    .label("PDF 自动裁边")
                                    .on_change(cx.listener(|s, b: &bool, w, cx| {
                                        s.crop = *b;
                                        if !s.crop
                                            && percentage(&s.percent.read(cx).value())
                                                .is_some_and(|n| n > 3.)
                                        {
                                            s.percent
                                                .update(cx, |e, cx| e.set_value("300%", w, cx));
                                        }
                                        s.preview(w, cx)
                                    })),
                            )
                            .child(
                                Checkbox::new("compress")
                                    .checked(self.compress)
                                    .disabled(!self.crop)
                                    .label("压缩纵向空白")
                                    .on_change(cx.listener(|s, b: &bool, w, cx| {
                                        s.compress = *b;
                                        s.preview(w, cx)
                                    })),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(caption("预览跟随"))
                            .child(Select::new(&self.follow).small().flex_1()),
                    )
                    .child(section("编辑器"))
                    .child(
                        Checkbox::new("currency")
                            .checked(self.currency)
                            .label("输入时将货币符号（￥、€、£ 等）替换为 $")
                            .on_change(cx.listener(|s, b: &bool, _, cx| {
                                s.currency = *b;
                                cx.notify()
                            })),
                    )
                    .child(
                        h_flex().gap_2().child(caption("编辑器字体")).child(
                            Input::new(&self.font)
                                .small()
                                .flex_1()
                                .aria_label("编辑器字体")
                                .suffix(
                                    Combobox::new(&self.families)
                                        .small()
                                        .appearance(false)
                                        .menu_width(px(310.))
                                        .menu_max_h(px(246.))
                                        .search_placeholder("搜索字体")
                                        .render_trigger(move |_, _, _| {
                                            div()
                                                .cursor_pointer()
                                                .w(px(22.))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(
                                                    editor::icon(
                                                        gpui_kit_assets::IconName::ChevronDown,
                                                    )
                                                    .size(px(15.))
                                                    .text_color(p.muted),
                                                )
                                        }),
                                ),
                        ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(caption("编辑器字号"))
                            .child(Input::new(&self.font_size).small().w(px(82.))),
                    ),
            )
            .when(!self.error.is_empty(), |v| {
                v.child(div().text_color(p.error).child(self.error.clone()))
            })
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(Button::new("cancel").label("取消").on_click(cx.listener(
                        |s, _, w, cx| {
                            s.cancel(w, cx);
                            w.close_dialog(cx)
                        },
                    )))
                    .child(
                        Button::new("save")
                            .label("保存设置")
                            .primary()
                            .on_click(cx.listener(|s, _, w, cx| s.accept(w, cx))),
                    ),
            )
    }
}
