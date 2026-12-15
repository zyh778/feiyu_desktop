//! CPU 2D 透明分层合成：视频帧缩放/镜像/Q 弹挤压、说话气泡、表情包与预乘 BGRA 输出。

use std::path::Path;

use anyhow::{anyhow, Result};
use cosmic_text::{Attrs, Buffer, Color as TextColor, Family, FontSystem, Metrics, Shaping, SwashCache, Wrap};
use dafeiyu_core::constants::{CANVAS_H, FEET_Y};
use dafeiyu_core::displays::Rect;
use dafeiyu_video::RgbaFrame;
use tiny_skia::{Color, FillRule, FilterQuality, Paint, PathBuilder, Pixmap, PixmapPaint, PixmapRef, Transform};

#[derive(Debug, Clone)]
pub struct MemeImage {
    pub width: u32,
    pub height: u32,
    pub premultiplied_rgba: Vec<u8>,
}

impl MemeImage {
    pub fn from_png_file(path: &Path) -> Result<Self> {
        let img = image::open(path)?.to_rgba8();
        let (width, height) = img.dimensions();
        let mut data = img.into_raw();
        for px in data.chunks_exact_mut(4) {
            let a = px[3] as u16;
            px[0] = ((px[0] as u16 * a + 127) / 255) as u8;
            px[1] = ((px[1] as u16 * a + 127) / 255) as u8;
            px[2] = ((px[2] as u16 * a + 127) / 255) as u8;
        }
        Ok(Self {
            width,
            height,
            premultiplied_rgba: data,
        })
    }
}

#[derive(Debug, Clone)]
pub struct BubbleOverlay {
    pub text: String,
    /// 0.0 = 正常显示，0.0..1.0 = 点击收缩消失动画进度。
    pub shrink_progress: f32,
    pub meme: Option<MemeImage>,
}

#[derive(Debug, Clone)]
pub struct RenderState {
    pub pet_x: f32,
    pub pet_y: f32,
    pub pet_w: f32,
    pub pet_h: f32,
    pub facing_right: bool,
    pub squash_y: f32,
    pub bubble: Option<BubbleOverlay>,
}

#[derive(Debug, Clone)]
pub struct RenderOutput {
    pub width: u32,
    pub height: u32,
    /// 预乘 BGRA 缓冲，可直接提交至 Win32 UpdateLayeredWindow 或 Linux X11 32-bit ARGB。
    pub premultiplied_bgra: Vec<u8>,
    /// 气泡在当前画布中的可点击矩形，用于点击 420ms 收缩关闭。
    pub bubble_rect: Option<Rect>,
}

pub struct PetRenderer {
    font_system: FontSystem,
    swash_cache: SwashCache,
    custom_font_family: Option<String>,
    pixmap: Option<Pixmap>,
}

impl Default for PetRenderer {
    fn default() -> Self {
        Self::new(None)
    }
}

const BUNDLED_FONT_BYTES: &[u8] = include_bytes!("../../../assets/fonts/上首软糖体.ttf");

impl PetRenderer {
    /// 直接从编译期内嵌的 `上首软糖体.ttf` 构建隔离字体库，完全跳过系统字体扫描。
    pub fn new(custom_font_path: Option<&Path>) -> Self {
        let mut db = cosmic_text::fontdb::Database::new();
        let mut custom_font_family = None;

        // 优先加载外部覆写字体（如用户自定义），再载入内嵌包内字体作为无依赖兜底
        if let Some(path) = custom_font_path {
            if let Ok(bytes) = std::fs::read(path) {
                let ids = db.load_font_source(cosmic_text::fontdb::Source::Binary(
                    std::sync::Arc::new(bytes),
                ));
                if let Some(first_id) = ids.first() {
                    if let Some(face) = db.face(*first_id) {
                        if let Some((family, _)) = face.families.first() {
                            custom_font_family = Some(family.clone());
                        }
                    }
                }
            }
        }

        let bundled_ids = db.load_font_source(cosmic_text::fontdb::Source::Binary(
            std::sync::Arc::new(BUNDLED_FONT_BYTES),
        ));
        if custom_font_family.is_none() {
            if let Some(first_id) = bundled_ids.first() {
                if let Some(face) = db.face(*first_id) {
                    if let Some((family, _)) = face.families.first() {
                        custom_font_family = Some(family.clone());
                    }
                }
            }
        }
        if let Some(ref family) = custom_font_family {
            db.set_sans_serif_family(family);
        }

        let font_system = FontSystem::new_with_locale_and_db("zh-CN".to_string(), db);
        Self {
            font_system,
            swash_cache: SwashCache::new(),
            custom_font_family,
            pixmap: None,
        }
    }

