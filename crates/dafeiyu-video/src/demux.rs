//! 纯 Rust WebM/Matroska 拆包器：提取 VP9 主视频块与 BlockAdditions Alpha 通道块。

use std::io::Cursor;

use anyhow::{anyhow, bail, Context, Result};
use webm_iterable::matroska_spec::{Block, Master, MatroskaSpec, SimpleBlock};
use webm_iterable::WebmIterator;

#[derive(Debug, Clone)]
pub struct WebmTrackInfo {
    pub track_number: u64,
    pub codec_id: String,
    pub width: u32,
    pub height: u32,
    pub alpha_mode: bool,
    pub timestamp_scale_ns: u64,
    pub default_duration_ns: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct WebmPacket {
    pub pts_ms: u64,
    pub color_data: Vec<u8>,
    pub alpha_data: Option<Vec<u8>>,
}

#[derive(Debug, Clone)]
pub struct WebmClip {
    pub info: WebmTrackInfo,
    pub packets: Vec<WebmPacket>,
    pub duration_ms: u64,
}

/// 从内存字节流拆包单个 WebM 动画，保留每帧的彩色块与可选 Alpha 附加块。
pub fn demux_webm(bytes: &[u8]) -> Result<WebmClip> {
    let mut cursor = Cursor::new(bytes);
    let iter = WebmIterator::new(
        &mut cursor,
        &[
            MatroskaSpec::TrackEntry(Master::Start),
            MatroskaSpec::BlockGroup(Master::Start),
        ],
    );

    let mut timestamp_scale_ns: u64 = 1_000_000;
    let mut video_track: Option<WebmTrackInfo> = None;
    let mut cluster_ts: u64 = 0;
    let mut packets: Vec<WebmPacket> = Vec::new();

    for tag in iter {
        let tag = tag.context("解析 WebM EBML 标签失败")?;
        match tag {
            MatroskaSpec::TimestampScale(scale) => {
                if scale > 0 {
                    timestamp_scale_ns = scale;
                }
            }
            MatroskaSpec::TrackEntry(Master::Full(children)) => {
                if video_track.is_none() {
                    if let Some(info) = parse_video_track(&children, timestamp_scale_ns) {
                        video_track = Some(info);
                    }
                }
            }
            MatroskaSpec::Timestamp(ts) => {
                cluster_ts = ts;
            }
            MatroskaSpec::SimpleBlock(raw) => {
                let Some(track) = video_track.as_ref() else {
                    continue;
                };
                let sb = SimpleBlock::try_from(raw.as_slice())
                    .map_err(|e| anyhow!("解析 SimpleBlock 失败：{e}"))?;
                if sb.track != track.track_number {
                    continue;
                }
                let pts_ms = compute_pts_ms(cluster_ts, sb.timestamp, timestamp_scale_ns);
                for frame in sb
                    .read_frame_data()
                    .map_err(|e| anyhow!("读取 SimpleBlock 帧数据失败：{e}"))?
                {
                    packets.push(WebmPacket {
                        pts_ms,
                        color_data: frame.data.to_vec(),
                        alpha_data: None,
                    });
                }
            }
            MatroskaSpec::BlockGroup(Master::Full(children)) => {
                let Some(track) = video_track.as_ref() else {
                    continue;
                };
                let mut block_raw: Option<&[u8]> = None;
                let mut alpha_raw: Option<Vec<u8>> = None;

                let mut in_block_more = false;
                let mut current_add_id: u64 = 1;
                for child in &children {
                    match child {
                        MatroskaSpec::Block(raw) => block_raw = Some(raw.as_slice()),
                        MatroskaSpec::BlockMore(Master::Start) => {
                            in_block_more = true;
                            current_add_id = 1;
                        }
                        MatroskaSpec::BlockMore(Master::End) => {
                            in_block_more = false;
                        }
                        MatroskaSpec::BlockMore(Master::Full(more_children)) => {
                            if let Some(alpha) = extract_alpha_from_block_more(more_children) {
                                alpha_raw = Some(alpha);
                            }
                        }
                        MatroskaSpec::BlockAddID(id) if in_block_more => {
                            current_add_id = *id;
                        }
                        MatroskaSpec::BlockAdditional(data) if in_block_more && current_add_id == 1 => {
                            alpha_raw = Some(data.clone());
                        }
                        MatroskaSpec::BlockAdditions(Master::Full(add_children)) => {
                            if let Some(alpha) = extract_alpha_from_additions(add_children) {
                                alpha_raw = Some(alpha);
                            }
                        }
                        _ => {}
                    }
                }

                if let Some(raw) = block_raw {
                    let block = Block::try_from(raw)
                        .map_err(|e| anyhow!("解析 Block 失败：{e}"))?;
                    if block.track != track.track_number {
                        continue;
                    }
                    let pts_ms = compute_pts_ms(cluster_ts, block.timestamp, timestamp_scale_ns);
                    let frames = block
                        .read_frame_data()
                        .map_err(|e| anyhow!("读取 Block 帧数据失败：{e}"))?;
                    if let Some(first) = frames.into_iter().next() {
                        packets.push(WebmPacket {
                            pts_ms,
                            color_data: first.data.to_vec(),
                            alpha_data: alpha_raw,
                        });
                    }
                }
            }
            _ => {}
        }
    }

    let mut info = video_track.ok_or_else(|| anyhow!("WebM 中未找到视频轨道"))?;
    info.timestamp_scale_ns = timestamp_scale_ns;
    if packets.is_empty() {
        bail!("WebM 视频轨道不包含任何帧");
    }

    let frame_step_ms = info
        .default_duration_ns
        .map(|ns| (ns / 1_000_000).max(1))
        .or_else(|| {
            packets
                .windows(2)
                .map(|w| w[1].pts_ms.saturating_sub(w[0].pts_ms))
                .find(|&d| d > 0)
        })
        .unwrap_or(33);
    let duration_ms = packets
        .last()
        .map(|p| p.pts_ms + frame_step_ms)
        .unwrap_or(frame_step_ms);

    Ok(WebmClip {
        info,
        packets,
        duration_ms,
    })
}

fn parse_video_track(children: &[MatroskaSpec], timestamp_scale_ns: u64) -> Option<WebmTrackInfo> {
    let mut track_number = 0u64;
    let mut track_type = 0u64;
    let mut codec_id = String::new();
    let mut width = 0u32;
    let mut height = 0u32;
    let mut alpha_mode = false;
    let mut default_duration_ns = None;

    for child in children {
        match child {
            MatroskaSpec::TrackNumber(n) => track_number = *n,
            MatroskaSpec::TrackType(t) => track_type = *t,
            MatroskaSpec::CodecID(id) => codec_id = id.clone(),
            MatroskaSpec::DefaultDuration(ns) => default_duration_ns = Some(*ns),
            MatroskaSpec::PixelWidth(w) => width = *w as u32,
            MatroskaSpec::PixelHeight(h) => height = *h as u32,
            MatroskaSpec::AlphaMode(mode) => alpha_mode = *mode != 0,
            MatroskaSpec::Video(Master::Full(video_children)) => {
                for vc in video_children {
                    match vc {
                        MatroskaSpec::PixelWidth(w) => width = *w as u32,
                        MatroskaSpec::PixelHeight(h) => height = *h as u32,
                        MatroskaSpec::AlphaMode(mode) => alpha_mode = *mode != 0,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    if track_type == 1 && track_number > 0 {
        Some(WebmTrackInfo {
            track_number,
            codec_id,
            width,
            height,
            alpha_mode,
            timestamp_scale_ns,
            default_duration_ns,
        })
    } else {
        None
    }
}

fn extract_alpha_from_additions(children: &[MatroskaSpec]) -> Option<Vec<u8>> {
    let mut in_more = false;
    let mut add_id = 1u64;
    for child in children {
        match child {
            MatroskaSpec::BlockMore(Master::Full(more)) => {
                if let Some(alpha) = extract_alpha_from_block_more(more) {
                    return Some(alpha);
                }
            }
            MatroskaSpec::BlockMore(Master::Start) => {
                in_more = true;
                add_id = 1;
            }
            MatroskaSpec::BlockMore(Master::End) => in_more = false,
            MatroskaSpec::BlockAddID(id) if in_more => add_id = *id,
            MatroskaSpec::BlockAdditional(data) if in_more && add_id == 1 => {
                return Some(data.clone());
            }
            _ => {}
        }
    }
    None
}

fn extract_alpha_from_block_more(children: &[MatroskaSpec]) -> Option<Vec<u8>> {
    let mut add_id = 1u64;
    let mut payload = None;
    for child in children {
        match child {
            MatroskaSpec::BlockAddID(id) => add_id = *id,
            MatroskaSpec::BlockAdditional(data) => payload = Some(data.clone()),
            _ => {}
        }
    }
    if add_id == 1 {
        payload
    } else {
        None
    }
}

fn compute_pts_ms(cluster_ts: u64, rel_ts: i16, timestamp_scale_ns: u64) -> u64 {
    let ticks = (cluster_ts as i64).saturating_add(rel_ts as i64).max(0) as u128;
    let ns = ticks.saturating_mul(timestamp_scale_ns as u128);
    (ns / 1_000_000) as u64
}
