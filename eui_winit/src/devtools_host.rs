//! 桌面端可选的本地 TCP / stdio DevTools 传输壳，将 `eui::devtools` 挂载到任意 `eui_winit` 应用。
//!
//! 默认完全关闭；仅在显式设置以下环境变量时启动后台线程：
//! - `EUI_DEVTOOLS_ADDR=127.0.0.1:9229`（仅接受 loopback 地址，逐行 JSON-RPC 2.0）
//! - `EUI_DEVTOOLS_STDIO=1`（从 stdin 读取 JSON-RPC 请求行，向 stdout 写回响应行）
//!
//! 后台线程绝不直接访问 `UiRuntime` 或窗口状态，仅通过 `mpsc` 通道投递请求并唤醒主循环
//! 在安全点（`Event::AboutToWait`）处理，每轮最多排空 32 条请求避免饥饿渲染。

use std::{
    io::{BufRead, BufReader, Write},
    net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs},
    sync::mpsc,
    thread,
    time::Duration,
};

use eui::devtools::handle_devtools_request;
use math::Vec2;

use crate::app::{EuiApplication, HostWaker};

const MAX_REQUESTS_PER_TURN: usize = 32;
const MAX_LINE_BYTES: usize = 1024 * 1024;
const REPLY_TIMEOUT: Duration = Duration::from_secs(10);

/// 桌面 DevTools 传输配置（默认全部关闭）。
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DevToolsConfig {
    /// 监听的 loopback TCP 地址（例如 `127.0.0.1:9229`）。
    pub tcp_addr: Option<String>,
    /// 是否启用 stdin/stdout 行分隔 JSON-RPC 传输。
    pub stdio: bool,
}

impl DevToolsConfig {
    /// 从环境变量读取配置；未显式设置时返回全关闭配置。
    pub fn from_env() -> Self {
        let tcp_addr = std::env::var("EUI_DEVTOOLS_ADDR")
            .ok()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        let stdio = std::env::var("EUI_DEVTOOLS_STDIO")
            .ok()
            .is_some_and(|value| matches!(value.trim(), "1" | "true" | "TRUE" | "yes"));
        Self { tcp_addr, stdio }
    }

    pub fn is_enabled(&self) -> bool {
        self.tcp_addr.is_some() || self.stdio
    }
}

struct PendingRequest {
    request_json: String,
    reply: mpsc::SyncSender<String>,
}

/// 持有 DevTools 请求接收端的主循环句柄；丢弃后后台线程自然停止发送。
pub struct DevToolsTransport {
    rx: mpsc::Receiver<PendingRequest>,
    tcp_local_addr: Option<SocketAddr>,
}

impl DevToolsTransport {
    /// 按配置启动可选的 TCP / stdio 传输；未启用时零线程零开销并返回 `Ok(None)`。
    pub fn start(config: &DevToolsConfig, wake: HostWaker) -> std::io::Result<Option<Self>> {
        if !config.is_enabled() {
            return Ok(None);
        }
        let (tx, rx) = mpsc::channel::<PendingRequest>();
        let mut tcp_local_addr = None;

        if let Some(addr_str) = &config.tcp_addr {
            let addr = resolve_loopback_addr(addr_str)?;
            let listener = TcpListener::bind(addr)?;
            let bound = listener.local_addr()?;
            tcp_local_addr = Some(bound);
            let tx_tcp = tx.clone();
            let wake_tcp = wake.clone();
            log::info!("EUI DevTools TCP listening on {bound}");
            thread::Builder::new()
                .name("eui-devtools-tcp".into())
                .spawn(move || accept_loop(listener, tx_tcp, wake_tcp))?;
        }

        if config.stdio {
            let tx_stdio = tx;
            log::info!("EUI DevTools stdio transport enabled");
            thread::Builder::new()
                .name("eui-devtools-stdio".into())
                .spawn(move || stdio_loop(tx_stdio, wake))?;
        }

        Ok(Some(Self { rx, tcp_local_addr }))
    }

    /// 若启用了 TCP 监听，返回实际绑定地址（便于 `127.0.0.1:0` 测试读取端口）。
    pub fn tcp_local_addr(&self) -> Option<SocketAddr> {
        self.tcp_local_addr
    }

    /// 在主循环安全点非阻塞处理排队请求（每轮最多 32 条）；若有请求执行则返回 `true`。
    pub fn drain<U: EuiApplication>(&self, app: &mut U, viewport: Vec2) -> bool {
        let mut handled = false;
        for _ in 0..MAX_REQUESTS_PER_TURN {
            let Ok(pending) = self.rx.try_recv() else {
                break;
            };
            let response = handle_devtools_request(app.runtime_mut(), viewport, &pending.request_json);
            let _ = pending.reply.send(response);
            handled = true;
        }
        handled
    }
}

fn resolve_loopback_addr(raw: &str) -> std::io::Result<SocketAddr> {
    let addr = raw
        .to_socket_addrs()?
        .find(|addr| addr.ip().is_loopback())
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("EUI DevTools TCP only allows loopback addresses, got '{raw}'"),
            )
        })?;
    Ok(addr)
}

