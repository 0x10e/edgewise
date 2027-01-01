//! Pictures in and out of memory: icons, files, bitmaps.
use smooth_core::svg::{Drawing, Words};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::{PropVariantToUInt32, PROPVARIANT};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Premultiplied BGRA.
#[derive(Clone, PartialEq)]
pub struct Pixels {
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}
impl std::fmt::Debug for Pixels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}x{}", self.w, self.h)
    }
}

impl Pixels {
    pub fn rgba(&self) -> Vec<u8> {
        self.bgra.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect()
    }
    /// Shrink by averaging; used for colour extraction and blurring.
    pub fn shrink(&self, w: u32, h: u32) -> Pixels {
        let (w, h) = (w.clamp(1, self.w.max(1)), h.clamp(1, self.h.max(1)));
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            let (y0, y1) = (y * self.h / h, ((y + 1) * self.h / h).max(y * self.h / h + 1));
            for x in 0..w {
                let (x0, x1) = (x * self.w / w, ((x + 1) * self.w / w).max(x * self.w / w + 1));
                let mut s = [0u32; 4];
                for yy in y0..y1 {
                    for p in self.bgra[((yy * self.w + x0) * 4) as usize..((yy * self.w + x1) * 4) as usize].as_chunks::<4>().0 {
                        for i in 0..4 {
                            s[i] += p[i] as u32;
                        }
                    }
                }
                let n = (y1 - y0) * (x1 - x0);
                out.extend(s.map(|v| (v / n) as u8));
            }
        }
        Pixels { w, h, bgra: out }
    }
    /// Three box passes: close to a Gaussian and fast.
    pub fn blur(&mut self, radius: usize) {
        let (w, h) = (self.w as usize, self.h as usize);
        if w == 0 || h == 0 || radius == 0 {
            return;
        }
        let mut tmp = vec![0u8; self.bgra.len()];
        let pass = |src: &[u8], dst: &mut [u8], n: usize, lines: usize, step: usize, line: usize| {
            for l in 0..lines {
                let at = |i: isize| l * line + (i.clamp(0, n as isize - 1) as usize) * step;
                for c in 0..4 {
                    let r = radius as isize;
                    let mut sum: u32 = (-r..=r).map(|i| src[at(i) + c] as u32).sum();
                    for i in 0..n as isize {
                        dst[at(i) + c] = (sum / (2 * r as u32 + 1)) as u8;
                        sum = sum + src[at(i + r + 1) + c] as u32 - src[at(i - r) + c] as u32;
                    }
                }
            }
        };
        for _ in 0..3 {
            pass(&self.bgra, &mut tmp, w, h, 4, w * 4);
            pass(&tmp, &mut self.bgra, h, w, w * 4, 4);
        }
    }
}

