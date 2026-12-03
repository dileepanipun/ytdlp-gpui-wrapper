use std::path::PathBuf;
use std::time::Duration;

use gpui::{
    actions, div, prelude::*, px, relative, rgb, size, App, Application, Bounds, Context,
    FocusHandle, Focusable, KeyBinding, MouseButton, MouseDownEvent, MouseUpEvent, SharedString,
    Task, Window, WindowBounds, WindowOptions,
};

use ytdlp_gpui_wrapper::ytdlp::{
    default_download_dir, path_display, ActiveSession, DownloadEvent, DownloadJob, Quality,
};

actions!(
    ytdlp_app,
    [PasteUrl, ClearUrl, StartDownload, CancelDownload, Quit]
);

struct YtDlpApp {
    url: String,
    url_focused: bool,
    quality: Quality,
    output_dir: PathBuf,
    status: SharedString,
    progress: f32,
    speed: SharedString,
    eta: SharedString,
    log: Vec<SharedString>,
    downloading: bool,
    job: Option<DownloadJob>,
    poll_task: Option<Task<()>>,
    focus_handle: FocusHandle,
}

impl Focusable for YtDlpApp {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl YtDlpApp {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut app = Self {
            url: String::new(),
            url_focused: true,
            quality: Quality::Best,
            output_dir: default_download_dir(),
            status: "Ready — paste a YouTube URL and press Download".into(),
            progress: 0.0,
            speed: "—".into(),
            eta: "—".into(),
            log: Vec::new(),
            downloading: false,
            job: None,
            poll_task: None,
            focus_handle: cx.focus_handle(),
        };

        if let Some(session) = ActiveSession::load() {
            app.restore_session(session, cx);
        }

        app
    }

    fn restore_session(&mut self, session: ActiveSession, cx: &mut Context<Self>) {
        self.url = session.url;
        self.quality = session.quality;
        self.output_dir = session.output_dir;
        self.progress = session.progress;
        self.url_focused = false;
        self.status = format!(
            "Resuming previous download from {:.1}%…",
            session.progress
        )
        .into();
        self.push_log(format!(
            "Restored session at {:.1}% — continuing with yt-dlp",
            session.progress
        ));
        self.begin_download_inner(true, cx);
    }

    fn persist_session(&self) {
        let session = ActiveSession {
            url: self.url.trim().to_string(),
            quality: self.quality,
            output_dir: self.output_dir.clone(),
            progress: self.progress,
        };
        if let Err(err) = session.save() {
            // Continuity is best-effort; keep the UI responsive if the disk write fails.
            eprintln!("failed to save active session: {err}");
        }
    }

    fn clear_session(&self) {
        ActiveSession::clear();
    }

    fn push_log(&mut self, line: impl Into<SharedString>) {
        self.log.push(line.into());
        if self.log.len() > 200 {
            let drain = self.log.len() - 200;
            self.log.drain(0..drain);
        }
    }

    fn paste_from_clipboard(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = cx.read_from_clipboard() {
            if let Some(text) = item.text() {
                let text = text.trim();
                if !text.is_empty() {
                    self.url = text.to_string();
                    self.url_focused = true;
                    self.status = "URL pasted from clipboard".into();
                    cx.notify();
                }
            }
        }
    }

    fn paste_url(&mut self, _: &PasteUrl, window: &mut Window, cx: &mut Context<Self>) {
        self.paste_from_clipboard(window, cx);
    }

    fn clear_url(&mut self, _: &ClearUrl, _window: &mut Window, cx: &mut Context<Self>) {
        self.url.clear();
        self.status = "URL cleared".into();
        cx.notify();
    }

    fn set_quality(&mut self, quality: Quality, cx: &mut Context<Self>) {
        if self.downloading {
            return;
        }
        self.quality = quality;
        self.status = format!("Quality set to {}", quality.label()).into();
        cx.notify();
    }

    fn begin_download(&mut self, cx: &mut Context<Self>) {
        self.begin_download_inner(false, cx);
    }

