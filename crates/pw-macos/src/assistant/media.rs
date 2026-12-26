//! What the assistant can see and read beyond a page: an image made ready for the model (decoded by ImageIO, its
//! longest side capped, encoded again as PNG or JPEG), and a file read as text (a PDF by PDFKit, a scanned one as
//! images of its pages; Word, RTF and OpenDocument text by the text system; text of any kind as it is). Pure work
//! on bytes, safe off the main thread: fetching is the caller's.

use std::ffi::c_void;

use objc2::msg_send;
use objc2::rc::{Allocated, Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_foundation::{NSData, NSDictionary, NSNumber, NSString};

/// The longest side of an image the model is given, in pixels: what models take in without scaling it down again.
const IMAGE_SIDE: i32 = 1600;
/// An encoded image over this is made again smaller.
const IMAGE_BYTES: usize = 1_500_000;
/// The longest side of a scanned PDF page's image.
const PAGE_SIDE: f64 = 1400.0;
/// Pages of a scanned PDF given as images in one read.
const PAGE_IMAGES: usize = 4;
/// Text given in one read, in characters; the rest is read with `from`.
pub const TEXT_CHARS: usize = 20_000;

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageSourceCreateWithData(data: *const c_void, options: *const c_void) -> *mut c_void;
    fn CGImageSourceCreateThumbnailAtIndex(
        source: *mut c_void,
        index: usize,
        options: *const c_void,
    ) -> *mut c_void;
    fn CGImageDestinationCreateWithData(
        data: *mut c_void,
        kind: *const c_void,
        count: usize,
        options: *const c_void,
    ) -> *mut c_void;
    fn CGImageDestinationAddImage(dest: *mut c_void, image: *const c_void, props: *const c_void);
    fn CGImageDestinationFinalize(dest: *mut c_void) -> bool;
    static kCGImageSourceCreateThumbnailFromImageAlways: *const c_void;
    static kCGImageSourceThumbnailMaxPixelSize: *const c_void;
    static kCGImageSourceCreateThumbnailWithTransform: *const c_void;
    static kCGImageDestinationLossyCompressionQuality: *const c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: *const c_void);
    fn CFDataCreateMutable(alloc: *const c_void, capacity: isize) -> *mut c_void;
    fn CFDataGetLength(data: *const c_void) -> isize;
    fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGRect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGImageGetWidth(image: *const c_void) -> usize;
    fn CGImageGetHeight(image: *const c_void) -> usize;
    fn CGImageGetAlphaInfo(image: *const c_void) -> u32;
    fn CGColorSpaceCreateDeviceRGB() -> *mut c_void;
    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits: usize,
        row: usize,
        space: *const c_void,
        info: u32,
    ) -> *mut c_void;
    fn CGBitmapContextCreateImage(ctx: *mut c_void) -> *mut c_void;
    fn CGContextSetRGBFillColor(ctx: *mut c_void, r: f64, g: f64, b: f64, a: f64);
    fn CGContextFillRect(ctx: *mut c_void, rect: CGRect);
    fn CGContextScaleCTM(ctx: *mut c_void, sx: f64, sy: f64);
    fn CGContextTranslateCTM(ctx: *mut c_void, tx: f64, ty: f64);
    fn CGContextDrawPDFPage(ctx: *mut c_void, page: *const c_void);
    fn CGPDFPageGetBoxRect(page: *const c_void, kind: i32) -> CGRect;
}

// PDFKit: its classes are looked up by name, so the framework must be linked.
#[link(name = "PDFKit", kind = "framework")]
unsafe extern "C" {}

/// An image ready for the model: its bytes and type.
#[derive(Debug)]
pub struct Image {
    pub bytes: Vec<u8>,
    pub mime: &'static str,
    pub width: usize,
    pub height: usize,
}

/// A CoreFoundation object this code owns.
struct Owned(*mut c_void);

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) };
        }
    }
}

/// `bytes` as an image the model can take: decoded at its small size (its orientation applied), its longest side at
/// most 1600 pixels, PNG when it has transparency, else JPEG. `None` when it isn't an image ImageIO reads (an SVG
/// among them).
pub fn image_for_model(bytes: &[u8]) -> Option<Image> {
    for side in [IMAGE_SIDE, 1024, 640] {
        let image = thumbnail(bytes, side)?;
        let encoded = encode(image.0)?;
        if encoded.bytes.len() <= IMAGE_BYTES || side == 640 {
            return Some(encoded);
        }
    }
    None
}

