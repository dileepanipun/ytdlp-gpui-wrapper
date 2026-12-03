use std::path::PathBuf;

// Smoke tests that the host tools the wrapper shells out to are usable.
#[test]
fn yt_dlp_and_ffmpeg_are_available() {
    assert!(
        std::process::Command::new("yt-dlp")
            .arg("--version")
            .status()
            .expect("spawn yt-dlp")
            .success()
    );
    assert!(
        std::process::Command::new("ffmpeg")
            .arg("-version")
            .status()
            .expect("spawn ffmpeg")
            .success()
    );
}

#[test]
fn downloads_short_video_to_temp_dir() {
    let out = std::env::temp_dir().join(format!(
        "ytdlp-gpui-wrapper-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();

    let template = out
        .join("%(title).80B [%(id)s].%(ext)s")
        .to_string_lossy()
        .into_owned();

    // First YouTube video — short and stable.
    let status = std::process::Command::new("yt-dlp")
        .args([
            "--newline",
            "--no-playlist",
            "--no-mtime",
            "-f",
            "bv*[height<=360]+ba/b[height<=360]/b",
            "-o",
            &template,
            "https://www.youtube.com/watch?v=jNQXAC9IVRw",
        ])
        .status()
        .expect("spawn yt-dlp download");

    assert!(status.success(), "yt-dlp failed: {status}");

    let files: Vec<PathBuf> = std::fs::read_dir(&out)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file())
        .collect();

    assert!(
        !files.is_empty(),
        "expected at least one downloaded file in {out:?}"
    );
    let _ = std::fs::remove_dir_all(&out);
}
