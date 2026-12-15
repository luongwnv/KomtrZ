use crate::settings::Settings;
use crate::theme::{self, Theme};
use crate::widgets as w;
use egui::{Context, Ui};
use image::{RgbaImage, imageops::FilterType};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::OnceLock;

#[cfg_attr(not(windows), allow(dead_code))]
const USER_AGENT: &str = concat!("KomtrZ/", env!("CARGO_PKG_VERSION"));
#[cfg_attr(not(windows), allow(dead_code))]
const TIMEOUT_MS: u32 = 8000;
#[cfg_attr(not(windows), allow(dead_code))]
const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_SIDE: u32 = 512;
const LENOVO_LINES: &[&str] =
    &["ThinkPad", "ThinkCentre", "ThinkStation", "ThinkBook", "IdeaPad", "IdeaCentre", "Yoga", "Legion", "Lenovo"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Vendor {
    Lenovo,
    Asus,
}

impl Vendor {
    pub fn name(self) -> &'static str {
        match self {
            Self::Lenovo => "Lenovo",
            Self::Asus => "ASUS",
        }
    }

    fn detect(manufacturer: &str) -> Option<Self> {
        let m = manufacturer.trim().to_ascii_lowercase();
        if m.starts_with("lenovo") {
            Some(Self::Lenovo)
        } else if m.starts_with("asus") {
            Some(Self::Asus)
        } else {
            None
        }
    }

    fn allows(self, url: &str) -> bool {
        let Some((host, _)) = split_url(url) else { return false };
        let host = host.to_ascii_lowercase();
        let domain = match self {
            Self::Lenovo => "lenovo.com",
            Self::Asus => "asus.com",
        };
        host == domain || host.ends_with(&format!(".{domain}"))
    }
}

#[derive(Clone, Debug, Default)]
struct Identity {
    manufacturer: String,
    product: String,
    family: String,
    version: String,
    sku: String,
}

impl Identity {
    fn current() -> &'static Identity {
        static ID: OnceLock<Identity> = OnceLock::new();
        ID.get_or_init(|| {
            use sysinfo::Product;
            let ok = |r: Result<String, sysinfo::Error>| r.map(|s| s.trim().to_string()).unwrap_or_default();
            Identity {
                manufacturer: ok(Product::vendor_name()),
                product: ok(Product::name()),
                family: ok(Product::family()),
                version: ok(Product::version()),
                sku: ok(Product::stock_keeping_unit()),
            }
        })
    }

    fn key(&self) -> String {
        format!("{}|{}|{}|{}|{}", self.manufacturer, self.product, self.family, self.version, self.sku)
    }
}

type Get<'a> = &'a dyn Fn(&str) -> Result<Vec<u8>, String>;

fn split_url(url: &str) -> Option<(&str, &str)> {
    let rest = url.strip_prefix("https://")?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    (!host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')).then_some((host, path))
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn absolute(url: &str) -> String {
    match url.strip_prefix("//") {
        Some(rest) => format!("https://{rest}"),
        None => url.replacen("http://", "https://", 1),
    }
}

fn lenovo_machine_type(product: &str, sku: &str) -> Option<String> {
    let valid = |s: &str| s.len() == 4 && s.chars().all(|c| c.is_ascii_alphanumeric()) && s.starts_with(|c: char| c.is_ascii_digit());
    let head: String = product.trim().chars().take(4).collect::<String>().to_ascii_uppercase();
    if product.trim().len() >= 4 && valid(&head) {
        return Some(head);
    }
    let i = sku.find("MT_")?;
    let mt: String = sku[i + 3..].chars().take(4).collect::<String>().to_ascii_uppercase();
    valid(&mt).then_some(mt)
}

fn lenovo_psref_url(name: &str) -> Option<String> {
    let cleaned: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || *c == ' ' || *c == '-').collect();
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    let first = *words.first()?;
    let line = LENOVO_LINES.iter().find(|l| l.eq_ignore_ascii_case(first))?;
    if words.len() < 2 {
        return None;
    }
    let key = words.join("_");
    Some(format!("https://psrefstuff.lenovo.com/syspool/Sys/Image/{line}/{key}/{key}_CT1_01.png"))
}

fn lenovo_support_image(json: &str) -> Option<String> {
    let v: Value = serde_json::from_str(json).ok()?;
    let items = v.as_array()?;
    let image = |i: &Value| i.get("Image").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).map(absolute);
    items
        .iter()
        .find(|i| i.get("Type").and_then(Value::as_str) == Some("Product.MachineType"))
        .and_then(image)
        .or_else(|| items.iter().find_map(image))
}

