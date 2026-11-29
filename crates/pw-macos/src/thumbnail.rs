//! Small images of image files, decoded at their small size by ImageIO (`CGImageSourceCreateThumbnailAtIndex`): a
//! 12-megapixel photo is never decoded whole. For the downloads panel; made on a background thread.

use std::ffi::c_void;
use std::path::Path;

use objc2::rc::Retained;
use objc2_app_kit::NSImage;
use objc2_foundation::{NSDictionary, NSNumber, NSSize, NSString, NSURL};

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageSourceCreateWithURL(url: *const c_void, options: *const c_void) -> *mut c_void;
    fn CGImageSourceCreateThumbnailAtIndex(
        source: *mut c_void,
        index: usize,
        options: *const c_void,
    ) -> *mut c_void;
    static kCGImageSourceCreateThumbnailFromImageAlways: *const c_void;
    static kCGImageSourceThumbnailMaxPixelSize: *const c_void;
    static kCGImageSourceCreateThumbnailWithTransform: *const c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: *const c_void);
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGImageGetWidth(image: *const c_void) -> usize;
    fn CGImageGetHeight(image: *const c_void) -> usize;
}

/// A thumbnail made off the main thread (a `CGImage`: immutable, safe to hand to the main thread).
pub struct Thumbnail(*mut c_void);

// SAFETY: a CGImage is immutable and thread-safe; this one is owned (released on drop).
unsafe impl Send for Thumbnail {}

impl Drop for Thumbnail {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) };
    }
}

impl Thumbnail {
    /// An image of it at its pixel size, for a view (on the main thread).
    pub fn into_image(self) -> Option<Retained<NSImage>> {
        let (w, h) = unsafe { (CGImageGetWidth(self.0), CGImageGetHeight(self.0)) };
        if w == 0 || h == 0 {
            return None;
        }
        let size = NSSize::new(w as f64 / 2.0, h as f64 / 2.0);
        unsafe {
            // Untyped send: a `CGImageRef` isn't an Objective-C object, and typed sends check the encoding.
            let init: unsafe extern "C" fn(
                *mut NSImage,
                objc2::runtime::Sel,
                *const c_void,
                NSSize,
            ) -> *mut NSImage = std::mem::transmute(objc2::ffi::objc_msgSend as *const ());
            let alloc: *mut NSImage = objc2::msg_send![objc2::class!(NSImage), alloc];
            Retained::from_raw(init(
                alloc,
                objc2::sel!(initWithCGImage:size:),
                self.0,
                size,
            ))
        }
    }
}

/// The image file at `path` with its longest side at most `max_pixels`, its orientation applied; `None` when it can't
/// be read as an image.
pub fn make(path: &Path, max_pixels: i32) -> Option<Thumbnail> {
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    unsafe {
        let key = |k: *const c_void| &*(k as *const NSString);
        let yes = NSNumber::new_bool(true);
        let size = NSNumber::new_i32(max_pixels);
        let options = NSDictionary::from_slices(
            &[
                key(kCGImageSourceCreateThumbnailFromImageAlways),
                key(kCGImageSourceThumbnailMaxPixelSize),
                key(kCGImageSourceCreateThumbnailWithTransform),
            ],
            &[&*yes, &*size, &*yes],
        );
        let source = CGImageSourceCreateWithURL(Retained::as_ptr(&url).cast(), std::ptr::null());
        if source.is_null() {
            return None;
        }
        let image =
            CGImageSourceCreateThumbnailAtIndex(source, 0, Retained::as_ptr(&options).cast());
        CFRelease(source);
        (!image.is_null()).then_some(Thumbnail(image))
    }
}
