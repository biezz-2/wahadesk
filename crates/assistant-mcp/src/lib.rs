use rand::RngCore;
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use wahadesk_assistant::{ApprovalRequest, AssistantToolRuntime, ToolDispatchOutcome};

/// F9-M01 & D7: Optional local-only MCP JSON-RPC server for external agents.
/// Security guarantees enforced in code:
/// 1. Binds STRICTLY to `127.0.0.1` (loopback only, never `0.0.0.0`).
/// 2. Requires a cryptographically random 256-bit Bearer token generated per start.
/// 3. Validates `Origin` header (rejects non-loopback browser origins to prevent DNS rebinding/CSRF).
/// 4. Default OFF (`FeatureFlags::assistant_mcp_server == false`).
/// 5. Shares the EXACT SAME `AssistantToolRuntime`, `SecurityPolicyEngine`, taint tracking,
///    and `ai_audit` log — and any write/tainted action ALWAYS emits an `ApprovalRequest`
///    to the WahaDesk UI (`approval_tx`), never silently executing!
pub struct LocalMcpServerConfig {
    pub port: u16,
    pub bearer_token: String,
    pub allowed_origins: Vec<String>,
}

impl LocalMcpServerConfig {
    pub fn generate_random(port: u16) -> Self {
        let mut bytes = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut bytes);
        let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        Self {
            port,
            bearer_token: token,
            allowed_origins: vec![
                "http://127.0.0.1".to_string(),
                "http://localhost".to_string(),
            ],
        }
    }
}

/// Validates HTTP `Origin` header (blocks cross-origin browser requests per F9-M01).
pub fn is_origin_allowed(origin: Option<&str>, allowed_prefixes: &[String]) -> bool {
    let Some(orig) = origin.map(str::trim).filter(|s| !s.is_empty()) else {
        // Non-browser local CLI MCP clients omit Origin header
        return true;
    };
    allowed_prefixes
        .iter()
        .any(|p| orig == p || orig.starts_with(&format!("{p}:")))
}

/// Constant-time string comparison for Bearer token verification.
pub fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub struct RunningLocalMcp {
    pub addr: SocketAddr,
    pub bearer_token: String,
    handle: tokio::task::JoinHandle<()>,
}

impl RunningLocalMcp {
    pub fn shutdown(self) {
        self.handle.abort();
    }
}

/// Spawns the loopback-only local MCP server (`127.0.0.1:<port>`).
pub async fn spawn_local_mcp_server(
    cfg: LocalMcpServerConfig,
    runtime: Arc<AssistantToolRuntime>,
    approval_tx: mpsc::UnboundedSender<ApprovalRequest>,
) -> std::io::Result<RunningLocalMcp> {
    let listener = TcpListener::bind(("127.0.0.1", cfg.port)).await?;
    let addr = listener.local_addr()?;
    let token = cfg.bearer_token.clone();
    let allowed_origins = cfg.allowed_origins.clone();

    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _peer)) = listener.accept().await else {
                break;
            };
            let rt = runtime.clone();
            let tok = token.clone();
            let origins = allowed_origins.clone();
            let ap_tx = approval_tx.clone();

            tokio::spawn(async move {
                let mut buf = vec![0u8; 65536];
                let Ok(n) = sock.read(&mut buf).await else {
                    return;
                };
                let raw = String::from_utf8_lossy(&buf[..n]);
                let (status, body) =
                    handle_http_mcp_request(&raw, &tok, &origins, &rt, &ap_tx).await;
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });

    Ok(RunningLocalMcp {
        addr,
        bearer_token: cfg.bearer_token,
        handle,
    })
}

