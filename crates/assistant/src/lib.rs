pub mod agent;
pub mod provider;

pub use agent::{
    map_reduce_chat_summaries, run_agent_loop, stream_turn_with_retry, AgentLoopConfig,
    AgentRunResult, ExecutedToolStep, ToolExecutor, MAX_AGENT_STEPS,
};
pub use provider::{
    build_provider, load_provider_api_key, store_provider_api_key, test_provider_connection,
    validate_provider_url, AnthropicProvider, BoxFuture, ChatMessage, ChatRole,
    ConnectionCheckReport, OpenAiProvider, Provider, ProviderConfig, ProviderError, ProviderKind,
    ProviderSecret, StreamDelta, ToolCallRequest, ToolDefinition, TurnRequest, TurnResponse,
    ANTHROPIC_API_VERSION,
};

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::sync::mpsc;

    /// Spawns a local mock HTTP server replying with a sequence of raw HTTP responses
    /// while capturing incoming request headers/bodies for strict protocol assertions (F8-08).
    async fn spawn_mock_http_server(
        responses: Vec<String>,
    ) -> (String, Arc<tokio::sync::Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let captured = Arc::new(tokio::sync::Mutex::new(Vec::new()));
        let cap_bg = captured.clone();

        tokio::spawn(async move {
            for resp_raw in responses {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 65536];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req_str = String::from_utf8_lossy(&buf[..n]).to_string();
                cap_bg.lock().await.push(req_str);
                let _ = sock.write_all(resp_raw.as_bytes()).await;
                let _ = sock.shutdown().await;
            }
        });

        (format!("http://127.0.0.1:{}", addr.port()), captured)
    }

    fn sse_http_ok(body: &str) -> String {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        )
    }

    fn http_status(code: u16, reason: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        )
    }

    struct CountingExecutor {
        calls: Arc<AtomicUsize>,
    }

    impl ToolExecutor for CountingExecutor {
        fn execute<'a>(
            &'a self,
            name: &'a str,
            args: Value,
        ) -> BoxFuture<'a, Result<String, String>> {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::SeqCst);
                Ok(
                    json!({ "tool": name, "echo": args, "result": "2 chat belum dibaca" })
                        .to_string(),
                )
            })
        }
    }

    #[test]
    fn f8_07_url_policy_enforces_https_except_localhost() {
        assert!(validate_provider_url("https://api.openai.com/v1").is_ok());
        assert!(validate_provider_url("https://api.anthropic.com").is_ok());
        assert!(validate_provider_url("http://127.0.0.1:11434/v1").is_ok());
        assert!(validate_provider_url("http://localhost:1234/v1").is_ok());
        assert!(matches!(
            validate_provider_url("http://api.openai.com/v1"),
            Err(ProviderError::InsecureUrl)
        ));
        assert!(matches!(
            validate_provider_url("ftp://example.com"),
            Err(ProviderError::InvalidUrl(_))
        ));
    }

    #[test]
    fn f8_04_provider_secret_never_leaks_in_debug_or_display() {
        let sec = ProviderSecret::new("sk-ant-super-secret-value-99999");
        let dbg = format!("{sec:?}");
        let disp = format!("{sec}");
        assert!(!dbg.contains("super-secret-value"));
        assert!(!disp.contains("super-secret-value"));
    }

    #[test]
    fn f8_02_resolved_endpoint_urls_match_spec() {
        let oa = ProviderConfig {
            id: "p1".into(),
            name: "OpenAI".into(),
            kind: ProviderKind::OpenAi,
            base_url: "https://api.openai.com/v1/".into(),
            model: "gpt-4o-mini".into(),
            secret_ref: "ref-1".into(),
            max_tokens: None,
            timeout_secs: 30,
            consented_at: None,
        };
        assert_eq!(
            oa.resolved_endpoint_url().unwrap(),
            "https://api.openai.com/v1/chat/completions"
        );

        let an = ProviderConfig {
            id: "p2".into(),
            name: "Anthropic".into(),
            kind: ProviderKind::Anthropic,
            base_url: "https://api.anthropic.com".into(),
            model: "claude-sonnet-4-6".into(),
            secret_ref: "ref-2".into(),
            max_tokens: Some(1024),
            timeout_secs: 30,
            consented_at: None,
        };
        assert_eq!(
            an.resolved_endpoint_url().unwrap(),
            "https://api.anthropic.com/v1/messages"
        );
    }

    #[tokio::test]
    async fn gerbang_f8_openai_stream_tool_call_and_roundtrip() {
        // Step 1: stream chunked tool_calls; Step 2: stream final text after receiving role=tool result
        let sse_step1 = concat!(
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_1\",\"type\":\"function\",\"function\":{\"name\":\"get_unread\",\"arguments\":\"{\\\"lim\"}}]},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"it\\\":5}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\n",
            "data: [DONE]\n\n"
        );
        let sse_step2 = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Ringkasan: \"},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"2 chat belum dibaca.\"},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n"
        );

        let (base, captured) =
            spawn_mock_http_server(vec![sse_http_ok(sse_step1), sse_http_ok(sse_step2)]).await;

        let cfg = ProviderConfig {
            id: "oa".into(),
            name: "Mock OpenAI".into(),
            kind: ProviderKind::OpenAi,
            base_url: format!("{base}/v1"),
            model: "test-model".into(),
            secret_ref: "ref-oa".into(),
            max_tokens: None,
            timeout_secs: 15,
            consented_at: Some(1),
        };
        let provider = OpenAiProvider::new(cfg, ProviderSecret::new("sk-test-oa")).unwrap();
        let exec_calls = Arc::new(AtomicUsize::new(0));
        let executor = CountingExecutor {
            calls: exec_calls.clone(),
        };
        let (tx, mut rx) = mpsc::unbounded_channel();
        let cancel = Arc::new(AtomicBool::new(false));

        let res = run_agent_loop(
            &provider,
            &executor,
            vec![ChatMessage::user("Apa yang belum dibaca?")],
            vec![ToolDefinition {
                name: "get_unread".into(),
                description: "Ambil chat belum dibaca".into(),
                input_schema: json!({"type":"object","properties":{"limit":{"type":"integer"}}}),
            }],
            &AgentLoopConfig::default(),
            Some(tx),
            cancel,
        )
        .await
        .unwrap();

        assert_eq!(res.steps_taken, 2);
        assert_eq!(exec_calls.load(Ordering::SeqCst), 1);
        assert_eq!(res.final_text, "Ringkasan: 2 chat belum dibaca.");

        // Verify streaming deltas arrived
        let mut streamed = String::new();
        while let Ok(d) = rx.try_recv() {
            if let StreamDelta::Text(t) = d {
                streamed.push_str(&t);
            }
        }
        assert_eq!(streamed, "Ringkasan: 2 chat belum dibaca.");

        // Verify exact OpenAI headers & tool result schema on step 2
        let reqs = captured.lock().await;
        assert_eq!(reqs.len(), 2);
        assert!(reqs[0]
            .to_ascii_lowercase()
            .contains("authorization: bearer sk-test-oa"));
        assert!(reqs[0].contains("/v1/chat/completions"));
        assert!(reqs[1].contains("\"role\":\"tool\""));
        assert!(reqs[1].contains("\"tool_call_id\":\"call_1\""));
    }

    #[tokio::test]
    async fn gerbang_f8_anthropic_stream_tool_use_and_roundtrip() {
        let sse_step1 = concat!(
            "event: content_block_start\n",
            "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_99\",\"name\":\"get_unread\",\"input\":{}}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"limit\\\":\"}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"10}\"}}\n\n",
            "event: message_delta\n",
            "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\"}}\n\n",
            "event: message_stop\n",
            "data: {\"type\":\"message_stop\"}\n\n"
        );
        let sse_step2 = concat!(
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Halo dari \"}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Anthropic!\"}}\n\n",
            "event: message_delta\n",
            "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"}}\n\n"
        );

        let (base, captured) =
            spawn_mock_http_server(vec![sse_http_ok(sse_step1), sse_http_ok(sse_step2)]).await;

        let cfg = ProviderConfig {
            id: "an".into(),
            name: "Mock Anthropic".into(),
            kind: ProviderKind::Anthropic,
            base_url: base,
            model: "claude-test".into(),
            secret_ref: "ref-an".into(),
            max_tokens: Some(512),
            timeout_secs: 15,
            consented_at: Some(1),
        };
        let provider = AnthropicProvider::new(cfg, ProviderSecret::new("sk-ant-test")).unwrap();
        let exec_calls = Arc::new(AtomicUsize::new(0));
        let executor = CountingExecutor {
            calls: exec_calls.clone(),
        };

        let res = run_agent_loop(
            &provider,
            &executor,
            vec![
                ChatMessage::system("Asisten pribadi"),
                ChatMessage::user("Cek pesan"),
            ],
            vec![ToolDefinition {
                name: "get_unread".into(),
                description: "Ambil belum dibaca".into(),
                input_schema: json!({"type":"object"}),
            }],
            &AgentLoopConfig::default(),
            None,
            Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap();

        assert_eq!(res.steps_taken, 2);
        assert_eq!(exec_calls.load(Ordering::SeqCst), 1);
        assert_eq!(res.final_text, "Halo dari Anthropic!");

        // Verify exact Anthropic headers, max_tokens, input_schema, and tool_result in user role
        let reqs = captured.lock().await;
        assert_eq!(reqs.len(), 2);
        let h0 = reqs[0].to_ascii_lowercase();
        assert!(h0.contains("x-api-key: sk-ant-test"));
        assert!(h0.contains("anthropic-version: 2023-06-01"));
        assert!(reqs[0].contains("/v1/messages"));
        assert!(reqs[0].contains("\"max_tokens\":512"));
        assert!(reqs[0].contains("\"input_schema\""));
        assert!(reqs[1].contains("\"type\":\"tool_result\""));
        assert!(reqs[1].contains("\"tool_use_id\":\"toolu_99\""));
    }

    #[tokio::test]
    async fn gerbang_f8_malformed_tool_json_is_never_executed_and_429_retries_with_backoff() {
        let rate_limited = http_status(429, "Too Many Requests", "{\"error\":\"rate_limited\"}");
        let malformed_tool = sse_http_ok(concat!(
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"bad_1\",\"type\":\"function\",\"function\":{\"name\":\"get_unread\",\"arguments\":\"{BROKEN_JSON\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\n",
            "data: [DONE]\n\n"
        ));
        let recovery_text = sse_http_ok(concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Maaf, JSON rusak sudah ditangani.\"},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n"
        ));

        let (base, _) =
            spawn_mock_http_server(vec![rate_limited, malformed_tool, recovery_text]).await;
        let cfg = ProviderConfig {
            id: "oa-err".into(),
            name: "Retry Test".into(),
            kind: ProviderKind::OpenAi,
            base_url: format!("{base}/v1"),
            model: "test-model".into(),
            secret_ref: "ref".into(),
            max_tokens: None,
            timeout_secs: 15,
            consented_at: Some(1),
        };
        let provider = OpenAiProvider::new(cfg, ProviderSecret::new("sk-test")).unwrap();
        let exec_calls = Arc::new(AtomicUsize::new(0));
        let executor = CountingExecutor {
            calls: exec_calls.clone(),
        };
        let loop_cfg = AgentLoopConfig {
            initial_backoff_ms: 20,
            ..Default::default()
        };

        let res = run_agent_loop(
            &provider,
            &executor,
            vec![ChatMessage::user("Tes")],
            vec![],
            &loop_cfg,
            None,
            Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap();

        // Malformed JSON tool MUST NOT have called executor!
        assert_eq!(exec_calls.load(Ordering::SeqCst), 0);
        assert_eq!(res.executed_tools.len(), 1);
        assert!(res.executed_tools[0].is_error);
        assert_eq!(res.final_text, "Maaf, JSON rusak sudah ditangani.");
    }

    #[tokio::test]
    async fn gerbang_f8_cancellation_and_chat_only_connection_check() {
        let chat_only_sse = sse_http_ok(concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"OK\"},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n"
        ));
        let (base, _) = spawn_mock_http_server(vec![chat_only_sse]).await;
        let cfg = ProviderConfig {
            id: "oa-chat-only".into(),
            name: "ChatOnly".into(),
            kind: ProviderKind::OpenAi,
            base_url: format!("{base}/v1"),
            model: "local-llama".into(),
            secret_ref: "ref".into(),
            max_tokens: None,
            timeout_secs: 15,
            consented_at: Some(1),
        };
        let provider = OpenAiProvider::new(cfg, ProviderSecret::default()).unwrap();

        // Test connection on a model without tool calling -> chat-only mode
        let report = test_provider_connection(&provider).await.unwrap();
        assert!(report.auth_ok);
        assert!(report.streaming_ok);
        assert!(!report.supports_tools);

        // Pre-cancelled turn fails immediately with ProviderError::Cancelled
        let cancel = Arc::new(AtomicBool::new(true));
        let err = provider
            .stream_turn(
                &TurnRequest {
                    messages: vec![ChatMessage::user("halo")],
                    tools: vec![],
                    max_tokens: None,
                },
                None,
                cancel,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, ProviderError::Cancelled));
    }
}
