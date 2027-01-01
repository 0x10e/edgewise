//! Reads files for the preview, away from the window, and only as much of them as it shows.
use crate::model::Model;
use crate::sizes::{decimal, short, size};
use smooth_core::papers::{self, Block, Deck, Table, Zip};
use smooth_platform::image::{self, Pixels};
use smooth_platform::util;
use std::fs::File;
use std::io::Read;
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::time::Duration;
use windows::core::*;
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Graphics::Imaging::BitmapEncoder;
use windows::Media::Core::MediaSource;
use windows::Storage::StorageFile;
use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream, InputStreamOptions};
use windows::Win32::Foundation::{PROPERTYKEY, SIZE};
use windows::Win32::Globalization::{MultiByteToWideChar, CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
use windows::Win32::Graphics::Gdi::DeleteObject;
use windows::Win32::Storage::EnhancedStorage::*;
use windows::Win32::Storage::FileSystem::{GetFileAttributesW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, INVALID_FILE_ATTRIBUTES};
use windows::Win32::System::Com::CLSIDFromString;
use windows::Win32::UI::Shell::PropertiesSystem::{PSFormatForDisplayAlloc, PDFF_DEFAULT};
use windows::Win32::UI::Shell::*;

/// What a file turned out to be.
pub enum Got {
    /// With how long each stays, if there are several, and how large it really is.
    Picture(Vec<(Pixels, u32)>, (u32, u32)),
    /// With its picture, its name, and who made it.
    Film(MediaSource, Option<Pixels>, Vec<String>),
    /// The sizes of the pages of a PDF.
    Pages(Vec<(f32, f32)>),
    Deck(Deck),
    Paper(Vec<Block>),
    Table(Table),
    Solid(Box<Model>),
    Text(String),
    List(Vec<(String, String)>),
    /// The program that shows it, if it may.
    Shown(GUID),
    Card(Option<Pixels>, Vec<String>),
    /// A page or a picture that was asked for by this name.
    Part(String, Option<Pixels>),
}
pub enum Want {
    Page(String, u32, u32),
    Part(String),
    Sheet(usize),
}

const PICTURES: &str = " jpg jpeg jpe jfif png bmp dib gif tif tiff ico cur webp heic heif avif jxl jxr wdp dds cr2 cr3 nef arw dng orf rw2 raf ";
const FILMS: &str = " mp4 m4v mov mkv webm avi wmv mpg mpeg m2ts mts 3gp 3g2 ogv ";
const SOUNDS: &str = " mp3 m4a aac wav flac ogg oga opus wma aif aiff ac3 amr ";
/// What these keep a picture of themselves as.
const COVERS: [&str; 4] = ["Thumbnails/thumbnail.png", "preview.jpg", "QuickLook/Thumbnail.jpg", "docProps/thumbnail.jpeg"];

pub fn ending(path: &str) -> String {
    let name = path.rsplit(['\\', '/']).next().unwrap_or("");
    name.rsplit_once('.').map_or(String::new(), |e| e.1.to_lowercase())
}
fn among(all: &str, e: &str) -> bool {
    !e.is_empty() && all.contains(&format!(" {e} "))
}
pub fn sound(path: &str) -> bool {
    among(SOUNDS, &ending(path))
}

/// Read it and say what it is. Then answer what the window wants of it, until nobody asks any more.
pub fn read(path: &str, max: u32, say: &dyn Fn(Got), wants: &Receiver<Want>) {
    let about = unsafe { GetFileAttributesW(&HSTRING::from(path)) };
    let folder = about != INVALID_FILE_ATTRIBUTES && about & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
    // One that is only in the cloud would be fetched by this.
    let here = about != INVALID_FILE_ATTRIBUTES && !folder && about & FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0 == 0;
    if here && known(path, max, say, wants).is_some() {
        return;
    }
    card(path, folder, say, wants);
}

fn known(path: &str, max: u32, say: &dyn Fn(Got), wants: &Receiver<Want>) -> Option<()> {
    let e = ending(path);
    if among(PICTURES, &e) {
        let all = if e == "gif" { image::frames(path, 96 << 20).ok() } else { None };
        let all = all.or_else(|| Some(vec![(image::load(path, max).ok().or_else(|| thumbnail(path, max as i32, true))?, 0)]))?;
        let (p, real) = (&all[0].0, image::size(path).unwrap_or_default());
        // On its side if the camera was.
        let real = if (p.w > p.h) == (real.0 > real.1) { real } else { (real.1, real.0) };
        let real = if real.0 > p.w { real } else { (p.w, p.h) };
        say(Got::Picture(all, real));
        return Some(());
    }
    if among(FILMS, &e) || among(SOUNDS, &e) || e == "ts" && stream(path) {
        let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path)).and_then(|f| f.join()).ok()?;
        let (cover, names) = if among(SOUNDS, &e) { (thumbnail(path, 600, true), song(path)) } else { (None, vec![]) };
        say(Got::Film(MediaSource::CreateFromStorageFile(&file).ok()?, cover, names));
        return Some(());
    }
    if matches!(e.as_str(), "svg" | "svgz") {
        // One that cannot be drawn is text like any other.
        let d = File::open(path).ok().and_then(|f| bytes(f, 32 << 20)).and_then(|b| smooth_core::svg::read(&b));
        // Small ones are made large, as there is nothing in them that could get worse.
        let side = |s: (f32, f32)| if s.0.max(s.1) > 512.0 { 2048 } else { 1024 };
        if let Some((d, p)) = d.and_then(|d| image::drawn(&d, side(d.size).min(max)).inspect_err(|e| eprintln!("cannot draw a picture: {e}")).ok().map(|p| (d, p))) {
            say(Got::Picture(vec![(p, 0)], (d.size.0.round() as u32, d.size.1.round() as u32)));
            return Some(());
        }
    }
    if among(smooth_core::solid::ENDINGS, &e) {
        // What cannot be read may still have something that shows it, or a small picture.
        if let Some(m) = Model::load(path, &e) {
            say(Got::Solid(Box::new(m)));
            return Some(());
        }
    }
    match e.as_str() {
        "pdf" | "ai" => return pdf(path, say, wants),
        "pptx" | "pptm" | "ppsx" | "ppsm" | "potx" | "docx" | "docm" | "dotx" | "xlsx" | "xlsm" | "xltx" => {
            let mut z = Zip::open(File::open(path).ok()?)?;
            say(match &e[..1] {
                "p" => Got::Deck(papers::deck(&mut z, mark())?),
                "d" => Got::Paper(papers::document(&mut z, mark())?),
                _ => Got::Table(papers::sheet(&mut z, 0, mark())?),
            });
            while let Ok(w) = wants.recv() {
                match w {
                    Want::Part(name) => {
                        let p = z.read(&name).and_then(|b| image::decode(&b, 2048).ok());
                        say(Got::Part(name, p));
                    }
                    Want::Sheet(n) => say(Got::Table(papers::sheet(&mut z, n, mark()).unwrap_or_default())),
                    Want::Page(..) => {}
                }
            }
            return Some(());
        }
        "odt" | "odp" | "ods" | "key" | "pages" | "numbers" => {
            let mut z = Zip::open(File::open(path).ok()?)?;
            let p = COVERS.iter().find_map(|c| image::decode(&z.read(c)?, max).ok())?;
            let size = (p.w, p.h);
            say(Got::Picture(vec![(p, 0)], size));
            return Some(());
        }
        "zip" | "jar" | "apk" | "nupkg" | "vsix" | "cbz" | "epub" => {
            let z = Zip::open(File::open(path).ok()?)?;
            let d = decimal();
            say(Got::List(z.all.iter().filter(|e| !e.name.ends_with('/')).take(5000).map(|e| (e.name.clone(), short(e.size, &d))).collect()));
            return Some(());
        }
        _ => {}
    }
    // What has a look of its own although it is made of letters.
    let dressed = matches!(e.as_str(), "rtf" | "html" | "htm" | "mht" | "mhtml" | "xhtml");
    let shown = || handler(&e).filter(|_| !foreign(path)).map(Got::Shown);
    if std::fs::metadata(path).ok()?.len() == 0 {
        return None;
    }
    let got = if dressed { shown().or_else(|| text(path).map(Got::Text)) } else { text(path).map(Got::Text).or_else(shown) }?;
    say(got);
    Some(())
}
fn mark() -> char {
    decimal().chars().next().unwrap_or('.')
}
/// Films have this ending too, and then every packet of 188 bytes begins the same way.
fn stream(path: &str) -> bool {
    let mut b = [0; 189];
    File::open(path).is_ok_and(|mut f| f.read_exact(&mut b).is_ok()) && b[0] == 0x47 && b[188] == 0x47
}

