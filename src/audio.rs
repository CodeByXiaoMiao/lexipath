use std::thread;

#[cfg(target_os = "windows")]
use std::sync::{Mutex, OnceLock};

#[cfg(target_os = "windows")]
static AUDIO_PLAYBACK_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

#[derive(Debug, Default, Clone, Copy)]
pub struct SystemSpeaker;

impl SystemSpeaker {
    pub fn speak(&self, text: &str) -> Result<(), String> {
        if text.trim().is_empty() {
            return Err("cannot speak empty text".to_owned());
        }

        speak_platform(text.to_owned())
    }
}

#[cfg(target_os = "windows")]
fn speak_platform(text: String) -> Result<(), String> {
    use std::fs;
    use std::io::{Read, Write};
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::{SystemTime, UNIX_EPOCH};

    const CREATE_NO_WINDOW: u32 = 0x08000000;
    const PIPER_ENV: &str = "LEXIPATH_PIPER";
    const MODEL_ENV: &str = "LEXIPATH_PIPER_MODEL";
    const PIPER_DIRECTORY: &str = "piper";
    const MODEL_DIRECTORY: &str = "models";
    const PIPER_FILE: &str = "piper.exe";
    const MODEL_FILE: &str = "en_US-lessac-medium.onnx";

    let piper = resolve_runtime_file(
        PIPER_ENV,
        &std::path::Path::new(PIPER_DIRECTORY).join(PIPER_FILE),
        PIPER_FILE,
    )?;
    let model = resolve_runtime_file(
        MODEL_ENV,
        &std::path::Path::new(PIPER_DIRECTORY)
            .join(MODEL_DIRECTORY)
            .join(MODEL_FILE),
        MODEL_FILE,
    )?;
    let piper_temp_directory = piper
        .parent()
        .ok_or_else(|| "Piper executable has no parent directory".to_owned())?
        .join("temp");
    fs::create_dir_all(&piper_temp_directory)
        .map_err(|error| format!("failed to create Piper temp directory: {error}"))?;
    let output = piper_temp_directory.join(format!(
        "lexipath-piper-{}-{}.wav",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|error| format!("could not create temporary audio name: {error}"))?
            .as_nanos()
    ));

    thread::Builder::new()
        .name("lexipath-piper-speech".to_owned())
        .spawn(move || {
            let result = (|| -> Result<(), String> {
                let mut child = Command::new(&piper)
                    .arg("--model")
                    .arg(&model)
                    .arg("--length_scale")
                    .arg("1.2")
                    .arg("--output_file")
                    .arg(&output)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::piped())
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn()
                    .map_err(|error| format!("failed to start Piper: {error}"))?;

                if let Some(mut stdin) = child.stdin.take() {
                    stdin
                        .write_all(text.as_bytes())
                        .map_err(|error| format!("failed to send text to Piper: {error}"))?;
                }

                let status = child
                    .wait()
                    .map_err(|error| format!("failed waiting for Piper: {error}"))?;
                if !status.success() {
                    let mut details = String::new();
                    if let Some(mut stderr) = child.stderr.take() {
                        let _ = stderr.read_to_string(&mut details);
                    }
                    let details = details.trim();
                    return Err(if details.is_empty() {
                        format!("Piper exited with status {status}")
                    } else {
                        format!("Piper failed: {details}")
                    });
                }

                play_wav(&output)?;

                Ok(())
            })();

            let _ = fs::remove_file(&output);
            if let Err(error) = result {
                eprintln!("Piper speech failed: {error}");
            }
        })
        .map(|_| ())
        .map_err(|error| format!("failed to start Piper speech thread: {error}"))
}

#[cfg(target_os = "windows")]
fn play_wav(path: &std::path::Path) -> Result<(), String> {
    use rodio::{Decoder, Source};
    use std::fs::File;
    use std::io::BufReader;

    let _playback_guard = AUDIO_PLAYBACK_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .map_err(|_| "Piper audio playback lock was poisoned".to_owned())?;
    let file = File::open(path).map_err(|error| format!("failed to open Piper WAV: {error}"))?;
    let source = Decoder::try_from(BufReader::new(file))
        .map_err(|error| format!("failed to decode Piper WAV: {error}"))?;
    let source_channels = source.channels().get();
    let source_rate = source.sample_rate().get();
    let samples: Vec<f32> = source.collect();
    render_wasapi(&samples, source_channels, source_rate)
}

