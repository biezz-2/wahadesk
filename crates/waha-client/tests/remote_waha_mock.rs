//! Integration test mock HTTP lokal meniru WAHA resmi (waha.devlike.pro).
//! Tidak menghubungi WAHA/akun live mana pun. Assert path, payload,
//! parsing adapter, capability per engine, dan error mapping.

use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use wahadesk_core::{ChatAppStateMutation, ConnectionKind, StatusPostPayload};
use wahadesk_waha_client::{BackendKind, ReplyQuote, WahaClient, WahaClientError};

#[derive(Debug, Clone)]
struct Recorded {
    method: String,
    path: String,
    api_key: Option<String>,
    body: serde_json::Value,
}

struct Mock {
    base: String,
    requests: Arc<Mutex<Vec<Recorded>>>,
    engine: Arc<Mutex<String>>,
}

impl Mock {
    fn client(&self) -> WahaClient {
        WahaClient::new(&self.base, ConnectionKind::Local, "test-key".into(), None)
            .unwrap()
            .with_backend_kind(BackendKind::WahaOfficial)
    }
    fn find(&self, method: &str, path_prefix: &str) -> Recorded {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .rev().find(|r| r.method == method && r.path.starts_with(path_prefix))
            .cloned()
            .unwrap_or_else(|| {
                panic!(
                    "request {method} {path_prefix} tidak ditemukan; tercatat: {:?}",
                    self.requests.lock().unwrap()
                )
            })
    }
    fn count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

async fn spawn_mock() -> Mock {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let requests = Arc::new(Mutex::new(Vec::new()));
    let engine = Arc::new(Mutex::new("NOWEB".to_string()));
    let reqs = requests.clone();
    let eng = engine.clone();
    let base_srv = base.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let reqs = reqs.clone();
            let eng = eng.clone();
            let base = base_srv.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 8192];
                let (head, body_start) = loop {
                    match socket.read(&mut tmp).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => {
                            buf.extend_from_slice(&tmp[..n]);
                            if let Some(pos) = find_subslice(&buf, b"\r\n\r\n") {
                                break (String::from_utf8_lossy(&buf[..pos]).to_string(), pos + 4);
                            }
                        }
                    }
                };
                let content_length: usize = head
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .and_then(|v| v.trim().parse().ok())
                    })
                    .unwrap_or(0);
                while buf.len() - body_start < content_length {
                    match socket.read(&mut tmp).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => buf.extend_from_slice(&tmp[..n]),
                    }
                }
                let body_bytes =
                    &buf[body_start..body_start + content_length.min(buf.len() - body_start)];
                let mut parts = head.lines();
                let request_line = parts.next().unwrap_or_default().to_string();
                let mut it = request_line.split_whitespace();
                let method = it.next().unwrap_or_default().to_string();
                let path = it.next().unwrap_or_default().to_string();
                let api_key = head.lines().find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    if k.eq_ignore_ascii_case("x-api-key") {
                        Some(v.trim().to_string())
                    } else {
                        None
                    }
                });
                let body: serde_json::Value =
                    serde_json::from_slice(body_bytes).unwrap_or(serde_json::Value::Null);
                reqs.lock().unwrap().push(Recorded {
                    method: method.clone(),
                    path: path.clone(),
                    api_key: api_key.clone(),
                    body,
                });
                let (status, content_type, payload) = route(
                    &method,
                    &path,
                    &base,
                    &eng.lock().unwrap(),
                    api_key.as_deref(),
                );
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    payload.len()
                );
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.write_all(&payload).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    Mock {
        base,
        requests,
        engine,
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn json(status: &str, value: serde_json::Value) -> (String, String, Vec<u8>) {
    (
        status.to_string(),
        "application/json".to_string(),
        serde_json::to_vec(&value).unwrap(),
    )
}

fn route(
    method: &str,
    path: &str,
    base: &str,
    engine: &str,
    api_key: Option<&str>,
) -> (String, String, Vec<u8>) {
    if api_key != Some("test-key") {
        return json(
            "401 Unauthorized",
            serde_json::json!({"message":"Unauthorized","statusCode":401}),
        );
    }
    let clean = path.split('?').next().unwrap_or(path);
    match (method, clean) {
        ("GET", "/api/sessions") => json(
            "200 OK",
            serde_json::json!([{
                "name":"default","status":"WORKING",
                "me":{"id":"628111@c.us","pushName":"Uji"},
                "engine":{"engine":engine}
            }]),
        ),
        ("GET", "/api/server/version") => json(
            "404 Not Found",
            serde_json::json!({"message":"Cannot GET /api/server/version","statusCode":404}),
        ),
        ("GET", "/api/default/auth/qr") => {
            json("200 OK", serde_json::json!({"value":"qr-raw-value"}))
        }
        ("POST", "/api/default/auth/request-code") => {
            json("200 OK", serde_json::json!({"code":"ABCD-1234"}))
        }
        ("POST", "/api/sessions/default/start") => json(
            "200 OK",
            serde_json::json!({"name":"default","status":"STARTING"}),
        ),
        ("GET", "/api/default/chats/overview") => json(
            "200 OK",
            serde_json::json!([
                {"id":"628111@c.us","name":"Budi","picture":"https://example.com/p.jpg",
                 "lastMessage":{"id":"false_628111@c.us_AAA","timestamp":1700000000,
                   "from":"628111@c.us","fromMe":false,"to":"628111@c.us","body":"halo","ack":3},
                 "_chat":{"unreadCount":2,"archived":false,"pinned":true}},
                {"id":"628222@c.us","name":"Arsip Lama",
                 "lastMessage":{"body":"lama","timestamp":1690000000,"fromMe":true,"ack":3},
                 "_chat":{"unreadCount":0,"archived":true}},
                {"id":"120363000000000001@g.us","name":"Grup Uji",
                 "lastMessage":{"body":"grup","timestamp":1700000100,"fromMe":false},
                 "_chat":{"unreadCount":5,"isMuted":true}}
            ]),
        ),
        ("GET", "/api/default/chats/628111%40c.us/messages") => json(
            "200 OK",
            serde_json::json!([
                {"id":"false_628111@c.us_AAA","timestamp":1700000000,"from":"628111@c.us",
                 "fromMe":false,"body":"halo","hasMedia":false,"ack":3,"replyTo":null,
                 "_data":{"notifyName":"Budi","type":"chat"}},
                {"id":"false_628111@c.us_BBB","timestamp":1700000060,"from":"628111@c.us",
                 "fromMe":false,"body":"keterangan foto","hasMedia":true,"ack":3,
                 "media":{"url":format!("{base}/api/files/false_628111@c.us_BBB.jpg"),
                          "mimetype":"image/jpeg","filename":"foto.jpg"},
                 "replyTo":{"id":"false_628111@c.us_AAA","participant":"628111@c.us","body":"halo"}},
                {"id":"false_120363000000000001@g.us_CCC_628333@c.us","timestamp":1700000120,
                 "from":"120363000000000001@g.us","participant":"628333@c.us","fromMe":false,
                 "body":"dari grup","hasMedia":false,"ack":2,"_data":{"notifyName":"Sari"}}
            ]),
        ),
        ("GET", "/api/default/chats/628111%40c.us/picture") => json(
            "200 OK",
            serde_json::json!({"url":format!("{base}/api/files/avatar.jpg")}),
        ),
        ("GET", "/api/default/chats/628999%40c.us/picture") => {
            json("200 OK", serde_json::json!({"url":null}))
        }
        ("GET", "/api/default/chats/all/messages/false_628111%40c.us_BBB") => json(
            "200 OK",
            serde_json::json!({
                "id":"false_628111@c.us_BBB","hasMedia":true,
                "media":{"url":format!("{base}/api/files/false_628111@c.us_BBB.jpg"),
                         "mimetype":"image/jpeg","filename":"foto.jpg"}
            }),
        ),
        ("GET", "/api/files/avatar.jpg") => (
            "200 OK".into(),
            "image/jpeg".into(),
            b"AVATAR-BYTES".to_vec(),
        ),
        ("GET", "/api/files/false_628111@c.us_BBB.jpg") => (
            "200 OK".into(),
            "image/jpeg".into(),
            b"MEDIA-BYTES".to_vec(),
        ),
        ("POST", "/api/sendText") => json(
            "200 OK",
            serde_json::json!({"id":"true_628111@c.us_BBB","fromMe":true,"body":"balas"}),
        ),
        ("POST", "/api/sendImage")
        | ("POST", "/api/sendVideo")
        | ("POST", "/api/sendVoice")
        | ("POST", "/api/sendSticker")
        | ("POST", "/api/sendFile") => json(
            "200 OK",
            serde_json::json!({"id":"true_628111@c.us_MMM",
                "media":{"url":format!("{base}/api/files/true_628111@c.us_MMM.bin"),
                         "mimetype":"application/octet-stream"}}),
        ),
        ("GET", "/api/default/groups/120363000000000001%40g.us") => json(
            "200 OK",
            serde_json::json!({
                "id":"120363000000000001@g.us","subject":"Grup Uji",
                "description":"deskripsi grup",
                "participants":[
                    {"id":"628111@c.us","admin":"superadmin"},
                    {"id":"628222@c.us","admin":null},
                    {"id":"628333@c.us","isAdmin":true}
                ]
            }),
        ),
        ("GET", "/api/default/groups/bad%40g.us") => json(
            "422 Unprocessable Entity",
            serde_json::json!({"message":"Group not found","statusCode":422}),
        ),
        ("GET", "/api/default/channels") => json(
            "200 OK",
            serde_json::json!([
                {"id":"120363000000000009@newsletter","name":"Saluran Uji",
                 "description":"info","role":"SUBSCRIBER","subscribersCount":123}
            ]),
        ),
        ("POST", "/api/default/status/text") | ("POST", "/api/default/status/image") => {
            json("200 OK", serde_json::json!({"id":"status-1"}))
        }
        ("GET", "/api/contacts/all") => json(
            "200 OK",
            serde_json::json!([
                {"id":"628111@c.us","name":"Joko Contoh","pushName":"Budi",
                 "isMyContact":true,"isBlocked":false}
            ]),
        ),
        ("GET", "/api/contacts/profile-picture") => json(
            "200 OK",
            serde_json::json!({"profilePictureURL":"https://example.com/budi.jpg"}),
        ),
        ("GET", "/api/contacts") => json(
            "200 OK",
            serde_json::json!({"id":"628111@c.us","name":"Joko Contoh","isMyContact":true}),
        ),
        ("GET", "/api/default/presence/628111%40c.us") => json(
            "200 OK",
            serde_json::json!({"id":"628111@c.us","presences":[
                {"participant":"628111@c.us","lastKnownPresence":"online","lastSeen":null}
            ]}),
        ),
        _ => json("200 OK", serde_json::json!({})),
    }
}

#[tokio::test]
async fn auth_qr_pairing_start_and_capabilities_noweb() {
    let mock = spawn_mock().await;
    let client = mock.client();
    assert!(client.is_official_waha());

    let sessions = client.list_sessions(true).await.unwrap();
    assert_eq!(sessions[0].engine_name.as_deref(), Some("NOWEB"));
    assert_eq!(sessions[0].me_push_name.as_deref(), Some("Uji"));
    let req = mock.find("GET", "/api/sessions");
    assert!(req.path.contains("all=true"), "path: {}", req.path);
    assert_eq!(req.api_key.as_deref(), Some("test-key"));

    assert_eq!(client.get_qr("default").await.unwrap(), "qr-raw-value");
    assert!(mock
        .find("GET", "/api/default/auth/qr")
        .path
        .contains("format=raw"));

    let code = client
        .request_pairing_code("default", "+62 812-3456-7890")
        .await
        .unwrap();
    assert_eq!(code.code, "ABCD-1234");
    assert_eq!(
        mock.find("POST", "/api/default/auth/request-code").body["phoneNumber"],
        "6281234567890"
    );

    client.start_session("default").await.unwrap();
    mock.find("POST", "/api/sessions/default/start");

    let caps = client.fetch_capabilities(true).await;
    assert!(caps.remote_waha && caps.archive_remote && caps.star_sync);
    assert!(caps.group_info && caps.status_post && caps.channels && caps.contacts);
    assert!(!caps.communities && !caps.status_list && !caps.sticker_sync);
    assert_eq!(caps.engine_name.as_deref(), Some("NOWEB"));
    assert_eq!(caps.server_version, None, "404 versi ditoleransi");
}

#[tokio::test]
async fn capabilities_gows_excludes_archive_and_star() {
    let mock = spawn_mock().await;
    *mock.engine.lock().unwrap() = "GOWS".to_string();
    let caps = mock.client().fetch_capabilities(true).await;
    assert_eq!(caps.engine_name.as_deref(), Some("GOWS"));
    assert!(!caps.archive_remote && !caps.star_sync);
    assert!(caps.group_info && caps.presence && caps.typing && caps.status_post);
}

#[tokio::test]
async fn chats_overview_adapter_archived_and_channel_filters() {
    let mock = spawn_mock().await;
    let client = mock.client();

    let chats = client.list_chats("acc", "default", 200, 0).await.unwrap();
    assert_eq!(chats.len(), 3);
    let budi = &chats[0];
    assert_eq!(budi.unread_count, 2, "unread dari _chat");
    assert!(budi.is_pinned && !budi.is_archived);
    assert_eq!(budi.last_message_preview.as_deref(), Some("halo"));
    assert_eq!(budi.last_message_from_me, Some(false));
    assert_eq!(
        chats[2].muted_until,
        Some(-1),
        "isMuted _chat = bisu selamanya"
    );

    let archived = client
        .list_chats_page("acc", "default", 200, 0, Some("archived"))
        .await
        .unwrap();
    assert_eq!(archived.len(), 1);
    assert_eq!(archived[0].chat_id, "628222@c.us");
    assert!(archived[0].is_archived);
    // Filter kustom tidak boleh bocor ke WAHA resmi.
    for r in mock.requests.lock().unwrap().iter() {
        assert!(!r.path.contains("filter="), "path bocor filter: {}", r.path);
    }

    let channels = client
        .list_chats_page("acc", "default", 200, 0, Some("channel"))
        .await
        .unwrap();
    assert_eq!(channels.len(), 1);
    assert!(channels[0].is_channel);
    assert_eq!(channels[0].name, "Saluran Uji");
    assert_eq!(channels[0].participant_count, 123);
    mock.find("GET", "/api/default/channels");
}

#[tokio::test]
async fn messages_adapter_media_download_and_avatar() {
    let mock = spawn_mock().await;
    let client = mock.client();

    let msgs = client
        .list_messages("acc", "default", "628111@c.us", 50, None)
        .await
        .unwrap();
    assert!(mock
        .find("GET", "/api/default/chats/628111%40c.us/messages")
        .path
        .contains("downloadMedia=true"));
    assert_eq!(msgs[0].msg_type, "text");
    assert_eq!(msgs[0].sender_name.as_deref(), Some("Budi"));
    assert_eq!(msgs[1].msg_type, "image");
    assert_eq!(msgs[1].mime_type.as_deref(), Some("image/jpeg"));
    assert_eq!(msgs[1].file_name.as_deref(), Some("foto.jpg"));
    assert!(msgs[1]
        .media_ref
        .as_deref()
        .unwrap()
        .ends_with("/api/files/false_628111@c.us_BBB.jpg"));
    assert_eq!(msgs[1].quoted_id.as_deref(), Some("false_628111@c.us_AAA"));
    assert_eq!(msgs[1].quoted_body.as_deref(), Some("halo"));
    // Pesan grup: participant jadi sender, from tetap grup.
    assert_eq!(msgs[2].chat_id, "120363000000000001@g.us");
    assert_eq!(msgs[2].sender_jid.as_deref(), Some("628333@c.us"));
    assert_eq!(msgs[2].sender_name.as_deref(), Some("Sari"));

    let dl = client
        .download_media("default", "false_628111@c.us_BBB", false)
        .await
        .unwrap();
    assert_eq!(dl.bytes, b"MEDIA-BYTES");
    assert_eq!(dl.filename.as_deref(), Some("foto.jpg"));
    assert!(dl.local_path.is_none(), "path server tidak dipercaya");
    mock.find(
        "GET",
        "/api/default/chats/all/messages/false_628111%40c.us_BBB",
    );
    assert_eq!(
        mock.find("GET", "/api/files/false_628111@c.us_BBB.jpg")
            .api_key
            .as_deref(),
        Some("test-key"),
        "unduh media same-origin membawa X-Api-Key"
    );

    let avatar = client
        .download_avatar("default", "628111@c.us")
        .await
        .unwrap();
    assert_eq!(avatar, b"AVATAR-BYTES");
    mock.find("GET", "/api/default/chats/628111%40c.us/picture");

    let err = client
        .download_avatar("default", "628999@c.us")
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("Foto profil tidak tersedia"),
        "{err}"
    );
}

