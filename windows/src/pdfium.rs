//! PDFium handles stay behind a single gate. Open documents own their backing
//! buffer, including while detached render jobs finish after a recompile.
use crate::crop::{self, Crop};
use anyhow::{Context, Result, ensure};
use libloading::Library;
use sha2::{Digest, Sha256};
use std::{
    ffi::c_void,
    fs,
    ops::Range,
    path::Path,
    sync::{Arc, LazyLock, Mutex},
};

type Handle = *mut c_void;
const CHECKSUM: &str = "55e7ebef29a1ec9523d1adb8b260a73e7dfb0f64d3f0285121d20ecd6148ef18";
static GATE: Mutex<()> = Mutex::new(());
static API: LazyLock<Result<Api>> = LazyLock::new(Api::load);

macro_rules! api {
    ($($name:ident($($arg:ty),*) -> $out:ty;)+) => {
        #[allow(non_snake_case)]
        struct Api{
            $($name:unsafe extern "system" fn($($arg),*)->$out,)+
            _lib:Library,
        }
        impl Api{
            fn load()->Result<Self>{
                let path=std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").context("无法获取 LocalAppData")?)
                    .join("TeXeed-GPUI/runtime/pdfium/155.0.8057/pdfium.dll");
                ensure!(path.is_absolute() && path.is_file(),"请先运行 scripts/install-pdfium.ps1 安装 PDFium。");
                ensure!(Sha256::digest(fs::read(&path)?).iter().map(|b|format!("{b:02x}")).collect::<String>()==CHECKSUM,"PDFium 版本或校验值不符。");
                // SAFETY: the pinned x64 library stays loaded for the process.
                // Types below match the public PDFium ABI, not Rust structs.
                unsafe{
                    let lib=Library::new(path)?;
                    let api=Self{
                        $($name:*lib.get(concat!(stringify!($name),"\0").as_bytes())?,)+
                        _lib:lib,
                    };
                    (api.FPDF_InitLibrary)();
                    Ok(api)
                }
            }
        }
    }
}
api! {
    FPDF_InitLibrary()->();
    FPDF_LoadMemDocument64(*const c_void,usize,*const i8)->Handle;
    FPDF_CloseDocument(Handle)->();
    FPDF_GetPageCount(Handle)->i32;
    FPDF_LoadPage(Handle,i32)->Handle;
    FPDF_ClosePage(Handle)->();
    FPDF_GetPageWidthF(Handle)->f32;
    FPDF_GetPageHeightF(Handle)->f32;
    FPDFPage_GetRotation(Handle)->i32;
    FPDFPage_CountObjects(Handle)->i32;
    FPDFPage_GetObject(Handle,i32)->Handle;
    FPDFPageObj_GetType(Handle)->i32;
    FPDFPageObj_GetIsActive(Handle,*mut i32)->i32;
    FPDFPageObj_SetIsActive(Handle,i32)->i32;
    FPDFPageObj_GetBounds(Handle,*mut f32,*mut f32,*mut f32,*mut f32)->i32;
    FPDF_DeviceToPage(Handle,i32,i32,i32,i32,i32,i32,i32,*mut f64,*mut f64)->i32;
    FPDF_PageToDevice(Handle,i32,i32,i32,i32,i32,f64,f64,*mut i32,*mut i32)->i32;
    FPDFBitmap_CreateEx(i32,i32,i32,Handle,i32)->Handle;
    FPDFBitmap_Destroy(Handle)->();
    FPDF_RenderPageBitmap(Handle,Handle,i32,i32,i32,i32,i32,i32)->();
}

