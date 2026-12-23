use super::*;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, GetDIBits, HBITMAP,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    ISharedBitmap, IShellItem, IThumbnailCache, LocalThumbnailCache, SHCreateItemFromParsingName,
    WTS_CACHEFLAGS, WTS_EXTRACT, WTS_FLAGS, WTS_INCACHEONLY, WTS_THUMBNAILID,
};
use windows::core::{Error, HRESULT, HSTRING, Result};

struct ComGuard;

impl ComGuard {
    fn init() -> Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        }
        Ok(Self)
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

fn extract_thumbnail(path: &Path) -> Result<ThumbnailImage> {
    let shell_item: IShellItem = unsafe {
        SHCreateItemFromParsingName(&HSTRING::from(path.to_string_lossy().as_ref()), None)?
    };

    let cache: IThumbnailCache =
        unsafe { CoCreateInstance(&LocalThumbnailCache, None, CLSCTX_INPROC_SERVER)? };

    if let Ok(result) = get_thumbnail_with_flags(&cache, &shell_item, WTS_INCACHEONLY) {
        if !result.low_quality {
            return Ok(result.image);
        }
    }

    if let Ok(result) = get_thumbnail_with_flags(&cache, &shell_item, WTS_EXTRACT) {
        return Ok(result.image);
    }

    Err(thumbnail_error("thumbnail unavailable"))
}

/* What File Explorer itself shows in its icon views: the item's thumbnail when it
has one (images, videos, folders with contents), otherwise its jumbo icon. */
/* The picture Explorer shows for an item: its thumbnail when it has one,
otherwise its jumbo icon. When the shell only has a small icon it pads it
onto a square, which is refused so the item keeps its regular shell icon
instead of a dark tile. */
fn shell_item_image(path: &Path, side: u32) -> Result<ThumbnailImage> {
    use windows::Win32::UI::Shell::{
        IShellItemImageFactory, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT,
        SIIGBF_THUMBNAILONLY,
    };

    let factory: IShellItemImageFactory = unsafe {
        SHCreateItemFromParsingName(&HSTRING::from(path.to_string_lossy().as_ref()), None)?
    };
    let square = |side: u32| SIZE {
        cx: side as i32,
        cy: side as i32,
    };
    if let Ok(hbitmap) =
        unsafe { factory.GetImage(square(side), SIIGBF_RESIZETOFIT | SIIGBF_THUMBNAILONLY) }
    {
        return shell_bitmap_to_image(hbitmap, false);
    }
    let hbitmap = unsafe {
        factory.GetImage(
            square(THUMBNAIL_SOURCE_SIZE),
            SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK,
        )
    }?;
    shell_bitmap_to_image(hbitmap, true).or_else(|_| {
        /* The shell only had a small icon to frame: scale the icon resource up
        instead, which is what Explorer's large views show. */
        let (rgba, w, h) = crate::core::icons::icon_rgba_at_size(path, THUMBNAIL_SOURCE_SIZE)
            .ok_or_else(|| thumbnail_error("no icon resource"))?;
        Ok(ThumbnailImage {
            size: [w as usize, h as usize],
            rgba,
            is_thumbnail: false,
        })
    })
}

fn shell_bitmap_to_image(hbitmap: HBITMAP, require_alpha: bool) -> Result<ThumbnailImage> {
    use windows::Win32::Graphics::Gdi::{BITMAP, DeleteObject, GetObjectW, HGDIOBJ};

    let mut info = BITMAP::default();
    let read = unsafe {
        GetObjectW(
            HGDIOBJ(hbitmap.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut info as *mut BITMAP as *mut _),
        )
    };
    let result = if read == 0 {
        Err(thumbnail_error("shell image has no bitmap header"))
    } else {
        hbitmap_to_rgba(
            hbitmap,
            SIZE {
                cx: info.bmWidth,
                cy: info.bmHeight.abs(),
            },
        )
        .and_then(|mut image| {
            image.is_thumbnail = !require_alpha;
            if require_alpha {
                let pixels = image.rgba.len() / 4;
                let opaque = image.rgba.chunks_exact(4).filter(|px| px[3] == 255).count();
                /* Fully opaque: a small icon padded onto a square. Almost empty: a small
                icon centred in a frame. Neither is the large icon Explorer shows. */
                if opaque == pixels || opaque * 25 < pixels {
                    return Err(thumbnail_error("shell has no large icon for this item"));
                }
            }
            /* The shell hands back premultiplied alpha; egui wants it straight. */
            for px in image.rgba.chunks_exact_mut(4) {
                let a = px[3] as u32;
                if a > 0 && a < 255 {
                    for c in &mut px[..3] {
                        *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                    }
                }
            }
            Ok(image)
        })
    };
    unsafe {
        let _ = DeleteObject(HGDIOBJ(hbitmap.0));
    }
    result
}

