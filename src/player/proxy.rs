use futures_util::StreamExt;
use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Handle;
use tracing::{debug, warn};

const MAX_REGISTERED_URLS: usize = 64;
const DEFAULT_UPSTREAM_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15";
const DEFAULT_REFERER: &str = "https://www.youtube.com/";

struct ProxyEntry {
    url: String,
    user_agent: String,
    referrer: String,
}

struct ProxyState {
    entries: HashMap<String, ProxyEntry>,
    order: VecDeque<String>,
    http: reqwest::Client,
}

/// Loopback-only (`127.0.0.1`) HTTP Range proxy backed by `reqwest` (`rustls-tls`).
///
/// Why: `libmpv`'s built-in `curl`/lavf HTTP client intermittently receives `HTTP error 403`
/// from `googlevideo.com` on signed URLs (especially IPv6-bound `VISIONOS` URLs) where
/// `reqwest` reliably receives `200`/`206 Partial Content` on the exact same URL.
#[derive(Clone)]
pub struct LocalStreamProxy {
    addr: SocketAddr,
    state: Arc<Mutex<ProxyState>>,
}

impl LocalStreamProxy {
    pub fn start(runtime_hint: Option<Handle>) -> Result<Self, String> {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::limited(10))
            .connect_timeout(std::time::Duration::from_secs(12))
            .pool_max_idle_per_host(8)
            .build()
            .map_err(|e| format!("Failed creating proxy reqwest client: {e}"))?;

        let state = Arc::new(Mutex::new(ProxyState {
            entries: HashMap::new(),
            order: VecDeque::new(),
            http,
        }));

        let std_listener = std::net::TcpListener::bind("127.0.0.1:0")
            .map_err(|e| format!("Failed binding loopback stream proxy: {e}"))?;
        std_listener
            .set_nonblocking(true)
            .map_err(|e| format!("Failed setting proxy socket nonblocking: {e}"))?;
        let addr = std_listener
            .local_addr()
            .map_err(|e| format!("Failed reading proxy local addr: {e}"))?;

        let state_bg = Arc::clone(&state);
        if let Some(handle) = runtime_hint.or_else(|| Handle::try_current().ok()) {
            handle.spawn(async move {
                if let Ok(listener) = TcpListener::from_std(std_listener) {
                    accept_loop(listener, state_bg).await;
                } else {
                    warn!("LocalStreamProxy failed converting std TcpListener");
                }
            });
        } else {
            std::thread::Builder::new()
                .name("watchkitty-stream-proxy".to_string())
                .spawn(move || {
                    let rt = match tokio::runtime::Builder::new_multi_thread()
                        .worker_threads(2)
                        .enable_all()
                        .build()
                    {
                        Ok(r) => r,
                        Err(e) => {
                            warn!(error = %e, "LocalStreamProxy Tokio runtime failed");
                            return;
                        }
                    };
                    rt.block_on(async move {
                        if let Ok(listener) = TcpListener::from_std(std_listener) {
                            accept_loop(listener, state_bg).await;
                        }
                    });
                })
                .map_err(|e| format!("Failed spawning proxy thread: {e}"))?;
        }

        debug!(addr = %addr, "Started loopback reqwest stream proxy");
        Ok(Self { addr, state })
    }

    /// Register an upstream URL and return a local `http://127.0.0.1:<port>/stream/<id>` URL.
    /// Non-HTTP URLs and already-local URLs are returned unchanged.
    pub fn register_url(
        &self,
        upstream_url: &str,
        user_agent: Option<&str>,
        referrer: Option<&str>,
    ) -> String {
        if !(upstream_url.starts_with("https://") || upstream_url.starts_with("http://")) {
            return upstream_url.to_string();
        }
        if upstream_url.starts_with("http://127.0.0.1:") {
            return upstream_url.to_string();
        }

        let token = uuid::Uuid::new_v4().simple().to_string();
        let entry = ProxyEntry {
            url: upstream_url.to_string(),
            user_agent: user_agent
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(DEFAULT_UPSTREAM_UA)
                .to_string(),
            referrer: referrer
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(DEFAULT_REFERER)
                .to_string(),
        };

        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.entries.insert(token.clone(), entry);
        st.order.push_back(token.clone());
        while st.order.len() > MAX_REGISTERED_URLS {
            if let Some(old) = st.order.pop_front() {
                st.entries.remove(&old);
            }
        }

        format!("http://{}/stream/{token}", self.addr)
    }
}

/// True for Google/YouTube media CDN URLs that benefit most from the `reqwest` proxy.
pub fn should_proxy_url(url: &str) -> bool {
    url.contains("googlevideo.com/") || url.contains("youtube.com/api/timedtext")
}

