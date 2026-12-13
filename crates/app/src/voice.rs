//! Voice note: rekam mikrofon (Windows MCI waveaudio), encode ke
//! OGG/Opus murni Rust (`opus-pure`, tanpa libopus C / ffmpeg), dan
//! playback voice note masuk (OGG/Opus didecode ke WAV sementara lalu
//! diputar MCI). WhatsApp menerima voice note sebagai AudioMessage
//! `PTT=true` dengan mimetype `audio/ogg; codecs=opus`, `seconds`, dan
//! `waveform` (byte amplitudo 0..=100) — ketiganya dihasilkan di sini.

use std::path::{Path, PathBuf};

/// Sample rate rekaman/encode voice note (wideband Opus, seperti WhatsApp).
pub const VOICE_SAMPLE_RATE: u32 = 16_000;
/// Bitrate Opus voice note.
pub const VOICE_BITRATE_BPS: i32 = 24_000;
/// Jumlah bucket waveform yang dikirim ke WhatsApp.
pub const WAVEFORM_BUCKETS: usize = 64;
/// Batas durasi voice note WhatsApp (16 menit).
pub const MAX_VOICE_SECONDS: usize = 16 * 60;
pub const VOICE_MIME: &str = "audio/ogg; codecs=opus";

/// Hasil encode voice note siap kirim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedVoiceNote {
    pub filename: String,
    /// Byte kontainer OGG (magic `OggS`, header `OpusHead`).
    pub bytes: Vec<u8>,
    pub mime_type: &'static str,
    /// Durasi bulat ke atas, minimal 1 (field `seconds` AudioMessage).
    pub duration_s: i64,
    /// Peaks amplitudo 0..=100, [`WAVEFORM_BUCKETS`] byte.
    pub waveform: Vec<u8>,
}

/// Metadata voice note dari berkas OGG/Opus yang sudah ada (lampiran).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceMeta {
    pub duration_s: i64,
    pub waveform: Vec<u8>,
}

/// `true` bila byte adalah kontainer OGG berisi Opus (bukan Vorbis/WAV).
pub fn is_ogg_opus(bytes: &[u8]) -> bool {
    bytes.len() > 36
        && &bytes[0..4] == b"OggS"
        && bytes[..bytes.len().min(256)]
            .windows(8)
            .any(|w| w == b"OpusHead")
}

/// Waveform peaks: RMS per bucket, diskalakan relatif terhadap bucket
/// terkeras dengan kurva akar agar suara pelan tetap terlihat.
/// Nilai 0..=100 seperti waveform WhatsApp; senyap total = semua 0.
pub fn waveform_peaks(samples: &[f32], buckets: usize) -> Vec<u8> {
    if buckets == 0 {
        return Vec::new();
    }
    if samples.is_empty() {
        return vec![0; buckets];
    }
    let mut rms = vec![0.0f64; buckets];
    for (i, bucket) in rms.iter_mut().enumerate() {
        let start = i * samples.len() / buckets;
        let end = ((i + 1) * samples.len() / buckets)
            .max(start + 1)
            .min(samples.len());
        let slice = &samples[start..end];
        let mean_sq =
            slice.iter().map(|s| (*s as f64) * (*s as f64)).sum::<f64>() / slice.len() as f64;
        *bucket = mean_sq.sqrt();
    }
    let peak = rms.iter().copied().fold(0.0f64, f64::max);
    if peak <= f64::EPSILON {
        return vec![0; buckets];
    }
    rms.iter()
        .map(|v| {
            let scaled = (v / peak).sqrt() * 100.0;
            scaled.round().clamp(0.0, 100.0) as u8
        })
        .collect()
}

fn duration_s_ceil(samples: usize, sample_rate: u32) -> i64 {
    if sample_rate == 0 {
        return 1;
    }
    ((samples as u64).div_ceil(sample_rate as u64) as i64).max(1)
}