pub(crate) fn wic() -> Result<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}
/// The most pixels one picture may have, which is half a gigabyte. A file of a few bytes can claim to be any size.
pub(crate) const MOST_PIXELS: usize = 128 << 20;
/// Room for so many pixels, or an error where the program would otherwise end.
fn room(w: u32, h: u32) -> Result<Vec<u8>> {
    let n = w as usize * h as usize;
    let mut b = vec![];
    if n > MOST_PIXELS || b.try_reserve_exact(n * 4).is_err() {
        return Err(E_OUTOFMEMORY.into());
    }
    b.resize(n * 4, 0);
    Ok(b)
}
fn copy_out(f: &IWICImagingFactory, src: &IWICBitmapSource, max: u32) -> Result<Pixels> {
    copy_as(f, src, max, &GUID_WICPixelFormat32bppPBGRA)
}
fn copy_as(f: &IWICImagingFactory, src: &IWICBitmapSource, max: u32, format: &GUID) -> Result<Pixels> {
    unsafe {
        let (mut w, mut h) = (0, 0);
        src.GetSize(&mut w, &mut h)?;
        if w == 0 || h == 0 {
            return Err(E_FAIL.into());
        }
        let mut src = src.clone();
        if max > 0 && w.max(h) > max {
            let k = max as f64 / w.max(h) as f64;
            (w, h) = (((w as f64 * k) as u32).max(1), ((h as f64 * k) as u32).max(1));
            let s = f.CreateBitmapScaler()?;
            s.Initialize(&src, w, h, WICBitmapInterpolationModeFant)?;
            src = s.cast()?;
        }
        let c = f.CreateFormatConverter()?;
        c.Initialize(&src, format, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let mut bgra = room(w, h)?;
        c.CopyPixels(std::ptr::null(), w * 4, &mut bgra)?;
        Ok(Pixels { w, h, bgra })
    }
}
/// Decode a picture file, scaled down so that its longer side is at most `max` (0: as it is).
pub fn load(path: &str, max: u32) -> Result<Pixels> {
    unsafe {
        let f = wic()?;
        let d = f.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        // Icon files hold several sizes; take the biggest.
        let mut best: Option<(u32, IWICBitmapFrameDecode)> = None;
        for i in 0..d.GetFrameCount()?.min(16) {
            let fr = d.GetFrame(i)?;
            let (mut w, mut h) = (0, 0);
            fr.GetSize(&mut w, &mut h)?;
            if best.as_ref().is_none_or(|b| w > b.0) {
                best = Some((w, fr));
            }
        }
        let (_, fr) = best.ok_or(Error::from(E_FAIL))?;
        // A camera held sideways only notes down that it was.
        let turn = match value(&fr.GetMetadataQueryReader(), w!("/app1/ifd/{ushort=274}")) {
            Some(3) => WICBitmapTransformRotate180,
            Some(6) => WICBitmapTransformRotate90,
            Some(8) => WICBitmapTransformRotate270,
            _ => return copy_out(&f, &fr.cast()?, max),
        };
        let p = copy_out(&f, &fr.cast()?, max)?;
        let b = f.CreateBitmapFromMemory(p.w, p.h, &GUID_WICPixelFormat32bppPBGRA, p.w * 4, &p.bgra)?;
        let r = f.CreateBitmapFlipRotator()?;
        r.Initialize(&b, turn)?;
        copy_out(&f, &r.cast()?, 0)
    }
}
/// How large the picture in a file is, without unpacking it.
pub fn size(path: &str) -> Result<(u32, u32)> {
    unsafe {
        let d = wic()?.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        let (mut w, mut h) = (0, 0);
        d.GetFrame(0)?.GetSize(&mut w, &mut h)?;
        Ok((w, h))
    }
}
/// A number among what a picture says about itself.
fn value(r: &Result<IWICMetadataQueryReader>, name: PCWSTR) -> Option<u32> {
    unsafe {
        let mut v = PROPVARIANT::default();
        r.as_ref().ok()?.GetMetadataByName(name, &mut v).ok()?;
        PropVariantToUInt32(&v).ok()
    }
}
/// The pictures of a GIF that moves, each with how long it stays, in milliseconds. An error when it does not move, or when
/// that would take more than `most` bytes.
pub fn frames(path: &str, most: usize) -> Result<Vec<(Pixels, u32)>> {
    unsafe {
        let f = wic()?;
        let d = f.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        let all = d.GetMetadataQueryReader();
        let n = d.GetFrameCount()?;
        let size = value(&all, w!("/logscrdesc/Width")).zip(value(&all, w!("/logscrdesc/Height")));
        let Some((w, h)) = size.filter(|(w, h)| n > 1 && *w as usize * *h as usize * 4 * n as usize <= most) else { return Err(E_FAIL.into()) };
        let mut now = Pixels { w, h, bgra: room(w, h)? };
        let mut out = vec![];
        for i in 0..n {
            let fr = d.GetFrame(i)?;
            let about = fr.GetMetadataQueryReader();
            let v = |n| value(&about, n).unwrap_or(0);
            let (x, y, after) = (v(w!("/imgdesc/Left")), v(w!("/imgdesc/Top")), v(w!("/grctlext/Disposal")));
            let p = copy_out(&f, &fr.cast()?, 0)?;
            let before = (after == 3).then(|| now.bgra.clone());
            // Only what this one covers is new.
            let (cols, rows) = (p.w.min(w.saturating_sub(x)) as usize, p.h.min(h.saturating_sub(y)) as usize);
            let at = |r: usize, c: usize| ((y as usize + r) * w as usize + x as usize + c) * 4;
            for r in 0..rows {
                for c in 0..cols {
                    let s = (r * p.w as usize + c) * 4;
                    if p.bgra[s + 3] != 0 {
                        let t = at(r, c);
                        now.bgra[t..t + 4].copy_from_slice(&p.bgra[s..s + 4]);
                    }
                }
            }
            // Browsers do not take less than this at its word either.
            let wait = v(w!("/grctlext/Delay")) * 10;
            out.push((now.clone(), if wait < 20 { 100 } else { wait }));
            match before {
                Some(b) => now.bgra = b,
                None if after == 2 => (0..rows).for_each(|r| now.bgra[at(r, 0)..at(r, 0) + cols * 4].fill(0)),
                None => {}
            }
        }
        Ok(out)
    }
}
pub fn decode(bytes: &[u8], max: u32) -> Result<Pixels> {
    decode_as(bytes, max, &GUID_WICPixelFormat32bppPBGRA)
}
/// The same with the colours as they are where it is clear.
pub fn decode_plain(bytes: &[u8], max: u32) -> Result<Pixels> {
    decode_as(bytes, max, &GUID_WICPixelFormat32bppBGRA)
}
fn decode_as(bytes: &[u8], max: u32, format: &GUID) -> Result<Pixels> {
    unsafe {
        let f = wic()?;
        let s = f.CreateStream()?;
        s.InitializeFromMemory(bytes)?;
        let d = f.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        copy_as(&f, &d.GetFrame(0)?.cast()?, max, format)
    }
}
pub fn save_png(path: &std::path::Path, p: &Pixels) -> Result<()> {
    Ok(std::fs::write(path, png(p)?)?)
}
/// As a PNG file has it.
pub fn png(p: &Pixels) -> Result<Vec<u8>> {
    unsafe {
        let f = wic()?;
        let bmp = f.CreateBitmapFromMemory(p.w, p.h, &GUID_WICPixelFormat32bppPBGRA, p.w * 4, &p.bgra)?;
        let c = f.CreateFormatConverter()?;
        c.Initialize(&bmp, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let s = SHCreateMemStream(None).ok_or(Error::from(E_OUTOFMEMORY))?;
        let e = f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        e.Initialize(&s, WICBitmapEncoderNoCache)?;
        let mut fr = None;
        e.CreateNewFrame(&mut fr, std::ptr::null_mut())?;
        let fr = fr.ok_or(Error::from(E_FAIL))?;
        fr.Initialize(None)?;
        fr.SetSize(p.w, p.h)?;
        let mut fmt = GUID_WICPixelFormat32bppBGRA;
        fr.SetPixelFormat(&mut fmt)?;
        fr.WriteSource(&c, std::ptr::null())?;
        fr.Commit()?;
        e.Commit()?;
        let mut n = 0;
        s.Seek(0, STREAM_SEEK_END, Some(&mut n))?;
        s.Seek(0, STREAM_SEEK_SET, None)?;
        let mut out = vec![0; n as usize];
        s.Read(out.as_mut_ptr() as _, n as u32, None).ok()?;
        Ok(out)
    }
}

/// A drawing with its longer side this long, on white, or on black if it is a light one.
pub fn drawn(d: &Drawing, side: u32) -> Result<Pixels> {
    unsafe {
        let k = side as f32 / d.size.0.max(d.size.1);
        let (w, h) = (((d.size.0 * k).round() as u32).clamp(1, side), ((d.size.1 * k).round() as u32).clamp(1, side));
        let b = wic()?.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
        // Without the graphics card: this is drawn once, and not while anything moves.
        let f: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let how = D2D1_RENDER_TARGET_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let t: ID2D1DeviceContext5 = f.CreateWicBitmapRenderTarget(&b, &how)?.cast()?;
        let s = SHCreateMemStream(Some(d.xml.as_bytes())).ok_or(Error::from(E_OUTOFMEMORY))?;
        let svg = t.CreateSvgDocument(&s, D2D_SIZE_F { width: d.size.0, height: d.size.1 })?;
        t.BeginDraw();
        t.Clear(None);
        t.SetTransform([k, 0.0, 0.0, k, 0.0, 0.0].as_ptr() as _);
        t.DrawSvgDocument(&svg);
        let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let mut all = None;
        write.GetSystemFontCollection(&mut all, false)?;
        t.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        for l in &d.words {
            // One line that cannot be written does not take the picture with it.
            let _ = written(&t, &write, all.as_ref(), l, k);
        }
        t.EndDraw(None, None)?;
        let mut p = Pixels { w, h, bgra: room(w, h)? };
        b.CopyPixels(std::ptr::null(), w * 4, &mut p.bgra)?;
        let (mut seen, mut light) = (0u64, 0u64);
        for q in p.bgra.as_chunks::<4>().0 {
            seen += q[3] as u64;
            light += q[0].min(q[1]).min(q[2]) as u64;
        }
        let ground = if light * 10 > seen * 8 { 0x20 } else { 255u32 };
        for q in p.bgra.as_chunks_mut::<4>().0 {
            let rest = ground * (255 - q[3] as u32) / 255;
            q[..3].iter_mut().for_each(|c| *c = (*c as u32 + rest).min(255) as u8);
            q[3] = 255;
        }
        Ok(p)
    }
}
/// A line of text in a drawing that is `k` times as large.
unsafe fn written(t: &ID2D1DeviceContext5, f: &IDWriteFactory, all: Option<&IDWriteFontCollection>, l: &Words, k: f32) -> Result<()> {
    let there = |name: &str| {
        let (mut i, mut ok) = (0, BOOL(0));
        all.is_some_and(|c| c.FindFamilyName(&HSTRING::from(name), &mut i, &mut ok).is_ok()) && ok.as_bool()
    };
    let mut runs = vec![];
    for r in &l.runs {
        let name = r.fonts.iter().find_map(|n| match n.as_str() {
            "serif" => Some("Times New Roman"),
            "monospace" | "ui-monospace" => Some("Consolas"),
            "sans-serif" => Some("Arial"),
            n => there(n).then_some(n),
        });
        let style = if r.slanted { DWRITE_FONT_STYLE_ITALIC } else { DWRITE_FONT_STYLE_NORMAL };
        let form = f.CreateTextFormat(&HSTRING::from(name.unwrap_or("Arial")), None, DWRITE_FONT_WEIGHT(r.weight as i32), style, DWRITE_FONT_STRETCH_NORMAL, r.size.max(0.01), w!("en-us"))?;
        form.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        let text = f.CreateTextLayout(&r.text.encode_utf16().collect::<Vec<_>>(), &form, 0.0, 0.0)?;
        let (mut m, mut line, mut n) = (DWRITE_TEXT_METRICS::default(), [DWRITE_LINE_METRICS::default()], 0);
        text.GetMetrics(&mut m)?;
        text.GetLineMetrics(Some(&mut line), &mut n)?;
        runs.push((text, m.widthIncludingTrailingWhitespace, line[0].baseline));
    }
    let (mut x, mut y) = (l.x - l.side * runs.iter().map(|r| r.1).sum::<f32>(), l.y);
    for (r, (text, wide, base)) in l.runs.iter().zip(&runs) {
        (x, y) = (x + r.off.0, y + r.off.1);
        let c = |by: u32| (r.color >> by & 255) as f32 / 255.0;
        let brush = t.CreateSolidColorBrush(&D2D1_COLOR_F { r: c(16), g: c(8), b: c(0), a: r.part }, None)?;
        let ([a, b, c, d, e, f], top) = (l.at, y - base);
        t.SetTransform([a * k, b * k, c * k, d * k, (e + a * x + c * top) * k, (f + b * x + d * top) * k].as_ptr() as _);
        t.DrawTextLayout(Default::default(), text, &brush, None, 0, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
        x += wide;
    }
    Ok(())
}

/// Pixels of a GDI bitmap. Frees nothing.
pub fn from_hbitmap(b: HBITMAP) -> Option<Pixels> {
    unsafe {
        let mut m = BITMAP::default();
        if GetObjectW(b.into(), size_of::<BITMAP>() as i32, Some(&mut m as *mut _ as _)) == 0 || m.bmWidth <= 0 || m.bmHeight == 0 {
            return None;
        }
        let (w, h) = (m.bmWidth, m.bmHeight.abs());
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let mut bgra = vec![0u8; w as usize * h as usize * 4];
        let dc = GetDC(None);
        let n = GetDIBits(dc, b, 0, h as u32, Some(bgra.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        (n != 0).then_some(Pixels { w: w as u32, h: h as u32, bgra })
    }
}
fn premultiply(p: &mut Pixels) {
    for q in p.bgra.as_chunks_mut::<4>().0 {
        let a = q[3] as u32;
        for c in &mut q[..3] {
            *c = (*c as u32 * a / 255) as u8;
        }
    }
}
pub fn from_hicon(icon: HICON) -> Option<Pixels> {
    unsafe {
        let mut i = ICONINFO::default();
        GetIconInfo(icon, &mut i).ok()?;
        let color = (!i.hbmColor.is_invalid()).then(|| from_hbitmap(i.hbmColor)).flatten();
        let mask = from_hbitmap(i.hbmMask);
        let _ = DeleteObject(i.hbmColor.into());
        let _ = DeleteObject(i.hbmMask.into());
        let mut p = color?;
        if p.bgra.as_chunks::<4>().0.iter().all(|q| q[3] == 0) {
            // An old icon without alpha: the mask says what is transparent.
            let m = mask?;
            for (q, m) in p.bgra.as_chunks_mut::<4>().0.iter_mut().zip(m.bgra.as_chunks::<4>().0) {
                q[3] = if m[0] == 0 { 255 } else { 0 };
            }
        }
        premultiply(&mut p);
        Some(p)
    }
}
fn exchange(p: &Pixels) -> Pixels {
    let mut out = p.clone();
    for q in out.bgra.as_chunks_mut::<4>().0 {
        let (most, least) = (q[0].max(q[1]).max(q[2]) as i32, q[0].min(q[1]).min(q[2]) as i32);
        let a = (q[3] as i32).max(most);
        for c in &mut q[..3] {
            *c = (*c as i32 + a - most - least) as u8;
        }
    }
    out
}
/// An icon drawn in black for a light taskbar, with light and dark exchanged; `None` for any other. Colours stay.
pub fn for_dark(p: &Pixels) -> Option<Pixels> {
    let (mut all, mut dark, mut light, mut seen) = (0u32, 0, 0, 0);
    for q in p.bgra.as_chunks::<4>().0 {
        let (a, most, least) = (q[3] as u32, q[0].max(q[1]).max(q[2]) as u32, q[0].min(q[1]).min(q[2]) as u32);
        all += a;
        dark += if most * 3 < a { a } else { 0 };
        light += if least * 5 > a * 3 { a } else { 0 };
        seen += if most * 5 > a * 2 { a } else { 0 };
    }
    // White on black can be seen already, and so can colours on a black tile. A tile fills most of the square.
    let tile = all / 255 * 10 > p.w * p.h * 7 && seen * 20 > all;
    if dark * 2 < all || light * 10 > all || tile || all == 0 {
        return None;
    }
    Some(exchange(p))
}
/// An icon drawn in white for a dark taskbar, with light and dark exchanged; `None` for any other. Colours stay.
pub fn for_light(p: &Pixels) -> Option<Pixels> {
    let (mut all, mut dark, mut light, mut colored) = (0u32, 0, 0, 0);
    for q in p.bgra.as_chunks::<4>().0 {
        let (a, most, least) = (q[3] as u32, q[0].max(q[1]).max(q[2]) as u32, q[0].min(q[1]).min(q[2]) as u32);
        all += a;
        dark += if most * 3 < a { a } else { 0 };
        light += if least * 5 > a * 3 { a } else { 0 };
        colored += if (most - least) * 6 > a { a } else { 0 };
    }
    // Dark on white can be seen already, and so can colours on a white tile. A tile fills most of the square.
    let tile = all / 255 * 10 > p.w * p.h * 7 && (dark + colored) * 20 > all;
    if light * 2 < all || dark * 10 > all || colored * 5 > all * 2 || tile || all == 0 {
        return None;
    }
    Some(exchange(p))
}
/// Trim transparent margins, so icons from different sources end up the same size.
/// Take the corners off a picture that fills its square. One with a shape of its own stays as it is.
pub fn round_off(mut p: Pixels) -> Pixels {
    let (w, h) = (p.w as usize, p.h as usize);
    let full = |x: usize, y: usize| p.bgra.get((y * w + x) * 4 + 3).is_some_and(|a| *a > 250);
    if w == 0 || h == 0 || ![(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)].iter().all(|c| full(c.0, c.1)) {
        return p;
    }
    let r = w.min(h) as f32 * 0.22;
    for (i, q) in p.bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        // How far it is inside the corner next to it.
        let deep = |at: usize, size: usize| r - (at as f32 + 0.5).min(size as f32 - at as f32 - 0.5);
        let (x, y) = (deep(i % w, w), deep(i / w, h));
        if x > 0.0 && y > 0.0 {
            let part = (r - x.hypot(y) + 0.5).clamp(0.0, 1.0);
            q.iter_mut().for_each(|v| *v = (*v as f32 * part).round() as u8);
        }
    }
    p
}
pub fn trim(p: Pixels) -> Pixels {
    let (w, h) = (p.w as usize, p.h as usize);
    let on = |x: usize, y: usize| p.bgra[(y * w + x) * 4 + 3] > 12;
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for y in 0..h {
        for x in 0..w {
            if on(x, y) {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
    }
    if x1 <= x0 {
        return p;
    }
    // Keep it square and centred.
    let s = (x1 - x0).max(y1 - y0);
    if s * 100 >= w.max(h) * 92 {
        return p;
    }
    let (cx, cy) = (x0 + x1, y0 + y1);
    let mut out = vec![0u8; s * s * 4];
    for y in 0..s {
        for x in 0..s {
            let (sx, sy) = ((cx + 2 * x) as isize - s as isize, (cy + 2 * y) as isize - s as isize);
            let (sx, sy) = (sx / 2, sy / 2);
            if sx >= 0 && sy >= 0 && (sx as usize) < w && (sy as usize) < h {
                let i = (sy as usize * w + sx as usize) * 4;
                out[(y * s + x) * 4..][..4].copy_from_slice(&p.bgra[i..i + 4]);
            }
        }
    }
    Pixels { w: s as u32, h: s as u32, bgra: out }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_full_squares_lose_their_corners() {
        let alpha = |p: &Pixels, x: usize, y: usize| p.bgra[(y * 32 + x) * 4 + 3];
        let square = || Pixels { w: 32, h: 32, bgra: vec![255; 32 * 32 * 4] };
        let p = round_off(square());
        assert_eq!([(0, 0), (31, 0), (0, 31), (31, 31)].map(|(x, y)| alpha(&p, x, y)), [0; 4]);
        assert_eq!([(16, 0), (0, 16), (31, 16), (16, 31), (3, 3)].map(|(x, y)| alpha(&p, x, y)), [255; 5]);
        let mut shaped = square();
        shaped.bgra[3] = 0;
        assert_eq!(alpha(&round_off(shaped), 31, 0), 255);
    }
    #[test]
    fn trimming_keeps_the_drawing() {
        let mut p = Pixels { w: 32, h: 32, bgra: vec![0; 32 * 32 * 4] };
        for y in 12..20 {
            for x in 8..24 {
                p.bgra[(y * 32 + x) * 4 + 3] = 255;
            }
        }
        let t = trim(p);
        assert_eq!((t.w, t.h), (16, 16));
        assert_eq!(t.bgra.as_chunks::<4>().0.iter().filter(|q| q[3] == 255).count(), 8 * 16);
    }
    /// A picture of a few bytes that says it is this big, and has nothing in it.
    fn claims(w: u32, h: u32) -> Vec<u8> {
        let crc = |b: &[u8]| !b.iter().fold(!0u32, |c, x| (0..8).fold(c ^ *x as u32, |c, _| if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 }));
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let size = [w.to_be_bytes(), h.to_be_bytes()].concat();
        for (name, data) in [(b"IHDR", [&size[..], &[8, 6, 0, 0, 0]].concat()), (b"IDAT", vec![0x78, 0x9c, 3, 0, 0, 0, 0, 1]), (b"IEND", vec![])] {
            let body = [&name[..], &data[..]].concat();
            out.extend((data.len() as u32).to_be_bytes());
            out.extend(&body);
            out.extend(crc(&body).to_be_bytes());
        }
        out
    }
    #[test]
    fn a_small_file_cannot_ask_for_all_the_memory() {
        std::thread::spawn(|| {
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.unwrap();
            assert_eq!(decode(&claims(300, 200), 0).map(|p| (p.w, p.h, p.bgra.len())).unwrap(), (300, 200, 240_000));
            // The first was 1.6 GB, the second more than CopyPixels can be told.
            for (w, h) in [(20_000, 20_000), (34_000, 32_000)] {
                assert!(decode(&claims(w, h), 0).is_err(), "{w}x{h}");
            }
        })
        .join()
        .unwrap();
    }
    #[test]
    fn drawings_are_drawn() {
        std::thread::spawn(|| {
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.unwrap();
            let draw = |s: &str| drawn(&smooth_core::svg::read(s.as_bytes()).unwrap(), 100).unwrap();
            let p = draw(
                r##"<svg viewBox="0 0 10 5"><style>.a{fill:red}</style><linearGradient id="g"><stop stop-color="lime"/><stop offset="1" stop-color="lime"/></linearGradient>
                <clipPath id="c"><circle cx="8" cy="2" r="1"/></clipPath><rect id="r" class="a" width="2" height="2"/><use href="#r" x="3" style="fill:blue"/>
                <path d="M6 0a1 1 0 012 0v4H6z" fill="url(#g)" clip-path="url(#c)"/><text x="0" y="5" font-size="3">MM</text></svg>"##,
            );
            let at = |p: &Pixels, x: u32, y: u32| <[u8; 4]>::try_from(&p.bgra[((y * p.w + x) * 4) as usize..][..4]).unwrap();
            assert_eq!((p.w, p.h), (100, 50));
            // The colour it has itself stays, whatever it is used with.
            assert_eq!([(10, 10), (40, 10), (25, 10), (78, 20), (62, 20)].map(|(x, y)| at(&p, x, y)), [[0, 0, 255, 255], [0, 0, 255, 255], [255; 4], [0, 255, 0, 255], [255; 4]]);
            let black = |y: std::ops::Range<u32>| y.flat_map(|y| (0..60).map(move |x| (x, y))).filter(|(x, y)| at(&p, *x, *y)[2] < 99).count();
            assert!(black(28..50) > 100 && black(21..27) == 0);
            // A light one would not be seen on white.
            assert_eq!(at(&draw(r#"<svg viewBox="0 0 9 9"><rect width="5" height="5" fill="white"/></svg>"#), 90, 90), [0x20, 0x20, 0x20, 255]);
        })
        .join()
        .unwrap();
    }
    #[test]
    fn black_icons_turn_light_and_others_stay() {
        let icon = |v: &[[u8; 4]]| Pixels { w: v.len() as u32, h: 1, bgra: v.concat() };
        let (black, red, white, clear) = ([0, 0, 0, 255], [0, 0, 255, 255], [255; 4], [0; 4]);
        let lit = for_dark(&icon(&[black, black, black, red, clear, clear, [0, 0, 0, 100], [20, 20, 20, 255]])).unwrap();
        assert_eq!(lit.bgra.as_chunks::<4>().0, [white, white, white, red, clear, clear, [100; 4], [235, 235, 235, 255]]);
        assert!(for_dark(&icon(&[black, black, white])).is_none(), "a white drawing on black");
        assert!(for_dark(&icon(&[red, [255, 120, 0, 255], black])).is_none());
        assert!(for_dark(&icon(&[black, black, black, red])).is_none(), "a coloured drawing on a black tile");
        assert!(for_dark(&icon(&[clear, clear])).is_none() && for_dark(&icon(&[])).is_none());
    }
    #[test]
    fn white_icons_turn_dark_and_others_stay() {
        let icon = |v: &[[u8; 4]]| Pixels { w: v.len() as u32, h: 1, bgra: v.concat() };
        let (black, red, white, clear) = ([0, 0, 0, 255], [0, 0, 255, 255], [255; 4], [0; 4]);
        let dim = for_light(&icon(&[white, white, white, red, clear, clear, [100; 4], [235, 235, 235, 255]])).unwrap();
        assert_eq!(dim.bgra.as_chunks::<4>().0, [black, black, black, red, clear, clear, [0, 0, 0, 100], [20, 20, 20, 255]]);
        assert!(for_light(&icon(&[white, white, black])).is_none(), "a black drawing on white");
        assert!(for_light(&icon(&[red, [255, 120, 0, 255], white])).is_none());
        assert!(for_light(&icon(&[white, white, white, red])).is_none(), "a coloured drawing on a white tile");
        assert!(for_light(&icon(&[clear, clear])).is_none() && for_light(&icon(&[])).is_none());
        // A filled white rounded-square tile with a coloured centre stays untouched.
        let mut tile = Pixels { w: 16, h: 16, bgra: vec![0; 16 * 16 * 4] };
        for y in 1..15 {
            for x in 1..15 {
                let c = if (6..10).contains(&x) && (6..10).contains(&y) { [244, 133, 66, 255] } else { [250, 250, 250, 255] };
                tile.bgra[(y * 16 + x) * 4..][..4].copy_from_slice(&c);
            }
        }
        assert!(for_light(&tile).is_none(), "a white app tile with a coloured logo");
    }
    #[test]
    fn blur_keeps_brightness() {
        let mut p = Pixels { w: 40, h: 20, bgra: vec![100; 40 * 20 * 4] };
        p.blur(6);
        assert!(p.bgra.iter().all(|v| *v == 100));
        assert_eq!(p.shrink(4, 4).bgra, vec![100; 64]);
    }
}