#[cfg(target_os = "windows")]
fn render_wasapi(samples: &[f32], source_channels: u16, source_rate: u32) -> Result<(), String> {
    use std::ffi::c_void;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::Media::Audio::{
        eMultimedia, eRender, IAudioClient, IAudioRenderClient, IMMDeviceEnumerator,
        MMDeviceEnumerator, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_MULTITHREADED,
    };
    use windows::Win32::System::Threading::CreateEventW;

    if samples.is_empty() {
        return Ok(());
    }

    let com_status = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if com_status.0 < 0 {
        return Err(format_hresult(
            "WASAPI COM initialization failed",
            com_status,
        ));
    }

    let result = unsafe {
        let result = (|| -> Result<(), String> {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|error| {
                    format_windows_error("WASAPI device enumerator failed", error)
                })?;
            let device = enumerator
                .GetDefaultAudioEndpoint(eRender, eMultimedia)
                .map_err(|error| format_windows_error("WASAPI default output failed", error))?;
            let client: IAudioClient = device
                .Activate(CLSCTX_ALL, None)
                .map_err(|error| format_windows_error("WASAPI client activation failed", error))?;

            let mix_format = client
                .GetMixFormat()
                .map_err(|error| format_windows_error("WASAPI mix format failed", error))?;
            let format_result = describe_mix_format(mix_format);
            let initialize_result = format_result.and_then(|format| {
                client
                    .Initialize(
                        AUDCLNT_SHAREMODE_SHARED,
                        AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                        500_000,
                        0,
                        mix_format,
                        None,
                    )
                    .map_err(|error| {
                        format_windows_error("WASAPI shared stream initialization failed", error)
                    })
                    .map(|_| format)
            });
            CoTaskMemFree(Some(mix_format.cast::<c_void>()));
            let format = initialize_result?;

            let output = resample_and_map(
                samples,
                source_channels,
                source_rate,
                format.channels,
                format.sample_rate,
            )?;
            let total_frames = output.len() / format.channels as usize;
            let buffer_size = client
                .GetBufferSize()
                .map_err(|error| format_windows_error("WASAPI buffer size failed", error))?;
            if buffer_size == 0 {
                return Err("WASAPI returned an empty render buffer".to_owned());
            }

            let render_client: IAudioRenderClient = client
                .GetService()
                .map_err(|error| format_windows_error("WASAPI render client failed", error))?;
            let event = CreateEventW(None, false, false, None)
                .map_err(|error| format_windows_error("WASAPI event creation failed", error))?;
            let result = (|| -> Result<(), String> {
                client
                    .SetEventHandle(event)
                    .map_err(|error| format_windows_error("WASAPI event binding failed", error))?;

                let mut frame_cursor = 0usize;
                let initial_frames = (buffer_size as usize).min(total_frames);
                write_render_frames(
                    &render_client,
                    &output,
                    frame_cursor,
                    initial_frames,
                    format,
                )?;
                frame_cursor += initial_frames;

                client
                    .Start()
                    .map_err(|error| format_windows_error("WASAPI playback start failed", error))?;

                while frame_cursor < total_frames {
                    wait_for_wasapi_event(event)?;
                    let padding = client.GetCurrentPadding().map_err(|error| {
                        format_windows_error("WASAPI padding query failed", error)
                    })?;
                    let available = buffer_size.saturating_sub(padding) as usize;
                    if available == 0 {
                        continue;
                    }
                    let frames = available.min(total_frames - frame_cursor);
                    write_render_frames(&render_client, &output, frame_cursor, frames, format)?;
                    frame_cursor += frames;
                }

                while client
                    .GetCurrentPadding()
                    .map_err(|error| format_windows_error("WASAPI drain query failed", error))?
                    > 0
                {
                    wait_for_wasapi_event(event)?;
                }

                client
                    .Stop()
                    .map_err(|error| format_windows_error("WASAPI playback stop failed", error))?;
                Ok(())
            })();
            let _ = CloseHandle(event);
            result
        })();
        CoUninitialize();
        result
    };

    result
}

#[cfg(target_os = "windows")]
#[derive(Clone, Copy)]
struct WasapiFormat {
    channels: u16,
    sample_rate: u32,
    bits_per_sample: u16,
    block_align: usize,
    is_float: bool,
}