fn pdf(path: &str, say: &dyn Fn(Got), wants: &Receiver<Want>) -> Option<()> {
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path)).and_then(|f| f.join()).ok()?;
    let d = PdfDocument::LoadFromFileAsync(&file).and_then(|d| d.join()).ok()?;
    // Asking a thousand pages for their size takes a while, and the first ones are what is seen.
    let n = d.PageCount().ok()?.min(2000);
    let size = |i| d.GetPage(i).and_then(|p| p.Size()).map(|s| (s.Width.max(1.0), s.Height.max(1.0)));
    let first = size(0).ok()?;
    say(Got::Pages((0..n).map(|i| if i < 200 { size(i).unwrap_or(first) } else { first }).collect()));
    let mut todo = vec![];
    loop {
        // What was wanted last is what is looked at now.
        match if todo.is_empty() { wants.recv().map_err(|_| TryRecvError::Disconnected) } else { wants.try_recv() } {
            Ok(w) => {
                todo.push(w);
                continue;
            }
            Err(TryRecvError::Disconnected) => return Some(()),
            Err(TryRecvError::Empty) => {}
        }
        if let Some(Want::Page(name, page, width)) = todo.pop() {
            say(Got::Part(name, render(&d, page, width).ok()));
        }
    }
}
fn render(d: &PdfDocument, page: u32, width: u32) -> Result<Pixels> {
    let (o, s) = (PdfPageRenderOptions::new()?, InMemoryRandomAccessStream::new()?);
    o.SetDestinationWidth(width)?;
    // Without the work of packing it.
    o.SetBitmapEncoderId(BitmapEncoder::BmpEncoderId()?)?;
    o.SetIsIgnoringHighContrast(true)?;
    d.GetPage(page)?.RenderWithOptionsToStreamAsync(&s, &o)?.join()?;
    let n = s.Size()? as u32;
    let r = DataReader::CreateDataReader(&s.GetInputStreamAt(0)?)?;
    r.SetInputStreamOptions(InputStreamOptions::None)?;
    r.LoadAsync(n)?.join()?;
    let mut b = vec![0; n as usize];
    r.ReadBytes(&mut b)?;
    image::decode(&b, 0)
}

