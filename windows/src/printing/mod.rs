mod device;
mod plan;
mod render;

mod view;
use crate::{
    Palette, Workspace,
    pdfium::{Document, PrintContent},
};
use anyhow::{Context as _, Result, ensure};
use device::{Batch, Media, Ticket};
use gpui::{prelude::*, *};
use gpui_component::{
    IndexPath, WindowExt,
    input::{InputEvent, InputState},
    select::{SearchableVec, SelectEvent, SelectState},
};
use plan::{A4, Face, MM, Mode, Options, Rect, Scale};
use render::Output;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
type Choice = Entity<SelectState<SearchableVec<String>>>;
type Field = Entity<InputState>;

struct Ready {
    faces: Vec<Arc<Face>>,
    media: Media,
    output: Output,
    mode: Mode,
    duplex: usize,
}
#[derive(Default, Clone, Copy, PartialEq)]
enum Page {
    #[default]
    Main,
    Setup,
    Advanced,
    Preview,
    Manual,
}
struct Panel {
    title: String,
    p: Palette,
    doc: Arc<Document>,
    sizes: Vec<plan::Size>,
    current: usize,
    region: Option<Rect>,
    printers: Vec<String>,
    printer: Choice,
    ticket: Option<Ticket>,
    connecting: bool,
    mode: usize,
    range: usize,
    scale: usize,
    percent_focused: bool,
    orientation: usize,
    parity: Choice,
    duplex: Choice,
    content: Choice,
    nup: Choice,
    arrange: Choice,
    binding: Choice,
    side: Choice,
    copies: Field,
    range_text: Field,
    percent: Field,
    poster: Field,
    overlap: Field,
    number: Field,
    collate: bool,
    gray: bool,
    draft: bool,
    reverse: bool,
    border: bool,
    cuts: bool,
    source: bool,
    paper: plan::Size,
    margins: Option<[f64; 4]>,
    dpi: u32,
    mono: bool,
    page: Page,
    resolution: usize,
    color: usize,
    preset: usize,
    hardware: bool,
    setup: [Field; 6],
    setup_orientation: usize,
    back_reverse: bool,
    back_rotate: bool,
    backs: Vec<Arc<Face>>,
    ready: Option<Arc<Ready>>,
    image: Option<Arc<RenderImage>>,
    face: usize,
    zoom: Option<f32>,
    main_zoom: Option<f32>,
    selection: String,
    error: String,
    note: String,
    busy: bool,
    revision: u64,
    cancel: Arc<AtomicBool>,
    _events: Vec<Subscription>,
}

fn idx(field: &Choice, cx: &App) -> usize {
    field.read(cx).selected_index(cx).map_or(0, |ix| ix.row)
}
fn set_choices(field: &Choice, values: Vec<String>, w: &mut Window, cx: &mut App) {
    let pos = (!values.is_empty()).then_some(IndexPath::new(0));
    field.update(cx, |v, cx| {
        v.set_items(SearchableVec::new(values), w, cx);
        v.set_selected_index(pos, w, cx)
    })
}
fn num(f: &Field, name: &str, lo: f64, hi: f64, cx: &App) -> Result<f64> {
    let n = f.read(cx).value().trim().parse::<f64>().unwrap_or(f64::NAN);
    ensure!((lo..=hi).contains(&n), "{name}应为 {lo}–{hi}。");
    Ok(n)
}
const DUPLEX: [&str; 5] = [
    "单面",
    "手动 · 长边",
    "手动 · 短边",
    "自动 · 长边",
    "自动 · 短边",
];

