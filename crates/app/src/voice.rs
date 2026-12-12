use std::path::PathBuf;

/// Lightweight native Windows voice note recorder using `winmm.dll` MCI (zero external C deps).
/// On non-Windows platforms, returns an informative message so the user can attach an audio file.
#[derive(Default)]
pub struct VoiceRecorder {
    recording: bool,
    #[cfg_attr(not(windows), allow(dead_code))]
    output_path: Option<PathBuf>,
}

impl VoiceRecorder {
    pub fn is_recording(&self) -> bool {
        self.recording
    }

    #[cfg(windows)]
    pub fn start(&mut self, temp_dir: &std::path::Path) -> Result<(), String> {
        if self.recording {
            return Ok(());
        }
        let _ = std::fs::create_dir_all(temp_dir);
        let out = temp_dir.join(format!("vn-{}.wav", uuid::Uuid::new_v4().simple()));
        mci_send("close wahadesk_rec").ok();
        mci_send("open new type waveaudio alias wahadesk_rec")?;
        mci_send("set wahadesk_rec time format ms bitspersample 16 channels 1 samplespersec 16000")
            .ok();
        mci_send("record wahadesk_rec")?;
        self.output_path = Some(out);
        self.recording = true;
        Ok(())
    }

    #[cfg(not(windows))]
    pub fn start(&mut self, _temp_dir: &std::path::Path) -> Result<(), String> {
        Err("Rekam mikrofon langsung tersedia di Windows; di OS ini silakan lampirkan file audio lewat tombol 📎.".into())
    }

    #[cfg(windows)]
    pub fn stop_and_read(&mut self) -> Result<(String, Vec<u8>), String> {
        if !self.recording {
            return Err("Tidak sedang merekam".into());
        }
        self.recording = false;
        let path = self
            .output_path
            .take()
            .ok_or_else(|| "Path rekaman tidak ditemukan".to_string())?;
        mci_send("stop wahadesk_rec").ok();
        let save_cmd = format!("save wahadesk_rec \"{}\"", path.display());
        let save_res = mci_send(&save_cmd);
        mci_send("close wahadesk_rec").ok();
        save_res?;
        let bytes =
            std::fs::read(&path).map_err(|e| format!("Gagal membaca hasil rekaman: {e}"))?;
        let _ = std::fs::remove_file(&path);
        Ok(("voice-note.wav".to_string(), bytes))
    }

    #[cfg(not(windows))]
    pub fn stop_and_read(&mut self) -> Result<(String, Vec<u8>), String> {
        self.recording = false;
        Err("Rekam mikrofon hanya didukung di Windows.".into())
    }

    pub fn cancel(&mut self) {
        if !self.recording {
            return;
        }
        self.recording = false;
        #[cfg(windows)]
        {
            let _ = mci_send("stop wahadesk_rec");
            let _ = mci_send("close wahadesk_rec");
        }
        if let Some(path) = self.output_path.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(windows)]
fn mci_send(cmd: &str) -> Result<(), String> {
    #[link(name = "winmm")]
    extern "system" {
        fn mciSendStringW(
            lpszCommand: *const u16,
            lpszReturnString: *mut u16,
            cchReturn: u32,
            hwndCallback: isize,
        ) -> u32;
    }
    let wide: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
    let rc = unsafe { mciSendStringW(wide.as_ptr(), std::ptr::null_mut(), 0, 0) };
    if rc == 0 {
        Ok(())
    } else {
        Err(format!("Windows MCI audio error code {rc}"))
    }
}