#[cfg(target_os = "windows")]
unsafe fn describe_mix_format(
    format: *const windows::Win32::Media::Audio::WAVEFORMATEX,
) -> Result<WasapiFormat, String> {
    const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
    const WAVE_FORMAT_EXTENSIBLE: u16 = 0xfffe;
    const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: windows::core::GUID =
        windows::core::GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

    let format_ptr = format;
    let format = std::ptr::read_unaligned(format_ptr);
    let format_tag = format.wFormatTag;
    let is_float = if format_tag == WAVE_FORMAT_IEEE_FLOAT {
        true
    } else if format_tag == WAVE_FORMAT_EXTENSIBLE && format.cbSize >= 22 {
        let subtype = std::ptr::read_unaligned(
            (format_ptr as *const u8)
                .add(24)
                .cast::<windows::core::GUID>(),
        );
        subtype == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
    } else if format_tag == 1 {
        false
    } else {
        return Err(format!(
            "WASAPI mix format tag is unsupported: {format_tag}"
        ));
    };

    let bytes_per_sample = (format.wBitsPerSample / 8) as usize;
    if format.nChannels == 0
        || format.nSamplesPerSec == 0
        || bytes_per_sample == 0
        || format.nBlockAlign as usize != bytes_per_sample * format.nChannels as usize
        || (is_float && !matches!(format.wBitsPerSample, 32 | 64))
        || (!is_float && !matches!(format.wBitsPerSample, 16 | 24 | 32))
    {
        return Err("WASAPI mix format has unsupported channel or sample layout".to_owned());
    }

    Ok(WasapiFormat {
        channels: format.nChannels,
        sample_rate: format.nSamplesPerSec,
        bits_per_sample: format.wBitsPerSample,
        block_align: format.nBlockAlign as usize,
        is_float,
    })
}

#[cfg(target_os = "windows")]
fn resample_and_map(
    samples: &[f32],
    source_channels: u16,
    source_rate: u32,
    output_channels: u16,
    output_rate: u32,
) -> Result<Vec<f32>, String> {
    if source_channels == 0 || source_rate == 0 || output_channels == 0 || output_rate == 0 {
        return Err("WASAPI received invalid source audio format".to_owned());
    }
    let source_channels = source_channels as usize;
    let output_channels = output_channels as usize;
    let source_frames = samples.len() / source_channels;
    if source_frames == 0 {
        return Ok(Vec::new());
    }

    let output_frames = ((source_frames as u64 * output_rate as u64 + source_rate as u64 - 1)
        / source_rate as u64) as usize;
    let mut output = vec![0.0; output_frames * output_channels];
    for output_frame in 0..output_frames {
        let source_position = output_frame as f64 * source_rate as f64 / output_rate as f64;
        let left_frame = (source_position.floor() as usize).min(source_frames - 1);
        let right_frame = (left_frame + 1).min(source_frames - 1);
        let fraction = (source_position - left_frame as f64) as f32;

        for output_channel in 0..output_channels {
            let sample = if source_channels == 1 {
                interpolate_sample(
                    samples,
                    left_frame,
                    right_frame,
                    0,
                    source_channels,
                    fraction,
                )
            } else if output_channels == 1 {
                let mut sum = 0.0;
                for source_channel in 0..source_channels {
                    sum += interpolate_sample(
                        samples,
                        left_frame,
                        right_frame,
                        source_channel,
                        source_channels,
                        fraction,
                    );
                }
                sum / source_channels as f32
            } else {
                interpolate_sample(
                    samples,
                    left_frame,
                    right_frame,
                    output_channel.min(source_channels - 1),
                    source_channels,
                    fraction,
                )
            };
            output[output_frame * output_channels + output_channel] = sample;
        }
    }
    Ok(output)
}

#[cfg(target_os = "windows")]
fn interpolate_sample(
    samples: &[f32],
    left_frame: usize,
    right_frame: usize,
    channel: usize,
    channels: usize,
    fraction: f32,
) -> f32 {
    let left = samples[left_frame * channels + channel];
    let right = samples[right_frame * channels + channel];
    left + (right - left) * fraction
}