impl Workspace {
    pub fn print_dialog(&self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let t = self
            .entry_for(self.active)
            .or(self.project.active_entry)
            .and_then(|i| self.tabs.get(i));
        let (tab, pdf) = t
            .and_then(|t| t.pdf.as_ref().map(|p| (t, p)))
            .filter(|(_, p)| p.file.is_file() && !p.pages.is_empty())
            .context("请先编译生成 PDF，再打印或查看打印预览。")?;
        let current = tab
            .visible_pdf_page()
            .unwrap_or(tab.pages.current)
            .saturating_sub(1)
            .min(pdf.pages.len() - 1);
        let sizes = pdf
            .pages
            .iter()
            .map(|page| {
                [
                    f64::from(page.geometry.full.width),
                    f64::from(page.geometry.full.height),
                ]
            })
            .collect::<Vec<_>>();
        let region = tab.pages.paper_bounds(current, &pdf.pages).and_then(|b| {
            let v = tab.pages.scroll.bounds();
            let offset = tab.pages.scroll.offset();
            let point = |x: Pixels, y: Pixels| {
                let at = [
                    ((x - b.left() - offset.x) / b.size.width).clamp(0., 1.),
                    ((y - b.top() - offset.y) / b.size.height).clamp(0., 1.),
                ];
                let [sx, sy] = pdf.pages[current].source(at);
                (
                    f64::from(sx) * sizes[current][0],
                    f64::from(sy) * sizes[current][1],
                )
            };
            let (x, y) = point(v.left(), v.top());
            let (right, bottom) = point(v.right(), v.bottom());
            (right > x && bottom > y).then_some(Rect::new(x, y, right - x, bottom - y))
        });
        let panel = cx.new(|cx| {
            let mut field =
                |value: &str| cx.new(|cx| InputState::new(w, cx).default_value(value.to_owned()));
            let range_text = field(&format!("1-{}", sizes.len()));
            let number = field(&(current + 1).to_string());
            let [copies, percent, poster, overlap] = ["1", "100.00", "180", "5"].map(&mut field);
            let setup = std::array::from_fn(|_| field(""));
            let mut choice = |names: &[&str], i| {
                cx.new(|cx| {
                    SelectState::new(
                        SearchableVec::new(names.iter().map(|s| s.to_string()).collect::<Vec<_>>()),
                        Some(IndexPath::new(i)),
                        w,
                        cx,
                    )
                })
            };
            let printer = choice(&["正在读取打印机…"], 0);
            let parity = choice(&["不分奇偶", "奇数页", "偶数页"], 0);
            let duplex = choice(&DUPLEX[..3], 0);
            let content = choice(&["文档与批注", "仅文档", "仅批注"], 0);
            let nup = choice(&["2", "4", "6", "9", "16"], 1);
            let arrange = choice(&["从左到右，再向下", "从上到下，再向右"], 0);
            let binding = choice(&["左侧装订", "右侧装订"], 0);
            let side = choice(&["正反两面", "仅正面", "仅背面"], 0);
            let mut events = vec![];
            for f in [
                &printer, &parity, &duplex, &content, &nup, &arrange, &binding, &side,
            ] {
                events.push(cx.subscribe_in(
                    f,
                    w,
                    |this: &mut Panel, e, event: &SelectEvent<SearchableVec<String>>, w, cx| {
                        if let SelectEvent::Confirm(Some(_)) = event {
                            if this.printer == *e {
                                this.connect(w, cx)
                            } else {
                                this.update(w, cx)
                            }
                        }
                    },
                ))
            }
            for f in [&range_text, &percent, &poster, &overlap, &number] {
                events.push(cx.subscribe_in(
                    f,
                    w,
                    |this: &mut Panel, e, event: &InputEvent, w, cx| {
                        if this.number == *e {
                            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                                let next = e
                                    .read(cx)
                                    .value()
                                    .trim()
                                    .parse::<usize>()
                                    .map(|v| v.saturating_sub(1))
                                    .unwrap_or(this.face);
                                this.jump(next, w, cx)
                            }
                        } else if matches!(event, InputEvent::Change) {
                            if this.range_text == *e {
                                this.range = 2
                            }
                            if this.percent == *e {
                                this.scale = 3
                            }
                            this.update(w, cx)
                        }
                    },
                ))
            }
            let mut panel = Panel {
                title: self.caption(),
                p: self.p,
                doc: pdf.pages[current].doc.clone(),
                sizes,
                current,
                region,
                printers: vec![],
                printer,
                ticket: None,
                connecting: true,
                mode: 0,
                range: 0,
                scale: 0,
                percent_focused: false,
                orientation: 0,
                parity,
                duplex,
                content,
                nup,
                arrange,
                binding,
                side,
                copies,
                range_text,
                percent,
                poster,
                overlap,
                number,
                collate: true,
                gray: false,
                draft: false,
                reverse: false,
                border: true,
                cuts: true,
                source: false,
                paper: A4,
                margins: None,
                dpi: 300,
                mono: false,
                page: Page::Main,
                resolution: 1,
                color: 0,
                preset: 0,
                hardware: true,
                setup,
                setup_orientation: 0,
                back_reverse: false,
                back_rotate: false,
                backs: vec![],
                ready: None,
                image: None,
                face: current,
                zoom: None,
                main_zoom: None,
                selection: String::new(),
                error: String::new(),
                note: "正在打开 PDF…".into(),
                busy: false,
                revision: 0,
                cancel: Arc::default(),
                _events: events,
            };
            panel.discover(w, cx);
            panel
        });
        w.open_dialog(cx, move |d, w, cx| {
            let busy = panel.read(cx).busy;
            let state = panel.clone();
            let cancel = panel.clone();
            d.title("打印与预览")
                .margin_top(px(20.))
                .width((w.viewport_size().width - px(32.)).min(px(1080.)))
                .overlay_closable(false)
                .close_button(!busy)
                .on_cancel(move |_, w, cx| cancel.update(cx, |s, cx| s.dismiss(w, cx)))
                .child(panel.clone())
                .on_close(move |_, w, cx| state.update(cx, |p, cx| p.clear(w, cx)))
        });
        Ok(())
    }
}