#[tokio::test]
async fn send_text_reply_and_media_kinds() {
    let mock = spawn_mock().await;
    let client = mock.client();

    let outcome = client
        .send_text_with_reply(
            "default",
            "628111@c.us",
            "balas",
            Some(ReplyQuote {
                message_id: "false_628111@c.us_AAA",
                participant_jid: Some("628111@c.us"),
                display_name: "Budi",
                quoted_type: "text",
                quoted_body: "halo",
                quoted_caption: None,
                file_name: None,
                mime_type: None,
                duration_s: None,
            }),
        )
        .await
        .unwrap();
    assert!(matches!(
        outcome,
        wahadesk_waha_client::SendOutcome::Sent { message_id: Some(ref id) } if id == "true_628111@c.us_BBB"
    ));
    let req = mock.find("POST", "/api/sendText");
    assert_eq!(req.body["reply_to"], "false_628111@c.us_AAA");
    assert!(req.body.get("replyToId").is_none(), "field kustom bocor");
    assert!(req.body.get("replyToSender").is_none());

    for (kind, filename, mime, endpoint) in [
        ("image", "a.jpg", "image/jpeg", "/api/sendImage"),
        ("video", "a.mp4", "video/mp4", "/api/sendVideo"),
        ("sticker", "a.webp", "image/webp", "/api/sendSticker"),
        ("document", "a.pdf", "application/pdf", "/api/sendFile"),
        ("audio", "a.mp3", "audio/mpeg", "/api/sendFile"),
        ("voice", "a.ogg", "audio/ogg; codecs=opus", "/api/sendVoice"),
    ] {
        let (id, media_ref) = client
            .send_media(
                "default",
                "628111@c.us",
                kind,
                filename,
                mime,
                b"bytes",
                "ket",
            )
            .await
            .unwrap();
        assert_eq!(id.as_deref(), Some("true_628111@c.us_MMM"));
        assert!(media_ref.unwrap().contains("/api/files/"));
        let req = mock.find("POST", endpoint);
        assert_eq!(req.body["file"]["mimetype"], mime);
        assert_eq!(req.body["file"]["filename"], filename);
        assert_eq!(req.body["file"]["data"], "Ynl0ZXM=");
        assert!(req.body.get("dataBase64").is_none(), "payload kustom bocor");
    }

    // Voice WAV harus minta konversi ke opus.
    client
        .send_media(
            "default",
            "628111@c.us",
            "voice",
            "a.wav",
            "audio/wav",
            b"w",
            "",
        )
        .await
        .unwrap();
    let voice_reqs: Vec<_> = mock
        .requests
        .lock()
        .unwrap()
        .iter()
        .filter(|r| r.path == "/api/sendVoice")
        .cloned()
        .collect();
    assert_eq!(voice_reqs.last().unwrap().body["convert"], true);
}