fn thumbnail(bytes: &[u8], side: i32) -> Option<Owned> {
    let data = NSData::with_bytes(bytes);
    unsafe {
        let key = |k: *const c_void| &*(k as *const NSString);
        let yes = NSNumber::new_bool(true);
        let size = NSNumber::new_i32(side);
        let options = NSDictionary::from_slices(
            &[
                key(kCGImageSourceCreateThumbnailFromImageAlways),
                key(kCGImageSourceThumbnailMaxPixelSize),
                key(kCGImageSourceCreateThumbnailWithTransform),
            ],
            &[&*yes, &*size, &*yes],
        );
        let source = Owned(CGImageSourceCreateWithData(
            Retained::as_ptr(&data).cast(),
            std::ptr::null(),
        ));
        if source.0.is_null() {
            return None;
        }
        let image = Owned(CGImageSourceCreateThumbnailAtIndex(
            source.0,
            0,
            Retained::as_ptr(&options).cast(),
        ));
        (!image.0.is_null()).then_some(image)
    }
}

/// A `CGImage` encoded: PNG when it has transparency (a JPEG would turn it black), else JPEG.
fn encode(image: *const c_void) -> Option<Image> {
    unsafe {
        let (width, height) = (CGImageGetWidth(image), CGImageGetHeight(image));
        if width == 0 || height == 0 {
            return None;
        }
        // kCGImageAlpha: Premultiplied/straight Last/First (1–4) and Only (7) carry transparency.
        let alpha = matches!(CGImageGetAlphaInfo(image), 1..=4 | 7);
        let (kind, mime) = if alpha {
            ("public.png", "image/png")
        } else {
            ("public.jpeg", "image/jpeg")
        };
        let out = Owned(CFDataCreateMutable(std::ptr::null(), 0));
        let kind = NSString::from_str(kind);
        let dest = Owned(CGImageDestinationCreateWithData(
            out.0,
            Retained::as_ptr(&kind).cast(),
            1,
            std::ptr::null(),
        ));
        if dest.0.is_null() {
            return None;
        }
        let quality = NSNumber::new_f64(0.8);
        let props = NSDictionary::from_slices(
            &[&*(kCGImageDestinationLossyCompressionQuality as *const NSString)],
            &[&*quality],
        );
        CGImageDestinationAddImage(dest.0, image, Retained::as_ptr(&props).cast());
        if !CGImageDestinationFinalize(dest.0) {
            return None;
        }
        let len = CFDataGetLength(out.0).max(0) as usize;
        let bytes = std::slice::from_raw_parts(CFDataGetBytePtr(out.0), len).to_vec();
        Some(Image {
            bytes,
            mime,
            width,
            height,
        })
    }
}

/// What reading a file gave.
#[derive(Default, Debug)]
pub struct Read {
    /// Its text, from `from` on, at most `TEXT_CHARS` characters.
    pub text: String,
    /// The whole text's length in characters, and where the next read would start (`None`: nothing after it).
    pub chars: usize,
    pub next: Option<usize>,
    /// What kind of file it was, in a word or two ("PDF, 12 pages").
    pub kind: String,
    /// Images of pages that have no text (a scanned PDF).
    pub images: Vec<Image>,
}

/// The kinds of file read.
#[derive(Debug, PartialEq, Eq)]
enum Kind {
    Pdf,
    Rtf,
    Word,
    OpenDocument,
    OldWord,
    Spreadsheet,
    Slides,
    Html,
    Image,
    Text,
}