async fn handle_http_mcp_request(
    raw: &str,
    expected_token: &str,
    allowed_origins: &[String],
    runtime: &AssistantToolRuntime,
    approval_tx: &mpsc::UnboundedSender<ApprovalRequest>,
) -> (&'static str, String) {
    let Some((head, body)) = raw.split_once("\r\n\r\n") else {
        return (
            "400 Bad Request",
            json!({"error":"invalid_http"}).to_string(),
        );
    };

    let mut auth_header: Option<&str> = None;
    let mut origin_header: Option<&str> = None;
    for line in head.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':') {
            let kl = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if kl == "authorization" {
                auth_header = Some(val);
            } else if kl == "origin" {
                origin_header = Some(val);
            }
        }
    }

    if !is_origin_allowed(origin_header, allowed_origins) {
        return (
            "403 Forbidden",
            json!({"error":"origin_not_allowed"}).to_string(),
        );
    }

    let provided = auth_header
        .and_then(|h| {
            h.strip_prefix("Bearer ")
                .or_else(|| h.strip_prefix("bearer "))
        })
        .unwrap_or("");
    if !constant_time_eq(provided, expected_token) {
        return (
            "401 Unauthorized",
            json!({"error":"invalid_bearer_token"}).to_string(),
        );
    }

    let rpc: Value = match serde_json::from_str(body.trim()) {
        Ok(v) => v,
        Err(e) => {
            return (
                "400 Bad Request",
                json!({"jsonrpc":"2.0","error":{"code":-32700,"message":e.to_string()}})
                    .to_string(),
            );
        }
    };
    let id = rpc.get("id").cloned().unwrap_or(Value::Null);
    let method = rpc.get("method").and_then(|v| v.as_str()).unwrap_or("");

    match method {
        "tools/list" => {
            let tools = runtime.policy.lock().await.active_tool_definitions();
            let payload: Vec<Value> = tools
                .into_iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "inputSchema": t.input_schema,
                    })
                })
                .collect();
            (
                "200 OK",
                json!({"jsonrpc":"2.0","id":id,"result":{"tools":payload}}).to_string(),
            )
        }
        "tools/call" => {
            let params = rpc.get("params").cloned().unwrap_or_else(|| json!({}));
            let tool_name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));

            match runtime.dispatch_tool(tool_name, args).await {
                ToolDispatchOutcome::Executed(text) => (
                    "200 OK",
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": { "content": [{ "type": "text", "text": text }] }
                    })
                    .to_string(),
                ),
                ToolDispatchOutcome::NeedsHumanApproval(req) => {
                    let req_id = req.id.clone();
                    let _ = approval_tx.send(*req);
                    (
                        "200 OK",
                        json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "status": "pending_ui_approval",
                                "approval_id": req_id,
                                "message": "Menunggu konfirmasi manusia di jendela WahaDesk."
                            }
                        })
                        .to_string(),
                    )
                }
                ToolDispatchOutcome::Denied(reason) => (
                    "200 OK",
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": -32001, "message": reason }
                    })
                    .to_string(),
                ),
            }
        }
        _ => (
            "200 OK",
            json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not found"}})
                .to_string(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::Mutex;
    use wahadesk_assistant::{ScopeKind, SecurityPolicyEngine, ToolMode};
    use wahadesk_storage::Storage;

    async fn send_raw_http(addr: SocketAddr, req: &str) -> String {
        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        stream.write_all(req.as_bytes()).await.unwrap();
        let mut resp = Vec::new();
        stream.read_to_end(&mut resp).await.unwrap();
        String::from_utf8_lossy(&resp).to_string()
    }

    #[tokio::test]
    async fn f9_m01_local_mcp_enforces_token_origin_and_ui_approval() {
        let storage = Storage::open_in_memory().await.unwrap();
        let mut pol = SecurityPolicyEngine::default();
        pol.assistant_enabled = true;
        pol.scope.kind = ScopeKind::AllChats;
        pol.set_tool_mode("send_message", ToolMode::Auto);
        // Mark session tainted -> even Auto send via MCP MUST route to WahaDesk UI approval!
        pol.mark_tainted(true);

        let rt = Arc::new(AssistantToolRuntime::new(
            "acc-1",
            "LocalMCP",
            "mcp-sess",
            storage,
            Arc::new(Mutex::new(pol)),
        ));
        let (ap_tx, mut ap_rx) = mpsc::unbounded_channel();
        let cfg = LocalMcpServerConfig::generate_random(0);
        let server = spawn_local_mcp_server(cfg, rt, ap_tx).await.unwrap();
        assert_eq!(server.addr.ip().to_string(), "127.0.0.1");

        // 1) Wrong bearer token -> 401
        let body = json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}).to_string();
        let r_unauth = send_raw_http(
            server.addr,
            &format!(
                "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer wrong\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            ),
        )
        .await;
        assert!(r_unauth.starts_with("HTTP/1.1 401"));

        // 2) Foreign browser Origin header -> 403
        let r_origin = send_raw_http(
            server.addr,
            &format!(
                "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: https://evil.example\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n{}",
                server.bearer_token,
                body.len(),
                body
            ),
        )
        .await;
        assert!(r_origin.starts_with("HTTP/1.1 403"));

        // 3) Valid token calling send_message on tainted session -> routed to WahaDesk UI approval (NOT executed!)
        let send_body = json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "send_message",
                "arguments": { "chat_id": "6280000000001@s.whatsapp.net", "body": "Halo uji" }
            }
        })
        .to_string();
        let r_send = send_raw_http(
            server.addr,
            &format!(
                "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n{}",
                server.bearer_token,
                send_body.len(),
                send_body
            ),
        )
        .await;
        assert!(r_send.contains("pending_ui_approval"));
        let pending = ap_rx
            .try_recv()
            .expect("approval request must reach WahaDesk UI");
        assert_eq!(pending.tool_name, "send_message");
        assert_eq!(pending.full_body, "Halo uji");

        server.shutdown();
    }
}