fn asus_model_code(product: &str) -> Option<String> {
    let last = product.split_whitespace().last()?;
    let code = last.split('_').next()?.to_ascii_uppercase();
    let ok = (4..=16).contains(&code.len())
        && code.chars().all(|c| c.is_ascii_alphanumeric())
        && code.chars().any(|c| c.is_ascii_digit())
        && code.chars().any(|c| c.is_ascii_alphabetic());
    ok.then_some(code)
}

fn asus_image(json: &str) -> Option<String> {
    let v: Value = serde_json::from_str(json).ok()?;
    v.get("Result")?
        .as_array()?
        .iter()
        .filter_map(|r| r.get("Content")?.as_array())
        .flatten()
        .find_map(|c| c.get("ImageURL").and_then(Value::as_str).filter(|s| !s.trim().is_empty()))
        .map(absolute)
}

fn asus_sized(url: &str) -> String {
    if url.contains("dlcdnwebimgs.asus.com/gain/") {
        let base = url.trim_end_matches('/');
        let base = match base.rsplit_once('/') {
            Some((head, tail)) if tail.starts_with('w') && tail[1..].chars().all(|c| c.is_ascii_digit()) && tail.len() > 1 => head,
            _ => base,
        };
        return format!("{base}/w{MAX_SIDE}");
    }
    if let Some(i) = url.rfind("_end_")
        && url.ends_with(".png")
        && url[i + 5..url.len() - 4].chars().all(|c| c.is_ascii_digit())
    {
        return format!("{}_end_500.png", &url[..i]);
    }
    url.to_string()
}

fn image_urls(id: &Identity, vendor: Vendor, get: Get) -> Vec<String> {
    let mut out = vec![];
    match vendor {
        Vendor::Lenovo => {
            for name in [&id.version, &id.family] {
                if let Some(u) = lenovo_psref_url(name)
                    && !out.contains(&u)
                {
                    out.push(u);
                }
            }
            if let Some(mt) = lenovo_machine_type(&id.product, &id.sku) {
                let api = format!("https://pcsupport.lenovo.com/us/en/api/v4/mse/getproducts?productId={}", encode(&mt));
                if let Some(u) = get(&api).ok().and_then(|b| lenovo_support_image(&String::from_utf8_lossy(&b))) {
                    out.push(u);
                }
            }
        }
        Vendor::Asus => {
            if let Some(code) = asus_model_code(&id.product) {
                let api = format!(
                    "https://odinapi.asus.com/recent-data/apiv2/SearchSuggestion?SystemCode=asus&WebsiteCode=global&SearchKey={}&SearchType=ProductsAll&RowLimit=4&sitelang=en-us",
                    encode(&code)
                );
                if let Some(u) = get(&api).ok().and_then(|b| asus_image(&String::from_utf8_lossy(&b))) {
                    out.push(asus_sized(&u));
                    if !out.contains(&u) {
                        out.push(u);
                    }
                }
            }
        }
    }
    out.retain(|u| vendor.allows(u));
    out
}

fn lookup(id: &Identity, vendor: Vendor, get: Get) -> Result<(RgbaImage, String), String> {
    let mut last = String::from("no product match");
    for url in image_urls(id, vendor, get) {
        for _ in 0..2 {
            match get(&url).and_then(|b| process(&b)) {
                Ok(img) => return Ok((img, url)),
                Err(e) => last = e,
            }
        }
    }
    Err(last)
}

fn process(bytes: &[u8]) -> Result<RgbaImage, String> {
    let mut img = image::load_from_memory(bytes).map_err(|e| e.to_string())?.to_rgba8();
    if img.width() < 32 || img.height() < 32 {
        return Err("image too small".into());
    }
    if img.pixels().all(|p| p[3] >= 250) {
        clear_backdrop(&mut img);
    }
    let img = crop_to_content(&img).ok_or("empty image")?;
    let scale = (MAX_SIDE as f32 / img.width().max(img.height()) as f32).min(1.0);
    if scale < 1.0 {
        let w = ((img.width() as f32 * scale).round() as u32).max(1);
        let h = ((img.height() as f32 * scale).round() as u32).max(1);
        return Ok(image::imageops::resize(&img, w, h, FilterType::Triangle));
    }
    Ok(img)
}

