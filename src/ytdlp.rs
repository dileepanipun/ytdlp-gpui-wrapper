use regex::Regex;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    Best,
    P1080,
    P720,
    P480,
    AudioOnly,
}

impl Quality {
    pub const ALL: [Quality; 5] = [
        Quality::Best,
        Quality::P1080,
        Quality::P720,
        Quality::P480,
        Quality::AudioOnly,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Quality::Best => "Best",
            Quality::P1080 => "1080p",
            Quality::P720 => "720p",
            Quality::P480 => "480p",
            Quality::AudioOnly => "Audio",
        }
    }

    fn format_args(self) -> Vec<&'static str> {
        match self {
            Quality::Best => vec!["-f", "bv*+ba/b"],
            Quality::P1080 => vec!["-f", "bv*[height<=1080]+ba/b[height<=1080]/b"],
            Quality::P720 => vec!["-f", "bv*[height<=720]+ba/b[height<=720]/b"],
            Quality::P480 => vec!["-f", "bv*[height<=480]+ba/b[height<=480]/b"],
            Quality::AudioOnly => vec!["-x", "--audio-format", "mp3", "--audio-quality", "0"],
        }
    }
}

#[derive(Debug, Clone)]
pub enum DownloadEvent {
    Started,
    Progress {
        percent: f32,
        speed: String,
        eta: String,
    },
    Log(String),
    Finished(PathBuf),
    Failed(String),
    Cancelled,
}

pub struct DownloadJob {
    pub cancel: Arc<AtomicBool>,
    pub events: Receiver<DownloadEvent>,
    _worker: JoinHandle<()>,
}

impl DownloadJob {
    pub fn start(url: String, quality: Quality, output_dir: PathBuf) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let cancel_flag = Arc::clone(&cancel);

        let worker = thread::spawn(move || {
            run_download(url, quality, output_dir, cancel_flag, tx);
        });

        Self {
            cancel,
            events: rx,
            _worker: worker,
        }
    }

    pub fn request_cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    pub fn drain_events(&self) -> Vec<DownloadEvent> {
        let mut events = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            events.push(event);
        }
        events
    }
}

fn run_download(
    url: String,
    quality: Quality,
    output_dir: PathBuf,
    cancel: Arc<AtomicBool>,
    tx: Sender<DownloadEvent>,
) {
    let _ = tx.send(DownloadEvent::Started);

    if let Err(err) = std::fs::create_dir_all(&output_dir) {
        let _ = tx.send(DownloadEvent::Failed(format!(
            "Could not create output directory: {err}"
        )));
        return;
    }

    if which("yt-dlp").is_none() {
        let _ = tx.send(DownloadEvent::Failed(
            "yt-dlp was not found on PATH. Install it first.".into(),
        ));
        return;
    }

    let output_template = output_dir
        .join("%(title).200B [%(id)s].%(ext)s")
        .to_string_lossy()
        .into_owned();

    let mut args = vec![
        "--newline".to_string(),
        "--no-playlist".to_string(),
        "--no-mtime".to_string(),
        "--progress".to_string(),
        "-o".to_string(),
        output_template,
    ];

    for arg in quality.format_args() {
        args.push(arg.to_string());
    }

    args.push(url);

    let _ = tx.send(DownloadEvent::Log(format!(
        "$ yt-dlp {}",
        args.iter()
            .map(|a| {
                if a.contains(' ') {
                    format!("\"{a}\"")
                } else {
                    a.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    )));

    let mut child = match Command::new("yt-dlp")
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(err) => {
            let _ = tx.send(DownloadEvent::Failed(format!(
                "Failed to start yt-dlp: {err}"
            )));
            return;
        }
    };

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let destination_re =
        Regex::new(r#"(?i)(?:Destination:|Merging formats into)\s+"?(.+?)"?\s*$"#)
            .expect("destination regex");

    let mut last_path: Option<PathBuf> = None;

    let reader_tx = tx.clone();
    let stdout_thread = stdout.map(|stdout| {
        let destination_re = destination_re.clone();
        thread::spawn(move || {
            let mut last_path = None;
            for line in BufReader::new(stdout).lines().flatten() {
                handle_line(&line, &destination_re, &reader_tx, &mut last_path);
            }
            last_path
        })
    });

    let stderr_tx = tx.clone();
    let stderr_thread = stderr.map(|stderr| {
        let destination_re = destination_re.clone();
        thread::spawn(move || {
            let mut last_path = None;
            for line in BufReader::new(stderr).lines().flatten() {
                handle_line(&line, &destination_re, &stderr_tx, &mut last_path);
            }
            last_path
        })
    });

    loop {
        if cancel.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = tx.send(DownloadEvent::Cancelled);
            return;
        }

        match child.try_wait() {
            Ok(Some(status)) => {
                if let Some(handle) = stdout_thread {
                    if let Ok(path) = handle.join() {
                        last_path = path.or(last_path);
                    }
                }
                if let Some(handle) = stderr_thread {
                    if let Ok(path) = handle.join() {
                        last_path = path.or(last_path);
                    }
                }

                if cancel.load(Ordering::SeqCst) {
                    let _ = tx.send(DownloadEvent::Cancelled);
                } else if status.success() {
                    let path = last_path.unwrap_or_else(|| output_dir.clone());
                    let _ = tx.send(DownloadEvent::Finished(path));
                } else {
                    let _ = tx.send(DownloadEvent::Failed(format!(
                        "yt-dlp exited with {status}"
                    )));
                }
                return;
            }
            Ok(None) => thread::sleep(std::time::Duration::from_millis(100)),
            Err(err) => {
                let _ = tx.send(DownloadEvent::Failed(format!(
                    "Failed while waiting for yt-dlp: {err}"
                )));
                return;
            }
        }
    }
}

/// Parsed fields from a yt-dlp `[download] N% …` progress line.
#[derive(Debug, Clone, PartialEq)]
pub struct ProgressUpdate {
    pub percent: f32,
    pub speed: Option<String>,
    pub eta: Option<String>,
}

fn progress_regex() -> &'static Regex {
    // `.*?` must live *inside* the optional speed/ETA groups. Otherwise the
    // engine matches only the percent and leaves speed/ETA as None even when
    // both are present later on the same line.
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?x)
            \[download\]\s+
            (?P<percent>\d+(?:\.\d+)?)%
            (?:.*?at\s+(?P<speed>\S+(?:\s+B/s)?))?
            (?:.*?ETA\s+(?P<eta>\S+))?
            ",
        )
        .expect("progress regex")
    })
}

