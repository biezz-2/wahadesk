use std::fmt;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;
use uuid::Uuid;
use wahadesk_core::redact_secret;

pub const EMBEDDED_INSTANCE_ID: &str = "embedded-local";
pub const EMBEDDED_ACCOUNT_ID: &str = "embedded-local:default";

const ENGINE_STARTUP_TIMEOUT: Duration = Duration::from_secs(10);
const LISTENING_PREFIX: &str = "WAHADESK_ENGINE_LISTENING=";

pub struct EmbeddedEngine {
    pub base_url: String,
    pub api_key: String,
    child: Child,
}

impl fmt::Debug for EmbeddedEngine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EmbeddedEngine")
            .field("base_url", &self.base_url)
            .field("api_key", &redact_secret(&self.api_key))
            .finish()
    }
}

impl EmbeddedEngine {
    /// Locates and launches the embedded `wahadesk-engine` sidecar with `--listen 127.0.0.1:0`
    /// so the OS kernel assigns an ephemeral port directly to the child process without any
    /// bind-release-spawn TOCTOU race (S-03). The actual listener URL is read from the child's
    /// startup stdout pipe, and the API key is passed exclusively via environment variable (S-04).
    pub fn start(data_dir: &Path, custom_media_dir: Option<&Path>) -> Result<Self, String> {
        let bin_path = find_engine_binary().ok_or_else(|| {
            "Binary engine tertanam (wahadesk-engine) tidak ditemukan di samping aplikasi atau folder dist/."
                .to_string()
        })?;

        let api_key = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());

        let engine_data = data_dir.join("engine");
        std::fs::create_dir_all(&engine_data)
            .map_err(|e| format!("Gagal membuat folder data engine: {e}"))?;

        let mut cmd = Command::new(&bin_path);
        cmd.arg("--listen")
            .arg("127.0.0.1:0")
            .arg("--data-dir")
            .arg(&engine_data);

        if let Some(mdir) = custom_media_dir {
            let _ = std::fs::create_dir_all(mdir);
            cmd.arg("--media-dir").arg(mdir);
        }

        cmd.env("WAHADESK_ENGINE_KEY", &api_key)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Gagal menjalankan wahadesk-engine: {e}"))?;

        let stdout = match child.stdout.take() {
            Some(s) => s,
            None => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Gagal membuka pipe stdout wahadesk-engine".into());
            }
        };

        let (tx, rx) = mpsc::channel::<Result<String, String>>();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) => {
                        let _ = tx.send(Err(
                            "wahadesk-engine keluar sebelum melaporkan alamat listener".into(),
                        ));
                        break;
                    }
                    Ok(_) => {
                        let trimmed = line.trim();
                        if let Some(url) = parse_listening_line(trimmed) {
                            let _ = tx.send(Ok(url));
                            break;
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(Err(format!("Gagal membaca stdout wahadesk-engine: {e}")));
                        break;
                    }
                }
            }
        });

        let base_url = match rx.recv_timeout(ENGINE_STARTUP_TIMEOUT) {
            Ok(Ok(url)) => url,
            Ok(Err(e)) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Timeout menunggu port listener dari wahadesk-engine".into());
            }
        };

        Ok(Self {
            base_url,
            api_key,
            child,
        })
    }
}

fn parse_listening_line(line: &str) -> Option<String> {
    let rest = line.strip_prefix(LISTENING_PREFIX)?.trim();
    if rest.starts_with("http://127.0.0.1:") || rest.starts_with("http://[::1]:") {
        Some(rest.to_string())
    } else {
        None
    }
}

impl Drop for EmbeddedEngine {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn find_engine_binary() -> Option<PathBuf> {
    let bin_name = if cfg!(windows) {
        "wahadesk-engine.exe"
    } else {
        "wahadesk-engine"
    };

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let beside = dir.join(bin_name);
            if beside.is_file() {
                return Some(beside);
            }
            if let Some(root) = dir.parent().and_then(|p| p.parent()) {
                let in_dist = root.join("dist").join(bin_name);
                if in_dist.is_file() {
                    return Some(in_dist);
                }
            }
        }
    }

    if let Ok(cwd) = std::env::current_dir() {
        for rel in [
            PathBuf::from(bin_name),
            PathBuf::from("dist").join(bin_name),
            PathBuf::from("engine")
                .join("wahadesk-engine")
                .join(bin_name),
        ] {
            let candidate = cwd.join(rel);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_loopback_listening_announcement_only() {
        assert_eq!(
            parse_listening_line("WAHADESK_ENGINE_LISTENING=http://127.0.0.1:49152"),
            Some("http://127.0.0.1:49152".to_string())
        );
        assert_eq!(
            parse_listening_line("WAHADESK_ENGINE_LISTENING=http://0.0.0.0:49152"),
            None
        );
        assert_eq!(parse_listening_line("random log line"), None);
    }
}
