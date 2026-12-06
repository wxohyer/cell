//! 数值调整与 Chrome 的 ew-resize 使用同一款 AppKit 光标。

use std::ffi::{c_char, c_void};

use winit::window::{CustomCursor, CustomCursorSource};

pub(crate) fn source() -> CustomCursorSource {
    system_cursor().unwrap_or_else(fallback_cursor)
}

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> *mut c_void;
    fn sel_registerName(name: *const c_char) -> *mut c_void;
    fn objc_msgSend(object: *mut c_void, selector: *mut c_void) -> *mut c_void;
}

fn system_cursor() -> Option<CustomCursorSource> {
    // 在窗口宿主主线程调用。仅在 AppKit 支持该公开 API 时读取其 1× 图像。
    unsafe {
        let class = objc_getClass(c"NSCursor".as_ptr());
        let method = sel_registerName(c"frameResizeCursorFromPosition:inDirections:".as_ptr());
        let responds: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> bool =
            std::mem::transmute(objc_msgSend as *const ());
        if !responds(
            class,
            sel_registerName(c"respondsToSelector:".as_ptr()),
            method,
        ) {
            return None;
        }
        let cursor_for: unsafe extern "C" fn(
            *mut c_void,
            *mut c_void,
            usize,
            usize,
        ) -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());
        let cursor = cursor_for(class, method, 1 << 1, 3);
        let image = objc_msgSend(cursor, sel_registerName(c"image".as_ptr()));
        let reps = objc_msgSend(image, sel_registerName(c"representations".as_ptr()));
        let bitmap = objc_msgSend(reps, sel_registerName(c"firstObject".as_ptr()));
        if bitmap.is_null()
            || !responds(
                bitmap,
                sel_registerName(c"isKindOfClass:".as_ptr()),
                objc_getClass(c"NSBitmapImageRep".as_ptr()),
            )
        {
            return None;
        }
        let integer: unsafe extern "C" fn(*mut c_void, *mut c_void) -> usize =
            std::mem::transmute(objc_msgSend as *const ());
        let read = |name: &std::ffi::CStr| integer(bitmap, sel_registerName(name.as_ptr()));
        let (width, height) = (read(c"pixelsWide"), read(c"pixelsHigh"));
        let boolean: unsafe extern "C" fn(*mut c_void, *mut c_void) -> bool =
            std::mem::transmute(objc_msgSend as *const ());
        if (width, height) != (24, 18)
            || read(c"bytesPerRow") != width * 4
            || read(c"samplesPerPixel") != 4
            || read(c"bitsPerSample") != 8
            || read(c"bitmapFormat") != 1
            || boolean(bitmap, sel_registerName(c"isPlanar".as_ptr()))
        {
            return None;
        }
        let data = objc_msgSend(bitmap, sel_registerName(c"bitmapData".as_ptr())).cast::<u8>();
        if data.is_null() {
            return None;
        }
        // AppKit 的图像 Alpha 在前，winit 的 macOS 位图路径使用 Alpha 在后。
        let rgba: Vec<u8> = std::slice::from_raw_parts(data, width * height * 4)
            .chunks_exact(4)
            .flat_map(|argb| [argb[1], argb[2], argb[3], argb[0]])
            .collect();
        CustomCursor::from_rgba(rgba, 24, 18, 12, 9).ok()
    }
}

fn fallback_cursor() -> CustomCursorSource {
    // 黑色箭头加白色描边，中心只保留水平连线。
    const ROWS: [&[u8; 21]; 11] = [
        b"     +         +     ",
        b"    ++         ++    ",
        b"   +#+         +#+   ",
        b"  +##+++++++++++##+  ",
        b" +#################+ ",
        b"+###################+",
        b" +#################+ ",
        b"  +##+++++++++++##+  ",
        b"   +#+         +#+   ",
        b"    ++         ++    ",
        b"     +         +     ",
    ];
    let rgba: Vec<u8> = ROWS
        .into_iter()
        .flatten()
        .flat_map(|pixel| match pixel {
            b'#' => [20, 20, 20, 255],
            b'+' => [255, 255, 255, 255],
            _ => [0, 0, 0, 0],
        })
        .collect();
    CustomCursor::from_rgba(rgba, 21, 11, 10, 5).expect("数值调整光标尺寸有效")
}