struct ExtractedThumbnail {
    image: ThumbnailImage,
    low_quality: bool,
}

fn get_thumbnail_with_flags(
    cache: &IThumbnailCache,
    shell_item: &IShellItem,
    flags: WTS_FLAGS,
) -> Result<ExtractedThumbnail> {
    let mut bitmap: Option<ISharedBitmap> = None;
    let mut out_flags = WTS_CACHEFLAGS::default();
    let mut thumbnail_id = WTS_THUMBNAILID::default();

    unsafe {
        cache.GetThumbnail(
            shell_item,
            THUMBNAIL_SOURCE_SIZE,
            flags,
            Some(&mut bitmap),
            Some(&mut out_flags),
            Some(&mut thumbnail_id),
        )?;
    }

    let Some(bitmap) = bitmap else {
        return Err(thumbnail_error("thumbnail bitmap missing"));
    };

    let image = shared_bitmap_to_rgba(&bitmap)?;

    let low_quality = image.size[0] < THUMBNAIL_SOURCE_SIZE as usize
        || image.size[1] < THUMBNAIL_SOURCE_SIZE as usize;

    Ok(ExtractedThumbnail { image, low_quality })
}

fn shared_bitmap_to_rgba(bitmap: &ISharedBitmap) -> Result<ThumbnailImage> {
    let size = unsafe { bitmap.GetSize()? };
    let hbitmap = unsafe { bitmap.GetSharedBitmap()? };
    hbitmap_to_rgba(hbitmap, size)
}

fn hbitmap_to_rgba(hbitmap: HBITMAP, size: SIZE) -> Result<ThumbnailImage> {
    let width = size.cx.max(0) as usize;
    let height = size.cy.max(0) as usize;
    if width == 0 || height == 0 || hbitmap.is_invalid() {
        return Err(thumbnail_error("thumbnail bitmap has invalid dimensions"));
    }

    let hdc = unsafe { CreateCompatibleDC(None) };
    if hdc.is_invalid() {
        return Err(thumbnail_error("failed to create thumbnail device context"));
    }

    let mut info = BITMAPINFO::default();
    info.bmiHeader.biSize =
        std::mem::size_of::<windows::Win32::Graphics::Gdi::BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = width as i32;
    info.bmiHeader.biHeight = -(height as i32);
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB.0;

    let mut bgra = vec![0u8; width * height * 4];
    let lines = unsafe {
        GetDIBits(
            hdc,
            hbitmap,
            0,
            height as u32,
            Some(bgra.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        )
    };

    unsafe {
        let _ = DeleteDC(hdc);
    }

    if lines == 0 {
        return Err(thumbnail_error("failed to read thumbnail bitmap pixels"));
    }

    let mut rgba = Vec::with_capacity(bgra.len());
    let mut has_alpha = false;
    for px in bgra.chunks_exact(4) {
        has_alpha |= px[3] != 0;
        rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
    }

    if !has_alpha {
        for px in rgba.chunks_exact_mut(4) {
            px[3] = 255;
        }
    }

    Ok(ThumbnailImage {
        size: [width, height],
        rgba,
        is_thumbnail: true,
    })
}

fn decode_image_fallback(path: &Path) -> Result<ThumbnailImage> {
    let image = image::open(path).map_err(|_| thumbnail_error("fallback image decode failed"))?;
    let thumb = image.thumbnail(THUMBNAIL_SOURCE_SIZE, THUMBNAIL_SOURCE_SIZE);
    let rgba = thumb.to_rgba8();
    let (width, height) = rgba.dimensions();

    Ok(ThumbnailImage {
        size: [width as usize, height as usize],
        rgba: rgba.into_raw(),
        is_thumbnail: true,
    })
}

fn thumbnail_error(message: &str) -> Error {
    Error::new(HRESULT(0x80004005u32 as i32), message)
}

/* COM stays up for the worker's whole life. Closing it after every picture let
Windows unload its image decoders each time, only to load them again. */
pub(super) struct Loader {
    _com: Option<ComGuard>,
}

impl Loader {
    pub fn new() -> Self {
        Self {
            _com: ComGuard::init().ok(),
        }
    }

    pub fn load(&self, path: &Path, side: u32) -> Option<ThumbnailImage> {
        shell_item_image(path, side)
            .or_else(|_| extract_thumbnail(path))
            .or_else(|_| decode_image_fallback(path))
            .ok()
    }
}