/// All of a file, if it is not too much.
fn bytes(f: File, most: u64) -> Option<Vec<u8>> {
    let mut b = vec![];
    (f.take(most + 1).read_to_end(&mut b).ok()? as u64 <= most).then_some(b)
}
/// The beginning of a file that is text.
fn text(path: &str) -> Option<String> {
    let mut b = vec![];
    File::open(path).ok()?.take(1 << 20).read_to_end(&mut b).ok()?;
    letters(&b).filter(|s| !s.trim().is_empty()).map(|s| s.replace('\r', "").replace('\t', "    "))
}
/// What a file says, for looking for words in it.
pub fn said(path: &str) -> Option<String> {
    if among(" docx docm dotx xlsx xlsm pptx pptm odt ods odp ", &ending(path)) {
        return Some(papers::said(&mut Zip::open(File::open(path).ok()?)?));
    }
    let (mut b, mut f) = (vec![], File::open(path).ok()?);
    (&mut f).take(8192).read_to_end(&mut b).ok()?;
    letters(&b)?;
    f.take(16 << 20).read_to_end(&mut b).ok()?;
    letters(&b)
}
fn letters(b: &[u8]) -> Option<String> {
    let wide = |b: &[u8], f: fn([u8; 2]) -> u16| String::from_utf16_lossy(&b.as_chunks::<2>().0.iter().map(|c| f(*c)).collect::<Vec<_>>());
    match b {
        [0xff, 0xfe, rest @ ..] => return Some(wide(rest, u16::from_le_bytes)),
        [0xfe, 0xff, rest @ ..] => return Some(wide(rest, u16::from_be_bytes)),
        _ => {}
    }
    let b = b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(b);
    // No text has these, and nearly everything else has them soon.
    if b.iter().take(8192).any(|c| *c < 9 || (14..27).contains(c)) {
        return None;
    }
    match std::str::from_utf8(b) {
        Ok(s) => Some(s.into()),
        // Cut in the middle of a letter.
        Err(e) if e.error_len().is_none() => Some(String::from_utf8_lossy(&b[..e.valid_up_to()]).into()),
        Err(_) => unsafe {
            let mut w = vec![0u16; b.len()];
            let n = MultiByteToWideChar(CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, Some(&mut w));
            Some(String::from_utf16_lossy(&w[..n as usize]))
        },
    }
}