/// Parse WAV (PCM 8/16/24/32-bit atau float32, mono/stereo) menjadi
/// sampel mono f32 pada sample rate aslinya.
fn parse_wav_mono(wav: &[u8]) -> Result<(Vec<f32>, u32), String> {
    if wav.len() < 44 || &wav[0..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return Err("Hasil rekaman bukan berkas WAV yang valid.".into());
    }
    let mut fmt: Option<(u16, u16, u32, u16)> = None; // format, channels, rate, bits
    let mut data: Option<&[u8]> = None;
    let mut pos = 12usize;
    while pos + 8 <= wav.len() {
        let id = &wav[pos..pos + 4];
        let size = u32::from_le_bytes(wav[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let start = pos + 8;
        let end = start.saturating_add(size).min(wav.len());
        match id {
            b"fmt " if end - start >= 16 => {
                let format = u16::from_le_bytes(wav[start..start + 2].try_into().unwrap());
                let channels = u16::from_le_bytes(wav[start + 2..start + 4].try_into().unwrap());
                let rate = u32::from_le_bytes(wav[start + 4..start + 8].try_into().unwrap());
                let bits = u16::from_le_bytes(wav[start + 14..start + 16].try_into().unwrap());
                fmt = Some((format, channels, rate, bits));
            }
            b"data" => data = Some(&wav[start..end]),
            _ => {}
        }
        // Chunk WAV selalu genap (padding 1 byte bila ganjil).
        pos = start + size + (size % 2);
    }
    let (format, channels, rate, bits) =
        fmt.ok_or_else(|| "WAV rekaman tidak memiliki chunk fmt.".to_string())?;
    let data = data.ok_or_else(|| "WAV rekaman tidak memiliki chunk data.".to_string())?;
    if channels == 0 || rate == 0 {
        return Err("WAV rekaman memiliki channel/sample-rate tidak valid.".into());
    }
    let bytes_per_sample = (bits as usize).div_ceil(8);
    if bytes_per_sample == 0 {
        return Err("WAV rekaman memiliki bit depth tidak valid.".into());
    }
    let frame_bytes = bytes_per_sample * channels as usize;
    let frames = data.len() / frame_bytes;
    if frames == 0 {
        return Err("Rekaman kosong; voice note tidak dikirim.".into());
    }
    let mut mono = Vec::with_capacity(frames);
    for f in 0..frames {
        let mut sum = 0.0f32;
        for ch in 0..channels as usize {
            let off = f * frame_bytes + ch * bytes_per_sample;
            let raw = &data[off..off + bytes_per_sample];
            let sample = match (format, bits) {
                (1, 8) => (raw[0] as f32 - 128.0) / 128.0,
                (1, 16) => i16::from_le_bytes(raw.try_into().unwrap()) as f32 / 32768.0,
                (1, 24) => {
                    let v = i32::from_le_bytes([raw[0], raw[1], raw[2], 0]) << 8 >> 8;
                    v as f32 / 8_388_608.0
                }
                (1, 32) => i32::from_le_bytes(raw.try_into().unwrap()) as f32 / 2_147_483_648.0,
                (3, 32) => f32::from_le_bytes(raw.try_into().unwrap()),
                _ => {
                    return Err(format!(
                        "Format WAV rekaman tidak didukung (format {format}, {bits}-bit)."
                    ))
                }
            };
            sum += sample.clamp(-1.0, 1.0);
        }
        mono.push(sum / channels as f32);
    }
    Ok((mono, rate))
}

/// Resample linear mono ke [`VOICE_SAMPLE_RATE`] (cukup untuk suara;
/// rekaman MCI sudah 16 kHz sehingga jalur utama tanpa resample).
fn resample_mono(samples: &[f32], from_rate: u32, to_rate: u32) -> Vec<f32> {
    if from_rate == to_rate || samples.is_empty() {
        return samples.to_vec();
    }
    let out_len = (samples.len() as u64 * to_rate as u64 / from_rate as u64).max(1) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * from_rate as f64 / to_rate as f64;
        let idx = pos.floor() as usize;
        let frac = (pos - idx as f64) as f32;
        let a = samples[idx.min(samples.len() - 1)];
        let b = samples[(idx + 1).min(samples.len() - 1)];
        out.push(a + (b - a) * frac);
    }
    out
}

/// Encode sampel mono 16 kHz menjadi OGG/Opus (frame 20 ms, VoIP,
/// akhir gapless: granule terakhir persis pre-skip + durasi asli).
fn encode_pcm16k_to_ogg_opus(samples: &[f32]) -> Result<Vec<u8>, String> {
    use opus_pure::{Application, OggOpusWriter, OpusEncoder, OpusHead, MAX_PACKET_BYTES};
    let rate = VOICE_SAMPLE_RATE as i32;
    let frame = (rate / 50) as usize; // 20 ms
    let mut encoder = OpusEncoder::new(rate, 1, Application::Voip)
        .map_err(|e| format!("Encoder Opus gagal dibuat: {e}"))?;
    encoder.bitrate_bps = VOICE_BITRATE_BPS;
    let head = OpusHead::for_encoder(&encoder, VOICE_SAMPLE_RATE);
    let ticks = 48_000usize / VOICE_SAMPLE_RATE as usize; // granule 48 kHz
    let total = samples.len();
    let frames = (total + (head.pre_skip as usize).div_ceil(ticks)).div_ceil(frame);
    let final_granule = u64::from(head.pre_skip) + (total * ticks) as u64;

    let mut out: Vec<u8> = Vec::new();
    let mut writer =
        OggOpusWriter::new(&mut out, head).map_err(|e| format!("Penulis OGG gagal dibuat: {e}"))?;
    let mut packet = vec![0u8; MAX_PACKET_BYTES];
    let mut block = vec![0.0f32; frame];
    for i in 0..frames {
        let start = (i * frame).min(total);
        let end = (start + frame).min(total);
        block[..end - start].copy_from_slice(&samples[start..end]);
        block[end - start..].fill(0.0);
        let n = encoder
            .encode(&block, frame, &mut packet)
            .map_err(|e| format!("Encode Opus gagal: {e}"))?;
        if i + 1 == frames {
            let duration = final_granule.saturating_sub(writer.granule() as u64);
            writer
                .write_packet_with_duration(&packet[..n], duration as u32)
                .map_err(|e| format!("Tulis paket OGG gagal: {e}"))?;
        } else {
            writer
                .write_packet(&packet[..n])
                .map_err(|e| format!("Tulis paket OGG gagal: {e}"))?;
        }
    }
    writer
        .finish()
        .map_err(|e| format!("Finalisasi OGG gagal: {e}"))?;
    Ok(out)
}

/// Encode WAV rekaman mikrofon menjadi voice note OGG/Opus siap kirim.
/// Gagal = error jujur; tidak pernah diam-diam mengirim WAV sebagai voice.
pub fn encode_wav_to_voice_note(wav: &[u8]) -> Result<EncodedVoiceNote, String> {
    let (mono, rate) = parse_wav_mono(wav)?;
    let samples = resample_mono(&mono, rate, VOICE_SAMPLE_RATE);
    if samples.len() < VOICE_SAMPLE_RATE as usize / 10 {
        return Err("Rekaman terlalu pendek (<0,1 detik); voice note tidak dikirim.".into());
    }
    if samples.len() > VOICE_SAMPLE_RATE as usize * MAX_VOICE_SECONDS {
        return Err("Rekaman melebihi batas voice note WhatsApp (16 menit).".into());
    }
    let waveform = waveform_peaks(&samples, WAVEFORM_BUCKETS);
    let duration_s = duration_s_ceil(samples.len(), VOICE_SAMPLE_RATE);
    let bytes = encode_pcm16k_to_ogg_opus(&samples)?;
    if !is_ogg_opus(&bytes) {
        return Err("Hasil encode bukan OGG/Opus; voice note tidak dikirim.".into());
    }
    Ok(EncodedVoiceNote {
        filename: "voice-note.ogg".to_string(),
        bytes,
        mime_type: VOICE_MIME,
        duration_s,
        waveform,
    })
}

/// Decode OGG/Opus menjadi sampel mono f32 pada `out_rate`
/// (8/12/16/24/48 kHz), dengan trim pre-skip/end-trim RFC 7845.
fn decode_ogg_opus_mono(bytes: &[u8], out_rate: i32) -> Result<Vec<f32>, String> {
    use opus_pure::{OggOpusReader, Trim, MAX_PACKET_SAMPLES};
    if !is_ogg_opus(bytes) {
        return Err("Berkas bukan OGG/Opus.".into());
    }
    let mut reader = OggOpusReader::new(std::io::Cursor::new(bytes))
        .map_err(|e| format!("Header OGG/Opus tidak valid: {e}"))?;
    let head = reader.head().clone();
    let channels = head.channel_count as usize;
    if channels == 0 || channels > 2 {
        return Err(format!("Jumlah channel Opus tidak didukung: {channels}"));
    }
    let mut decoder = head
        .decoder(out_rate)
        .map_err(|e| format!("Decoder Opus gagal dibuat: {e}"))?;
    let mut trim =
        Trim::new(&head, out_rate, channels).map_err(|e| format!("Trim Opus gagal: {e}"))?;
    let max_samples = out_rate as usize * (MAX_VOICE_SECONDS + 60);
    let mut block = vec![0.0f32; MAX_PACKET_SAMPLES * channels];
    let mut mono: Vec<f32> = Vec::new();
    for packet in reader.packets() {
        let packet = packet.map_err(|e| format!("Paket OGG rusak: {e}"))?;
        let n = decoder
            .decode(&packet.data, MAX_PACKET_SAMPLES, &mut block)
            .map_err(|e| format!("Decode Opus gagal: {e}"))?;
        let kept = trim.keep(&packet, &block[..n * channels]);
        if channels == 1 {
            mono.extend_from_slice(kept);
        } else {
            mono.extend(
                kept.chunks_exact(channels)
                    .map(|c| c.iter().sum::<f32>() / channels as f32),
            );
        }
        if mono.len() > max_samples {
            return Err("Voice note terlalu panjang untuk diputar di aplikasi.".into());
        }
    }
    if mono.is_empty() {
        return Err("Voice note tidak berisi audio.".into());
    }
    Ok(mono)
}

/// Durasi + waveform dari berkas OGG/Opus yang sudah ada.
pub fn analyze_ogg_opus(bytes: &[u8]) -> Result<VoiceMeta, String> {
    let samples = decode_ogg_opus_mono(bytes, VOICE_SAMPLE_RATE as i32)?;
    Ok(VoiceMeta {
        duration_s: duration_s_ceil(samples.len(), VOICE_SAMPLE_RATE),
        waveform: waveform_peaks(&samples, WAVEFORM_BUCKETS),
    })
}

/// WAV PCM16 mono dari sampel f32 (untuk playback MCI).
fn wav_pcm16_mono(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// Decode OGG/Opus menjadi WAV 16 kHz mono siap putar.
pub fn decode_ogg_opus_to_wav(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let samples = decode_ogg_opus_mono(bytes, VOICE_SAMPLE_RATE as i32)?;
    Ok(wav_pcm16_mono(&samples, VOICE_SAMPLE_RATE))
}

/// Putar berkas voice note/audio lokal di dalam aplikasi (Windows MCI).
/// OGG/Opus didecode dulu ke WAV sementara karena MCI tidak mengenal
/// Opus; WAV/MP3 diputar langsung. Di non-Windows mengembalikan error
/// agar pemanggil membuka berkas dengan aplikasi bawaan OS.
pub fn play_voice_note_file(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let play_path: PathBuf = match ext.as_str() {
            "ogg" | "opus" => {
                let bytes =
                    std::fs::read(path).map_err(|e| format!("Gagal membaca voice note: {e}"))?;
                let wav = decode_ogg_opus_to_wav(&bytes)?;
                let tmp = std::env::temp_dir().join(format!(
                    "wahadesk-vn-play-{}.wav",
                    uuid::Uuid::new_v4().simple()
                ));
                std::fs::write(&tmp, wav)
                    .map_err(|e| format!("Gagal menulis WAV sementara: {e}"))?;
                tmp
            }
            "wav" | "mp3" => path.to_path_buf(),
            _ => {
                return Err(format!(
                    "Format audio .{ext} belum bisa diputar di aplikasi."
                ))
            }
        };
        mci_send("close wahadesk_vn").ok();
        let kind = if play_path.extension().is_some_and(|e| e == "mp3") {
            "mpegvideo"
        } else {
            "waveaudio"
        };
        mci_send(&format!(
            "open \"{}\" type {kind} alias wahadesk_vn",
            play_path.display()
        ))?;
        mci_send("play wahadesk_vn")?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err("Pemutaran audio di aplikasi hanya tersedia di Windows.".into())
    }
}

/// Hentikan playback voice note (bila ada).
#[allow(dead_code)]
pub fn stop_voice_note_playback() {
    #[cfg(windows)]
    {
        let _ = mci_send("stop wahadesk_vn");
        let _ = mci_send("close wahadesk_vn");
    }
}

/// Lightweight native Windows voice note recorder using `winmm.dll` MCI
/// (zero external C deps). Hasil rekaman WAV langsung diencode ke
/// OGG/Opus oleh [`encode_wav_to_voice_note`].
/// On non-Windows platforms, returns an informative message so the user
/// can attach an audio file.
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
    pub fn start(&mut self, temp_dir: &Path) -> Result<(), String> {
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
    pub fn start(&mut self, _temp_dir: &Path) -> Result<(), String> {
        Err("Rekam mikrofon langsung tersedia di Windows; di OS ini silakan lampirkan file audio lewat tombol 📎.".into())
    }

    /// Berhenti merekam lalu encode ke OGG/Opus siap kirim.
    #[cfg(windows)]
    pub fn stop_and_encode(&mut self) -> Result<EncodedVoiceNote, String> {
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
        let wav = std::fs::read(&path).map_err(|e| format!("Gagal membaca hasil rekaman: {e}"))?;
        let _ = std::fs::remove_file(&path);
        encode_wav_to_voice_note(&wav)
    }

    #[cfg(not(windows))]
    pub fn stop_and_encode(&mut self) -> Result<EncodedVoiceNote, String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn sine_wav(seconds: f32, rate: u32, channels: u16, freq: f32, amp: f32) -> Vec<u8> {
        let frames = (seconds * rate as f32) as usize;
        let mut samples = Vec::with_capacity(frames * channels as usize);
        for i in 0..frames {
            let s = amp * (2.0 * std::f32::consts::PI * freq * i as f32 / rate as f32).sin();
            for _ in 0..channels {
                samples.push(s);
            }
        }
        // Tulis WAV PCM16 manual (mono/stereo).
        let data_len = (samples.len() * 2) as u32;
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * channels as u32 * 2).to_le_bytes());
        out.extend_from_slice(&(channels * 2).to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for s in samples {
            out.extend_from_slice(&((s * 32767.0) as i16).to_le_bytes());
        }
        out
    }

    #[test]
    fn encode_wav_menghasilkan_ogg_opus_dengan_durasi_dan_waveform() {
        let wav = sine_wav(1.0, 16_000, 1, 440.0, 0.5);
        let vn = encode_wav_to_voice_note(&wav).expect("encode harus berhasil");
        assert_eq!(&vn.bytes[0..4], b"OggS", "magic kontainer OGG");
        assert!(is_ogg_opus(&vn.bytes), "header OpusHead harus ada");
        assert_eq!(vn.filename, "voice-note.ogg");
        assert_eq!(vn.mime_type, "audio/ogg; codecs=opus");
        assert_eq!(vn.duration_s, 1);
        assert_eq!(vn.waveform.len(), WAVEFORM_BUCKETS);
        assert!(vn.waveform.iter().all(|v| *v <= 100));
        assert!(vn.waveform.iter().any(|v| *v > 50), "sinus keras terlihat");
        // Jauh lebih kecil dari WAV mentah (32 KB/detik).
        assert!(
            vn.bytes.len() < wav.len() / 4,
            "opus terkompresi: {}",
            vn.bytes.len()
        );
    }

    #[test]
    fn decode_ogg_opus_roundtrip_durasi_dan_amplitudo() {
        let wav = sine_wav(2.0, 16_000, 1, 330.0, 0.6);
        let vn = encode_wav_to_voice_note(&wav).unwrap();
        let meta = analyze_ogg_opus(&vn.bytes).unwrap();
        assert_eq!(meta.duration_s, 2);
        assert_eq!(meta.waveform.len(), WAVEFORM_BUCKETS);
        let decoded_wav = decode_ogg_opus_to_wav(&vn.bytes).unwrap();
        let (samples, rate) = parse_wav_mono(&decoded_wav).unwrap();
        assert_eq!(rate, 16_000);
        // Gapless: tepat 2 detik (+/- satu frame 20 ms).
        assert!(
            (samples.len() as i64 - 32_000).abs() <= 320,
            "sampel decode {}",
            samples.len()
        );
        let peak = samples.iter().fold(0.0f32, |a, s| a.max(s.abs()));
        assert!(peak > 0.3, "amplitudo hasil decode {peak}");
    }

    #[test]
    fn encode_stereo_44k_diresample_ke_16k_mono() {
        let wav = sine_wav(0.5, 44_100, 2, 440.0, 0.5);
        let vn = encode_wav_to_voice_note(&wav).unwrap();
        assert_eq!(vn.duration_s, 1, "0,5 detik dibulatkan ke atas");
        let meta = analyze_ogg_opus(&vn.bytes).unwrap();
        assert_eq!(meta.duration_s, 1);
    }

    #[test]
    fn waveform_senyap_nol_dan_keras_lebih_tinggi_dari_pelan() {
        assert!(waveform_peaks(&vec![0.0; 16_000], 64)
            .iter()
            .all(|v| *v == 0));
        let mut samples = vec![0.05f32; 8_000];
        samples.extend(vec![0.9f32; 8_000]);
        let wf = waveform_peaks(&samples, 64);
        assert!(wf[0] < wf[63], "bucket pelan {} < keras {}", wf[0], wf[63]);
        assert_eq!(wf[63], 100);
    }

    #[test]
    fn encode_menolak_bukan_wav_dan_terlalu_pendek() {
        assert!(encode_wav_to_voice_note(b"bukan wav sama sekali").is_err());
        assert!(encode_wav_to_voice_note(&sine_wav(0.01, 16_000, 1, 440.0, 0.5)).is_err());
        assert!(!is_ogg_opus(b"RIFF....WAVEfmt "));
        assert!(decode_ogg_opus_to_wav(b"OggS bukan opus").is_err());
    }
}
