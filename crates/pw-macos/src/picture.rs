//! Pictures of pages that the browser keeps for itself (`control::steps`): WebKit paints one, and it is made into JPEG
//! off the main thread. (`Page::snapshot` encodes where WebKit answers, on the main thread: fine for the few pictures an
//! agent asks for, not for one after each of its steps.)

use std::ffi::c_void;

use objc2::rc::Retained;
use objc2_app_kit::NSImage;
use objc2_core_graphics::CGImage;
use objc2_foundation::{NSDictionary, NSMutableData, NSNumber, NSString};

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageDestinationCreateWithData(
        data: *mut c_void,
        kind: *const c_void,
        count: usize,
        options: *const c_void,
    ) -> *mut c_void;
    fn CGImageDestinationAddImage(to: *mut c_void, image: *const c_void, how: *const c_void);
    fn CGImageDestinationFinalize(to: *mut c_void) -> bool;
    static kCGImageDestinationLossyCompressionQuality: *const c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: *const c_void);
}

/// A page as it was painted. Nobody changes it after, so it may go to another thread.
pub struct Picture(Retained<CGImage>);

impl Picture {
    /// Of the image WebKit answered with. Main thread.
    pub fn of(image: &NSImage) -> Option<Self> {
        // SAFETY: no rectangle is given to write to, and no hints.
        let image = unsafe {
            image.CGImageForProposedRect_context_hints(std::ptr::null_mut(), None, None)
        }?;
        Some(Self(image))
    }

    pub fn pixels(&self) -> usize {
        self.width() * self.height()
    }

    pub fn width(&self) -> usize {
        CGImage::width(Some(&self.0))
    }

    pub fn height(&self) -> usize {
        CGImage::height(Some(&self.0))
    }

    /// It as JPEG, `quality` from 0 to 1. Not on the main thread: some milliseconds of work.
    pub fn jpeg(&self, quality: f64) -> Option<Vec<u8>> {
        self.encoded("public.jpeg", quality)
    }

    pub fn png(&self) -> Option<Vec<u8>> {
        self.encoded("public.png", 1.0)
    }

    fn encoded(&self, kind: &str, quality: f64) -> Option<Vec<u8>> {
        let data = NSMutableData::new();
        let kind = NSString::from_str(kind);
        // SAFETY: strings, numbers, data and dictionaries of Foundation are Core Foundation's too; what is created here is
        // released here.
        unsafe {
            let key = &*(kCGImageDestinationLossyCompressionQuality as *const NSString);
            let how = NSDictionary::from_slices(&[key], &[&*NSNumber::new_f64(quality)]);
            let to = CGImageDestinationCreateWithData(
                Retained::as_ptr(&data).cast_mut().cast(),
                Retained::as_ptr(&kind).cast(),
                1,
                std::ptr::null(),
            );
            if to.is_null() {
                return None;
            }
            CGImageDestinationAddImage(
                to,
                Retained::as_ptr(&self.0).cast(),
                Retained::as_ptr(&how).cast(),
            );
            let done = CGImageDestinationFinalize(to);
            CFRelease(to);
            done.then(|| data.to_vec())
        }
    }
}