pub struct Document {
    bytes: Vec<u8>,
    fingerprint: std::sync::OnceLock<String>,
    pdf: Handle,
    api: &'static Api,
}
// SAFETY: API calls, including destruction, hold GATE. No native handle
// escapes a method. The backing Vec is immutable and its allocation is stable.
unsafe impl Send for Document {}
unsafe impl Sync for Document {}
impl Drop for Document {
    fn drop(&mut self) {
        let _guard = GATE.lock().unwrap_or_else(|e| e.into_inner());
        unsafe { (self.api.FPDF_CloseDocument)(self.pdf) }
    }
}
struct Page<'a> {
    native: Handle,
    api: &'a Api,
    paper: [f32; 2],
}
impl Drop for Page<'_> {
    fn drop(&mut self) {
        unsafe { (self.api.FPDF_ClosePage)(self.native) }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Tile {
    pub extent: [usize; 2],
    pub origin: [usize; 2],
    pub size: [usize; 2],
}
pub struct Geometry {
    pub full: Crop,
    pub compressed: Crop,
    pub edge: Crop,
}
impl Document {
    pub fn open(file: &Path) -> Result<(Arc<Self>, usize)> {
        let api = API.as_ref().map_err(|e| anyhow::anyhow!("{e:#}"))?;
        let bytes = fs::read(file)?;
        let (pdf, count) = {
            let _guard = GATE.lock().unwrap_or_else(|e| e.into_inner());
            // SAFETY: PDFium borrows bytes until CloseDocument.
            unsafe {
                let pdf = (api.FPDF_LoadMemDocument64)(
                    bytes.as_ptr().cast(),
                    bytes.len(),
                    std::ptr::null(),
                );
                ensure!(!pdf.is_null(), "无法打开 PDF");
                (pdf, (api.FPDF_GetPageCount)(pdf))
            }
        };
        let doc = Arc::new(Self {
            bytes,
            fingerprint: Default::default(),
            pdf,
            api,
        });
        ensure!(count > 0, "PDF 没有可显示的页面");
        Ok((doc, count as usize))
    }
    fn page<T>(&self, n: usize, f: impl FnOnce(&Page) -> Result<T>) -> Result<T> {
        let _guard = GATE.lock().unwrap_or_else(|e| e.into_inner());
        let api = self.api;
        // SAFETY: Page and borrowed objects are destroyed before the guard.
        let page = unsafe {
            let native = (api.FPDF_LoadPage)(self.pdf, n.try_into()?);
            ensure!(!native.is_null(), "无法载入第 {} 页", n + 1);
            Page {
                native,
                api,
                paper: [
                    (api.FPDF_GetPageWidthF)(native),
                    (api.FPDF_GetPageHeightF)(native),
                ],
            }
        };
        ensure!(
            page.paper.iter().all(|x| (0.1..=1e6).contains(x)),
            "PDF 页面尺寸无效"
        );
        f(&page)
    }
    pub fn analyze(&self, n: usize, layout: Option<crop::Layout>) -> Result<Geometry> {
        self.page(n, |page| {
            let full = Crop::whole(page.paper);
            let scale = (1_000_000. / (full.width * full.height)).sqrt().min(1.);
            let [w, h] = page.paper.map(|x| (x * scale).round().max(1.) as usize);
            let data = page.render(
                &full,
                Tile {
                    extent: [w, h],
                    origin: [0, 0],
                    size: [w, h],
                },
            )?;
            let rows = data
                .chunks_exact(w * 4)
                .map(|row| {
                    row.as_chunks::<4>()
                        .0
                        .iter()
                        .any(|pixel| pixel[..3].iter().any(|&c| c < 250))
                })
                .collect();
            let layout = if unsafe { (page.api.FPDFPage_GetRotation)(page.native) } == 0 {
                layout
            } else {
                None
            };
            let compressed = Crop::detect(page.paper, layout, rows, &page.graphics());
            Ok(Geometry {
                full,
                edge: compressed.edges(),
                compressed,
            })
        })
    }
    pub fn fingerprint(&self) -> &str {
        self.fingerprint.get_or_init(|| {
            Sha256::digest(&self.bytes)
                .iter()
                .map(|b| format!("{b:02X}"))
                .collect()
        })
    }
    pub fn matches_revision(&self, id: &str) -> bool {
        self.fingerprint.get().is_some_and(|s| s == id)
    }
    // A large virtual device retains sub-point precision for rotated and cropped pages.
    pub fn page_rect(&self, n: usize, rect: [f32; 4]) -> Result<[f64; 4]> {
        self.page(n, |page| {
            let point = |x: f32, y: f32| -> Result<(f64, f64)> {
                let (mut a, mut b) = (0., 0.);
                let units = |p: f32| (p * 1024.).round() as i32;
                // SAFETY: The page is live under GATE and the outputs are writable doubles.
                let ok = unsafe {
                    (page.api.FPDF_DeviceToPage)(
                        page.native,
                        0,
                        0,
                        units(page.paper[0]),
                        units(page.paper[1]),
                        0,
                        units(x),
                        units(y),
                        &mut a,
                        &mut b,
                    )
                };
                ensure!(
                    ok != 0 && a.is_finite() && b.is_finite(),
                    "无法定位 PDF 选区。"
                );
                Ok((a, b))
            };
            let (x, y) = point(rect[0], rect[1])?;
            let (right, bottom) = point(rect[2], rect[3])?;
            Ok([
                x.min(right),
                y.min(bottom),
                (x - right).abs(),
                (y - bottom).abs(),
            ])
        })
    }
    pub fn render(&self, n: usize, crop: &Crop, tile: Tile) -> Result<Vec<u8>> {
        // PDFium filters subpixel glyphs across the clipping edge. Keep
        // neighbouring pixels while rendering, then trim to the tile bounds.
        let [x, y] = tile.origin;
        let [w, h] = tile.size;
        let [width, height] = tile.extent;
        let margin = (24. * (width as f32 / crop.width).max(height as f32 / crop.height))
            .ceil()
            .clamp(16., 128.) as usize;
        let left = x.min(margin);
        let top = y.min(margin);
        let stride = w + left + (width - x - w).min(margin);
        let rows = h + top + (height - y - h).min(margin);
        let expanded = Tile {
            origin: [x - left, y - top],
            size: [stride, rows],
            ..tile
        };
        let mut data = self.page(n, |page| page.render(crop, expanded))?;
        if left > 0 || top > 0 || stride != w {
            for row in 0..h {
                let start = ((row + top) * stride + left) * 4;
                data.copy_within(start..start + w * 4, row * w * 4);
            }
        }
        data.truncate(w * h * 4);
        Ok(data)
    }
}
impl Page<'_> {
    fn graphics(&self) -> Vec<Range<f32>> {
        let api = self.api;
        let mut objects = Vec::new();
        let [w, h] = self.paper.map(|p| (p * 100.).round() as i32);
        // SAFETY: objects belong to the open page. Transform the bounding
        // corners to the rotated, cropped display coordinate system.
        unsafe {
            for i in 0..(api.FPDFPage_CountObjects)(self.native) {
                let obj = (api.FPDFPage_GetObject)(self.native, i);
                if obj.is_null() || !(2..=5).contains(&(api.FPDFPageObj_GetType)(obj)) {
                    continue;
                }
                let [mut l, mut b, mut r, mut t] = [0.; 4];
                if (api.FPDFPageObj_GetBounds)(obj, &mut l, &mut b, &mut r, &mut t) == 0
                    || !(l + b + r + t).is_finite()
                {
                    continue;
                }
                let device = |x: f32, y: f32| {
                    let (mut a, mut b) = (0, 0);
                    ((api.FPDF_PageToDevice)(
                        self.native,
                        0,
                        0,
                        w,
                        h,
                        0,
                        x.into(),
                        y.into(),
                        &mut a,
                        &mut b,
                    ) != 0)
                        .then_some((a, b))
                };
                let (Some((x, y)), Some((u, v))) = (device(l, b), device(r, t)) else {
                    continue;
                };
                if x.max(u) > 0 && x.min(u) < w {
                    objects.push((y.min(v).max(0) as f32 / 100.)..(y.max(v).min(h) as f32 / 100.))
                }
            }
        }
        objects
    }
    fn render(&self, crop: &Crop, tile: Tile) -> Result<Vec<u8>> {
        let [w, h] = tile.size;
        let [width, height] = tile.extent;
        let [x, y] = tile.origin;
        ensure!(
            w > 0 && h > 0 && w.checked_mul(h).is_some_and(|n| n <= 24_000_000),
            "预览图尺寸无效"
        );
        let mut bytes = vec![255; w * h * 4];
        let sx = width as f32 / crop.width;
        let sy = height as f32 / crop.height;
        let left = -(crop.left * sx).round() as i32 - x as i32;
        let page_width = (self.paper[0] * sx).round() as i32;
        let page_height = (self.paper[1] * sy).round() as i32;
        let mut start = 0;
        let mut offset = 0.;
        for (i, band) in crop.bands.iter().enumerate() {
            offset += band.end - band.start;
            let next = if i + 1 == crop.bands.len() {
                height
            } else {
                ((offset * sy).round() as usize).min(height)
            };
            let base = start;
            start = next;
            let start = base.saturating_sub(y);
            let end = next.saturating_sub(y).min(h);
            if end <= start {
                continue;
            }
            let row = &mut bytes[start * w * 4..end * w * 4];
            // SAFETY: format 4 is straight BGRA. Each bitmap wraps only its own
            // band, with a positive stride, and is released before the Vec moves.
            unsafe {
                let bitmap = (self.api.FPDFBitmap_CreateEx)(
                    w as i32,
                    (end - start) as i32,
                    4,
                    row.as_mut_ptr().cast(),
                    (w * 4) as i32,
                );
                ensure!(!bitmap.is_null(), "无法创建预览图");
                (self.api.FPDF_RenderPageBitmap)(
                    bitmap,
                    self.native,
                    left,
                    -(band.start * sy).round() as i32 - y.saturating_sub(base) as i32,
                    page_width,
                    page_height,
                    0,
                    1,
                );
                (self.api.FPDFBitmap_Destroy)(bitmap);
            }
        }
        Ok(bytes)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrintContent {
    All,
    Document,
    Annotations,
}

impl Document {
    /// The caller passes a tightly packed clip of the destination. PDFium
    /// rasterizes this clip directly at output resolution, even on posters.
    pub fn print_clip(
        &self,
        n: usize,
        content: PrintContent,
        origin: [f64; 2],
        scale: f64,
        size: [usize; 2],
    ) -> Result<Vec<u8>> {
        self.page(n, |p| {
            let [w, h] = size;
            ensure!(
                w > 0 && h > 0 && w.checked_mul(h).is_some_and(|s| s <= 32 * 1024 * 1024),
                "打印区域过大。"
            );
            let [pw, ph] = p.paper.map(|v| f64::from(v) * scale);
            ensure!(
                [pw, ph, origin[0].abs(), origin[1].abs()]
                    .iter()
                    .all(|&v| v.is_finite() && v < 1e9),
                "打印倍率过大。"
            );
            let mut data = vec![255; w * h * 4];
            let mut hidden = Vec::new();
            // SAFETY: page and object handles stay under the PDFium gate.
            // The bitmap borrows only data and is released before returning.
            unsafe {
                let mut run = || -> Result<()> {
                    if content == PrintContent::Annotations {
                        for index in 0..(p.api.FPDFPage_CountObjects)(p.native) {
                            let o = (p.api.FPDFPage_GetObject)(p.native, index);
                            let mut active = 0;
                            ensure!(
                                !o.is_null()
                                    && (p.api.FPDFPageObj_GetIsActive)(o, &mut active) != 0,
                                "无法读取 PDF 内容状态。"
                            );
                            if active != 0 {
                                ensure!(
                                    (p.api.FPDFPageObj_SetIsActive)(o, 0) != 0,
                                    "无法分离 PDF 批注。"
                                );
                                hidden.push(o)
                            }
                        }
                    }
                    let bitmap = (p.api.FPDFBitmap_CreateEx)(
                        w as i32,
                        h as i32,
                        4,
                        data.as_mut_ptr().cast(),
                        (w * 4) as i32,
                    );
                    ensure!(!bitmap.is_null(), "无法创建打印图像。");
                    let flags = if content == PrintContent::Document {
                        0x800
                    } else {
                        0x801
                    };
                    (p.api.FPDF_RenderPageBitmap)(
                        bitmap,
                        p.native,
                        origin[0].round() as i32,
                        origin[1].round() as i32,
                        pw.round().max(1.) as i32,
                        ph.round().max(1.) as i32,
                        0,
                        flags,
                    );
                    (p.api.FPDFBitmap_Destroy)(bitmap);
                    Ok(())
                };
                let result = run();
                for o in hidden {
                    (p.api.FPDFPageObj_SetIsActive)(o, 1);
                }
                result?;
            }
            Ok(data)
        })
    }
}