fn dispatch_line(
    line: String,
    tx: &mpsc::Sender<PendingRequest>,
    wake: &HostWaker,
) -> Option<String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.len() > MAX_LINE_BYTES {
        return Some(
            r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"request exceeds 1 MiB limit"}}"#
                .to_owned(),
        );
    }
    let (reply_tx, reply_rx) = mpsc::sync_channel::<String>(1);
    if tx
        .send(PendingRequest {
            request_json: trimmed.to_owned(),
            reply: reply_tx,
        })
        .is_err()
    {
        return None;
    }
    wake();
    reply_rx.recv_timeout(REPLY_TIMEOUT).ok().or_else(|| {
        Some(
            r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32001,"message":"host main loop reply timed out"}}"#
                .to_owned(),
        )
    })
}

fn accept_loop(listener: TcpListener, tx: mpsc::Sender<PendingRequest>, wake: HostWaker) {
    for stream in listener.incoming() {
        let Ok(stream) = stream else {
            continue;
        };
        let tx_conn = tx.clone();
        let wake_conn = wake.clone();
        let _ = thread::Builder::new()
            .name("eui-devtools-conn".into())
            .spawn(move || handle_tcp_client(stream, tx_conn, wake_conn));
    }
}

fn handle_tcp_client(
    stream: TcpStream,
    tx: mpsc::Sender<PendingRequest>,
    wake: HostWaker,
) {
    let Ok(read_stream) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(read_stream);
    let mut writer = stream;
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                if let Some(reply) = dispatch_line(std::mem::take(&mut line), &tx, &wake) {
                    if writer.write_all(reply.as_bytes()).is_err()
                        || writer.write_all(b"\n").is_err()
                        || writer.flush().is_err()
                    {
                        break;
                    }
                }
            }
        }
    }
}

fn stdio_loop(tx: mpsc::Sender<PendingRequest>, wake: HostWaker) {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = stdout.lock();
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                if let Some(reply) = dispatch_line(std::mem::take(&mut line), &tx, &wake) {
                    if writer.write_all(reply.as_bytes()).is_err()
                        || writer.write_all(b"\n").is_err()
                        || writer.flush().is_err()
                    {
                        break;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    #[test]
    fn disabled_config_starts_no_transport_and_rejects_non_loopback() {
        let wake: HostWaker = Arc::new(|| {});
        assert!(DevToolsTransport::start(&DevToolsConfig::default(), wake).unwrap().is_none());
        assert!(resolve_loopback_addr("0.0.0.0:9229").is_err());
        assert!(resolve_loopback_addr("127.0.0.1:0").is_ok());
    }

    #[test]
    fn tcp_transport_roundtrips_json_rpc_request_and_triggers_wake() {
        let woke = Arc::new(AtomicBool::new(false));
        let woke_flag = Arc::clone(&woke);
        let wake: HostWaker = Arc::new(move || woke_flag.store(true, Ordering::SeqCst));
        let config = DevToolsConfig {
            tcp_addr: Some("127.0.0.1:0".into()),
            stdio: false,
        };
        let transport = DevToolsTransport::start(&config, wake)
            .unwrap()
            .expect("transport should start");
        let addr = transport.tcp_local_addr().unwrap();

        let client_handle = thread::spawn(move || {
            let mut stream = TcpStream::connect(addr).unwrap();
            stream
                .write_all(br#"{"jsonrpc":"2.0","id":42,"method":"ui.ping"}"#)
                .unwrap();
            stream.write_all(b"\n").unwrap();
            stream.flush().unwrap();
            let mut reply = String::new();
            BufReader::new(stream).read_line(&mut reply).unwrap();
            reply
        });

        // Wait briefly for the client thread to enqueue the request.
        for _ in 0..50 {
            if woke.load(Ordering::SeqCst) {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert!(woke.load(Ordering::SeqCst));

        struct DummyApp(eui::UiRuntime);
        impl EuiApplication for DummyApp {
            fn init() -> Self {
                Self(eui::UiRuntime::new(eui::UiScene::new(eui::Button::new("ok"))))
            }
            fn runtime(&self) -> &eui::UiRuntime {
                &self.0
            }
            fn runtime_mut(&mut self) -> &mut eui::UiRuntime {
                &mut self.0
            }
            fn process_frame(
                &mut self,
                frame: eui::UiFrame,
                _size: Vec2,
            ) -> crate::app::FrameOutput {
                crate::app::FrameOutput::new(frame.mesh, frame.mesh_changed)
            }
        }
        let mut app = DummyApp::init();
        assert!(transport.drain(&mut app, Vec2::new(320.0, 200.0)));

        let reply = client_handle.join().unwrap();
        assert!(reply.contains("\"id\":42"), "unexpected reply: {reply}");
        assert!(reply.contains("eui-devtools/v1"), "unexpected reply: {reply}");
    }
}
