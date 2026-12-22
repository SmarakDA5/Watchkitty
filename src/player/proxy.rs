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
/// Fetch large `googlevideo.com` streams in 2 MiB ranged chunks with keep-alive & 1-chunk prefetch
/// to avoid YouTube's single-stream throttling and eliminate mid-playback buffering stalls.
const CHUNK_SIZE: u64 = 2 * 1024 * 1024;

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

/// Loopback-only (`127.0.0.1`) chunked HTTP Range proxy backed by `reqwest` (`rustls-tls`).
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
            .pool_idle_timeout(std::time::Duration::from_secs(90))
            .pool_max_idle_per_host(16)
            .tcp_nodelay(true)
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
                        .worker_threads(3)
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

        debug!(addr = %addr, "Started loopback chunked reqwest stream proxy");
        Ok(Self { addr, state })
    }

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

pub fn should_proxy_url(url: &str) -> bool {
    url.contains("googlevideo.com/") || url.contains("youtube.com/api/timedtext")
}

async fn accept_loop(listener: TcpListener, state: Arc<Mutex<ProxyState>>) {
    loop {
        match listener.accept().await {
            Ok((socket, _)) => {
                let _ = socket.set_nodelay(true);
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

pub fn parse_range_start(range_header: Option<&str>) -> Option<(u64, Option<u64>)> {
    let hdr = range_header?.trim();
    let rest = hdr.strip_prefix("bytes=")?;
    let (start_s, end_s) = rest.split_once('-')?;
    let start = start_s.trim().parse::<u64>().ok()?;
    let end = if end_s.trim().is_empty() {
        None
    } else {
        end_s.trim().parse::<u64>().ok()
    };
    Some((start, end))
}

pub fn parse_content_range_total(header_val: &str) -> Option<(u64, u64, u64)> {
    // e.g. "bytes 0-2097151/12345678"
    let rest = header_val.trim().strip_prefix("bytes ")?;
    let (span, total_s) = rest.split_once('/')?;
    let (start_s, end_s) = span.split_once('-')?;
    let start = start_s.trim().parse::<u64>().ok()?;
    let end = end_s.trim().parse::<u64>().ok()?;
    let total = total_s.trim().parse::<u64>().ok()?;
    Some((start, end, total))
}

async fn fetch_with_retry(
    http: &reqwest::Client,
    url: &str,
    method: &str,
    ua: &str,
    referer: &str,
    range: Option<&str>,
    if_range: Option<&str>,
) -> Result<reqwest::Response, String> {
    let mut last_err = String::new();
    let backoffs_ms = [150u64, 350, 700, 0];
    for (attempt, delay_ms) in backoffs_ms.iter().enumerate() {
        let mut req = if method == "HEAD" {
            http.head(url)
        } else {
            http.get(url)
        };
        req = req.header("User-Agent", ua).header("Accept", "*/*");
        if attempt % 2 == 0 {
            req = req.header("Referer", referer);
        }
        if let Some(rng) = range {
            req = req.header("Range", rng);
        }
        if let Some(ir) = if_range {
            req = req.header("If-Range", ir);
        }

        match req.send().await {
            Ok(resp) => {
                let code = resp.status().as_u16();
                if (code == 403 || resp.status().is_server_error()) && *delay_ms > 0 {
                    debug!(attempt, status = code, "Retrying transient upstream response");
                    tokio::time::sleep(std::time::Duration::from_millis(*delay_ms)).await;
                    continue;
                }
                return Ok(resp);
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
    Err(last_err)
}

async fn fetch_chunk_bytes(
    http: reqwest::Client,
    url: String,
    ua: String,
    referer: String,
    start: u64,
    end: u64,
) -> Result<Vec<u8>, String> {
    let rng = format!("bytes={start}-{end}");
    let resp = fetch_with_retry(&http, &url, "GET", &ua, &referer, Some(&rng), None).await?;
    if !resp.status().is_success() && resp.status().as_u16() != 206 {
        return Err(format!("Chunk HTTP {}", resp.status()));
    }
    resp.bytes()
        .await
        .map(|b| b.to_vec())
        .map_err(|e| e.to_string())
}

async fn handle_client(stream: TcpStream, state: Arc<Mutex<ProxyState>>) -> Result<(), String> {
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

    // Anti-throttle fast path: for open-ended GET requests to googlevideo.com media streams,
    // fetch 2 MiB ranged chunks with 1-chunk background prefetch to avoid YouTube bandwidth throttling.
    let parsed_range = parse_range_start(range_header.as_deref());
    let use_chunked = method == "GET"
        && entry_url.contains("googlevideo.com/")
        && matches!(parsed_range, None | Some((_, None)));

    if use_chunked {
        let start = parsed_range.map(|(s, _)| s).unwrap_or(0);
        let first_end = start.saturating_add(CHUNK_SIZE - 1);
        let first_range = format!("bytes={start}-{first_end}");

        let resp = match fetch_with_retry(
            &http,
            &entry_url,
            "GET",
            &ua,
            &referer,
            Some(&first_range),
            if_range_header.as_deref(),
        )
        .await
        {
            Ok(r) => r,
            Err(e) => {
                let body = format!("Upstream proxy error: {e}");
                let hdr = format!(
                    "HTTP/1.1 502 Bad Gateway\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = write_half.write_all(hdr.as_bytes()).await;
                let _ = write_half.write_all(body.as_bytes()).await;
                return Err(e);
            }
        };

        let content_range_info = resp
            .headers()
            .get("content-range")
            .and_then(|v| v.to_str().ok())
            .and_then(parse_content_range_total);
        let content_type = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("application/octet-stream")
            .to_string();

        if let (Some((_cs, ce, total)), 206) = (content_range_info, resp.status().as_u16()) {
            let remaining = total.saturating_sub(start);
            let status_line = if parsed_range.is_some() {
                format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{}/{total}\r\n",
                    total.saturating_sub(1)
                )
            } else {
                "HTTP/1.1 200 OK\r\n".to_string()
            };
            let head = format!(
                "{status_line}Content-Type: {content_type}\r\nContent-Length: {remaining}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n"
            );
            write_half
                .write_all(head.as_bytes())
                .await
                .map_err(|e| e.to_string())?;

            // Immediately kick off prefetch for chunk 2 while streaming chunk 1 directly to libmpv.
            let mut next_start = ce.saturating_add(1);
            let mut prefetch = if next_start < total {
                let pe = (next_start + CHUNK_SIZE - 1).min(total - 1);
                next_start = pe + 1;
                Some(tokio::spawn(fetch_chunk_bytes(
                    http.clone(),
                    entry_url.clone(),
                    ua.clone(),
                    referer.clone(),
                    ce + 1,
                    pe,
                )))
            } else {
                None
            };

            let mut first_stream = resp.bytes_stream();
            while let Some(chunk_res) = first_stream.next().await {
                let chunk = chunk_res.map_err(|e| e.to_string())?;
                if write_half.write_all(&chunk).await.is_err() {
                    if let Some(h) = prefetch {
                        h.abort();
                    }
                    return Ok(());
                }
            }

            while let Some(handle) = prefetch.take() {
                // Start prefetching the chunk after this one concurrently.
                let next_prefetch = if next_start < total {
                    let ps = next_start;
                    let pe = (ps + CHUNK_SIZE - 1).min(total - 1);
                    next_start = pe + 1;
                    Some(tokio::spawn(fetch_chunk_bytes(
                        http.clone(),
                        entry_url.clone(),
                        ua.clone(),
                        referer.clone(),
                        ps,
                        pe,
                    )))
                } else {
                    None
                };

                match handle.await {
                    Ok(Ok(bytes)) => {
                        if write_half.write_all(&bytes).await.is_err() {
                            if let Some(np) = next_prefetch {
                                np.abort();
                            }
                            return Ok(());
                        }
                    }
                    Ok(Err(e)) => {
                        if let Some(np) = next_prefetch {
                            np.abort();
                        }
                        warn!(error = %e, "Chunked proxy prefetch failed");
                        return Err(e);
                    }
                    Err(e) => {
                        if let Some(np) = next_prefetch {
                            np.abort();
                        }
                        return Err(e.to_string());
                    }
                }
                prefetch = next_prefetch;
            }
            let _ = write_half.shutdown().await;
            return Ok(());
        }

        // Upstream didn't return 206 + Content-Range; stream the single response straight through.
        let status = resp.status();
        let reason = status.canonical_reason().unwrap_or("OK");
        let mut response_head = format!("HTTP/1.1 {} {}\r\n", status.as_u16(), reason);
        let mut has_len = false;
        for (name, value) in resp.headers() {
            let lower = name.as_str().to_ascii_lowercase();
            if matches!(
                lower.as_str(),
                "content-type" | "content-length" | "content-range" | "accept-ranges" | "etag" | "last-modified"
            ) {
                if let Ok(vs) = value.to_str() {
                    if lower == "content-length" {
                        has_len = true;
                    }
                    response_head.push_str(&format!("{}: {}\r\n", name.as_str(), vs));
                }
            }
        }
        if !has_len {
            if let Some(len) = resp.content_length() {
                response_head.push_str(&format!("Content-Length: {len}\r\n"));
            }
        }
        response_head.push_str("Connection: close\r\n\r\n");
        write_half
            .write_all(response_head.as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        let mut s = resp.bytes_stream();
        while let Some(c) = s.next().await {
            let chunk = c.map_err(|e| e.to_string())?;
            if write_half.write_all(&chunk).await.is_err() {
                break;
            }
        }
        let _ = write_half.shutdown().await;
        return Ok(());
    }

    // Standard pass-through (bounded Range requests, HEAD, timedtext subtitles, etc.)
    let resp = match fetch_with_retry(
        &http,
        &entry_url,
        &method,
        &ua,
        &referer,
        range_header.as_deref(),
        if_range_header.as_deref(),
    )
    .await
    {
        Ok(r) => r,
        Err(e) => {
            let body = format!("Upstream proxy error: {e}");
            let hdr = format!(
                "HTTP/1.1 502 Bad Gateway\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = write_half.write_all(hdr.as_bytes()).await;
            let _ = write_half.write_all(body.as_bytes()).await;
            return Err(e);
        }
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
            break;
        }
    }
    let _ = write_half.shutdown().await;
    Ok(())
}