impl Panel {
    fn dismiss(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.busy {
            self.cancel.store(true, Ordering::Relaxed);
            self.note = "正在取消提交，请稍候再关闭。".into();
            cx.notify();
        } else if self.page == Page::Main {
            return true;
        } else {
            if self.page == Page::Preview {
                self.zoom = self.main_zoom.take()
            }
            self.page = Page::Main;
            self.backs.clear();
            self.update(w, cx)
        }
        false
    }
    fn shortcut(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let m = e.keystroke.modifiers;
        match e.keystroke.key.as_str() {
            "p" if m.control && !m.shift && !m.alt && !m.platform => {
                cx.stop_propagation();
                if self.page == Page::Main && !e.is_held {
                    self.submit(w, cx)
                }
            }
            "f5" if self.page == Page::Main => {
                cx.stop_propagation();
                self.update(w, cx)
            }
            _ => {}
        }
    }
    fn clear(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.revision += 1;
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(image) = self.image.take() {
            cx.drop_image(image, Some(w))
        }
    }
    fn discover(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let task = cx.background_spawn(async { device::enumerate() });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |s, w, cx| {
                s.printers = result.unwrap_or_default();
                set_choices(&s.printer, s.printers.clone(), w, cx);
                s.connect(w, cx)
            });
        })
        .detach()
    }
    fn connect(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.ticket = None;
        self.ready = None;
        self.connecting = true;
        self.note = "查询打印机…".into();
        self.revision += 1;
        let rev = self.revision;
        cx.notify();
        let Some(name) = self.printers.get(idx(&self.printer, cx)).cloned() else {
            self.connecting = false;
            self.update(w, cx);
            return;
        };
        let task = cx.background_spawn(async move { Ticket::open(&name) });
        cx.spawn_in(w, async move |this, cx| {
            let r = task.await;
            let _ = this.update_in(cx, |s, w, cx| {
                if rev != s.revision {
                    return;
                }
                s.connecting = false;
                match r {
                    Ok(t) => s.install(t, w, cx),
                    Err(e) => {
                        s.note.clear();
                        s.error = format!("{e:#}");
                        cx.notify()
                    }
                }
            });
        })
        .detach()
    }
    fn install(&mut self, t: Ticket, w: &mut Window, cx: &mut Context<Self>) {
        let count = if t.duplex { 5 } else { 3 };
        set_choices(
            &self.duplex,
            DUPLEX[..count].iter().map(|s| s.to_string()).collect(),
            w,
            cx,
        );
        self.ticket = Some(t);
        self.update(w, cx)
    }
    fn values(&mut self, cx: &App) -> Result<(Options, Vec<usize>, Output)> {
        let pages = match self.range {
            1 | 3 => vec![self.current],
            2 => plan::parse(&self.range_text.read(cx).value(), self.sizes.len())?,
            _ => (0..self.sizes.len()).collect(),
        };
        let parity = idx(&self.parity, cx);
        let pages = plan::select(pages, parity, self.reverse);
        self.selection = format!("实际页码　{}", plan::describe(&pages, parity));
        let mut output = Output {
            content: match idx(&self.content, cx) {
                1 => PrintContent::Document,
                2 => PrintContent::Annotations,
                _ => PrintContent::All,
            },
            gray: self.gray,
            mono: self.mono,
            dpi: self.dpi,
            ..Output::default()
        };
        let mode = match self.mode {
            1 => Mode::Multiple {
                count: [2, 4, 6, 9, 16][idx(&self.nup, cx)],
                vertical: idx(&self.arrange, cx) == 1,
                border: self.border,
            },
            2 => Mode::Booklet {
                right: idx(&self.binding, cx) == 1,
                side: idx(&self.side, cx),
            },
            3 => {
                let overlap = num(&self.overlap, "重叠边 (mm)", 0., 30., cx)?;
                output.seam = overlap * MM;
                Mode::Poster {
                    percent: num(&self.poster, "拼接倍率 (%)", 10., 1000., cx)?,
                    overlap,
                    cuts: self.cuts,
                }
            }
            _ => Mode::Single(match self.scale {
                1 => Scale::Actual,
                2 => Scale::Shrink,
                3 => Scale::Percent(num(&self.percent, "打印倍率 (%)", 1., 1000., cx)?),
                _ => Scale::Fit,
            }),
        };
        let options = Options {
            mode,
            paper: self.paper,
            orientation: self.orientation,
            source_paper: self.source,
            margins: self.margins,
            view: self.region.filter(|_| self.range == 3),
        };
        Ok((options, pages, output))
    }
    fn jump(&mut self, face: usize, w: &mut Window, cx: &mut Context<Self>) {
        self.face = face;
        self.update(w, cx)
    }
    fn update(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if self.busy || self.connecting {
            return;
        }
        self.cancel.store(true, Ordering::Relaxed);
        self.cancel = Arc::default();
        let stop = self.cancel.clone();
        self.revision += 1;
        let rev = self.revision;
        self.error.clear();
        self.ready = None;
        self.selection.clear();
        self.note.clear();
        let (options, pages, output) = match self.values(cx) {
            Ok(v) => v,
            Err(e) => {
                self.error = format!("{e:#}");
                self.clear(w, cx);
                return;
            }
        };
        let duplex = idx(&self.duplex, cx);
        let mut media = Media::new(self.ticket.clone(), duplex, self.gray, self.draft);
        let sizes = self.sizes.clone();
        let doc = self.doc.clone();
        let page = self.face;
        let delay = cx.background_executor().timer(Duration::from_millis(95));
        let task = cx.background_spawn(async move {
            delay.await;
            ensure!(!stop.load(Ordering::Relaxed), "已取消预览");
            let faces = plan::build(&sizes, &pages, options, |size| media.layout(size))?;
            let index = page.min(faces.len() - 1);
            let image = render::render(&doc, &faces[index], output, 120., &stop)?;
            let pixels = image::RgbaImage::from_raw(image.w as u32, image.h as u32, image.data)
                .context("无效的打印图像。")?;
            let data = Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]));
            Ok::<_, anyhow::Error>((
                index,
                data,
                Ready {
                    faces,
                    media,
                    output,
                    mode: options.mode,
                    duplex,
                },
            ))
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |s, w, cx| {
                if s.revision != rev {
                    return;
                }
                if let Some(old) = s.image.take() {
                    cx.drop_image(old, Some(w))
                }
                match result {
                    Err(e) => s.error = format!("{e:#}"),
                    Ok((face, image, ready)) => {
                        let [width, height] = ready.faces[face].paper.size;
                        s.note = if s.ticket.is_none() {
                            "没有可用打印机，仅显示预览。".into()
                        } else {
                            format!(
                                "{:.1} × {:.1} mm　·　{} 面　·　{} dpi",
                                width / MM,
                                height / MM,
                                ready.faces.len(),
                                s.dpi
                            )
                        };
                        if !matches!(ready.mode, Mode::Poster { .. })
                            && ready.faces[face].items.iter().any(|i| {
                                let (t, c) = (i.target, i.clip);
                                t.x < c.x - 0.1
                                    || t.y < c.y - 0.1
                                    || t.x + t.w > c.x + c.w + 0.1
                                    || t.y + t.h > c.y + c.h + 0.1
                            })
                        {
                            s.note.push_str("　内容超出可打印区域，边缘将被裁切。");
                        }
                        s.ready = Some(Arc::new(ready));
                        s.face = face;
                        s.number
                            .update(cx, |e, cx| e.set_value((face + 1).to_string(), w, cx));
                        s.image = Some(image)
                    }
                }
                cx.notify()
            });
        })
        .detach()
    }
}