    fn begin_download_inner(&mut self, resuming: bool, cx: &mut Context<Self>) {
        if self.downloading {
            return;
        }

        let url = self.url.trim().to_string();
        if url.is_empty() {
            self.status = "Paste a video URL first".into();
            self.clear_session();
            cx.notify();
            return;
        }

        if !(url.starts_with("http://") || url.starts_with("https://")) {
            self.status = "URL must start with http:// or https://".into();
            self.clear_session();
            cx.notify();
            return;
        }

        self.downloading = true;
        if !resuming {
            self.progress = 0.0;
            self.log.clear();
            self.status = "Starting download…".into();
        }
        self.speed = "—".into();
        self.eta = "—".into();
        self.push_log(format!("Output: {}", path_display(&self.output_dir)));
        if resuming {
            self.push_log("Continuity: yt-dlp will reuse any partial files");
        }

        self.persist_session();

        let job = DownloadJob::start(url, self.quality, self.output_dir.clone());
        self.job = Some(job);
        self.start_polling(cx);
        cx.notify();
    }

    fn start_download(
        &mut self,
        _: &StartDownload,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.begin_download(cx);
    }

    fn request_cancel(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = &self.job {
            job.request_cancel();
            self.status = "Cancelling…".into();
            cx.notify();
        }
    }

    fn cancel_download(
        &mut self,
        _: &CancelDownload,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.request_cancel(cx);
    }

    fn start_polling(&mut self, cx: &mut Context<Self>) {
        self.poll_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;

                let done = this
                    .update(cx, |app, cx| {
                        app.poll_job(cx);
                        !app.downloading
                    })
                    .unwrap_or(true);

                if done {
                    break;
                }
            }
        }));
    }

    fn poll_job(&mut self, cx: &mut Context<Self>) {
        let Some(job) = &self.job else {
            return;
        };

        let events = job.drain_events();
        if events.is_empty() {
            return;
        }

        for event in events {
            match event {
                DownloadEvent::Started => {
                    self.status = "Downloading…".into();
                    self.persist_session();
                }
                DownloadEvent::Progress {
                    percent,
                    speed,
                    eta,
                } => {
                    let percent = percent.clamp(0.0, 100.0);
                    let crossed_percent =
                        percent as u32 != self.progress as u32 || percent >= 100.0;
                    self.progress = percent;
                    // Keep the last known speed/ETA when a progress tick omits them
                    // (e.g. completion lines with no ETA) instead of flashing "—".
                    if speed != "—" {
                        self.speed = speed.into();
                    }
                    if eta != "—" {
                        self.eta = eta.into();
                    }
                    self.status = format!("Downloading… {percent:.1}%").into();
                    if crossed_percent {
                        self.persist_session();
                    }
                }
                DownloadEvent::Log(line) => self.push_log(line),
                DownloadEvent::Finished(path) => {
                    self.downloading = false;
                    self.progress = 100.0;
                    self.status = format!("Finished: {}", path_display(&path)).into();
                    self.push_log(format!("Saved to {}", path_display(&path)));
                    self.job = None;
                    self.poll_task = None;
                    self.clear_session();
                }
                DownloadEvent::Failed(err) => {
                    self.downloading = false;
                    self.status = format!("Failed: {err}").into();
                    self.push_log(err);
                    self.job = None;
                    self.poll_task = None;
                    self.clear_session();
                }
                DownloadEvent::Cancelled => {
                    self.downloading = false;
                    self.status = "Download cancelled".into();
                    self.push_log("Cancelled by user");
                    self.job = None;
                    self.poll_task = None;
                    self.clear_session();
                }
            }
        }

        cx.notify();
    }

    fn on_url_click(&mut self, _: &MouseDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.url_focused = true;
        cx.notify();
    }

    fn on_keystroke(&mut self, keystroke: &gpui::Keystroke, cx: &mut Context<Self>) {
        if !self.url_focused || self.downloading {
            return;
        }

        if keystroke.key == "backspace" {
            self.url.pop();
            cx.notify();
            return;
        }

        if let Some(ch) = keystroke.key_char.as_ref() {
            if !ch.is_empty() && !keystroke.modifiers.control && !keystroke.modifiers.platform {
                self.url.push_str(ch);
                cx.notify();
            }
        }
    }

    fn quality_button(&self, quality: Quality, cx: &mut Context<Self>) -> impl IntoElement {
        let selected = self.quality == quality;
        let disabled = self.downloading;

        div()
            .id(SharedString::from(format!("quality-{}", quality.label())))
            .px_3()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(if selected {
                rgb(0xe8a838)
            } else {
                rgb(0x3a3f4b)
            })
            .bg(if selected {
                rgb(0x3a3018)
            } else {
                rgb(0x23262e)
            })
            .text_color(if selected {
                rgb(0xffd27a)
            } else {
                rgb(0xc8cdd8)
            })
            .opacity(if disabled { 0.5 } else { 1.0 })
            .cursor_pointer()
            .hover(move |style| {
                if disabled {
                    style
                } else {
                    style.bg(rgb(0x2c313c))
                }
            })
            .child(quality.label())
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseUpEvent, _window, cx| {
                    this.set_quality(quality, cx);
                }),
            )
    }

    fn action_button(
        &self,
        id: &'static str,
        label: &'static str,
        accent: bool,
        enabled: bool,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl IntoElement {
        div()
            .id(id)
            .px_4()
            .py_2()
            .rounded_md()
            .bg(if !enabled {
                rgb(0x2a2e36)
            } else if accent {
                rgb(0xc47a12)
            } else {
                rgb(0x343a46)
            })
            .text_color(if enabled {
                rgb(0xffffff)
            } else {
                rgb(0x8b919e)
            })
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .opacity(if enabled { 1.0 } else { 0.55 })
            .when(enabled, |el| {
                el.cursor_pointer().hover(|style| {
                    style.bg(if accent {
                        rgb(0xd98a1c)
                    } else {
                        rgb(0x3f4654)
                    })
                })
            })
            .child(label)
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseUpEvent, window, cx| {
                    if enabled {
                        on_click(this, window, cx);
                    }
                }),
            )
    }
}