fn distance(a: &image::Rgba<u8>, b: &image::Rgba<u8>) -> u8 {
    (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0)
}

fn backdrop(img: &RgbaImage) -> Option<image::Rgba<u8>> {
    let (w, h) = img.dimensions();
    let bg = *img.get_pixel(0, 0);
    let border: Vec<_> = (0..w).flat_map(|x| [(x, 0), (x, h - 1)]).chain((0..h).flat_map(|y| [(0, y), (w - 1, y)])).collect();
    let close = border.iter().filter(|&&(x, y)| distance(img.get_pixel(x, y), &bg) <= 12).count();
    (close * 10 >= border.len() * 9).then_some(bg)
}

fn clear_backdrop(img: &mut RgbaImage) {
    let Some(bg) = backdrop(img) else { return };
    let tol = if bg[0].min(bg[1]).min(bg[2]) >= 200 { 18 } else { 6 };
    let (w, h) = img.dimensions();
    let mut seen = vec![false; (w * h) as usize];
    let mut stack: Vec<(u32, u32)> = vec![];
    for x in 0..w {
        stack.push((x, 0));
        stack.push((x, h - 1));
    }
    for y in 0..h {
        stack.push((0, y));
        stack.push((w - 1, y));
    }
    while let Some((x, y)) = stack.pop() {
        let i = (y * w + x) as usize;
        if seen[i] || distance(img.get_pixel(x, y), &bg) > tol {
            continue;
        }
        seen[i] = true;
        img.get_pixel_mut(x, y)[3] = 0;
        if x > 0 {
            stack.push((x - 1, y));
        }
        if x + 1 < w {
            stack.push((x + 1, y));
        }
        if y > 0 {
            stack.push((x, y - 1));
        }
        if y + 1 < h {
            stack.push((x, y + 1));
        }
    }
}

fn crop_to_content(img: &RgbaImage) -> Option<RgbaImage> {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for (x, y, p) in img.enumerate_pixels() {
        if p[3] > 8 {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
    }
    (x0 <= x1 && y0 <= y1).then(|| image::imageops::crop_imm(img, x0, y0, x1 - x0 + 1, y1 - y0 + 1).to_image())
}

#[derive(Serialize, Deserialize)]
struct Meta {
    key: String,
    source: String,
    vendor: String,
}

fn cache_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("KomtrZ"))
}

fn cached_meta() -> Option<(PathBuf, Meta)> {
    let dir = cache_dir()?;
    let meta: Meta = serde_json::from_slice(&std::fs::read(dir.join("machine-photo.json")).ok()?).ok()?;
    let png = dir.join("machine-photo.png");
    (meta.key == Identity::current().key() && png.is_file()).then_some((png, meta))
}

fn save_cache(img: &RgbaImage, meta: &Meta) {
    let Some(dir) = cache_dir() else { return };
    let _ = std::fs::create_dir_all(&dir);
    let tmp = dir.join("machine-photo.png.tmp");
    if img.save_with_format(&tmp, image::ImageFormat::Png).is_ok()
        && std::fs::rename(&tmp, dir.join("machine-photo.png")).is_ok()
        && let Ok(json) = serde_json::to_vec_pretty(meta)
    {
        let _ = std::fs::write(dir.join("machine-photo.json"), json);
    }
}

#[cfg(windows)]
mod net {
    use std::ffi::c_void;
    use windows::Win32::Networking::WinHttp::*;
    use windows::core::{HSTRING, PCWSTR};

    struct Handle(*mut c_void);

    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    fn handle(h: *mut c_void, what: &str) -> Result<Handle, String> {
        if h.is_null() { Err(format!("{what} failed")) } else { Ok(Handle(h)) }
    }