/// What `bytes` are, by what they start with (and, for a text, by its type): the address's word isn't trusted.
fn kind_of(bytes: &[u8], mime: &str) -> Option<Kind> {
    let starts = |p: &[u8]| bytes.starts_with(p);
    let zip_has = |name: &[u8]| bytes.windows(name.len()).take(64 * 1024).any(|w| w == name);
    if starts(b"%PDF-") {
        return Some(Kind::Pdf);
    }
    if starts(b"{\\rtf") {
        return Some(Kind::Rtf);
    }
    if starts(b"PK\x03\x04") {
        return Some(if zip_has(b"word/") {
            Kind::Word
        } else if zip_has(b"xl/") {
            Kind::Spreadsheet
        } else if zip_has(b"ppt/") {
            Kind::Slides
        } else if zip_has(b"application/vnd.oasis.opendocument.text") {
            Kind::OpenDocument
        } else {
            return None;
        });
    }
    if starts(&[0xD0, 0xCF, 0x11, 0xE0]) {
        return Some(Kind::OldWord);
    }
    if thumbnail(bytes, 16).is_some() {
        return Some(Kind::Image);
    }
    let text = std::str::from_utf8(bytes)
        .ok()
        .filter(|t| !t.contains('\0'))?;
    let head = text.trim_start_matches('\u{feff}').trim_start();
    let lower: String = head
        .chars()
        .take(200)
        .collect::<String>()
        .to_ascii_lowercase();
    if mime.contains("html") || lower.starts_with("<!doctype html") || lower.starts_with("<html") {
        return Some(Kind::Html);
    }
    Some(Kind::Text)
}

/// Reads `bytes` (the type the server gave: `mime`) as text, from character `from` on. A scanned PDF's pages come as
/// images, from page `from + 1`. Err: why it can't be read, in words for the model.
pub fn read(bytes: &[u8], mime: &str, from: usize) -> Result<Read, String> {
    let kind = kind_of(bytes, mime).ok_or_else(|| {
        format!(
            "a file of a kind that isn't read ({}, {} bytes)",
            if mime.is_empty() {
                "unknown type"
            } else {
                mime
            },
            bytes.len()
        )
    })?;
    match kind {
        Kind::Pdf => read_pdf(bytes, from),
        Kind::Rtf | Kind::Word | Kind::OpenDocument | Kind::OldWord => {
            let (kind, word) = match kind {
                Kind::Rtf => ("NSRTF", "RTF document"),
                Kind::Word => ("NSOfficeOpenXML", "Word document"),
                Kind::OpenDocument => ("NSOpenDocument", "OpenDocument text"),
                _ => ("NSDocFormat", "Word 97 document"),
            };
            let text =
                rich_text(bytes, kind).ok_or_else(|| format!("a {word} that couldn't be read"))?;
            Ok(cut(text, from, word.to_string()))
        }
        Kind::Spreadsheet => Err("a spreadsheet: not read yet".into()),
        Kind::Slides => Err("a slide deck: not read yet".into()),
        Kind::Html => Err("a web page: open it with open_page and read it".into()),
        Kind::Image => Err("an image: look at it with view_image".into()),
        Kind::Text => {
            let text = String::from_utf8_lossy(bytes)
                .trim_start_matches('\u{feff}')
                .to_string();
            let word = if mime.is_empty() {
                "text".to_string()
            } else {
                mime.to_string()
            };
            Ok(cut(text, from, word))
        }
    }
}

/// `text` from character `from`, at most `TEXT_CHARS` of it.
fn cut(text: String, from: usize, kind: String) -> Read {
    let chars = text.chars().count();
    let shown: String = text.chars().skip(from).take(TEXT_CHARS).collect();
    let end = from + shown.chars().count();
    Read {
        text: shown,
        chars,
        next: (end < chars).then_some(end),
        kind,
        images: Vec::new(),
    }
}

/// A Word, RTF or OpenDocument file's text, by the text system (never as HTML, which would load through WebKit).
/// `kind`: the document type's value (`NSRTFTextDocumentType` is `NSRTF`).
fn rich_text(bytes: &[u8], kind: &str) -> Option<String> {
    let data = NSData::with_bytes(bytes);
    let key = NSString::from_str("DocumentType");
    let value = NSString::from_str(kind);
    let options = NSDictionary::from_slices(&[&*key], &[&*value]);
    unsafe {
        let alloc: Allocated<AnyObject> = msg_send![objc2::class!(NSAttributedString), alloc];
        let made: Option<Retained<AnyObject>> = msg_send![
            alloc,
            initWithData: &*data,
            options: &*options,
            documentAttributes: std::ptr::null_mut::<*mut AnyObject>(),
            error: std::ptr::null_mut::<*mut AnyObject>()
        ];
        let made = made?;
        let text: Retained<NSString> = msg_send![&*made, string];
        Some(text.to_string())
    }
}

