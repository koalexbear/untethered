//! Playing in the timeline (ROADMAP P2), as Discord does: a video plays where
//! it is, and an audio file or voice message gets a player with seek. One
//! plays at a time; opening the viewer, another room, or another file stops
//! it, and so does closing the window. The file is fetched (decrypted) into
//! the private runtime directory on Linux and played through GStreamer; on
//! Windows into the temporary directory, read into memory and removed as
//! Media Foundation opens it (player.rs).
use crate::{
    App, Msg,
    backend::Command,
    media::Media,
    player::{Control, Event, Player},
};
use iced::Task;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// How long a playing video's controls stay after the pointer last moved
/// over it, as on Discord.
const PEEK: Duration = Duration::from_millis(2500);

pub enum Source {
    Attachment(Media),
    Link(String),
}

pub struct InlinePlayer {
    pub room: String,
    pub event: String,
    pub player: Option<Player>,
    pub failed: bool,
    pub link: bool,
    download: Option<iced::task::Handle>,
    epoch: u64,
    file: Option<tempfile::TempPath>,
    /// Until when the controls show while it plays.
    peek_until: Option<Instant>,
}

/// Whether a video's controls show: always while it's paused or over, and
/// while it plays only for a moment after the pointer moves over it.
fn controls_shown(playing: bool, peek_until: Option<Instant>, now: Instant) -> bool {
    !playing || peek_until.is_some_and(|until| now < until)
}

