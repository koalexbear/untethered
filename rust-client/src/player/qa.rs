//! Debug builds: `UNTETHERED_QA_PLAY=<file>` plays a file through the
//! player with no window, driving it as the viewer does (play, pause, seek,
//! mute, the end, again), checks what comes back and exits 0 if all passed
//! (scripts/qa_windows_video.py runs the Windows build under Wine). The
//! report goes to stderr and, with `UNTETHERED_QA_PLAY_OUT=<dir>`, to
//! `report.txt` there with PNGs of the first picture and one after a seek.
use super::{Control, Event, Player};
use iced::widget::image::Handle;
use std::{
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

struct Run {
    player: Player,
    started: Instant,
    pictures: u32,
    ended: bool,
    failed: Option<String>,
    lines: Vec<String>,
    passed: bool,
    out: Option<PathBuf>,
}

impl Run {
    /// Handle the player's events as the app does, for `time`.
    fn pump(&mut self, time: Duration) {
        let until = Instant::now() + time;
        self.pump_until(until, |_| false);
    }

    /// Handle events until `done` or `until`; whether `done` came true.
    fn pump_until(&mut self, until: Instant, done: impl Fn(&Self) -> bool) -> bool {
        loop {
            while let Ok(event) = self.player.feed.events.try_recv() {
                match event {
                    Event::Frame(frame) => {
                        self.player.frame = Some(frame);
                        self.pictures += 1;
                    }
                    Event::Ended => {
                        self.player.finished();
                        self.ended = true;
                    }
                    Event::Failed(reason) => self.failed = Some(reason),
                }
            }
            self.player.poll();
            if done(self) {
                return true;
            }
            if Instant::now() >= until || self.failed.is_some() {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn say(&mut self, line: String) {
        let line = format!("[{:6.2}s] {line}", self.started.elapsed().as_secs_f32());
        eprintln!("{line}");
        self.lines.push(line);
    }

    fn check(&mut self, ok: bool, what: String) {
        self.passed &= ok;
        self.say(format!("{} {what}", if ok { "ok  " } else { "FAIL" }));
    }

    fn position(&self) -> f32 {
        self.player.position.as_secs_f32()
    }

    /// Save the shown picture as a PNG in the output directory.
    fn save(&mut self, name: &str) {
        let (
            Some(dir),
            Some(Handle::Rgba {
                width,
                height,
                pixels,
                ..
            }),
        ) = (&self.out, &self.player.frame)
        else {
            return;
        };
        let path = dir.join(name);
        let saved = image::save_buffer(&path, pixels, *width, *height, image::ColorType::Rgba8);
        let line = match saved {
            Ok(()) => format!("saved {} ({width}x{height})", path.display()),
            Err(e) => format!("couldn't save {}: {e}", path.display()),
        };
        self.say(line);
    }
}

pub fn play(file: &Path) -> i32 {
    let out = std::env::var_os("UNTETHERED_QA_PLAY_OUT").map(PathBuf::from);
    if let Some(dir) = &out {
        let _ = std::fs::create_dir_all(dir);
    }
    // Windows removes the file it plays: give it a copy.
    let dir = out.clone().unwrap_or_else(std::env::temp_dir);
    let copy = dir.join(format!(
        "qa-playing.{}",
        file.extension().and_then(|e| e.to_str()).unwrap_or("mp4")
    ));
    if let Err(e) = std::fs::copy(file, &copy) {
        eprintln!("FAIL can't copy {}: {e}", file.display());
        return 1;
    }
    // The poster and duration a video being sent gets (ROADMAP P5).
    let poster = super::poster(&copy);
    let started = Instant::now();
    let player = match Player::open(&copy) {
        Ok(player) => player,
        Err(reason) => {
            eprintln!("FAIL the player didn't open: {reason}");
            return 1;
        }
    };
    let mut run = Run {
        player,
        started,
        pictures: 0,
        ended: false,
        failed: None,
        lines: Vec::new(),
        passed: true,
        out,
    };
    // The wall clock at the start, to line the report up with a recording.
    let epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
        - started.elapsed().as_secs_f64();
    run.say(format!(
        "playing {} (started at {epoch:.3})",
        file.display()
    ));
    match poster {
        Ok(p) => run.check(
            p.width > 0
                && p.pixels.len() == p.width as usize * p.height as usize * 4
                && p.duration.is_some(),
            format!(
                "poster for sending: {}x{}, duration {:?}",
                p.width, p.height, p.duration
            ),
        ),
        Err(reason) => run.check(false, format!("poster for sending: {reason}")),
    }
    script(&mut run);
    if let Some(reason) = run.failed.clone() {
        run.check(false, format!("the player failed: {reason}"));
    }
    run.say(if run.passed { "PASS" } else { "FAIL" }.to_owned());
    if let Some(dir) = &run.out
        && let Ok(mut report) = std::fs::File::create(dir.join("report.txt"))
    {
        let _ = writeln!(report, "{}", run.lines.join("\n"));
    }
    let passed = run.passed;
    drop(run);
    let _ = std::fs::remove_file(&copy);
    if passed { 0 } else { 1 }
}

fn script(run: &mut Run) {
    let soon = |s: u64| Instant::now() + Duration::from_secs(s);
    // The first picture, as the viewer shows it.
    let first = run.pump_until(soon(15), |r| r.pictures > 0 && r.player.duration.is_some());
    let waited = run.started.elapsed().as_millis();
    run.check(
        first,
        format!("first picture and duration after {waited} ms"),
    );
    if !first {
        return;
    }
    let total = run.player.duration.unwrap_or_default().as_secs_f32();
    run.say(format!("duration {total:.2} s"));
    run.save("first.png");
    #[cfg(windows)]
    {
        let gone = std::fs::read_dir(run.out.clone().unwrap_or_else(std::env::temp_dir))
            .map(|d| {
                !d.flatten()
                    .any(|e| e.file_name().to_string_lossy().starts_with("qa-playing"))
            })
            .unwrap_or(false);
        run.check(
            gone,
            "the file was removed once read (playing from memory)".into(),
        );
    }
    // It plays on, pictures coming. The position follows the sound, and a
    // sound output can be slow to start: PulseAudio's takes a second here,
    // which GStreamer waits out and Wine's audio clock crawls through. So
    // the first start only has to move; real time is checked after the
    // seeks below.
    let started = Instant::now();
    let under_way = run.pump_until(soon(5), |r| r.player.position.as_secs_f32() > 0.1);
    let at = run.position();
    let waited = started.elapsed().as_secs_f32();
    run.check(
        under_way,
        format!("under way: position {at:.2} s after {waited:.2} s"),
    );
    #[cfg(windows)]
    {
        let formats = run.player.pipeline.formats();
        run.say(format!("formats: {formats}"));
    }
    let (from, pictures) = (run.position(), run.pictures);
    run.pump(Duration::from_millis(1500));
    let moved = run.position() - from;
    let shown = run.pictures - pictures;
    run.check(
        moved > 0.5 && shown >= 10,
        format!("plays on: position moved {moved:.2} s and {shown} pictures in 1.5 s"),
    );
    // Pause holds the position.
    run.player.control(Control::Toggle);
    run.pump(Duration::from_millis(200));
    let held = run.position();
    let pictures = run.pictures;
    run.pump(Duration::from_millis(800));
    run.check(
        !run.player.playing && (run.position() - held).abs() < 0.05 && run.pictures == pictures,
        format!(
            "paused: position {held:.2} -> {:.2} s, {} pictures",
            run.position(),
            run.pictures - pictures
        ),
    );
    // Seeking while paused shows the picture there.
    let pictures = run.pictures;
    run.player.control(Control::Seek(0.5));
    let shown = run.pump_until(soon(5), |r| r.pictures > pictures);
    run.pump(Duration::from_millis(300));
    let middle = run.position();
    run.check(
        shown && (middle - total / 2.).abs() < 0.3,
        format!("seek to the middle while paused: picture shown {shown}, position {middle:.2} s"),
    );
    run.save("middle.png");
    // Muted, it plays on from there.
    run.player.control(Control::Mute);
    run.player.control(Control::Toggle);
    run.pump(Duration::from_millis(1000));
    let moved = run.position() - middle;
    run.check(
        run.player.muted && (moved - 1.).abs() < 0.3,
        format!("muted and playing: moved {moved:.2} s in 1 s"),
    );
    run.player.control(Control::Mute);
    // The end comes, at the duration.
    run.player.control(Control::Seek(0.9));
    let wait = Duration::from_secs_f32(total * 0.1 + 5.);
    let ended = run.pump_until(Instant::now() + wait, |r| r.ended);
    run.check(
        ended && (run.position() - total).abs() < 0.3,
        format!("ended at {:.2} s of {total:.2}", run.position()),
    );
    // Play again starts over, in real time.
    let pictures = run.pictures;
    run.player.control(Control::Toggle);
    run.pump(Duration::from_millis(1000));
    run.check(
        run.player.playing && (run.position() - 1.).abs() < 0.3 && run.pictures >= 10 + pictures,
        format!(
            "again from the start: position {:.2} s, {} pictures",
            run.position(),
            run.pictures - pictures
        ),
    );
}
