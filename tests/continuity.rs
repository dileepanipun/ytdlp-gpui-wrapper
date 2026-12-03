use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use ytdlp_gpui_wrapper::ytdlp::{ytdlp_args, ActiveSession, Quality};

fn unique_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "ytdlp-gpui-continuity-{label}-{}-{nanos}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

/// Simulates: download starts → progress is saved → app closes → app reopens and resumes.
#[test]
fn closed_mid_download_session_can_be_restored() {
    let dir = unique_dir("restore");
    let session_path = dir.join("active-session");

    let mid_download = ActiveSession {
        url: "https://www.youtube.com/watch?v=jNQXAC9IVRw".into(),
        quality: Quality::P720,
        output_dir: dir.join("downloads"),
        progress: 41.25,
    };
    mid_download
        .save_to(&session_path)
        .expect("persist session before accidental close");

    // App process exits here; only the session file remains on disk.
    drop(mid_download);

    let restored = ActiveSession::load_from(&session_path)
        .expect("reopening the app should find the unfinished session");

    assert_eq!(
        restored.url,
        "https://www.youtube.com/watch?v=jNQXAC9IVRw"
    );
    assert_eq!(restored.quality, Quality::P720);
    assert_eq!(restored.output_dir, dir.join("downloads"));
    assert!((restored.progress - 41.25).abs() < f32::EPSILON);

    let _ = std::fs::remove_dir_all(&dir);
}

/// Progress checkpoints written during a download must survive and overwrite older state.
#[test]
fn progress_checkpoints_overwrite_previous_session() {
    let dir = unique_dir("progress");
    let session_path = dir.join("active-session");

    let mut session = ActiveSession {
        url: "https://example.com/watch?v=continuity".into(),
        quality: Quality::Best,
        output_dir: dir.join("out"),
        progress: 10.0,
    };
    session.save_to(&session_path).unwrap();

    session.progress = 63.0;
    session.save_to(&session_path).unwrap();

    let loaded = ActiveSession::load_from(&session_path).unwrap();
    assert!((loaded.progress - 63.0).abs() < f32::EPSILON);
    assert_eq!(loaded.quality, Quality::Best);

    let _ = std::fs::remove_dir_all(&dir);
}

/// Finished / cancelled downloads clear resume state so the next launch stays idle.
#[test]
fn clearing_session_disables_auto_resume() {
    let dir = unique_dir("clear");
    let session_path = dir.join("active-session");

    ActiveSession {
        url: "https://example.com/a".into(),
        quality: Quality::AudioOnly,
        output_dir: dir.clone(),
        progress: 88.0,
    }
    .save_to(&session_path)
    .unwrap();

    assert!(session_path.is_file());
    std::fs::remove_file(&session_path).expect("clear session like Finished/Cancelled");
    assert!(ActiveSession::load_from(&session_path).is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn every_quality_survives_session_roundtrip() {
    let dir = unique_dir("quality");
    let session_path = dir.join("active-session");

    for quality in Quality::ALL {
        let session = ActiveSession {
            url: format!("https://example.com/{}", quality.label()),
            quality,
            output_dir: dir.join(quality.label()),
            progress: 12.5,
        };
        session.save_to(&session_path).unwrap();
        let loaded = ActiveSession::load_from(&session_path).unwrap();
        assert_eq!(loaded.quality, quality);
        assert_eq!(loaded.url, session.url);
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn incomplete_or_corrupt_session_is_ignored() {
    assert!(ActiveSession::parse("").is_none());
    assert!(ActiveSession::parse("url=\nquality=best\noutput_dir=/tmp\n").is_none());
    assert!(ActiveSession::parse(
        "url=https://example.com\nquality=not-a-real-quality\noutput_dir=/tmp\n"
    )
    .is_none());
    assert!(ActiveSession::parse("this is not a session file").is_none());
}

#[test]
fn download_args_enable_yt_dlp_continue_for_partial_files() {
    let args = ytdlp_args(
        "https://www.youtube.com/watch?v=jNQXAC9IVRw",
        Quality::P480,
        &PathBuf::from("/tmp/ytdlp-out"),
    );

    assert!(
        args.iter().any(|arg| arg == "--continue"),
        "continuity requires yt-dlp --continue so partial files resume: {args:?}"
    );
    assert!(args.iter().any(|arg| arg == "--no-playlist"));
    assert_eq!(
        args.last().map(String::as_str),
        Some("https://www.youtube.com/watch?v=jNQXAC9IVRw")
    );
}