/// What another program has registered for showing such files.
fn handler(ending: &str) -> Option<GUID> {
    unsafe {
        let (mut b, mut n) = ([0u16; 64], 64);
        let id = w!("{8895b1c6-b41f-4c1c-a562-0d564250836f}");
        AssocQueryStringW(ASSOCF_NOTRUNCATE, ASSOCSTR_SHELLEXTENSION, &HSTRING::from(format!(".{ending}")), id, Some(PWSTR(b.as_mut_ptr())), &mut n).ok().ok()?;
        CLSIDFromString(PCWSTR(b.as_ptr())).ok()
    }
}
/// It came from the internet, as Windows notes down beside the file. Those are not handed to other programs unasked: a page
/// can make them call somewhere.
fn foreign(path: &str) -> bool {
    std::fs::read_to_string(format!("{path}:Zone.Identifier")).is_ok_and(|s| s.lines().any(|l| matches!(l.trim(), "ZoneId=3" | "ZoneId=4")))
}

fn item(path: &str) -> Option<IShellItem2> {
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None).ok() }
}
fn thumbnail(path: &str, size: i32, only: bool) -> Option<Pixels> {
    unsafe {
        let how = if only { SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK } else { SIIGBF_BIGGERSIZEOK };
        let b = item(path)?.cast::<IShellItemImageFactory>().ok()?.GetImage(SIZE { cx: size, cy: size }, how).ok()?;
        let p = image::from_hbitmap(b);
        let _ = DeleteObject(b.into());
        p
    }
}
fn property(i: &IShellItem2, key: &PROPERTYKEY) -> Option<String> {
    unsafe {
        let v = i.GetProperty(key).ok()?;
        let s = util::take(PSFormatForDisplayAlloc(key, &v, PDFF_DEFAULT).ok()?);
        // Windows puts marks for the direction of writing around dates.
        let s = s.replace(['\u{200e}', '\u{200f}', '\u{202a}', '\u{202c}'], "");
        (!s.is_empty()).then_some(s)
    }
}
/// Who made a piece of music, and what it is called.
fn song(path: &str) -> Vec<String> {
    let Some(i) = item(path) else { return vec![] };
    [PKEY_Title, PKEY_Music_Artist, PKEY_Music_AlbumTitle].iter().filter_map(|k| property(&i, k)).collect()
}
/// What there is to say about something that cannot be looked into.
fn card(path: &str, folder: bool, say: &dyn Fn(Got), wants: &Receiver<Want>) {
    let picture = thumbnail(path, 256, false);
    let i = item(path);
    let of = |k: &PROPERTYKEY| i.as_ref().and_then(|i| property(i, k));
    let (kind, date) = (of(&PKEY_ItemTypeText), of(&PKEY_DateModified));
    let tell = |bytes: Option<u64>| {
        let size = bytes.map(|n| short(n, &decimal()));
        say(Got::Card(picture.clone(), kind.iter().chain(&size).chain(&date).cloned().collect()));
    };
    if !folder {
        return tell(std::fs::metadata(path).ok().map(|m| m.len()));
    }
    let mut known = size(path);
    tell(known);
    // Somebody is counting; look in on them now and then while the folder is looked at.
    while known.is_none() && matches!(wants.recv_timeout(Duration::from_millis(400)), Err(RecvTimeoutError::Timeout)) {
        known = size(path);
        if known.is_some() {
            tell(known);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_told_from_everything_else() {
        assert_eq!(letters(b"plain").as_deref(), Some("plain"));
        assert_eq!(letters(b"\xef\xbb\xbfmark").as_deref(), Some("mark"));
        assert_eq!(letters(b"\xff\xfeh\0i\0").as_deref(), Some("hi"));
        assert_eq!(letters(b"\xfe\xff\0h\0i").as_deref(), Some("hi"));
        assert_eq!(letters(b"cut \xc4").as_deref(), Some("cut "));
        assert_eq!(letters("çğı".as_bytes()).as_deref(), Some("çğı"));
        assert!(letters(b"\x89PNG\r\n\x1a\n\0\0").is_none() && letters(b"MZ\x90\0\x03").is_none());
        assert_eq!(letters(b"").as_deref(), Some(""));
    }
    #[test]
    fn endings() {
        assert_eq!(["C:\\a.b\\c", "C:\\x.TAR.Gz", "x.", ""].map(ending), ["", "gz", "", ""]);
        assert!(among(PICTURES, "jpg") && !among(PICTURES, ""));
        assert!(sound("a.MP3") && !sound("a.mp4"));
    }
}
