//! Blocking spooler RPC and driver calls are confined to worker threads.
//! No system defaults are changed. The DEVMODE includes driver-private bytes.
use super::{plan::*, render::*};
use crate::pdfium::Document;
use anyhow::{Context, Result, ensure};
use std::{
    os::windows::ffi::OsStrExt,
    path::Path,
    ptr::{null, null_mut},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use windows_sys::Win32::{
    Graphics::{Gdi::*, Printing::*},
    Storage::Xps::*,
};

fn wide(name: &str) -> Vec<u16> {
    name.encode_utf16().chain([0]).collect()
}
fn name_in(buffer: &[u64], p: *const u16) -> Option<String> {
    let b = buffer.as_ptr() as usize;
    let addr = p as usize;
    let limit = b + size_of_val(buffer);
    if addr < b || addr >= limit || !addr.is_multiple_of(2) {
        return None;
    }
    // SAFETY: the address is aligned and contained in the initialized enumeration buffer.
    let v = unsafe { std::slice::from_raw_parts(p, (limit - addr) / 2) };
    Some(String::from_utf16_lossy(
        &v[..v.iter().position(|&x| x == 0)?],
    ))
}
pub fn enumerate() -> Result<Vec<String>> {
    let mut result = vec![];
    let flags = PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS;
    // SAFETY: level 4 pointers refer into the allocated buffer and are copied
    // to Rust strings before that buffer is released.
    unsafe {
        let (mut bytes, mut count) = (0, 0);
        EnumPrintersW(flags, null(), 4, null_mut(), 0, &mut bytes, &mut count);
        if bytes == 0 {
            return Ok(result);
        }
        ensure!(bytes <= 16 << 20, "打印机目录过大。");
        let mut buf = vec![0u64; (bytes as usize).div_ceil(8)];
        ensure!(
            EnumPrintersW(
                flags,
                null(),
                4,
                buf.as_mut_ptr().cast(),
                bytes,
                &mut bytes,
                &mut count
            ) != 0,
            "无法读取打印机列表。"
        );
        ensure!(
            count as usize <= size_of_val(buf.as_slice()) / size_of::<PRINTER_INFO_4W>(),
            "打印机目录无效。"
        );
        let records =
            std::slice::from_raw_parts(buf.as_ptr().cast::<PRINTER_INFO_4W>(), count as usize);
        for record in records {
            if let Some(n) = name_in(&buf, record.pPrinterName) {
                result.push(n)
            }
        }
        let mut default = vec![0u16; 1024];
        let mut n = default.len() as u32;
        if GetDefaultPrinterW(default.as_mut_ptr(), &mut n) != 0
            && n > 0
            && n as usize <= default.len()
        {
            let preferred = String::from_utf16_lossy(&default[..n as usize - 1]);
            result.sort_by_key(|s| s != &preferred);
        }
    }
    Ok(result)
}

struct Printer(PRINTER_HANDLE);
impl Drop for Printer {
    fn drop(&mut self) {
        unsafe {
            ClosePrinter(self.0);
        }
    }
}
struct ContextDC(HDC);
impl Drop for ContextDC {
    fn drop(&mut self) {
        unsafe {
            DeleteDC(self.0);
        }
    }
}
#[derive(Clone)]
pub struct Ticket {
    name: Vec<u16>,
    mode: Vec<u64>,
    pub duplex: bool,
}
impl Ticket {
    fn ptr(&self) -> *const DEVMODEW {
        self.mode.as_ptr().cast()
    }
    fn settings(&self) -> &DEVMODEW {
        // SAFETY: Ticket construction checks the size. DEVMODEW is plain
        // integer data and the backing allocation is aligned to eight bytes.
        unsafe { &*self.ptr() }
    }
    pub fn open(name: &str) -> Result<Self> {
        let mut t = Self {
            name: wide(name),
            mode: vec![],
            duplex: false,
        };
        t.query(None)?;
        // SAFETY: the name and negotiated settings outlive this call.
        t.duplex = unsafe {
            DeviceCapabilitiesW(t.name.as_ptr(), null(), DC_DUPLEX, null_mut(), t.ptr()) == 1
        };
        Ok(t)
    }
    fn query(&mut self, owner: Option<isize>) -> Result<bool> {
        // SAFETY: each call owns one printer handle. The driver first supplies
        // its required byte size. Input and output never alias.
        unsafe {
            let name = self.name.as_ptr();
            let mut h = PRINTER_HANDLE::default();
            ensure!(OpenPrinterW(name, &mut h, null()) != 0, "无法打开打印机。");
            let h = Printer(h);
            let hwnd = owner.unwrap_or_default() as *mut std::ffi::c_void;
            let n = DocumentPropertiesW(hwnd, h.0, name, null_mut(), null(), 0);
            ensure!(
                (size_of::<DEVMODEW>() as i32..=2 << 20).contains(&n),
                "打印机驱动未提供有效的属性数据。"
            );
            let mut output = vec![0u64; (n as usize).div_ceil(8)];
            let mut flags = DM_OUT_BUFFER;
            if owner.is_some() {
                flags |= DM_IN_PROMPT
            }
            let input = if self.mode.is_empty() {
                null()
            } else {
                flags |= DM_IN_BUFFER;
                self.ptr()
            };
            let ret =
                DocumentPropertiesW(hwnd, h.0, name, output.as_mut_ptr().cast(), input, flags);
            if ret == 2 && owner.is_some() {
                return Ok(false);
            }
            ensure!(ret == 1, "打印机驱动拒绝了当前设置。");
            let mode = &*output.as_ptr().cast::<DEVMODEW>();
            ensure!(
                usize::from(mode.dmSize) + usize::from(mode.dmDriverExtra) <= n as usize,
                "无效的打印机属性。"
            );
            self.mode = output;
        }
        Ok(true)
    }
    pub fn properties(&mut self, hwnd: isize) -> Result<bool> {
        self.query(Some(hwnd))
    }
    fn dc(&self) -> Result<ContextDC> {
        // SAFETY: the printer name is terminated and the settings are validated.
        let h = unsafe {
            CreateDCW(
                wide("WINSPOOL").as_ptr(),
                self.name.as_ptr(),
                null(),
                self.ptr(),
            )
        };
        ensure!(!h.is_null(), "无法取得打印机页面信息。");
        Ok(ContextDC(h))
    }

    pub fn paper(&self) -> Result<Paper> {
        self.dc()?.paper()
    }
    pub fn configure(&self, [w, h]: Size, duplex: usize, gray: bool, draft: bool) -> Result<Self> {
        let mut job = self.clone();
        let sides = match duplex {
            3 => DMDUP_VERTICAL,
            4 => DMDUP_HORIZONTAL,
            _ => DMDUP_SIMPLEX,
        };
        let (width, height) = ((w.min(h) * 10. / MM).round(), (w.max(h) * 10. / MM).round());
        ensure!(
            width >= 1. && height <= i16::MAX as f64,
            "纸张尺寸超出打印机支持的范围。"
        );
        let code = match (width as i16, height as i16) {
            (2100, 2970) => DMPAPER_A4,
            (2970, 4200) => DMPAPER_A3,
            (1480, 2100) => DMPAPER_A5,
            (2159, 2794) => DMPAPER_LETTER,
            (2159, 3556) => DMPAPER_LEGAL,
            _ => 0,
        };
        // SAFETY: job privately owns the aligned settings, including vendor data.
        // The first union arm represents printers.
        unsafe {
            let s = &mut *job.mode.as_mut_ptr().cast::<DEVMODEW>();
            s.Anonymous2.dmNup = DMNUP_ONEUP;
            s.dmFields |=
                DM_NUP | DM_ORIENTATION | DM_SCALE | DM_COPIES | DM_DUPLEX | DM_COLLATE | DM_COLOR;
            s.dmFields &= !(DM_FORMNAME | DM_PAPERSIZE | DM_PAPERLENGTH | DM_PAPERWIDTH);
            let printer = &mut s.Anonymous1.Anonymous1;
            printer.dmScale = 100;
            printer.dmCopies = 1;
            printer.dmOrientation = if w > h { 2 } else { 1 };
            printer.dmPaperSize = code as i16;
            if code == 0 {
                s.dmFields |= DM_PAPERLENGTH | DM_PAPERWIDTH;
                printer.dmPaperWidth = width as i16;
                printer.dmPaperLength = height as i16;
            } else {
                s.dmFields |= DM_PAPERSIZE
            }
            if draft {
                printer.dmPrintQuality = -1;
                s.dmFields |= DM_PRINTQUALITY;
                s.dmFields &= !DM_YRESOLUTION;
            }
            s.dmCollate = DMCOLLATE_FALSE;
            s.dmColor = if gray {
                DMCOLOR_MONOCHROME
            } else {
                DMCOLOR_COLOR
            };
            s.dmDuplex = sides;
        }
        job.query(None)?;
        ensure!(
            sides == DMDUP_SIMPLEX || job.settings().dmDuplex == sides,
            "驱动拒绝了所选自动双面方式，请改用手动双面。"
        );
        Ok(job)
    }
}

impl ContextDC {
    fn cap(&self, k: u32) -> i32 {
        unsafe { GetDeviceCaps(self.0, k as i32) }
    }
    fn paper(&self) -> Result<Paper> {
        let (dx, dy) = (self.cap(LOGPIXELSX), self.cap(LOGPIXELSY));
        ensure!(dx > 0 && dy > 0, "打印机未提供分辨率。");
        let x = |v| f64::from(self.cap(v)) * 96. / f64::from(dx);
        let y = |v| f64::from(self.cap(v)) * 96. / f64::from(dy);
        let size = [x(PHYSICALWIDTH), y(PHYSICALHEIGHT)];
        let area = Rect::new(
            x(PHYSICALOFFSETX),
            y(PHYSICALOFFSETY),
            x(HORZRES),
            y(VERTRES),
        )
        .intersection(Rect::full(size));
        ensure!(area.w > 0. && area.h > 0., "打印机未提供有效的可打印区域。");
        Ok(Paper { size, area })
    }
    fn write(&self, image: &Bitmap) -> Result<()> {
        let meta = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: image.w as i32,
                biHeight: -(image.h as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: a negative height specifies a top-down, tightly packed BGRA
        // bitmap. GDI starts the coordinate system at the printable corner.
        unsafe {
            ensure!(StartPage(self.0) > 0, "无法开始打印页面。");
            let lines = StretchDIBits(
                self.0,
                -self.cap(PHYSICALOFFSETX),
                -self.cap(PHYSICALOFFSETY),
                self.cap(PHYSICALWIDTH),
                self.cap(PHYSICALHEIGHT),
                0,
                0,
                image.w as i32,
                image.h as i32,
                image.data.as_ptr().cast(),
                &meta,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
            ensure!(lines > 0, "打印机拒绝了页面图像。");
            ensure!(EndPage(self.0) > 0, "打印页面提交失败。");
        }
        Ok(())
    }
}
/// Cache only negotiated driver settings. Pages with the same dimensions
/// share one ticket. Never hold the PDFium lock across a driver call.
pub struct Media {
    ticket: Option<Ticket>,
    duplex: usize,
    gray: bool,
    draft: bool,
    cache: Vec<(Size, Paper, Ticket)>,
}
impl Media {
    pub fn new(ticket: Option<Ticket>, duplex: usize, gray: bool, draft: bool) -> Self {
        Self {
            ticket,
            duplex,
            gray,
            draft,
            cache: vec![],
        }
    }
    pub fn layout(&mut self, s: Size) -> Result<Paper> {
        if let Some((_, paper, _)) = self.cache.iter().find(|(key, _, _)| *key == s) {
            return Ok(*paper);
        }
        let Some(ticket) = &self.ticket else {
            return Ok(Paper::fallback(s));
        };
        let t = ticket.configure(s, self.duplex, self.gray, self.draft)?;
        let paper = t.paper()?;
        self.cache.push((s, paper, t));
        Ok(paper)
    }
    fn for_face(&self, face: &Face) -> Result<&Ticket> {
        self.cache
            .iter()
            .find(|(_, paper, _)| paper.size == face.paper.size)
            .map(|(_, _, t)| t)
            .context("没有可用打印机。")
    }
}
pub struct Batch<'a> {
    pub doc: &'a Document,
    pub output: Output,
    pub title: &'a str,
    pub faces: &'a [Arc<Face>],
    pub stop: &'a AtomicBool,
    pub rotate: bool,
}
impl Media {
    pub fn submit(&self, job: Batch<'_>, path: Option<&Path>) -> Result<()> {
        let first = job.faces.first().context("没有可打印页面。")?;
        let mut ticket = self.for_face(first)?;
        let mut dc = ticket.dc()?;
        let title = wide(job.title);
        let file = path.map(|p| p.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>());
        let info = DOCINFOW {
            cbSize: size_of::<DOCINFOW>() as i32,
            lpszDocName: title.as_ptr(),
            lpszOutput: file.as_ref().map_or(null(), |s| s.as_ptr()),
            ..Default::default()
        };
        ensure!(!job.stop.load(Ordering::Relaxed), "已取消提交。");
        // SAFETY: the strings, settings and DC stay live through EndDoc or
        // AbortDoc. All spooler calls for this job happen on the same thread.
        unsafe { ensure!(StartDocW(dc.0, &info) > 0, "无法开始打印或已取消。") };
        let result = (|| {
            for face in job.faces {
                ensure!(!job.stop.load(Ordering::Relaxed), "已取消提交。");
                let next = self.for_face(face)?;
                if !std::ptr::eq(ticket, next) {
                    let h = unsafe { ResetDCW(dc.0, next.ptr()) };
                    ensure!(!h.is_null(), "打印机无法在任务中切换纸张。");
                    dc.0 = h;
                    ticket = next;
                }
                let mut image = render(
                    job.doc,
                    face,
                    job.output,
                    f64::from(job.output.dpi),
                    job.stop,
                )?;
                if job.rotate {
                    image.rotate()
                }
                ensure!(!job.stop.load(Ordering::Relaxed), "已取消提交。");
                dc.write(&image)?
            }
            ensure!(!job.stop.load(Ordering::Relaxed), "已取消提交。");
            ensure!(unsafe { EndDoc(dc.0) } > 0, "提交打印任务失败。");
            Ok(())
        })();
        if result.is_err() {
            unsafe {
                AbortDoc(dc.0);
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Requires TeX Live, PDFium and an explicitly selected virtual PDF test"]
    fn virtual_pdf_roundtrip() -> Result<()> {
        if std::env::var_os("TEXEED_GPUI_TEST_VIRTUAL_PRINT").as_deref()
            != Some(std::ffi::OsStr::new("1"))
        {
            return Ok(());
        }
        let printer = "Microsoft Print to PDF";
        ensure!(enumerate()?.iter().any(|n| n == printer), "缺少虚拟打印机");
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("input.tex");
        crate::storage::create(&path)?;
        let (pdf, _) = crate::typeset::compile(&path, &Default::default(), 2, "")?;
        let page = &pdf.pages[0];
        let sizes = [[
            page.geometry.full.width as f64,
            page.geometry.full.height as f64,
        ]];
        let mut media = Media::new(Some(Ticket::open(printer)?), 0, false, false);
        let props = Options {
            mode: Mode::Single(Scale::Fit),
            paper: A4,
            orientation: 0,
            source_paper: false,
            margins: None,
            view: None,
        };
        let faces = super::super::plan::build(&sizes, &[0], props, |s| media.layout(s))?;
        let stop = AtomicBool::new(false);
        let output = Output {
            dpi: 150,
            ..Output::default()
        };
        let mut preview = render(&page.doc, &faces[0], output, 96., &stop)?;
        let ink = |m: &Bitmap| {
            m.data
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0] < 200)
                .count()
        };
        assert!(ink(&preview) > 500);
        let corner = Options {
            view: Some(Rect::new(0., 0., 20., 20.)),
            ..props
        };
        let region = super::super::plan::build(&sizes, &[0], corner, |s| media.layout(s))?;
        assert_eq!(ink(&render(&page.doc, &region[0], output, 96., &stop)?), 0);
        let empty = render(
            &page.doc,
            &faces[0],
            Output {
                content: crate::pdfium::PrintContent::Annotations,
                ..output
            },
            96.,
            &stop,
        )?;
        assert_eq!(ink(&empty), 0);
        let file = dir.path().join("虚拟打印.pdf");
        media.submit(
            Batch {
                doc: &page.doc,
                output,
                title: "TeXeed PDF test",
                faces: &faces,
                stop: &stop,
                rotate: false,
            },
            Some(&file),
        )?;
        for _ in 0..100 {
            if let Ok((result, count)) = Document::open(&file) {
                assert_eq!(count, 1);
                let geometry = result.analyze(0, None)?;
                let actual = [geometry.full.width as f64, geometry.full.height as f64];
                for (points, dip) in actual.into_iter().zip(A4) {
                    assert!((points * PT - dip).abs() < 2.0);
                }
                let printed_faces =
                    super::super::plan::build(&[actual], &[0], props, |s| media.layout(s))?;
                let printed = render(&result, &printed_faces[0], output, 96., &stop)?;
                let bbox = |img: &Bitmap| {
                    let mut b = [img.w, img.h, 0, 0];
                    for (n, p) in img.data.as_chunks::<4>().0.iter().enumerate() {
                        if p[0] < 180 {
                            let x = n % img.w;
                            let y = n / img.w;
                            b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
                        }
                    }
                    b
                };
                println!(
                    "points={actual:?} source={:?} printed={:?}",
                    bbox(&preview),
                    bbox(&printed)
                );
                assert!(
                    bbox(&preview)
                        .into_iter()
                        .zip(bbox(&printed))
                        .all(|(a, b)| a.abs_diff(b) <= 3)
                );
                println!(
                    "ink source={} output={} paper={:?}",
                    ink(&preview),
                    ink(&printed),
                    faces[0].paper
                );
                assert!(ink(&printed) > 500);
                preview.rotate();
                preview.rotate();
                assert!(ink(&preview) > 500);
                let corner = Options {
                    view: Some(Rect::new(0., 0., 20., 20.)),
                    ..props
                };
                let region = super::super::plan::build(&sizes, &[0], corner, |s| media.layout(s))?;
                assert_eq!(ink(&render(&page.doc, &region[0], output, 96., &stop)?), 0);
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        anyhow::bail!("虚拟打印未生成有效 PDF")
    }
}