    pub fn get(url: &str) -> Result<Vec<u8>, String> {
        let (host, path) = super::split_url(url).ok_or("unsupported url")?;
        let err = |e: windows::core::Error| e.to_string();
        unsafe {
            let session = handle(
                WinHttpOpen(&HSTRING::from(super::USER_AGENT), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0),
                "open",
            )?;
            let ms = super::TIMEOUT_MS as i32;
            let _ = WinHttpSetTimeouts(session.0, ms, ms, ms, ms);
            let _ = WinHttpSetOption(Some(session.0 as *const c_void), WINHTTP_OPTION_DECOMPRESSION, Some(&3u32.to_ne_bytes()));
            let connect = handle(WinHttpConnect(session.0, &HSTRING::from(host), INTERNET_DEFAULT_HTTPS_PORT, 0), "connect")?;
            let request = handle(
                WinHttpOpenRequest(
                    connect.0,
                    &HSTRING::from("GET"),
                    &HSTRING::from(path),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    std::ptr::null(),
                    WINHTTP_FLAG_SECURE,
                ),
                "request",
            )?;
            let headers: Vec<u16> = "Accept: */*\r\n".encode_utf16().collect();
            WinHttpSendRequest(request.0, Some(&headers), None, 0, 0, 0).map_err(err)?;
            WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(err)?;
            let mut status = 0u32;
            let mut len = 4u32;
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut u32 as *mut c_void),
                &mut len,
                std::ptr::null_mut(),
            )
            .map_err(err)?;
            if status != 200 {
                return Err(format!("HTTP {status}"));
            }
            let mut body = Vec::new();
            loop {
                let mut avail = 0u32;
                WinHttpQueryDataAvailable(request.0, &mut avail).map_err(err)?;
                if avail == 0 {
                    break;
                }
                let start = body.len();
                body.resize(start + avail as usize, 0);
                let mut read = 0u32;
                WinHttpReadData(request.0, body[start..].as_mut_ptr().cast(), avail, &mut read).map_err(err)?;
                body.truncate(start + read as usize);
                if body.len() > super::MAX_BYTES {
                    return Err("response too large".into());
                }
            }
            Ok(body)
        }
    }
}

#[cfg(windows)]
fn http_get(url: &str) -> Result<Vec<u8>, String> {
    net::get(url)
}

#[cfg(target_os = "linux")]
fn http_get(url: &str) -> Result<Vec<u8>, String> {
    if split_url(url).is_none() {
        return Err(format!("refused URL {url}"));
    }
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(12))).build().into();
    let mut resp = agent.get(url).header("User-Agent", USER_AGENT).call().map_err(|e| e.to_string())?;
    resp.body_mut().with_config().limit(16 * 1024 * 1024).read_to_vec().map_err(|e| e.to_string())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn http_get(_url: &str) -> Result<Vec<u8>, String> {
    Err("network lookups only run on Windows and Linux".into())
}

fn offline() -> bool {
    !cfg!(any(windows, target_os = "linux"))
        || std::env::var_os("KOMTR_SOURCE").is_some_and(|v| v == "mock")
        || std::env::args().any(|a| a == "--mock")
}

#[derive(Default)]
struct State {
    started: bool,
    busy: bool,
    failed: bool,
    ready: bool,
    showing: bool,
    applied: Option<bool>,
}

fn state() -> &'static Mutex<State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(Default::default)
}

pub fn vendor() -> Option<Vendor> {
    if offline() { None } else { Vendor::detect(&Identity::current().manufacturer) }
}

fn cached_for(enabled: bool) -> Option<(PathBuf, String)> {
    if !enabled || vendor().is_none() {
        return None;
    }
    cached_meta().map(|(png, meta)| (png, meta.vendor))
}

pub fn cached() -> Option<(PathBuf, String)> {
    cached_for(Settings::load().machine_photo_online)
}

fn spawn(ctx: &Context, vendor: Vendor) {
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let id = Identity::current();
        let found = lookup(id, vendor, &http_get);
        if let Ok((img, source)) = &found {
            save_cache(img, &Meta { key: id.key(), source: source.clone(), vendor: vendor.name().into() });
        }
        let mut s = state().lock();
        s.busy = false;
        s.ready = found.is_ok();
        s.failed = found.is_err();
        drop(s);
        ctx.request_repaint();
    });
}

pub fn update(ctx: &Context, enabled: bool) -> Option<Option<(PathBuf, String)>> {
    let v = vendor()?;
    let mut s = state().lock();
    if enabled && !s.started {
        s.started = true;
        if cached_meta().is_none() {
            s.busy = true;
            spawn(ctx, v);
        }
    }
    if s.applied != Some(enabled) || std::mem::take(&mut s.ready) {
        s.applied = Some(enabled);
        let photo = cached_for(enabled);
        s.showing = photo.is_some();
        return Some(photo);
    }
    None
}