/// Parse a single yt-dlp stdout/stderr line for download progress.
pub fn parse_progress_line(line: &str) -> Option<ProgressUpdate> {
    let caps = progress_regex().captures(line.trim())?;
    let percent = caps
        .name("percent")
        .and_then(|m| m.as_str().parse::<f32>().ok())?;
    let speed = caps
        .name("speed")
        .map(|m| m.as_str().to_string())
        .filter(|s| !s.is_empty());
    let eta = caps
        .name("eta")
        .map(|m| m.as_str().to_string())
        .filter(|s| !s.is_empty());
    Some(ProgressUpdate {
        percent,
        speed,
        eta,
    })
}

fn handle_line(
    line: &str,
    destination_re: &Regex,
    tx: &Sender<DownloadEvent>,
    last_path: &mut Option<PathBuf>,
) {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return;
    }

    if let Some(update) = parse_progress_line(trimmed) {
        let _ = tx.send(DownloadEvent::Progress {
            percent: update.percent,
            speed: update.speed.unwrap_or_else(|| "—".into()),
            eta: update.eta.unwrap_or_else(|| "—".into()),
        });
    }

    if let Some(caps) = destination_re.captures(trimmed) {
        let path = PathBuf::from(caps[1].trim_matches('"'));
        *last_path = Some(path);
    }

    let _ = tx.send(DownloadEvent::Log(trimmed.to_string()));
}

fn which(bin: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths).find_map(|dir| {
            let full = dir.join(bin);
            if full.is_file() {
                Some(full)
            } else {
                None
            }
        })
    })
}

pub fn default_download_dir() -> PathBuf {
    dirs::download_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("ytdlp-gpui")
}

pub fn path_display(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_speed_and_eta_from_typical_progress_line() {
        let update = parse_progress_line(
            "[download]   0.6% of ~ 1234.56MiB at  234.56KiB/s ETA 01:29:23",
        )
        .expect("progress line");
        assert!((update.percent - 0.6).abs() < f32::EPSILON);
        assert_eq!(update.speed.as_deref(), Some("234.56KiB/s"));
        assert_eq!(update.eta.as_deref(), Some("01:29:23"));
    }

    #[test]
    fn parses_fragment_progress_and_unknown_speed() {
        let frag = parse_progress_line(
            "[download]  45.2% of ~  100.00MiB at  500.00KiB/s ETA 00:01:45 (frag 12/50)",
        )
        .expect("frag line");
        assert!((frag.percent - 45.2).abs() < f32::EPSILON);
        assert_eq!(frag.speed.as_deref(), Some("500.00KiB/s"));
        assert_eq!(frag.eta.as_deref(), Some("00:01:45"));

        let unknown =
            parse_progress_line("[download]   0.0% of ? at Unknown B/s ETA Unknown")
                .expect("unknown speed line");
        assert_eq!(unknown.speed.as_deref(), Some("Unknown B/s"));
        assert_eq!(unknown.eta.as_deref(), Some("Unknown"));
    }

    #[test]
    fn ignores_non_progress_download_lines() {
        assert!(parse_progress_line("[download] Destination: /tmp/foo.mp4").is_none());
        assert!(parse_progress_line("[download] Downloading item 1 of 1").is_none());
    }
}
