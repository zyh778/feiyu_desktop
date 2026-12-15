//! WebM (VP9 + Matroska AlphaMode) 透明动画拆包、解码与帧序列输出。

pub mod decoder;
pub mod demux;
pub mod player;

use std::fs;
use std::path::Path;

use anyhow::{anyhow, Context, Result};

pub use decoder::{RgbaFrame, Vp9AlphaDecoder};
pub use demux::{demux_webm, WebmClip, WebmPacket, WebmTrackInfo};
pub use player::{PlayRequest, PlayerHandle, PlaybackEvent};

/// 解码完整动画并保留帧时间戳，适合 Phase 0 播放与首帧提取。
#[derive(Debug, Clone)]
pub struct DecodedClip {
    pub width: u32,
    pub height: u32,
    pub duration_ms: u64,
    pub frames: Vec<RgbaFrame>,
}

/// 仅解码 WebM 的第一帧（可用于设置页静态预览兜底与快速校验）。
pub fn decode_first_frame(path: &Path) -> Result<RgbaFrame> {
    let bytes = fs::read(path).with_context(|| format!("读取动画失败：{}", path.display()))?;
    let clip = demux_webm(&bytes)?;
    let mut dec = Vp9AlphaDecoder::new();
    for packet in &clip.packets {
        let frames = dec.decode_packet(packet)?;
        if let Some(frame) = frames.into_iter().next() {
            return Ok(frame);
        }
    }
    Err(anyhow!("动画未产生有效首帧：{}", path.display()))
}

/// 解码整段 WebM 透明动画。
pub fn decode_clip(path: &Path) -> Result<DecodedClip> {
    let bytes = fs::read(path).with_context(|| format!("读取动画失败：{}", path.display()))?;
    let clip = demux_webm(&bytes)?;
    let mut dec = Vp9AlphaDecoder::new();
    let mut frames = Vec::with_capacity(clip.packets.len());
    for packet in &clip.packets {
        frames.extend(dec.decode_packet(packet)?);
    }
    let first = frames
        .first()
        .ok_or_else(|| anyhow!("动画未产生任何帧：{}", path.display()))?;
    Ok(DecodedClip {
        width: first.width,
        height: first.height,
        duration_ms: clip.duration_ms,
        frames,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::Instant;

    fn assets_webm_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/webm")
    }

    #[test]
    fn decodes_idle_animation_with_valid_alpha() {
        let path = assets_webm_dir().join("待机呼吸休闲.webm");
        let start = Instant::now();
        let clip = decode_clip(&path).expect("待机呼吸休闲.webm 应完整解码");
        let elapsed = start.elapsed();
        assert_eq!(clip.width, 640);
        assert_eq!(clip.height, 360);
        assert!(!clip.frames.is_empty());

        let first = &clip.frames[0];
        // 有损 VP9 Alpha 压缩在透明背景处可能存在 0..=2 的微弱量化噪声；确认背景接近全透明且主体不透明。
        assert!(
            first.premultiplied_rgba[3] <= 4,
            "左上角应近乎全透明，实得 alpha={}",
            first.premultiplied_rgba[3]
        );
        let min_a = first.premultiplied_rgba.chunks_exact(4).map(|p| p[3]).min().unwrap();
        let max_a = first.premultiplied_rgba.chunks_exact(4).map(|p| p[3]).max().unwrap();
        let opaque_pixels = first
            .premultiplied_rgba
            .chunks_exact(4)
            .filter(|px| px[3] > 200)
            .count();
        assert!(opaque_pixels > 5000, "人物不透明像素数过少：{opaque_pixels}");
        eprintln!(
            "待机呼吸休闲.webm: {}x{}, {} 帧, 时长 {} ms, alpha=[{}..{}], top-left={}, opaque={}, 解码耗时 {:?} ({:.2} ms/帧)",
            clip.width,
            clip.height,
            clip.frames.len(),
            clip.duration_ms,
            min_a,
            max_a,
            first.premultiplied_rgba[3],
            opaque_pixels,
            elapsed,
            elapsed.as_secs_f64() * 1000.0 / clip.frames.len() as f64
        );
    }

    #[test]
    fn decodes_first_frame_of_all_106_upstream_animations() {
        let dir = assets_webm_dir();
        let mut files: Vec<PathBuf> = fs::read_dir(&dir)
            .expect("读取 assets/webm 目录")
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("webm"))
            .collect();
        files.sort();
        assert_eq!(files.len(), 106, "应存在全部 106 个原版动画");

        let start = Instant::now();
        for file in &files {
            let frame = decode_first_frame(file)
                .unwrap_or_else(|e| panic!("解码首帧失败 {}：{e:#}", file.display()));
            assert_eq!(frame.width, 640, "{}", file.display());
            assert_eq!(frame.height, 360, "{}", file.display());
            assert!(
                frame.premultiplied_rgba[3] <= 4,
                "左上角非透明（alpha={}）：{}",
                frame.premultiplied_rgba[3],
                file.display()
            );
            let opaque = frame
                .premultiplied_rgba
                .chunks_exact(4)
                .filter(|px| px[3] > 200)
                .count();
            assert!(opaque > 2000, "主体不透明像素异常少（{opaque}）：{}", file.display());
        }
        eprintln!("全部 106 个动画首帧纯 Rust VP9+Alpha 解码通过，总耗时 {:?}", start.elapsed());
    }
}