async fn accept_loop(listener: TcpListener, state: Arc<Mutex<ProxyState>>) {
    loop {
        match listener.accept().await {
            Ok((socket, _)) => {
                let st = Arc::clone(&state);
                tokio::spawn(async move {
                    if let Err(e) = handle_client(socket, st).await {
                        debug!(error = %e, "Proxy client stream ended");
                    }
                });
            }
            Err(e) => {
                warn!(error = %e, "LocalStreamProxy accept error");
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        }
    }
}

async fn handle_client(
    stream: TcpStream,
    state: Arc<Mutex<ProxyState>>,
) -> Result<(), String> {
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);

    let mut req_line = String::new();
    let n = reader
        .read_line(&mut req_line)
        .await
        .map_err(|e| e.to_string())?;
    if n == 0 {
        return Ok(());
    }
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_ascii_uppercase();
    let path = parts.next().unwrap_or("/");

    let mut range_header: Option<String> = None;
    let mut if_range_header: Option<String> = None;
    loop {
        let mut line = String::new();
        let bytes = reader
            .read_line(&mut line)
            .await
            .map_err(|e| e.to_string())?;
        if bytes == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let kl = k.trim().to_ascii_lowercase();
            let vt = v.trim();
            if kl == "range" {
                range_header = Some(vt.to_string());
            } else if kl == "if-range" {
                if_range_header = Some(vt.to_string());
            }
        }
    }

    let token = path
        .strip_prefix("/stream/")
        .map(|s| s.split('?').next().unwrap_or(s))
        .unwrap_or("");
    let entry_opt = {
        let st = state.lock().unwrap_or_else(|e| e.into_inner());
        st.entries.get(token).map(|entry| {
            (
                entry.url.clone(),
                entry.user_agent.clone(),
                entry.referrer.clone(),
                st.http.clone(),
            )
        })
    };
    let Some((entry_url, ua, referer, http)) = entry_opt else {
        let _ = write_half
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await;
        return Ok(());
    };

    // Retry transient upstream 403/5xx from googlevideo edge nodes (CDN token propagation delay).
    let mut upstream_resp = None;
    let mut last_err = String::new();
    let backoffs_ms = [150u64, 350, 700, 0];
    for (attempt, delay_ms) in backoffs_ms.iter().enumerate() {
        let mut req = if method == "HEAD" {
            http.head(&entry_url)
        } else {
            http.get(&entry_url)
        };
        req = req.header("User-Agent", &ua).header("Accept", "*/*");
        if attempt % 2 == 0 {
            req = req.header("Referer", &referer);
        }
        if let Some(ref rng) = range_header {
            req = req.header("Range", rng);
        } else if method == "GET" && attempt > 0 {
            req = req.header("Range", "bytes=0-");
        }
        if let Some(ref ir) = if_range_header {
            req = req.header("If-Range", ir);
        }

        match req.send().await {
            Ok(resp) => {
                let code = resp.status().as_u16();
                debug!(
                    attempt,
                    method = %method,
                    range = ?range_header,
                    status = %resp.status(),
                    "Proxy upstream response"
                );
                if (code == 403 || resp.status().is_server_error()) && *delay_ms > 0 {
                    tokio::time::sleep(std::time::Duration::from_millis(*delay_ms)).await;
                    continue;
                }
                upstream_resp = Some(resp);
                break;
            }
            Err(e) => {
                last_err = e.to_string();
                if *delay_ms > 0 {
                    tokio::time::sleep(std::time::Duration::from_millis(*delay_ms)).await;
                    continue;
                }
            }
        }
    }

    let Some(resp) = upstream_resp else {
        let body = format!("Upstream proxy error: {last_err}");
        let hdr = format!(
            "HTTP/1.1 502 Bad Gateway\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = write_half.write_all(hdr.as_bytes()).await;
        let _ = write_half.write_all(body.as_bytes()).await;
        return Err(last_err);
    };

    let status = resp.status();
    let reason = status.canonical_reason().unwrap_or("OK");
    let mut response_head = format!("HTTP/1.1 {} {}\r\n", status.as_u16(), reason);
    let mut has_content_length = false;
    for (name, value) in resp.headers() {
        let lower = name.as_str().to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "content-type" | "content-length" | "content-range" | "accept-ranges" | "etag" | "last-modified"
        ) {
            if let Ok(vs) = value.to_str() {
                if lower == "content-length" {
                    has_content_length = true;
                }
                response_head.push_str(&format!("{}: {}\r\n", name.as_str(), vs));
            }
        }
    }
    if !has_content_length {
        if let Some(len) = resp.content_length() {
            response_head.push_str(&format!("Content-Length: {len}\r\n"));
        }
    }
    response_head.push_str("Connection: close\r\n\r\n");

    write_half
        .write_all(response_head.as_bytes())
        .await
        .map_err(|e| e.to_string())?;

    if method == "HEAD" {
        return Ok(());
    }

    let mut stream = resp.bytes_stream();
    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res.map_err(|e| e.to_string())?;
        if write_half.write_all(&chunk).await.is_err() {
            break; // libmpv closed range socket (e.g. seek/stop) — normal.
        }
    }
    let _ = write_half.shutdown().await;
    Ok(())
}