#[tokio::test]
async fn presence_typing_archive_read_delete_reaction_star() {
    let mock = spawn_mock().await;
    let client = mock.client();

    client.set_own_presence("default", "online").await.unwrap();
    assert_eq!(
        mock.find("POST", "/api/default/presence").body["presence"],
        "online"
    );
    client
        .subscribe_presence("default", "628111@c.us")
        .await
        .unwrap();
    mock.find("POST", "/api/default/presence/628111%40c.us/subscribe");
    let presences = client.get_presence("default", "628111@c.us").await.unwrap();
    assert_eq!(presences.len(), 1);

    client
        .set_typing("default", "628111@c.us", true)
        .await
        .unwrap();
    mock.find("POST", "/api/startTyping");
    client
        .set_typing("default", "628111@c.us", false)
        .await
        .unwrap();
    mock.find("POST", "/api/stopTyping");

    client
        .set_chat_archived_remote("default", "628111@c.us", true)
        .await
        .unwrap();
    mock.find("POST", "/api/default/chats/628111%40c.us/archive");
    client
        .mark_chat_read("default", "628111@c.us")
        .await
        .unwrap();
    mock.find("POST", "/api/default/chats/628111%40c.us/messages/read");
    client
        .delete_message_for_everyone("default", "628111@c.us", "true_628111@c.us_BBB")
        .await
        .unwrap();
    mock.find(
        "DELETE",
        "/api/default/chats/628111%40c.us/messages/true_628111%40c.us_BBB",
    );

    client
        .send_reaction(
            "default",
            "628111@c.us",
            "false_628111@c.us_AAA",
            None,
            "👍",
            false,
        )
        .await
        .unwrap();
    let req = mock.find("PUT", "/api/reaction");
    assert_eq!(req.body["reaction"], "👍");

    // sync_chat_state resmi: star/archive/mark-read terpetakan,
    // pin/mute lokal saja tanpa request.
    let before = mock.count();
    assert!(!client
        .sync_chat_state(
            "default",
            "628111@c.us",
            &ChatAppStateMutation::Pin { pinned: true },
        )
        .await
        .unwrap());
    assert_eq!(mock.count(), before, "pin remote tidak boleh menembak API");
    assert!(client
        .sync_chat_state(
            "default",
            "628111@c.us",
            &ChatAppStateMutation::StarMessage {
                message_id: "false_628111@c.us_AAA".into(),
                starred: true,
            },
        )
        .await
        .unwrap());
    let req = mock.find("PUT", "/api/star");
    assert_eq!(req.body["star"], true);
    assert_eq!(req.body["chatId"], "628111@c.us");
}