impl Render for YtDlpApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let progress_width = (self.progress / 100.0).clamp(0.0, 1.0);
        let url_display = if self.url.is_empty() {
            SharedString::from("https://www.youtube.com/watch?v=…")
        } else {
            SharedString::from(self.url.clone())
        };
        let url_color = if self.url.is_empty() {
            rgb(0x6b7280)
        } else {
            rgb(0xe8eaef)
        };

        div()
            .key_context("YtDlpApp")
            .track_focus(&self.focus_handle(cx))
            .on_action(cx.listener(Self::paste_url))
            .on_action(cx.listener(Self::clear_url))
            .on_action(cx.listener(Self::start_download))
            .on_action(cx.listener(Self::cancel_download))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x12141a))
            .text_color(rgb(0xe8eaef))
            .font_family("JetBrainsMono Nerd Font")
            .child(
                div()
                    .px_6()
                    .py_4()
                    .border_b_1()
                    .border_color(rgb(0x2a2e38))
                    .bg(rgb(0x171a21))
                    .child(
                        div()
                            .text_xl()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb(0xffd27a))
                            .child("yt-dlp"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(0x9aa3b2))
                            .child("GPUI desktop wrapper for YouTube downloads"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .p_6()
                    .flex_1()
                    .child(
                        div()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(0x9aa3b2))
                                    .mb_1()
                                    .child("VIDEO URL"),
                            )
                            .child(
                                div()
                                    .id("url-field")
                                    .flex()
                                    .items_center()
                                    .px_3()
                                    .py_2()
                                    .rounded_md()
                                    .bg(rgb(0x1c2028))
                                    .border_1()
                                    .border_color(if self.url_focused {
                                        rgb(0xe8a838)
                                    } else {
                                        rgb(0x343a46)
                                    })
                                    .min_h(px(40.))
                                    .cursor_text()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(Self::on_url_click),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .text_sm()
                                            .text_color(url_color)
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .child(url_display),
                                    ),
                            )
                            .child(
                                div()
                                    .mt_2()
                                    .flex()
                                    .gap_2()
                                    .child(self.action_button(
                                        "paste",
                                        "Paste",
                                        false,
                                        !self.downloading,
                                        cx,
                                        |this, window, cx| {
                                            this.paste_from_clipboard(window, cx);
                                        },
                                    ))
                                    .child(self.action_button(
                                        "clear",
                                        "Clear",
                                        false,
                                        !self.downloading && !self.url.is_empty(),
                                        cx,
                                        |this, _window, cx| {
                                            this.url.clear();
                                            this.status = "URL cleared".into();
                                            cx.notify();
                                        },
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(0x9aa3b2))
                                    .mb_1()
                                    .child("QUALITY"),
                            )
                            .child(div().flex().gap_2().children(
                                Quality::ALL.into_iter().map(|q| self.quality_button(q, cx)),
                            )),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(0x9aa3b2))
                            .child(format!("Save to  {}", path_display(&self.output_dir))),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(self.action_button(
                                "download",
                                "Download",
                                true,
                                !self.downloading,
                                cx,
                                |this, _window, cx| {
                                    this.begin_download(cx);
                                },
                            ))
                            .child(self.action_button(
                                "cancel",
                                "Cancel",
                                false,
                                self.downloading,
                                cx,
                                |this, _window, cx| {
                                    this.request_cancel(cx);
                                },
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .justify_between()
                                    .text_sm()
                                    .child(self.status.clone())
                                    .child(format!(
                                        "{:.1}%  ·  {}  ·  ETA {}",
                                        self.progress, self.speed, self.eta
                                    )),
                            )
                            .child(
                                div()
                                    .h(px(10.))
                                    .w_full()
                                    .rounded_full()
                                    .bg(rgb(0x23262e))
                                    .child(
                                        div()
                                            .h_full()
                                            .rounded_full()
                                            .bg(rgb(0xe8a838))
                                            .w(relative(progress_width)),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .min_h(px(180.))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(0x9aa3b2))
                                    .mb_1()
                                    .child("LOG"),
                            )
                            .child(
                                div()
                                    .id("log")
                                    .flex_1()
                                    .p_3()
                                    .rounded_md()
                                    .bg(rgb(0x0e1015))
                                    .border_1()
                                    .border_color(rgb(0x2a2e38))
                                    .overflow_hidden()
                                    .text_xs()
                                    .text_color(rgb(0xaeb6c4))
                                    .font_family("JetBrainsMono Nerd Font")
                                    .children(self.log.iter().rev().take(18).rev().cloned().map(
                                        |line| {
                                            div()
                                                .whitespace_nowrap()
                                                .overflow_hidden()
                                                .child(line)
                                        },
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(0x6b7280))
                            .child(
                                "Shortcuts: Ctrl+V paste · Enter download · Esc cancel · Ctrl+Q quit · close mid-download resumes next launch",
                            ),
                    ),
            )
    }
}

fn main() {
    Application::new().run(|cx: &mut App| {
        cx.on_action(|_: &Quit, cx| cx.quit());

        cx.bind_keys([
            KeyBinding::new("ctrl-v", PasteUrl, Some("YtDlpApp")),
            KeyBinding::new("ctrl-shift-v", PasteUrl, Some("YtDlpApp")),
            KeyBinding::new("ctrl-l", ClearUrl, Some("YtDlpApp")),
            KeyBinding::new("enter", StartDownload, Some("YtDlpApp")),
            KeyBinding::new("escape", CancelDownload, Some("YtDlpApp")),
            KeyBinding::new("ctrl-q", Quit, None),
        ]);

        let bounds = Bounds::centered(None, size(px(780.), px(640.)), cx);
        let window = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                |_, cx| cx.new(YtDlpApp::new),
            )
            .unwrap();

        let view = window.update(cx, |_, _, cx| cx.entity()).unwrap();
        cx.observe_keystrokes(move |event, _, cx| {
            view.update(cx, |app, cx| {
                app.on_keystroke(&event.keystroke, cx);
            });
        })
        .detach();

        window
            .update(cx, |view, window, cx| {
                window.focus(&view.focus_handle(cx));
                cx.activate(true);
            })
            .ok();
    });
}