    pub fn render(
        &mut self,
        canvas_w: u32,
        canvas_h: u32,
        frame: &RgbaFrame,
        state: &RenderState,
    ) -> Result<RenderOutput> {
        if canvas_w == 0 || canvas_h == 0 {
            return Err(anyhow!("画布尺寸不能为 0"));
        }
        let need_alloc = match self.pixmap.as_ref() {
            Some(p) => p.width() != canvas_w || p.height() != canvas_h,
            None => true,
        };
        if need_alloc {
            self.pixmap = Some(Pixmap::new(canvas_w, canvas_h).ok_or_else(|| anyhow!("分配画布失败"))?);
        }
        let pixmap = self.pixmap.as_mut().expect("pixmap allocated");
        pixmap.fill(Color::TRANSPARENT);

        let src = PixmapRef::from_bytes(&frame.premultiplied_rgba, frame.width, frame.height)
            .ok_or_else(|| anyhow!("视频帧尺寸与缓冲不匹配"))?;

        let sx = state.pet_w / frame.width as f32;
        let sy_base = state.pet_h / frame.height as f32;
        let squash = state.squash_y.clamp(0.4, 1.2);
        let sy = sy_base * squash;
        let feet_offset = (FEET_Y / CANVAS_H) as f32 * state.pet_h;
        let draw_y = state.pet_y + feet_offset * (1.0 - squash);

        let transform = if state.facing_right {
            Transform::from_scale(-sx, sy).post_translate(state.pet_x + state.pet_w, draw_y)
        } else {
            Transform::from_scale(sx, sy).post_translate(state.pet_x, draw_y)
        };

        let paint = PixmapPaint {
            opacity: 1.0,
            blend_mode: tiny_skia::BlendMode::SourceOver,
            quality: FilterQuality::Bilinear,
        };
        pixmap.draw_pixmap(0, 0, src, &paint, transform, None);

        let mut bubble_rect = None;
        if let Some(bubble) = state.bubble.as_ref() {
            if bubble.shrink_progress < 1.0 {
                bubble_rect = self.draw_bubble(canvas_w, canvas_h, state, bubble);
            }
        }

        let pixmap = self.pixmap.as_ref().expect("pixmap exists");
        let mut bgra = pixmap.data().to_vec();
        rgba_to_bgra_in_place(&mut bgra);

        Ok(RenderOutput {
            width: canvas_w,
            height: canvas_h,
            premultiplied_bgra: bgra,
            bubble_rect,
        })
    }