/// A PDF, opened. Err: why not, in words for the model.
fn open_pdf(bytes: &[u8]) -> Result<Retained<AnyObject>, String> {
    let data = NSData::with_bytes(bytes);
    let doc: Option<Retained<AnyObject>> = unsafe {
        let alloc: Allocated<AnyObject> = msg_send![objc2::class!(PDFDocument), alloc];
        msg_send![alloc, initWithData: &*data]
    };
    let doc = doc.ok_or("a PDF that couldn't be opened")?;
    let locked: bool = unsafe { msg_send![&*doc, isLocked] };
    if locked {
        return Err("a PDF locked with a password".into());
    }
    Ok(doc)
}

fn pdf_page(doc: &AnyObject, i: usize) -> Option<Retained<AnyObject>> {
    unsafe { msg_send![doc, pageAtIndex: i] }
}

/// What each page of a PDF says (nothing of one that is a picture). Err: why it can't be read, in words for the model.
pub fn pdf_texts(bytes: &[u8]) -> Result<Vec<String>, String> {
    Ok(texts_of(&*open_pdf(bytes)?))
}

fn texts_of(doc: &AnyObject) -> Vec<String> {
    let pages: usize = unsafe { msg_send![doc, pageCount] };
    // A page at a time: what reading one leaves behind is let go before the next.
    (0..pages)
        .map(|i| {
            autoreleasepool(|_| {
                pdf_page(doc, i)
                    .and_then(|p| unsafe { msg_send![&*p, string] })
                    .map(|s: Retained<NSString>| s.to_string())
                    .unwrap_or_default()
            })
        })
        .collect()
}

fn read_pdf(bytes: &[u8], from: usize) -> Result<Read, String> {
    let doc = open_pdf(bytes)?;
    let texts = texts_of(&doc);
    let pages = texts.len();
    let page = |i: usize| pdf_page(&doc, i);
    let kind = format!("PDF, {pages} page{}", if pages == 1 { "" } else { "s" });
    let words: usize = texts.iter().map(|t| t.split_whitespace().count()).sum();
    // Text on its pages: read as text, page by page.
    if words >= pages.max(1) * 3 {
        let text = texts
            .iter()
            .enumerate()
            .map(|(i, t)| format!("--- page {} ---\n{}", i + 1, t.trim()))
            .collect::<Vec<_>>()
            .join("\n\n");
        return Ok(cut(text, from, kind));
    }
    // A scanned PDF: images of its pages, a few at a time, from page `from + 1`.
    let mut images = Vec::new();
    for i in from..pages.min(from + PAGE_IMAGES) {
        let Some(p) = page(i) else { continue };
        let page_ref: *const c_void = unsafe {
            let get: unsafe extern "C" fn(*const AnyObject, objc2::runtime::Sel) -> *const c_void =
                std::mem::transmute(objc2::ffi::objc_msgSend as *const ());
            get(&*p, objc2::sel!(pageRef))
        };
        if let Some(image) = render_page(page_ref) {
            images.push(image);
        }
    }
    let end = from + images.len();
    Ok(Read {
        text: String::new(),
        chars: 0,
        next: (end < pages).then_some(end),
        kind: format!(
            "{kind}, scanned (no text): pages {}–{end} as images",
            from + 1
        ),
        images,
    })
}

