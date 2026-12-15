//! 单实例锁与 instance.json 生命周期管理（零外部依赖，兼容 1.3.2 探测契约）。

use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Result;
use dafeiyu_core::paths::instance_path;
use serde_json::{json, Value};

/// 检测是否已有活跃的大肥鱼实例；若存活则唤醒其设置页并返回 true。
pub fn notify_existing_instance(data_dir: &Path) -> bool {
    let path = instance_path(data_dir);
    let Ok(raw) = fs::read_to_string(&path) else {
        return false;
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return false;
    };
    let Some(port) = val.get("port").and_then(|v| v.as_u64()).map(|p| p as u16) else {
        return false;
    };
    let Some(health_body) = http_request(port, "GET", "/health") else {
        return false;
    };
    if !health_body.contains("\"dafeiyu-desktop\"") {
        return false;
    }
    let _ = http_request(port, "POST", "/desktop/open-settings");
    true
}

fn http_request(port: u16, method: &str, path: &str) -> Option<String> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(450)).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(600)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(450)));
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).ok()?;
    let mut buf = String::new();
    let _ = stream.read_to_string(&mut buf);
    Some(buf)
}

pub struct InstanceGuard {
    path: PathBuf,
    pid: u32,
}

impl InstanceGuard {
    pub fn write(data_dir: &Path, port: u16) -> Result<Self> {
        let path = instance_path(data_dir);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let pid = std::process::id();
        let payload = serde_json::to_string_pretty(&json!({
            "port": port,
            "pid": pid,
            "runtime": "rust-hybrid"
        }))? + "\n";
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, payload)?;
        fs::rename(&tmp, &path)?;
        Ok(Self { path, pid })
    }
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        if let Ok(raw) = fs::read_to_string(&self.path) {
            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                if v.get("pid").and_then(|p| p.as_u64()) == Some(self.pid as u64) {
                    let _ = fs::remove_file(&self.path);
                }
            }
        }
    }
}