    fn draw_bubble(
        &mut self,
        canvas_w: u32,
        canvas_h: u32,
        state: &RenderState,
        bubble: &BubbleOverlay,
    ) -> Option<Rect> {
        // 按桌宠宽度等比缩放气泡字号与配图尺寸，避免表情包在气泡里显得过小
        let font_size = (state.pet_w * 0.034).clamp(14.5, 19.0);
        let line_height = (font_size * 1.42).round();
        let meme_size = if bubble.meme.is_some() {
            (state.pet_w * 0.38).clamp(136.0, 208.0)
        } else {
            0.0
        };
        let max_text_w = (state.pet_w * 0.54)
            .max(meme_size)
            .clamp(210.0, 290.0)
            .min((canvas_w as f32 - 36.0).max(120.0));

        let metrics = Metrics::new(font_size, line_height);
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        buffer.set_wrap(Wrap::WordOrGlyph);
        buffer.set_size(Some(max_text_w), None);
        let attrs = match self.custom_font_family.as_deref() {
            Some(family) => Attrs::new().family(Family::Name(family)),
            None => Attrs::new().family(Family::SansSerif),
        };
        buffer.set_text(&bubble.text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.font_system, false);

        let mut text_w = 0.0f32;
        let mut line_count = 0usize;
        for run in buffer.layout_runs() {
            text_w = text_w.max(run.line_w);
            line_count += 1;
        }
        let has_text = !bubble.text.trim().is_empty();
        let text_h = if has_text {
            (line_count.max(1) as f32) * metrics.line_height
        } else {
            0.0
        };

        // 按原始宽高比计算表情包绘制尺寸（大边贴合 meme_size，不裁切、不强行拉伸）
        let (meme_draw_w, meme_draw_h) = match bubble.meme.as_ref() {
            Some(meme) if meme.width > 0 && meme.height > 0 => {
                let s = meme_size / meme.width.max(meme.height) as f32;
                (meme.width as f32 * s, meme.height as f32 * s)
            }
            _ => (0.0, 0.0),
        };
        let meme_gap = if meme_draw_h > 0.0 && has_text { 10.0 } else { 0.0 };

        let pad_x = 14.0f32;
        let pad_y = 11.0f32;
        let tail_h = 8.0f32;
        let content_w = text_w.max(meme_draw_w);
        let box_w = (content_w + pad_x * 2.0).clamp(56.0, canvas_w as f32 - 12.0);
        let box_h = (text_h + meme_draw_h + meme_gap + pad_y * 2.0)
            .min(canvas_h as f32 - tail_h - 14.0);

        let scale = (1.0 - bubble.shrink_progress.clamp(0.0, 1.0)).max(0.01);
        let center_x = (state.pet_x + state.pet_w * 0.5)
            .clamp(box_w * 0.5 + 6.0, canvas_w as f32 - box_w * 0.5 - 6.0);
        let anchor_y = (state.pet_y + state.pet_h * 0.14).max(box_h + tail_h + 8.0);
        let bw = box_w * scale;
        let bh = box_h * scale;
        let bx = center_x - bw * 0.5;
        let by = anchor_y - tail_h * scale - bh;
        let radius = 14.0 * scale;

        let pixmap = self.pixmap.as_mut()?;

        // 柔和双层投影（微偏移，立体悬浮感）
        if let Some(shadow_path) = bubble_with_tail_path(bx, by + 4.0 * scale, bw, bh, radius, tail_h * scale) {
            let mut paint = Paint::default();
            paint.set_color(Color::from_rgba8(18, 32, 58, (46.0 * scale) as u8));
            paint.anti_alias = true;
            pixmap.fill_path(&shadow_path, &paint, FillRule::Winding, Transform::identity(), None);
        }

        // 气泡底板与指向小三角尾巴
        if let Some(card_path) = bubble_with_tail_path(bx, by, bw, bh, radius, tail_h * scale) {
            let mut paint = Paint::default();
            paint.set_color(Color::from_rgba8(255, 255, 255, (248.0 * scale) as u8));
            paint.anti_alias = true;
            pixmap.fill_path(&card_path, &paint, FillRule::Winding, Transform::identity(), None);

            let mut border = Paint::default();
            border.set_color(Color::from_rgba8(176, 196, 228, (200.0 * scale) as u8));
            border.anti_alias = true;
            let stroke = tiny_skia::Stroke {
                width: 1.25,
                ..Default::default()
            };
            pixmap.stroke_path(&card_path, &border, &stroke, Transform::identity(), None);
        }

        // 收缩动画后期跳过文字/表情包光栅化，保持轻量流畅
        if scale > 0.35 {
            let text_origin_x = bx + (bw - text_w * scale).max(pad_x * 2.0 * scale) * 0.5;
            let text_origin_y = by + pad_y * scale;
            if has_text {
                let text_color = TextColor::rgba(30, 46, 72, (255.0 * scale) as u8);
                buffer.draw(
                    &mut self.font_system,
                    &mut self.swash_cache,
                    text_color,
                    |x, y, w, h, color| {
                        let a = color.a();
                        if a == 0 || w == 0 || h == 0 {
                            return;
                        }
                        let px_x = (text_origin_x + x as f32).round() as i32;
                        let px_y = (text_origin_y + y as f32).round() as i32;
                        blend_solid_rect(pixmap, px_x, px_y, w, h, color.r(), color.g(), color.b(), a);
                    },
                );
            }

            if let Some(meme) = bubble.meme.as_ref() {
                if meme.width > 0 && meme.height > 0 {
                    if let Some(meme_ref) = PixmapRef::from_bytes(&meme.premultiplied_rgba, meme.width, meme.height) {
                        let mw = meme_draw_w * scale;
                        let mh = meme_draw_h * scale;
                        let s = mw / meme.width as f32;
                        let mx = bx + (bw - mw) * 0.5;
                        let my = text_origin_y + text_h * scale + meme_gap * scale;
                        let mp = PixmapPaint {
                            opacity: scale,
                            blend_mode: tiny_skia::BlendMode::SourceOver,
                            quality: FilterQuality::Bilinear,
                        };
                        // 给表情包裁出柔和圆角，与气泡气质统一
                        let mut clip_mask = tiny_skia::Mask::new(canvas_w, canvas_h);
                        if let (Some(mask), Some(clip_path)) = (
                            clip_mask.as_mut(),
                            rounded_rect_path(mx, my, mw, mh, (10.0 * scale).min(mw * 0.18)),
                        ) {
                            mask.fill_path(&clip_path, FillRule::Winding, true, Transform::identity());
                            pixmap.draw_pixmap(
                                0,
                                0,
                                meme_ref,
                                &mp,
                                Transform::from_scale(s, s).post_translate(mx, my),
                                Some(mask),
                            );
                        } else {
                            pixmap.draw_pixmap(
                                0,
                                0,
                                meme_ref,
                                &mp,
                                Transform::from_scale(s, s).post_translate(mx, my),
                                None,
                            );
                        }
                    }
                }
            }
        }

        Some(Rect {
            x: bx as f64,
            y: by as f64,
            width: bw as f64,
            height: (bh + tail_h * scale) as f64,
        })
    }
}

