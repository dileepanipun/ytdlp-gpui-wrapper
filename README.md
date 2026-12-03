# ytdlp-gpui-wrapper

A free and open-source desktop app for downloading videos and audio. It is a small [GPUI](https://www.gpui.rs/) window that runs [`yt-dlp`](https://github.com/yt-dlp/yt-dlp) on your machine and shows progress while the download runs.

You can download this project, build it, and use it on your own computer. There is no account, no sign-in, and no phone-home. The program only talks to the site you paste a link from, through the `yt-dlp` and `ffmpeg` tools you install yourself.

The app is released under the [MIT License](LICENSE). You may use it, change it, and share it, including in your own projects. Keep the copyright notice in the license file when you redistribute it.

This project is not affiliated with YouTube, yt-dlp, or the GPUI / Zed projects. You are responsible for following the rules of the sites you download from.

## What it does

- Accepts any `http://` or `https://` URL that `yt-dlp` supports (YouTube and the many other sites yt-dlp knows).
- Downloads one video at a time. Playlists are not expanded (`--no-playlist`).
- Quality presets: **Best**, **1080p**, **720p**, **480p**, and **Audio** (MP3).
- Shows live percent, speed, ETA, and a log of yt-dlp output.
- Lets you cancel a download that is still running.
- Writes files into your Downloads folder, inside a `ytdlp-gpui` directory. On a typical Linux desktop that is `~/Downloads/ytdlp-gpui`.
- Names files from the video title and id: `Title [videoId].ext`.

Video presets ask yt-dlp for the best video and audio that fit the height cap, then merge them. The Audio preset extracts MP3 at the highest VBR setting (`--audio-quality 0`). Merging and MP3 extraction need `ffmpeg`.

## What you need

A Linux desktop session (Wayland or X11) with a working GPU driver. The app has been run on [Omarchy](https://omarchy.org/). GPUI opens a native window, so this is a desktop program, not a server or a browser page.

Install these three tools and make sure each one is on your `PATH`:

| Tool | Why |
| --- | --- |
| Rust (stable), via rustup or your distro | Builds the app |
| `yt-dlp` | Does the actual download |
| `ffmpeg` | Merges video and audio, and extracts MP3 |

Check them:

```bash
rustc --version
yt-dlp --version
ffmpeg -version
```

Each command should print a version. If a command is not found, install that tool before you build.

## Install the tools

### Arch Linux and Omarchy

```bash
sudo pacman -S --needed rustup yt-dlp ffmpeg
rustup default stable
source "$HOME/.cargo/env"
```

### Debian and Ubuntu

`ffmpeg` is in the distro repositories. Current `yt-dlp` is easiest to install from the upstream release, because distro packages are often old.

```bash
sudo apt update
sudo apt install -y ffmpeg curl build-essential pkg-config ca-certificates
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"
sudo curl -L https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp -o /usr/local/bin/yt-dlp
sudo chmod a+rx /usr/local/bin/yt-dlp
```

### Fedora

```bash
sudo dnf install -y yt-dlp ffmpeg curl
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"
```

If `yt-dlp` is not in your Fedora version, use the same `/usr/local/bin/yt-dlp` curl command as in the Debian section.

### Other systems

1. Install [rustup](https://rustup.rs/) and run `rustup default stable`.
2. Install [ffmpeg](https://ffmpeg.org/) from your package manager.
3. Install [yt-dlp](https://github.com/yt-dlp/yt-dlp#installation) and confirm `yt-dlp --version` works in the same terminal you will use to build.

Open a new terminal after installing Rust so `cargo` is on your `PATH`. If `cargo` is still missing, run `source "$HOME/.cargo/env"`.

## Get the source and run it

```bash
git clone https://github.com/dileepanipun/ytdlp-gpui-wrapper.git
cd ytdlp-gpui-wrapper
cargo run --release
```

The first release build compiles GPUI and its dependencies. That can take several minutes. Later builds are much faster.

A debug build is fine while you are changing the code:

```bash
cargo run
```

The window is about 780×640. It starts with the URL field focused and the status line `Ready — paste a YouTube URL and press Download`.

## Use the app

1. Copy a video link, then click **Paste** or press `Ctrl+V`. You can also click the URL field and type the link. `Backspace` deletes the last character.
2. Pick a quality. **Best** is the default. Buttons stay disabled while a download is running.
3. Press **Download** or `Enter`.
4. Watch the bar, speed, ETA, and log. The log keeps the latest lines and shows the yt-dlp command that was started.
5. Press **Cancel** or `Esc` to stop the current download. A finished file stays in the output folder. A cancelled run may leave a partial file there; delete that file if you do not want it.
6. Press `Ctrl+Q` to quit.

The line under the quality buttons shows the folder that will receive the file.

| Key | Action |
| --- | --- |
| `Ctrl+V` or `Ctrl+Shift+V` | Paste the clipboard into the URL field |
| `Ctrl+L` | Clear the URL |
| `Enter` | Start the download |
| `Esc` | Cancel the download |
| `Ctrl+Q` | Quit |
| `Backspace` | Delete the last character of the URL, when the field is focused |

The URL must start with `http://` or `https://`. An empty field, or a value that is not an HTTP URL, is rejected and the status line says why.

If yt-dlp is not on `PATH`, the log reports that and the download stops. Install it, open a new terminal, and run the app again.

## Build from a downloaded archive

If you download a zip or tar from GitHub instead of cloning:

1. Unpack it.
2. Open a terminal in the unpacked directory (the one that contains `Cargo.toml`).
3. Run `cargo run --release`.

Keep the `vendor/` directory. The build uses a small local patch of the `xattr` crate so the project compiles with current Linux `libc`. That vendored crate is the upstream 0.2.3 release with the patch, and it stays under its own MIT / Apache-2.0 license. You do not install it separately.

## Develop

```bash
cargo test
```

One test only checks that `yt-dlp` and `ffmpeg` run. Another downloads a short public YouTube video into a temporary directory and then deletes it, so that test needs a network connection.

The download logic lives in `src/ytdlp.rs`. The window lives in `src/main.rs`.

## License

This application is MIT licensed. See [LICENSE](LICENSE).

`vendor/xattr` is a patched copy of [xattr](https://github.com/Stebalien/xattr) 0.2.3 by Steven Allen, licensed under MIT or Apache-2.0. Its license terms stay with that directory.