#[cfg(target_os = "windows")]
unsafe fn write_render_frames(
    render_client: &windows::Win32::Media::Audio::IAudioRenderClient,
    samples: &[f32],
    frame_start: usize,
    frame_count: usize,
    format: WasapiFormat,
) -> Result<(), String> {
    if frame_count == 0 {
        return Ok(());
    }
    let data = render_client
        .GetBuffer(frame_count as u32)
        .map_err(|error| format_windows_error("WASAPI buffer acquisition failed", error))?;
    let bytes = std::slice::from_raw_parts_mut(data, frame_count * format.block_align);
    let bytes_per_sample = (format.bits_per_sample / 8) as usize;
    for frame in 0..frame_count {
        for channel in 0..format.channels as usize {
            let sample = samples[(frame_start + frame) * format.channels as usize + channel]
                .clamp(-1.0, 1.0);
            let offset = frame * format.block_align + channel * bytes_per_sample;
            let destination = &mut bytes[offset..offset + bytes_per_sample];
            if format.is_float {
                if format.bits_per_sample == 32 {
                    destination.copy_from_slice(&sample.to_le_bytes());
                } else {
                    destination.copy_from_slice(&(sample as f64).to_le_bytes());
                }
            } else {
                match format.bits_per_sample {
                    16 => destination
                        .copy_from_slice(&((sample * 32767.0).round() as i16).to_le_bytes()),
                    24 => {
                        let value = (sample * 8_388_607.0).round() as i32;
                        destination[..3].copy_from_slice(&value.to_le_bytes()[..3]);
                    }
                    32 => destination.copy_from_slice(
                        &((sample * 2_147_483_647.0).round() as i32).to_le_bytes(),
                    ),
                    _ => unreachable!("unsupported format was rejected before playback"),
                }
            }
        }
    }
    render_client
        .ReleaseBuffer(frame_count as u32, 0)
        .map_err(|error| format_windows_error("WASAPI buffer release failed", error))
}

#[cfg(target_os = "windows")]
fn wait_for_wasapi_event(event: windows::Win32::Foundation::HANDLE) -> Result<(), String> {
    use windows::Win32::Foundation::{WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows::Win32::System::Threading::WaitForSingleObject;

    let wait_result = unsafe { WaitForSingleObject(event, 5_000) };
    if wait_result == WAIT_OBJECT_0 {
        Ok(())
    } else if wait_result == WAIT_TIMEOUT {
        Err("WASAPI render event timed out".to_owned())
    } else if wait_result == WAIT_FAILED {
        Err("WASAPI render event wait failed".to_owned())
    } else {
        Err(format!(
            "WASAPI returned unexpected wait result: {}",
            wait_result.0
        ))
    }
}

#[cfg(target_os = "windows")]
fn format_hresult(context: &str, error: windows::core::HRESULT) -> String {
    format!("{context}: HRESULT 0x{:08X}", error.0 as u32)
}

#[cfg(target_os = "windows")]
fn format_windows_error(context: &str, error: windows::core::Error) -> String {
    format_hresult(context, error.code())
}

#[cfg(target_os = "windows")]
fn resolve_runtime_file(
    environment_variable: &str,
    relative_path: &std::path::Path,
    display_name: &str,
) -> Result<std::path::PathBuf, String> {
    use std::path::PathBuf;

    if let Ok(value) = std::env::var(environment_variable) {
        let path = PathBuf::from(value);
        if path.is_file() {
            return Ok(path);
        }
        return Err(format!(
            "{environment_variable} points to a missing file: {}",
            path.display()
        ));
    }

    let mut candidates = Vec::new();
    if let Ok(executable) = std::env::current_exe() {
        if let Some(directory) = executable.parent() {
            candidates.push(directory.join(relative_path));
        }
    }
    if let Ok(directory) = std::env::current_dir() {
        candidates.push(directory.join(relative_path));
    }

    candidates
        .into_iter()
        .find(|path| path.is_file())
        .ok_or_else(|| {
            format!(
                "未找到 Piper 文件 {display_name}。请按 piper\\piper.exe 和 piper\\models 目录结构放置文件，或设置环境变量 {environment_variable}。"
            )
        })
}

#[cfg(not(target_os = "windows"))]
fn speak_platform(_text: String) -> Result<(), String> {
    Err("Piper speech is currently configured for Windows only".to_owned())
}