pub fn rgba_to_bgra_in_place(pixels: &mut [u8]) {
    for px in pixels.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
}

fn blend_solid_rect(pixmap: &mut Pixmap, x: i32, y: i32, w: u32, h: u32, r: u8, g: u8, b: u8, a: u8) {
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let data = pixmap.data_mut();
    let sa = a as u16;
    let sr = (r as u16 * sa + 127) / 255;
    let sg = (g as u16 * sa + 127) / 255;
    let sb = (b as u16 * sa + 127) / 255;
    let inv_a = 255 - sa;

    for dy in 0..h as i32 {
        let yy = y + dy;
        if yy < 0 || yy >= ph {
            continue;
        }
        for dx in 0..w as i32 {
            let xx = x + dx;
            if xx < 0 || xx >= pw {
                continue;
            }
            let idx = ((yy * pw + xx) * 4) as usize;
            data[idx] = (sr + (data[idx] as u16 * inv_a + 127) / 255).min(255) as u8;
            data[idx + 1] = (sg + (data[idx + 1] as u16 * inv_a + 127) / 255).min(255) as u8;
            data[idx + 2] = (sb + (data[idx + 2] as u16 * inv_a + 127) / 255).min(255) as u8;
            data[idx + 3] = (sa + (data[idx + 3] as u16 * inv_a + 127) / 255).min(255) as u8;
        }
    }
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let r = r.min(w * 0.5).min(h * 0.5);
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

/// 绘制底部带柔和尖角的说话气泡轮廓路径，避免分开绘制导致描边重叠。
fn bubble_with_tail_path(x: f32, y: f32, w: f32, h: f32, r: f32, tail_h: f32) -> Option<tiny_skia::Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let r = r.min(w * 0.5).min(h * 0.5);
    let cx = x + w * 0.5;
    let tail_half_w = (tail_h * 1.15).min((w - r * 2.0).max(0.0) * 0.4);
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    if tail_h > 1.0 && tail_half_w > 1.0 {
        pb.line_to(cx + tail_half_w, y + h);
        pb.line_to(cx, y + h + tail_h);
        pb.line_to(cx - tail_half_w, y + h);
    }
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn renders_pet_frame_with_chinese_bubble_and_meme() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let frame = dafeiyu_video::decode_first_frame(&root.join("assets/webm/待机呼吸休闲.webm"))
            .expect("decode first frame");
        let meme = MemeImage::from_png_file(&root.join("assets/memes/可爱.png"))
            .expect("load meme png");
        let font = root.join("assets/fonts/上首软糖体.ttf");
        let mut renderer = PetRenderer::new(Some(&font));
        let out = renderer
            .render(
                520,
                420,
                &frame,
                &RenderState {
                    pet_x: 107.0,
                    pet_y: 200.0,
                    pet_w: 306.0,
                    pet_h: 172.125,
                    facing_right: true,
                    squash_y: 0.85,
                    bubble: Some(BubbleOverlay {
                        text: "你好呀，今天也要元气满满！".to_string(),
                        shrink_progress: 0.0,
                        meme: Some(meme),
                    }),
                },
            )
            .expect("render layered frame");

        assert_eq!(out.premultiplied_bgra.len(), 520 * 420 * 4);
        assert!(out.bubble_rect.is_some());
        // 画布角落应严格全透明
        assert_eq!(out.premultiplied_bgra[3], 0);
        // 人物与气泡应渲染出大量有效像素
        let visible = out
            .premultiplied_bgra
            .chunks_exact(4)
            .filter(|px| px[3] > 200)
            .count();
        assert!(visible > 15000, "合成后可见像素过少：{visible}");
    }
}
