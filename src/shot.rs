use egui::{ColorImage, Context, ScreenshotCallback, ViewportCommand};

pub struct Shot {
    path: String,
    requested: bool,
}

impl Shot {
    pub fn from_env() -> Option<Self> {
        std::env::var("KOMTR_SHOT").ok().map(|path| Self { path, requested: false })
    }

    pub fn page() -> Option<String> {
        std::env::var("KOMTR_PAGE").ok()
    }

    pub fn step(&mut self, ctx: &Context, tick: u64) {
        if self.requested || tick < 12 {
            return;
        }
        self.requested = true;
        let path = self.path.clone();
        let c = ctx.clone();
        ctx.send_viewport_cmd(ViewportCommand::Screenshot(ScreenshotCallback::new(move |img| {
            png(&img, &path);
            c.send_viewport_cmd(ViewportCommand::Close);
            c.request_repaint();
        })));
    }
}

fn png(img: &ColorImage, path: &str) {
    let [w, h] = img.resolution();
    let rgba: Vec<u8> = img.pixels().iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
    if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, rgba) {
        let _ = buf.save_with_format(path, image::ImageFormat::Png);
    }
}
