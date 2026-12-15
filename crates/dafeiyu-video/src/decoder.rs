//! VP9 双轨（Color + Alpha）解码与 SIMD 预乘 RGBA 转换。

use anyhow::{anyhow, bail, Result};
use filmcraft_vp9::{Decoder, Picture};
use yuv::{yuv420_alpha_to_rgba, YuvPlanarImageWithAlpha, YuvRange, YuvStandardMatrix};

use crate::demux::WebmPacket;

/// 解码完成的一帧透明动画（预乘 RGBA，可直接交给 tiny-skia 零拷贝绘制）。
#[derive(Debug, Clone)]
pub struct RgbaFrame {
    pub width: u32,
    pub height: u32,
    pub pts_ms: u64,
    pub premultiplied_rgba: Vec<u8>,
}

/// 单个动画的双路 VP9 解码器（彩色轨 + Alpha 附加轨）。
pub struct Vp9AlphaDecoder {
    color: Decoder,
    alpha: Decoder,
    opaque_fallback: Vec<u8>,
}

impl Default for Vp9AlphaDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Vp9AlphaDecoder {
    pub fn new() -> Self {
        // 使用单线程同步解码（threads=1）：
        // 1. 消除彩色轨与 Alpha 轨异步帧线程竞态导致的 alpha 滞后（偶发整帧不透明 alpha=255）及尾帧遗漏；
        // 2. 避免每次切动作或循环重复创建两组 rayon 线程池，640×360 VP9 单线程已远超实时需求。
        Self {
            color: Decoder::with_threads(1),
            alpha: Decoder::with_threads(1),
            opaque_fallback: Vec::new(),
        }
    }

    pub fn decode_packet(&mut self, packet: &WebmPacket) -> Result<Vec<RgbaFrame>> {
        let color_pics = self
            .color
            .decode(&packet.color_data, packet.pts_ms as i64)
            .map_err(|e| anyhow!("VP9 彩色帧解码失败：{e:?}"))?;

        let alpha_pics = if let Some(alpha_bytes) = packet.alpha_data.as_deref() {
            self.alpha
                .decode(alpha_bytes, packet.pts_ms as i64)
                .map_err(|e| anyhow!("VP9 Alpha 帧解码失败：{e:?}"))?
        } else {
            Vec::new()
        };

        let mut out = Vec::with_capacity(color_pics.len());
        for (idx, color_pic) in color_pics.iter().enumerate() {
            let alpha_pic = alpha_pics.get(idx).or_else(|| alpha_pics.last());
            out.push(self.compose_frame(color_pic, alpha_pic, packet.pts_ms)?);
        }
        Ok(out)
    }

    fn compose_frame(
        &mut self,
        color: &Picture,
        alpha: Option<&Picture>,
        pts_ms: u64,
    ) -> Result<RgbaFrame> {
        let width = color.width;
        let height = color.height;
        if width == 0 || height == 0 {
            bail!("解码得到空尺寸视频帧");
        }
        if color.bit_depth != 8 {
            bail!("暂不支持 {} bit VP9 素材", color.bit_depth);
        }
        let y_plane = color.y.as_u8().ok_or_else(|| anyhow!("Y 平面非 8-bit"))?;
        let u_plane = color.u.as_u8().ok_or_else(|| anyhow!("U 平面非 8-bit"))?;
        let v_plane = color.v.as_u8().ok_or_else(|| anyhow!("V 平面非 8-bit"))?;

        let (a_plane, a_stride): (&[u8], u32) = match alpha {
            Some(ap) if ap.width == width && ap.height == height => (
                ap.y.as_u8().ok_or_else(|| anyhow!("Alpha Y 平面非 8-bit"))?,
                ap.y_stride as u32,
            ),
            _ => {
                let needed = (width as usize) * (height as usize);
                if self.opaque_fallback.len() < needed {
                    self.opaque_fallback.resize(needed, 255);
                }
                (&self.opaque_fallback[..needed], width)
            }
        };

        let range = if color.color.full_range {
            YuvRange::Full
        } else {
            YuvRange::Limited
        };
        let matrix = match color.color.color_space {
            2 => YuvStandardMatrix::Bt709,
            5 => YuvStandardMatrix::Bt2020,
            _ => YuvStandardMatrix::Bt601,
        };

        let mut rgba = vec![0u8; (width as usize) * (height as usize) * 4];
        if color.subsampling_x && color.subsampling_y {
            let planar = YuvPlanarImageWithAlpha {
                y_plane,
                y_stride: color.y_stride as u32,
                u_plane,
                u_stride: color.uv_stride as u32,
                v_plane,
                v_stride: color.uv_stride as u32,
                a_plane,
                a_stride,
                width,
                height,
            };
            yuv420_alpha_to_rgba(&planar, &mut rgba, width * 4, range, matrix, true)
                .map_err(|e| anyhow!("YUV420+Alpha 转 Premultiplied RGBA 失败：{e:?}"))?;
            // 清除有损 VP9 Alpha 压缩在全透明背景留下的 1..=2 微弱量化底噪，确保窗口边缘完全透明且命中判定干净。
            for px in rgba.chunks_exact_mut(4) {
                if px[3] <= 2 {
                    px[0] = 0;
                    px[1] = 0;
                    px[2] = 0;
                    px[3] = 0;
                }
            }
        } else {
            bail!(
                "暂不支持子采样模式 subsampling=({}, {})",
                color.subsampling_x,
                color.subsampling_y
            );
        }

        Ok(RgbaFrame {
            width,
            height,
            pts_ms,
            premultiplied_rgba: rgba,
        })
    }
}
