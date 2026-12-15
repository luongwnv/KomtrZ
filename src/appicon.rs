use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, OnceLock};

enum Slot {
    Pending,
    Missing,
    Ready(TextureHandle),
}

struct Cache {
    slots: HashMap<String, Slot>,
    tx: Sender<String>,
    rx: Receiver<(String, Option<ColorImage>)>,
}

fn cache(ctx: &Context) -> &'static Mutex<Cache> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    CACHE.get_or_init(|| {
        let (tx, jobs) = channel::<String>();
        let (done, rx) = channel();
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("komtr-icons".into())
            .spawn(move || {
                while let Ok(path) = jobs.recv() {
                    let img = extract(&path, 64);
                    if done.send((path, img)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            })
            .expect("spawn icon worker");
        Mutex::new(Cache { slots: HashMap::new(), tx, rx })
    })
}

pub fn texture(ctx: &Context, exe: &str) -> Option<TextureHandle> {
    if exe.is_empty() || !cfg!(any(windows, target_os = "macos")) || std::env::var_os("KOMTR_SOURCE").is_some_and(|v| v == "mock") {
        return None;
    }
    let mut c = cache(ctx).lock().ok()?;
    while let Ok((path, img)) = c.rx.try_recv() {
        let slot = match img {
            Some(img) => Slot::Ready(ctx.load_texture(format!("icon:{path}"), img, TextureOptions::LINEAR)),
            None => Slot::Missing,
        };
        c.slots.insert(path, slot);
    }
    let key = if cfg!(windows) { exe.to_ascii_lowercase() } else { exe.to_string() };
    match c.slots.get(&key) {
        Some(Slot::Ready(t)) => Some(t.clone()),
        Some(_) => None,
        None => {
            let _ = c.tx.send(key.clone());
            c.slots.insert(key, Slot::Pending);
            None
        }
    }
}

#[cfg(target_os = "macos")]
fn extract(path: &str, size: u32) -> Option<ColorImage> {
    let png = crate::data::macos::icon_png(path, size)?;
    let img = image::open(png).ok()?.into_rgba8();
    Some(ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw()))
}

#[cfg(windows)]
fn extract(path: &str, size: u32) -> Option<ColorImage> {
    use egui::Color32;
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDIBits,
    };
    use windows::Win32::UI::Shell::SHDefExtractIconW;
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};
    use windows::core::HSTRING;
    unsafe {
        let mut icon = HICON::default();
        let hr = SHDefExtractIconW(&HSTRING::from(path), 0, 0, Some(&mut icon), None, size);
        if hr.is_err() || icon.is_invalid() {
            return None;
        }
        let mut info = ICONINFO::default();
        let ok = GetIconInfo(icon, &mut info).is_ok();
        let mut pixels = vec![0u8; (size * size * 4) as usize];
        let mut got = false;
        if ok && !info.hbmColor.is_invalid() {
            let dc = CreateCompatibleDC(None);
            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: size as i32,
                    biHeight: -(size as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            got = GetDIBits(dc, info.hbmColor, 0, size, Some(pixels.as_mut_ptr().cast()), &mut bmi, DIB_RGB_COLORS) > 0;
            let _ = DeleteDC(dc);
        }
        if !info.hbmColor.is_invalid() {
            let _ = DeleteObject(info.hbmColor.into());
        }
        if !info.hbmMask.is_invalid() {
            let _ = DeleteObject(info.hbmMask.into());
        }
        let _ = DestroyIcon(icon);
        if !got {
            return None;
        }
        let has_alpha = pixels.chunks(4).any(|p| p[3] != 0);
        let colors: Vec<Color32> = pixels
            .chunks(4)
            .map(|p| {
                let a = if has_alpha { p[3] } else { 255 };
                Color32::from_rgba_unmultiplied(p[2], p[1], p[0], a)
            })
            .collect();
        Some(ColorImage::new([size as usize, size as usize], colors))
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn extract(_path: &str, _size: u32) -> Option<ColorImage> {
    None
}
