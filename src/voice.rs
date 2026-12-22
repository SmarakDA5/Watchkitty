use std::path::PathBuf;

/// Cross-platform desktop microphone recorder outputting a 16 kHz / 16-bit / mono PCM WAV file.
/// - Windows: uses built-in `winmm.dll` (`mciSendStringW`) with zero extra crates.
/// - Linux: uses `parecord` (PulseAudio/PipeWire) or `arecord` (ALSA).
pub struct VoiceRecorder {
    output_path: PathBuf,
    #[cfg(target_os = "linux")]
    child: Option<std::process::Child>,
}

impl VoiceRecorder {
    pub fn start(temp_dir: &std::path::Path) -> Result<Self, String> {
        std::fs::create_dir_all(temp_dir).map_err(|e| format!("Failed creating temp dir: {e}"))?;
        let filename = format!("watchkitty_voice_{}.wav", uuid::Uuid::new_v4().simple());
        let output_path = temp_dir.join(filename);

        #[cfg(target_os = "windows")]
        {
            win_mci::mci_exec("close wk_voice").ok();
            win_mci::mci_exec("open new type waveaudio alias wk_voice")?;
            let _ = win_mci::mci_exec(
                "set wk_voice time format ms bitspersample 16 channels 1 samplespersec 16000 alignment 2 bytespersec 32000",
            );
            win_mci::mci_exec("record wk_voice")?;
            Ok(Self { output_path })
        }

        #[cfg(target_os = "linux")]
        {
            let mut child = std::process::Command::new("parecord")
                .args([
                    "--file-format=wav",
                    "--rate=16000",
                    "--channels=1",
                    "--format=s16le",
                ])
                .arg(&output_path)
                .spawn()
                .or_else(|_| {
                    std::process::Command::new("arecord")
                        .args(["-f", "S16_LE", "-r", "16000", "-c", "1", "-t", "wav"])
                        .arg(&output_path)
                        .spawn()
                })
                .map_err(|e| {
                    format!(
                        "Could not start microphone recorder (install pipewire/pulseaudio `parecord` or alsa `arecord`): {e}"
                    )
                })?;
            let _ = child.try_wait();
            Ok(Self {
                output_path,
                child: Some(child),
            })
        }

        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        {
            let _ = output_path;
            Err("Microphone recording is not yet supported on this OS.".to_string())
        }
    }

    #[allow(unused_mut)]
    pub fn stop(mut self) -> Result<PathBuf, String> {
        #[cfg(target_os = "windows")]
        {
            let path_s = self.output_path.to_string_lossy().to_string();
            let _ = win_mci::mci_exec("stop wk_voice");
            let save_res = win_mci::mci_exec(&format!("save wk_voice \"{path_s}\""));
            let _ = win_mci::mci_exec("close wk_voice");
            save_res?;
            if !self.output_path.exists() {
                return Err("Recorded audio file was not saved.".to_string());
            }
            Ok(self.output_path)
        }

        #[cfg(target_os = "linux")]
        {
            if let Some(ref mut child) = self.child {
                let _ = child.kill();
                let _ = child.wait();
            }
            if !self.output_path.exists() {
                return Err("Recorded audio file was not created.".to_string());
            }
            Ok(self.output_path)
        }

        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        {
            Err("Microphone recording is not yet supported on this OS.".to_string())
        }
    }
}

#[cfg(target_os = "windows")]
mod win_mci {
    #[link(name = "winmm")]
    unsafe extern "system" {
        fn mciSendStringW(
            lpsz_command: *const u16,
            lpsz_return_string: *mut u16,
            cch_return: u32,
            hwnd_callback: *mut std::ffi::c_void,
        ) -> u32;
        fn mciGetErrorStringW(fdw_error: u32, lpsz_error_text: *mut u16, cch_error_text: u32)
            -> i32;
    }

    pub fn mci_exec(cmd: &str) -> Result<(), String> {
        let wide: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
        let mut ret = [0u16; 256];
        let code = unsafe {
            mciSendStringW(
                wide.as_ptr(),
                ret.as_mut_ptr(),
                ret.len() as u32,
                std::ptr::null_mut(),
            )
        };
        if code == 0 {
            return Ok(());
        }
        let mut err_buf = [0u16; 256];
        let ok = unsafe { mciGetErrorStringW(code, err_buf.as_mut_ptr(), err_buf.len() as u32) };
        if ok != 0 {
            let end = err_buf
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(err_buf.len());
            Err(String::from_utf16_lossy(&err_buf[..end]))
        } else {
            Err(format!("Windows audio error {code}"))
        }
    }
}
