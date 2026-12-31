//! Explicit durable server configuration and process-local listener status.
use crate::sync;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::{net::SocketAddr, path::PathBuf};

#[derive(Clone, Debug, Default, Serialize)]
pub struct ServerStatus {
    pub configured_addr: Option<String>,
    pub listening_addr: Option<String>,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct ServerRuntime {
    listener: Option<sync::RunningServer>,
    configured_addr: Option<String>,
    error: Option<String>,
}

fn parse_address(address: &str) -> Result<SocketAddr, String> {
    let addr: SocketAddr = address.trim().parse().map_err(|_|
        "Địa chỉ máy chủ không hợp lệ; hãy nhập dạng IP:cổng trên mạng Tailscale/LAN.".to_string())?;
    if addr.ip().is_unspecified() {
        return Err("Hãy chọn địa chỉ Tailscale/LAN cụ thể; không nghe trên mọi giao diện.".into());
    }
    Ok(addr)
}

impl ServerRuntime {
    /// Startup errors are status, never a desktop setup failure.
    pub fn autostart(db: &Connection, path: PathBuf) -> Self {
        let mut runtime = Self::default();
        let result = (|| -> Result<(), String> {
            let role: Option<String> = db.query_row(
                "SELECT value FROM sync_state WHERE key='machine_role'", [], |r| r.get(0))
                .optional().map_err(|e| e.to_string())?;
            if role.as_deref() != Some("server") { return Ok(()); }
            runtime.configured_addr = db.query_row(
                "SELECT value FROM sync_state WHERE key='server_bind_addr'", [], |r| r.get(0))
                .optional().map_err(|e| e.to_string())?;
            let address = runtime.configured_addr.as_deref().ok_or("Thiếu địa chỉ máy chủ đã lưu.")?;
            runtime.listener = Some(sync::start_server(parse_address(address)?, path).map_err(|e| e.to_string())?);
            Ok(())
        })();
        if let Err(error) = result {
            runtime.error = Some(format!("Không tự mở được máy chủ đồng bộ: {error}. Vẫn dùng offline được; hãy kiểm tra địa chỉ/cổng rồi bấm mở lại."));
        }
        runtime
    }

    pub fn status(&self) -> ServerStatus {
        let running = self.listener.as_ref().filter(|s| s.is_running());
        ServerStatus {
            configured_addr: self.configured_addr.clone(),
            listening_addr: running.map(|s| s.addr.to_string()),
            error: if self.listener.is_some() && running.is_none() {
                Some("Máy chủ đồng bộ đã dừng; vẫn dùng offline được, hãy bấm mở lại.".into())
            } else { self.error.clone() },
        }
    }

    /// Persist only after a successful bind; serialize UI retries with the runtime mutex.
    pub fn start(&mut self, db: &Connection, path: PathBuf, address: &str) -> Result<String, String> {
        let result = (|| -> Result<String, String> {
            let addr = parse_address(address)?;
            if let Some(active) = self.listener.as_ref().filter(|s| s.is_running()) {
                if active.addr == addr { self.error = None; return Ok(active.addr.to_string()); }
                return Err(format!("Máy chủ đã chạy tại {}; không mở thêm máy chủ tại địa chỉ khác.", active.addr));
            }
            self.listener = None;
            let listener = sync::start_server(addr, path).map_err(|e| e.to_string())?;
            // Port zero is useful for tests; retain its actual bound port for restart.
            let bound = listener.addr.to_string();
            let tx = db.unchecked_transaction().map_err(|e| e.to_string())?;
            for (key, value) in [("machine_role", "server"), ("server_bind_addr", bound.as_str())] {
                tx.execute("INSERT INTO sync_state(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                    params![key, value]).map_err(|e| e.to_string())?;
            }
            tx.commit().map_err(|e| e.to_string())?;
            self.configured_addr = Some(bound.clone());
            self.listener = Some(listener);
            self.error = None;
            Ok(bound)
        })();
        result.map_err(|error| {
            let message = format!("Không mở được máy chủ đồng bộ: {error}. Vẫn dùng offline được.");
            self.error = Some(message.clone());
            message
        })
    }
}
