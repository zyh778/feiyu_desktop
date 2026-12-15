//! 独立后台动画解码线程：按时间戳流式解帧、低内存占用并支持无缝切动作。

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{bounded, Receiver, Sender, TryRecvError};
use tracing::warn;

use crate::{demux_webm, RgbaFrame, Vp9AlphaDecoder};

#[derive(Debug, Clone)]
pub struct PlayRequest {
    pub id: u64,
    pub path: PathBuf,
    pub looping: bool,
}

#[derive(Debug, Clone)]
pub enum PlaybackEvent {
    FrameReady(u64),
    Ended(u64),
    Error { id: u64, message: String },
}

enum PlayerCmd {
    Play(PlayRequest),
    Shutdown,
}

/// 动画播放句柄：主线程通过它发送切动作命令并零拷贝读取最新解码帧。
pub struct PlayerHandle {
    cmd_tx: Sender<PlayerCmd>,
    event_rx: Receiver<PlaybackEvent>,
    latest_frame: Arc<Mutex<Option<(u64, Arc<RgbaFrame>)>>>,
    worker: Option<JoinHandle<()>>,
}

impl PlayerHandle {
    pub fn spawn(on_frame: impl Fn(PlaybackEvent) + Send + 'static) -> Self {
        let (cmd_tx, cmd_rx) = bounded::<PlayerCmd>(16);
        let (event_tx, event_rx) = bounded::<PlaybackEvent>(64);
        let latest_frame = Arc::new(Mutex::new(None));
        let shared = Arc::clone(&latest_frame);

        let worker = thread::Builder::new()
            .name("dafeiyu-video".to_string())
            .spawn(move || run_decode_loop(cmd_rx, event_tx, shared, on_frame))
            .expect("spawn video decode thread");

        Self {
            cmd_tx,
            event_rx,
            latest_frame,
            worker: Some(worker),
        }
    }

    pub fn play(&self, req: PlayRequest) {
        let _ = self.cmd_tx.send(PlayerCmd::Play(req));
    }

    pub fn latest_frame(&self) -> Option<(u64, Arc<RgbaFrame>)> {
        self.latest_frame.lock().ok()?.clone()
    }

    pub fn try_recv_event(&self) -> Option<PlaybackEvent> {
        self.event_rx.try_recv().ok()
    }
}

impl Drop for PlayerHandle {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(PlayerCmd::Shutdown);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

fn run_decode_loop(
    cmd_rx: Receiver<PlayerCmd>,
    event_tx: Sender<PlaybackEvent>,
    latest_frame: Arc<Mutex<Option<(u64, Arc<RgbaFrame>)>>>,
    on_frame: impl Fn(PlaybackEvent),
) {
    let mut pending: Option<PlayRequest> = None;

    loop {
        let req = match pending.take() {
            Some(req) => req,
            None => match cmd_rx.recv() {
                Ok(PlayerCmd::Play(req)) => req,
                Ok(PlayerCmd::Shutdown) | Err(_) => return,
            },
        };

        let bytes = match fs::read(&req.path) {
            Ok(b) => b,
            Err(err) => {
                let ev = PlaybackEvent::Error {
                    id: req.id,
                    message: format!("读取动画失败：{} ({err})", req.path.display()),
                };
                warn!("{}", format!("{ev:?}"));
                let _ = event_tx.try_send(ev.clone());
                on_frame(ev);
                continue;
            }
        };

        let clip = match demux_webm(&bytes) {
            Ok(c) => c,
            Err(err) => {
                let ev = PlaybackEvent::Error {
                    id: req.id,
                    message: format!("拆包动画失败：{} ({err:#})", req.path.display()),
                };
                warn!("{}", format!("{ev:?}"));
                let _ = event_tx.try_send(ev.clone());
                on_frame(ev);
                continue;
            }
        };

        'playback: loop {
            let mut dec = Vp9AlphaDecoder::new();
            let started = Instant::now();
            let first_pts = clip.packets.first().map(|p| p.pts_ms).unwrap_or(0);

            for packet in &clip.packets {
                // 优先响应新的切动作命令，做到零延迟响应点击/拖拽/切换。
                match cmd_rx.try_recv() {
                    Ok(PlayerCmd::Play(next)) => {
                        pending = Some(next);
                        break 'playback;
                    }
                    Ok(PlayerCmd::Shutdown) | Err(TryRecvError::Disconnected) => return,
                    Err(TryRecvError::Empty) => {}
                }

                let decoded = match dec.decode_packet(packet) {
                    Ok(frames) => frames,
                    Err(err) => {
                        let ev = PlaybackEvent::Error {
                            id: req.id,
                            message: format!("解码帧失败：{err:#}"),
                        };
                        let _ = event_tx.try_send(ev.clone());
                        on_frame(ev);
                        break 'playback;
                    }
                };

                for frame in decoded {
                    let target_ms = frame.pts_ms.saturating_sub(first_pts);
                    let elapsed = started.elapsed();
                    let target = Duration::from_millis(target_ms);
                    if target > elapsed {
                        let wait = target - elapsed;
                        match cmd_rx.recv_timeout(wait) {
                            Ok(PlayerCmd::Play(next)) => {
                                pending = Some(next);
                                break 'playback;
                            }
                            Ok(PlayerCmd::Shutdown) => return,
                            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => return,
                            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
                        }
                    }

                    if let Ok(mut slot) = latest_frame.lock() {
                        *slot = Some((req.id, Arc::new(frame)));
                    }
                    let ev = PlaybackEvent::FrameReady(req.id);
                    let _ = event_tx.try_send(ev.clone());
                    on_frame(ev);
                }
            }

            if !req.looping {
                let ev = PlaybackEvent::Ended(req.id);
                let _ = event_tx.try_send(ev.clone());
                on_frame(ev);
                break 'playback;
            }
        }
    }
}