impl Panel {
    fn properties(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let Some(mut ticket) = self.ticket.clone() else {
            return;
        };
        let Ok(handle) = HasWindowHandle::window_handle(w) else {
            return;
        };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return;
        };
        let owner = handle.hwnd.get();
        self.busy = true;
        self.note = "正在读取打印机属性…".into();
        self.error.clear();
        self.revision += 1;
        let task = cx.background_spawn(async move {
            if ticket.properties(owner)? {
                Ok::<_, anyhow::Error>(Some((ticket.paper()?, ticket)))
            } else {
                Ok(None)
            }
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |s, w, cx| {
                s.busy = false;
                match result {
                    Ok(Some((paper, ticket))) => {
                        s.paper = paper.size;
                        s.orientation = if s.paper[0] > s.paper[1] { 2 } else { 1 };
                        s.install(ticket, w, cx);
                    }
                    Ok(None) => s.update(w, cx),
                    Err(e) => {
                        s.error = format!("{e:#}");
                        cx.notify()
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }
    fn prepare(&self, ready: &Ready, cx: &App) -> Result<Vec<Arc<Face>>> {
        let count = self
            .copies
            .read(cx)
            .value()
            .trim()
            .parse::<usize>()
            .unwrap_or(0);
        ensure!((1..=999).contains(&count), "份数应为 1–999。");
        if let Mode::Booklet { side, .. } = ready.mode {
            ensure!(
                side != 0 || ready.duplex != 0,
                "小册子正反两面需要选择自动或手动双面方式。"
            );
            ensure!(
                side == 0 || ready.duplex == 0,
                "只打印小册子正面或背面时，请选择单面。"
            );
        }
        plan::copies(&ready.faces, count, self.collate, ready.duplex != 0)
    }
    fn submit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(ready) = self.ready.clone() else {
            return;
        };
        if self.busy || self.ticket.is_none() {
            return;
        }
        let back = self.page == Page::Manual;
        let mut faces = if back {
            self.backs.clone()
        } else {
            match self.prepare(&ready, cx) {
                Ok(faces) => faces,
                Err(e) => {
                    self.error = format!("{e:#}");
                    cx.notify();
                    return;
                }
            }
        };
        let rotate = back && self.back_rotate;
        let manual = !back && matches!(ready.duplex, 1 | 2);
        if back && self.back_reverse {
            faces.reverse()
        }
        if manual {
            self.backs = faces.iter().skip(1).step_by(2).cloned().collect();
            faces = faces.into_iter().step_by(2).collect()
        }
        self.busy = true;
        self.note = "正在提交打印任务…".into();
        self.error.clear();
        self.cancel = Arc::default();
        let stop = self.cancel.clone();
        let title = self.title.clone();
        let doc = self.doc.clone();
        let name = self.printers[idx(&self.printer, cx)].as_str();
        let save = match name {
            "Microsoft Print to PDF" => Some(("PDF", "pdf")),
            "Microsoft XPS Document Writer" => Some(("XPS", "oxps")),
            _ => None,
        }
        .map(|(label, ext)| {
            rfd::AsyncFileDialog::new()
                .set_parent(w)
                .add_filter(label, &[ext])
                .set_file_name(format!("TeXeed.{ext}"))
        });
        cx.spawn_in(w, async move |this, cx| {
            let path: Option<PathBuf> = if let Some(dialog) = save {
                let Some(file) = dialog.save_file().await else {
                    let _ = this.update(cx, |s, cx| {
                        s.busy = false;
                        s.note = "已取消提交。".into();
                        cx.notify()
                    });
                    return;
                };
                Some(file.path().to_path_buf())
            } else {
                None
            };
            let result = cx
                .background_spawn(async move {
                    ready.media.submit(
                        Batch {
                            doc: &doc,
                            output: ready.output,
                            title: &title,
                            faces: &faces,
                            stop: &stop,
                            rotate,
                        },
                        path.as_deref(),
                    )
                })
                .await;
            let _ = this.update_in(cx, |s, w, cx| {
                s.busy = false;
                match result {
                    Ok(()) if manual => {
                        s.page = Page::Manual;
                        s.back_reverse = false;
                        s.back_rotate = false;
                        s.note = "已提交正面。".into()
                    }
                    Ok(()) => {
                        s.clear(w, cx);
                        w.close_dialog(cx)
                    }
                    Err(e) => {
                        s.error = format!("{e:#}");
                    }
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
}