impl App {
    /// Play `media` (the message `event`'s) in place, or pause and resume it.
    pub fn play_inline(&mut self, event: String, source: Source) -> Task<Msg> {
        if let Some(p) = self
            .inline_player
            .as_mut()
            .filter(|p| p.event == event && p.room == self.selected)
        {
            if let Some(player) = &mut p.player {
                player.control(Control::Toggle);
            }
            p.peek_until = Some(Instant::now() + PEEK);
            return Task::none();
        }
        crate::player::warm_up();
        // A completion can arrive after stopping, including after a room switch.
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let epoch = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::var_os("XDG_RUNTIME_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let file = tempfile::Builder::new()
            .prefix("untethered-play-")
            .tempfile_in(dir)
            .ok();
        let (writer, file) = file.map(|f| f.into_parts()).unzip();
        // Dropping the old one stops it and removes its file.
        self.inline_player = Some(InlinePlayer {
            room: self.selected.clone(),
            event,
            player: None,
            failed: writer.is_none(),
            link: matches!(source, Source::Link(_)),
            download: None,
            epoch,
            file,
            // It was just clicked: the pointer is over it.
            peek_until: Some(Instant::now() + PEEK),
        });
        let Some(writer) = writer else {
            return Task::none();
        };
        let media = match source {
            Source::Attachment(media) => media,
            Source::Link(url) => {
                let (task, handle) = Task::perform(fetch_link(url, writer), move |ok| {
                    Msg::InlineFetched(epoch, ok)
                })
                .abortable();
                if let Some(player) = &mut self.inline_player {
                    player.download = Some(handle.abort_on_drop());
                }
                return task;
            }
        };
        let (tx, rx) = async_channel::bounded(1);
        if self
            .commands
            .try_send(Command::Fetch {
                media,
                file: writer,
                result: tx,
            })
            .is_err()
        {
            return Task::done(Msg::InlineFetched(epoch, false));
        }
        let (task, handle) =
            Task::perform(async move { rx.recv().await.unwrap_or(false) }, move |ok| {
                Msg::InlineFetched(epoch, ok)
            })
            .abortable();
        if let Some(player) = &mut self.inline_player {
            player.download = Some(handle.abort_on_drop());
        }
        task
    }

    pub fn inline_fetched(&mut self, epoch: u64, ok: bool) {
        let Some(p) = self.inline_player.as_mut().filter(|p| p.epoch == epoch) else {
            return;
        };
        match p.file.as_ref().filter(|_| ok).map(|f| Player::open(f)) {
            Some(Ok(player)) => p.player = Some(player),
            Some(Err(reason)) => {
                eprintln!("Inline player: {reason}");
                p.failed = true;
            }
            None => p.failed = true,
        }
    }

    pub fn inline_event(&mut self, event: Event) {
        let Some(p) = &mut self.inline_player else {
            return;
        };
        let Some(player) = &mut p.player else {
            return;
        };
        match event {
            Event::Frame(frame) => {
                player.frame = Some(frame);
                player.poll();
            }
            Event::Ended => player.finished(),
            Event::Failed(reason) => {
                eprintln!("Inline player: {reason}");
                p.player = None;
                p.failed = true;
            }
        }
    }

    pub fn inline_control(&mut self, control: Control) {
        let Some(p) = &mut self.inline_player else {
            return;
        };
        if let Some(player) = &mut p.player {
            player.control(control);
            p.peek_until = Some(Instant::now() + PEEK);
        }
    }

    /// The pointer moved over the playing video (true), or left it.
    pub fn inline_pointer(&mut self, over: bool) {
        if let Some(p) = &mut self.inline_player {
            p.peek_until = over.then(|| Instant::now() + PEEK);
        }
    }

    /// Whether the controls over the video `event` show now. The tick that
    /// moves the time on while it plays redraws it as they hide.
    pub fn inline_controls(&self, event: &str) -> bool {
        self.inline_playing(Some(event))
            .and_then(|p| Some((p.player.as_ref()?, p.peek_until)))
            .is_some_and(|(player, until)| controls_shown(player.playing, until, Instant::now()))
    }

    pub fn inline_scrub(&mut self, at: f32) {
        if let Some(player) = self.inline_player.as_mut().and_then(|p| p.player.as_mut()) {
            player.scrub = Some(at);
        }
    }

    /// While something plays, its position moves on; audio has no frames
    /// to read it from.
    pub fn inline_tick(&mut self) {
        if let Some(player) = self.inline_player.as_mut().and_then(|p| p.player.as_mut()) {
            player.poll();
        }
    }

    /// The player for the message `event` in the open room, if it's that one.
    pub fn inline_playing(&self, event: Option<&str>) -> Option<&InlinePlayer> {
        self.inline_player
            .as_ref()
            .filter(|p| p.room == self.selected && Some(p.event.as_str()) == event)
    }

    /// Whether a tick should move the shown position on.
    pub fn inline_running(&self) -> bool {
        self.inline_player
            .as_ref()
            .and_then(|p| p.player.as_ref())
            .is_some_and(|p| p.playing)
    }

    pub fn stop_inline(&mut self) {
        self.inline_player = None;
    }
}

/// Fetch only on Play, without the Matrix client's credentials. Bound both
/// the streamed bytes and elapsed time, including for chunked responses.
async fn fetch_link(url: String, writer: std::fs::File) -> bool {
    use tokio::io::AsyncWriteExt;
    let mut file = tokio::fs::File::from_std(writer);
    let Ok(client) = reqwest_sdk::Client::builder()
        .referer(false)
        .https_only(url.starts_with("https://"))
        .timeout(Duration::from_secs(90))
        .build()
    else {
        return false;
    };
    let Ok(mut response) = client
        .get(url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
    else {
        return false;
    };
    let limit = crate::media::MAX_BYTES;
    if response.content_length().is_some_and(|size| size > limit) {
        return false;
    }
    let mut bytes = 0;
    let mut header = Vec::with_capacity(12);
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                bytes += chunk.len() as u64;
                if bytes > limit {
                    return false;
                }
                header.extend_from_slice(&chunk[..(12 - header.len()).min(chunk.len())]);
                if file.write_all(&chunk).await.is_err() {
                    return false;
                }
            }
            Ok(None) => break,
            Err(_) => return false,
        }
    }
    // Don't hand HTML error pages or playlists to the platform player.
    (header.get(4..8) == Some(b"ftyp") || header.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]))
        && file.flush().await.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_to_the_tray_cancels_a_video_that_is_loading() {
        use crate::tray;
        use iced::futures::{FutureExt, StreamExt};
        use std::io::Write;

        let clip = || {
            let content = serde_json::json!({
                "msgtype": "m.video", "url": "mxc://h/clip", "body": "clip.mp4"
            });
            Source::Attachment(Media::parse(&content).unwrap())
        };
        let (backend, commands) = async_channel::bounded(4);
        let mut app = App::new(backend);
        let _ = app.open_window();
        let task = app.play_inline("$clip".into(), clip());
        let Ok(Command::Fetch {
            mut file, result, ..
        }) = commands.try_recv()
        else {
            panic!("a click on Play fetches the video");
        };
        let loading = app.inline_player.as_ref().unwrap();
        let epoch = loading.epoch;
        let copy = loading.file.as_ref().unwrap().to_path_buf();
        let mut task = iced_runtime::task::into_stream(task).unwrap();
        assert!(task.next().now_or_never().is_none(), "still loading");

        let _ = app.tray_event(tray::Event::Hide(app.main_window_id().unwrap()));
        assert!(app.inline_player.is_none());
        // The engine sees that nobody waits for the download any more.
        assert!(task.next().now_or_never().unwrap().is_none());
        drop(task);
        assert!(result.is_closed());
        // What it was still writing doesn't bring the copy back.
        file.write_all(b"late").unwrap();
        drop(file);
        assert!(!copy.exists());

        // Played again in the new window, the video isn't failed by the
        // first download's answer.
        let _ = app.open_window();
        let _task = app.play_inline("$clip".into(), clip());
        app.inline_fetched(epoch, false);
        assert!(!app.inline_player.as_ref().unwrap().failed);
    }

    #[test]
    fn controls_hide_a_moment_after_the_pointer_stops_while_it_plays() {
        let now = Instant::now();
        // Paused or over: always.
        assert!(controls_shown(false, None, now));
        // Playing: just after the pointer moved, not once that's past or
        // the pointer left.
        assert!(controls_shown(true, Some(now + PEEK), now));
        assert!(!controls_shown(
            true,
            Some(now),
            now + Duration::from_millis(1)
        ));
        assert!(!controls_shown(true, None, now));
    }
}