/// A PDF page drawn on white, its longest side `PAGE_SIDE`.
fn render_page(page: *const c_void) -> Option<Image> {
    if page.is_null() {
        return None;
    }
    unsafe {
        let box_ = CGPDFPageGetBoxRect(page, 1); // the crop box: what a viewer shows
        if box_.w <= 0.0 || box_.h <= 0.0 {
            return None;
        }
        let scale = PAGE_SIDE / box_.w.max(box_.h);
        let (w, h) = ((box_.w * scale) as usize, (box_.h * scale) as usize);
        let space = Owned(CGColorSpaceCreateDeviceRGB());
        // 8 bits a component, no alpha (kCGImageAlphaNoneSkipLast).
        let ctx = Owned(CGBitmapContextCreate(
            std::ptr::null_mut(),
            w,
            h,
            8,
            0,
            space.0,
            5,
        ));
        if ctx.0.is_null() {
            return None;
        }
        CGContextSetRGBFillColor(ctx.0, 1.0, 1.0, 1.0, 1.0);
        CGContextFillRect(
            ctx.0,
            CGRect {
                x: 0.0,
                y: 0.0,
                w: w as f64,
                h: h as f64,
            },
        );
        CGContextScaleCTM(ctx.0, scale, scale);
        CGContextTranslateCTM(ctx.0, -box_.x, -box_.y);
        CGContextDrawPDFPage(ctx.0, page);
        let image = Owned(CGBitmapContextCreateImage(ctx.0));
        if image.0.is_null() {
            return None;
        }
        encode(image.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-page PDF with `lines` of text, laid out by hand (offsets counted for the cross-reference table).
    pub fn tiny_pdf(lines: &[&str]) -> Vec<u8> {
        let text: String = lines
            .iter()
            .enumerate()
            .map(|(i, l)| format!("BT /F1 14 Tf 72 {} Td ({l}) Tj ET\n", 720 - 20 * i))
            .collect();
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>"
                .to_string(),
            format!("<< /Length {} >>\nstream\n{text}endstream", text.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
        for o in offsets {
            out.extend(format!("{o:010} 00000 n \n").bytes());
        }
        out.extend(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .bytes(),
        );
        out
    }

    #[test]
    fn a_pdf_is_read_as_text_page_by_page() {
        let r = read(
            &tiny_pdf(&["Invoice 4417", "Total 88 EUR"]),
            "application/pdf",
            0,
        )
        .unwrap();
        assert!(
            r.text.contains("Invoice 4417") && r.text.contains("Total 88 EUR"),
            "{}",
            r.text
        );
        assert!(r.text.starts_with("--- page 1 ---"), "{}", r.text);
        assert_eq!(r.kind, "PDF, 1 page");
        assert!(r.next.is_none() && r.images.is_empty());
    }

    #[test]
    fn a_pdf_without_text_comes_as_an_image_of_its_page() {
        let r = read(&tiny_pdf(&[]), "application/pdf", 0).unwrap();
        assert_eq!(r.images.len(), 1, "{}", r.kind);
        let page = &r.images[0];
        assert_eq!(page.mime, "image/jpeg");
        assert!(page.bytes.starts_with(&[0xFF, 0xD8]), "a JPEG");
        assert_eq!(page.height, 1400);
    }

    #[test]
    fn text_is_read_and_cut_with_a_way_on() {
        let long = "a".repeat(TEXT_CHARS + 10);
        let r = read(long.as_bytes(), "text/plain", 0).unwrap();
        assert_eq!(r.text.chars().count(), TEXT_CHARS);
        assert_eq!((r.chars, r.next), (TEXT_CHARS + 10, Some(TEXT_CHARS)));
        let rest = read(long.as_bytes(), "text/plain", TEXT_CHARS).unwrap();
        assert_eq!((rest.text.len(), rest.next), (10, None));
        assert_eq!(
            read("\u{feff}name,total\nA,1\n".as_bytes(), "text/csv", 0)
                .unwrap()
                .text,
            "name,total\nA,1\n"
        );
    }

    #[test]
    fn rtf_is_read_by_the_text_system() {
        let r = read(br"{\rtf1\ansi Order {\b 5521} ships Monday.}", "", 0).unwrap();
        assert_eq!(r.text.trim(), "Order 5521 ships Monday.");
        assert_eq!(r.kind, "RTF document");
    }

    #[test]
    fn what_isnt_read_says_why() {
        assert!(
            read(b"<!doctype html><title>x</title>", "text/html", 0)
                .unwrap_err()
                .contains("open_page")
        );
        assert!(
            read(b"\0\x01\x02binary", "application/octet-stream", 0)
                .unwrap_err()
                .contains("isn't read")
        );
        assert!(
            read(b"PK\x03\x04....xl/workbook.xml", "", 0)
                .unwrap_err()
                .contains("spreadsheet")
        );
    }

    #[test]
    fn an_image_is_made_ready_for_the_model() {
        use base64::Engine as _;
        // A 1×1 PNG, opaque: given as a JPEG.
        let png = base64::engine::general_purpose::STANDARD
            .decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg==")
            .unwrap();
        let image = image_for_model(&png).expect("an image");
        assert_eq!((image.width, image.height), (1, 1));
        assert!(image.bytes.starts_with(&[0xFF, 0xD8]) || image.bytes.starts_with(b"\x89PNG"));
        assert!(image_for_model(b"<svg xmlns='http://www.w3.org/2000/svg'/>").is_none());
        assert!(image_for_model(b"not an image").is_none());
    }
}
