use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use uuid::Uuid;

pub const EMBEDDED_INSTANCE_ID: &str = "embedded-local";
pub const EMBEDDED_ACCOUNT_ID: &str = "embedded-local:default";

pub struct EmbeddedEngine {
    pub base_url: String,
    pub api_key: String,
    child: Child,
}

impl EmbeddedEngine {
    /// Locates and launches the embedded `wahadesk-engine` sidecar on a random loopback port
    /// with a fresh per-launch API key passed via environment variable (never in CLI args).
    pub fn start(data_dir: &Path, custom_media_dir: Option<&Path>) -> Result<Self, String> {
        let bin_path = find_engine_binary().ok_or_else(|| {
            "Binary engine tertanam (wahadesk-engine) tidak ditemukan di samping aplikasi atau folder dist/."
                .to_string()
        })?;

        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|e| format!("Gagal memilih port loopback: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("Gagal membaca port lokal: {e}"))?
            .port();
        drop(listener);

        let listen_addr = format!("127.0.0.1:{port}");
        let base_url = format!("http://{listen_addr}");
        let api_key = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());

        let engine_data = data_dir.join("engine");
        std::fs::create_dir_all(&engine_data)
            .map_err(|e| format!("Gagal membuat folder data engine: {e}"))?;

        let mut cmd = Command::new(&bin_path);
        cmd.arg("--listen")
            .arg(&listen_addr)
            .arg("--data-dir")
            .arg(&engine_data);

        if let Some(mdir) = custom_media_dir {
            let _ = std::fs::create_dir_all(mdir);
            cmd.arg("--media-dir").arg(mdir);
        }

        cmd.env("WAHADESK_ENGINE_KEY", &api_key)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let child = cmd
            .spawn()
            .map_err(|e| format!("Gagal menjalankan wahadesk-engine: {e}"))?;

        Ok(Self {
            base_url,
            api_key,
            child,
        })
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
            PathBuf::from("engine").join("wahadesk-engine").join(bin_name),
        ] {
            let candidate = cwd.join(rel);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}