pub fn photo_button(ui: &mut Ui, t: &Theme, settings: &mut Settings) {
    let Some(v) = vendor() else { return };
    let (busy, failed, showing) = {
        let s = state().lock();
        (s.busy, s.failed, s.showing)
    };
    let caption = if !settings.machine_photo_online {
        if w::pill_button(ui, t, &format!("Get photo from {}", v.name()), None, false, false, true).clicked() {
            settings.machine_photo_online = true;
        }
        return;
    } else if showing {
        format!("Photo: {}", v.name())
    } else if busy {
        format!("Getting photo from {}...", v.name())
    } else if failed {
        format!("No photo found on {}'s site", v.name())
    } else {
        return;
    };
    w::text(ui, caption, theme::mono(11.0), t.ink_faint);
}

#[cfg(test)]
mod tests {
    use super::*;

    const LENOVO_FIXTURE: &str = r#"[{"Id":"LAPTOPS-AND-NETBOOKS/THINKPAD-X-SERIES-LAPTOPS/THINKPAD-X1-CARBON-9TH-GEN-TYPE-20XW-20XX","Brand":"TPG","Name":"X1 Carbon 9th Gen (Type 20XW, 20XX) Laptop (ThinkPad)","Image":"https://download.lenovo.com/images/ProdImageLaptops/tp_x1_carbon.jpg","Serial":"","Type":"Product.SubSeries"},{"Id":"LAPTOPS-AND-NETBOOKS/THINKPAD-X-SERIES-LAPTOPS/THINKPAD-X1-CARBON-9TH-GEN-TYPE-20XW-20XX/20XW","Brand":"TPG","Name":"X1 Carbon 9th Gen (Type 20XW, 20XX) Laptop (ThinkPad) - Type 20XW","Image":"//download.lenovo.com/images/ProdImageLaptops/tp_x1_carbon_mt.jpg","Serial":"","Type":"Product.MachineType"}]"#;
    const ASUS_FIXTURE: &str = r#"{"Status":"200","Message":"Success","Result":[{"Type":"Explore Product","Count":"1","Content":[{"DataId":"99999","HashId":"qxozpl2yst21x4gg","OnlineDate":"2022-02-28T10:01:59","Url":"https://www.asus.com/supportonly/UX3402ZA/HelpDesk/","Title":"UX3402ZA","ImageURL":"https://dlcdnwebimgs.asus.com/gain/dd73b2a2-b680-4385-ae39-e95ba0168855/w185","M1Id":19168,"AIProductLine":null}]}]}"#;

    #[test]
    fn parses_lenovo_support_json() {
        assert_eq!(
            lenovo_support_image(LENOVO_FIXTURE).as_deref(),
            Some("https://download.lenovo.com/images/ProdImageLaptops/tp_x1_carbon_mt.jpg")
        );
        assert_eq!(lenovo_support_image("[]"), None);
        assert_eq!(lenovo_support_image("<html>blocked</html>"), None);
    }