#[tokio::test]
async fn group_info_leave_status_and_contacts() {
    let mock = spawn_mock().await;
    let client = mock.client();

    let meta = client
        .get_group_info("default", "120363000000000001@g.us")
        .await
        .unwrap();
    mock.find("GET", "/api/default/groups/120363000000000001%40g.us");
    assert_eq!(meta.name, "Grup Uji");
    assert_eq!(meta.description, "deskripsi grup");
    assert_eq!(meta.participant_count, 3);
    assert!(meta.members[0].is_admin && !meta.members[1].is_admin && meta.members[2].is_admin);
    assert!(
        meta.community_jid.is_none(),
        "relasi komunitas tidak dikarang"
    );

    client
        .leave_group("default", "120363000000000001@g.us")
        .await
        .unwrap();
    mock.find("POST", "/api/default/groups/120363000000000001%40g.us/leave");

    let id = client
        .post_status(
            "default",
            &StatusPostPayload::Text {
                text: "halo status".into(),
                background_hex: "128C7E".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(id, "status-1");
    let req = mock.find("POST", "/api/default/status/text");
    assert_eq!(req.body["backgroundColor"], "#128C7E");
    assert!(req.body.get("kind").is_none(), "payload kustom bocor");

    let id = client
        .post_status(
            "default",
            &StatusPostPayload::Media {
                media_kind: "image".into(),
                filename: "s.jpg".into(),
                mimetype: "image/jpeg".into(),
                data_base64: "Ynl0ZXM=".into(),
                caption: "ket".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(id, "status-1");
    let req = mock.find("POST", "/api/default/status/image");
    assert_eq!(req.body["file"]["data"], "Ynl0ZXM=");
    assert_eq!(req.body["caption"], "ket");

    let contacts = client.list_contacts("default").await.unwrap();
    assert_eq!(contacts[0].display_name().as_deref(), Some("Joko Contoh"));
    assert!(mock
        .find("GET", "/api/contacts/all")
        .path
        .contains("session=default"));
    let contact = client.get_contact("default", "628111@c.us").await.unwrap();
    assert_eq!(contact.id, "628111@c.us");
    let pic = client
        .contact_profile_picture("default", "628111@c.us")
        .await
        .unwrap();
    assert_eq!(pic.as_deref(), Some("https://example.com/budi.jpg"));
}

#[tokio::test]
async fn unsupported_features_and_error_mapping_are_honest() {
    let mock = spawn_mock().await;
    let client = mock.client();
    let before = mock.count();

    for result in [
        client.list_statuses("default").await.map(|_| ()),
        client.list_all_stickers("default").await.map(|_| ()),
        client.refresh_stickers("default").await.map(|_| ()),
        client.list_communities("default").await.map(|_| ()),
        client
            .download_media("default", "false_628111@c.us_BBB", true)
            .await
            .map(|_| ()),
    ] {
        let err = result.unwrap_err();
        assert!(
            matches!(err, WahaClientError::Unsupported(_)),
            "harus Unsupported jujur, dapat: {err}"
        );
        assert!(err.to_string().contains("WAHA Remote"), "{err}");
    }
    assert_eq!(mock.count(), before, "fitur unsupported tidak menembak API");

    // Error WAHA resmi {message,statusCode} tampil sebagai pesan, bukan JSON mentah.
    let err = client
        .get_group_info("default", "bad@g.us")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("Group not found"), "{err}");
    assert!(!err.to_string().contains("statusCode"), "{err}");

    // API key salah -> 401 terpetakan.
    let bad = WahaClient::new(&mock.base, ConnectionKind::Local, "salah".into(), None)
        .unwrap()
        .with_backend_kind(BackendKind::WahaOfficial);
    assert!(matches!(
        bad.list_sessions(true).await.unwrap_err(),
        WahaClientError::Unauthorized
    ));
    // Probe capability dengan key salah -> terbatas, bukan optimistis.
    let caps = bad.fetch_capabilities(true).await;
    assert!(caps.remote_waha && !caps.presence && !caps.group_info);
}