    #[test]
    fn parses_asus_search_json() {
        assert_eq!(
            asus_image(ASUS_FIXTURE).as_deref(),
            Some("https://dlcdnwebimgs.asus.com/gain/dd73b2a2-b680-4385-ae39-e95ba0168855/w185")
        );
        assert_eq!(asus_image(r#"{"Status":"200","Result":[]}"#), None);
    }

    #[test]
    fn sizes_asus_urls() {
        assert_eq!(asus_sized("https://dlcdnwebimgs.asus.com/gain/abc/"), "https://dlcdnwebimgs.asus.com/gain/abc/w512");
        assert_eq!(asus_sized("https://dlcdnwebimgs.asus.com/gain/abc/w185"), "https://dlcdnwebimgs.asus.com/gain/abc/w512");
        assert_eq!(
            asus_sized("https://www.asus.com/media/global/gallery/x_setting_xxx_0_90_end_184.png"),
            "https://www.asus.com/media/global/gallery/x_setting_xxx_0_90_end_500.png"
        );
    }

    #[test]
    fn extracts_model_keys() {
        assert_eq!(lenovo_machine_type("20XWCTO1WW", "").as_deref(), Some("20XW"));
        assert_eq!(lenovo_machine_type("INVALID", "LENOVO_MT_82XQ_BU_idea_FM_IdeaPad Slim 3").as_deref(), Some("82XQ"));
        assert_eq!(lenovo_machine_type("To be filled", ""), None);
        assert_eq!(
            lenovo_psref_url("ThinkPad T14 Gen 2 (Intel)").as_deref(),
            Some("https://psrefstuff.lenovo.com/syspool/Sys/Image/ThinkPad/ThinkPad_T14_Gen_2_Intel/ThinkPad_T14_Gen_2_Intel_CT1_01.png")
        );
        assert_eq!(lenovo_psref_url("ThinkPad"), None);
        assert_eq!(lenovo_psref_url("Default string"), None);
        assert_eq!(asus_model_code("ASUS Zenbook 14 UX3402ZA_UX3402ZA").as_deref(), Some("UX3402ZA"));
        assert_eq!(asus_model_code("VivoBook_ASUSLaptop X512DA_X512DA").as_deref(), Some("X512DA"));
        assert_eq!(asus_model_code("System Product Name"), None);
    }

    #[test]
    fn detects_vendor_and_guards_hosts() {
        assert_eq!(Vendor::detect("LENOVO"), Some(Vendor::Lenovo));
        assert_eq!(Vendor::detect("ASUSTeK COMPUTER INC."), Some(Vendor::Asus));
        assert_eq!(Vendor::detect("Contoso"), None);
        assert!(Vendor::Lenovo.allows("https://download.lenovo.com/a.jpg"));
        assert!(!Vendor::Lenovo.allows("https://lenovo.com.example.net/a.jpg"));
        assert!(!Vendor::Asus.allows("http://dlcdnwebimgs.asus.com/a.png"));
    }

    #[test]
    fn clears_white_backdrop_and_crops() {
        let mut img = RgbaImage::from_pixel(64, 48, image::Rgba([255, 255, 255, 255]));
        for y in 10..30 {
            for x in 20..50 {
                img.put_pixel(x, y, image::Rgba([40, 40, 44, 255]));
            }
        }
        let mut png = vec![];
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let out = process(&png).unwrap();
        assert_eq!(out.dimensions(), (30, 20));
        assert!(out.pixels().all(|p| p[3] == 255));
    }

    #[test]
    fn clears_dark_backdrop_but_keeps_busy_photos() {
        let mut img = RgbaImage::from_pixel(40, 40, image::Rgba([0, 0, 0, 255]));
        for y in 5..25 {
            for x in 10..30 {
                img.put_pixel(x, y, image::Rgba([20, 20, 20, 255]));
            }
        }
        clear_backdrop(&mut img);
        assert_eq!(crop_to_content(&img).unwrap().dimensions(), (20, 20));
        let mut busy = RgbaImage::from_fn(40, 40, |x, y| image::Rgba([(x * 6) as u8, (y * 6) as u8, 90, 255]));
        clear_backdrop(&mut busy);
        assert!(busy.pixels().all(|p| p[3] == 255));
    }

    // Manual end-to-end check: KOMTR_PHOTO_OUT=/some/dir cargo test live_fetch -- --ignored
    #[test]
    #[ignore]
    fn live_fetch() {
        let out = PathBuf::from(std::env::var("KOMTR_PHOTO_OUT").expect("set KOMTR_PHOTO_OUT"));
        let curl = |url: &str| -> Result<Vec<u8>, String> {
            let o =
                std::process::Command::new("curl").args(["-sf", "-m", "8", "-A", USER_AGENT, url]).output().map_err(|e| e.to_string())?;
            if o.status.success() { Ok(o.stdout) } else { Err(format!("curl failed for {url}")) }
        };
        let samples = [
            (
                "lenovo-psref",
                Vendor::Lenovo,
                Identity { product: "20XWCTO1WW".into(), version: "ThinkPad X1 Carbon Gen 9".into(), ..Default::default() },
            ),
            ("lenovo-support", Vendor::Lenovo, Identity { product: "82JQ0000US".into(), ..Default::default() }),
            ("lenovo-jpeg", Vendor::Lenovo, Identity { product: "20XWCTO1WW".into(), ..Default::default() }),
            ("asus", Vendor::Asus, Identity { product: "ASUS Zenbook 14 UX3402ZA_UX3402ZA".into(), ..Default::default() }),
        ];
        for (name, vendor, id) in samples {
            let (img, source) = lookup(&id, vendor, &curl).unwrap_or_else(|e| panic!("{name}: {e}"));
            println!("{name}: {} x {} from {source}", img.width(), img.height());
            img.save(out.join(format!("{name}.png"))).unwrap();
        }
    }
}
